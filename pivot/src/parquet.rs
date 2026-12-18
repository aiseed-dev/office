//! **A large table kept in a Parquet file** (docs/design/large-table.ja.adoc,
//! step 3, 2026-12-17).
//!
//! [`write`] puts a [`DataTable`] into a Parquet file; [`read`] makes one from
//! the bytes of a file. Both go through the Arrow conversion of
//! [`crate::arrow`] ([`arrow::read_table`] and [`arrow::to_table`]), so the
//! column types in a file are the ones `write_df` and `read_df` use.
//!
//! A Parquet file is a received file, so [`read`] refuses before it decodes
//! anything when the file declares more than [`Limits`] allow. The numbers a
//! file declares can be false, so the reader also checks the page headers
//! itself (see [`read_with_limits`]) before it lets polars decode a page.

use std::io::{Cursor, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};

use polars::prelude::*;
use polars_arrow::array::{
    new_empty_array, Array, DictionaryArray, Utf8Array, Utf8ViewArray,
};
use polars_arrow::datatypes::{ArrowDataType, Field, IntegerType};

use book::datatable::DataTable;
use book::zipguard::EXPANDED_LIMIT;

use crate::arrow::{column_values, read_table, to_table, Frame};

/// What a Parquet file may hold. A file over a limit is refused before its
/// data is decoded.
#[derive(Debug, Clone)]
pub struct Limits {
    /// The bytes that all pages together expand to (the sum of the sizes the
    /// file declares, and the sum of the sizes the page headers declare).
    /// The same 1 GiB as an archive (`book::zipguard::EXPANDED_LIMIT`).
    pub expanded_bytes: u64,
    /// The most columns. A sheet has 16,384 columns (`book::calc::WHOLE_COLS`
    /// is the index of the last one).
    pub columns: usize,
    /// The most rows (the header row is not counted). `Pos` rows are `u32`,
    /// and the header takes one of them, so a table has at most `u32::MAX - 1`
    /// rows below it. Excel's 1,048,576 rows is not the bound: a table that is
    /// longer is kept (only the save to xlsx refuses it).
    pub rows: usize,
    /// The most cells (rows times columns). A null costs a fraction of a bit in
    /// a file and eight bytes or more in memory, so the size limit alone does
    /// not bound the memory.
    /// While a file is read, a cell takes 8 bytes in the polars frame, 16 to 24
    /// in the columns that `to_table` collects and about 8 in the table, and one
    /// column at a time takes 40 bytes a cell as `Value` (`size_of::<Value>()`).
    /// 2^26 cells (10 columns of 6.7 million rows) is about 2 GiB at the peak.
    /// The number was chosen when this was written (2026-12-17), for that peak.
    pub cells: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            expanded_bytes: EXPANDED_LIMIT,
            columns: book::calc::WHOLE_COLS as usize + 1,
            rows: u32::MAX as usize - 1,
            cells: 1 << 26,
        }
    }
}

// ---- messages ---------------------------------------------------------------

fn not_parquet() -> String {
    "Parquet のファイルではありません。開きません".to_string()
}

fn damaged(what: &str) -> String {
    format!("Parquet のファイルが壊れています({what})。開きません")
}

fn polars_err(e: impl std::fmt::Display) -> String {
    format!("Parquet のデータが読めません: {e}")
}

fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The error text of a file that expands to more than the limit, in the words of
/// `book::zipguard::too_big()`
pub fn too_big(limit: u64) -> String {
    let size = if limit.is_multiple_of(1 << 30) {
        format!("{} GiB", limit >> 30)
    } else {
        format!("{} バイト", grouped(limit))
    };
    format!("Parquet のファイルを展開した大きさが上限({size})を超えます。開きません")
}

fn too_many(what: &str, unit: &str, n: u64, max: u64) -> String {
    format!(
        "Parquet のファイルの{what}が {} {unit}あり、上限({} {unit})を超えます。開きません",
        grouped(n),
        grouped(max)
    )
}

// ---- writing ----------------------------------------------------------------

/// Writes the table as a Parquet file.
///
/// The column types are those of [`crate::arrow::read_table`]: Int64 for whole
/// numbers, Float64, Date32 for whole dates, Timestamp (microseconds) for dates
/// with a time and for times and durations, Boolean and String, so polars, DuckDB
/// and pandas read them as such. The type is taken from the values at the time of
/// writing: a column of whole numbers is Int64 even if the sheet later gets a
/// fraction. A column with nothing in it is typed by its kind: text is String,
/// logical is Boolean and a number is Float64 (or Date32 or Timestamp by its
/// number format), so it comes back as the same kind.
///
/// Compression is zstd at polars' default: `ParquetCompression::Zstd(None)`
/// passes level 0 to zstd, which means zstd's own default (level 3). Row groups
/// are polars' default of 262,144 rows, and pages are 1 MiB.
pub fn write(table: &DataTable, date1904: bool, out: impl Write) -> Result<(), String> {
    let frame = read_table(table, date1904);
    write_frame(&frame, out)
}

fn write_frame(frame: &Frame, out: impl Write) -> Result<(), String> {
    let mut df = frame_to_df(frame)?;
    ParquetWriter::new(out)
        .with_compression(ParquetCompression::Zstd(None))
        .finish(&mut df)
        .map(|_| ())
        .map_err(|e| format!("Parquet のファイルに書けません: {e}"))
}

fn frame_to_df(frame: &Frame) -> Result<DataFrame, String> {
    let mut cols = Vec::with_capacity(frame.fields.len());
    for (c, fl) in frame.fields.iter().enumerate() {
        let arrays: Vec<Box<dyn Array>> = frame.chunks.iter().filter_map(|k| k.get(c).cloned()).collect();
        let s = Series::try_from((fl, arrays)).map_err(polars_err)?;
        cols.push(Column::from(s));
    }
    DataFrame::new(frame.rows(), cols).map_err(polars_err)
}

// ---- reading ----------------------------------------------------------------

/// Reads a Parquet file into a table, with the limits of [`Limits::default`].
/// See [`read_with_limits`].
pub fn read(bytes: &[u8], date1904: bool) -> Result<DataTable, String> {
    read_with_limits(bytes, date1904, &Limits::default())
}

/// Reads a Parquet file into a table.
///
/// The conversion is that of [`crate::arrow::to_table`]: every column type that
/// `write_df` accepts is accepted, and a type it refuses (a list, a struct,
/// binary) is refused with a message that names the column and its type. Files
/// of other tools are read: snappy, gzip, lz4, brotli, zstd and uncompressed,
/// dictionary-encoded text, several row groups, nulls. A file with no column
/// is refused, as a table has at least one.
///
/// Before polars decodes a page the reader checks, from the metadata and from
/// the page headers:
///
/// * the footer is a well-formed Thrift structure whose lists and strings are
///   not longer than the footer itself (polars sizes a `Vec` from the count a
///   list declares, so a count of two billion would ask for hundreds of
///   gigabytes);
/// * the columns, the rows and the cells are within `limits`;
/// * every column chunk lies inside the file;
/// * the sum of the uncompressed sizes that the column chunks declare, and the
///   sum of the ones the page headers declare, are within `limits`. The reader
///   makes the buffer of a page as large as its header says, so the second
///   sum is what bounds the memory of decompression;
/// * a page does not declare more values than its row group has rows.
///
/// After the decode, the bytes of text are counted once more, because a
/// dictionary page can be referred to by every row.
///
/// A panic inside polars becomes an error.
pub fn read_with_limits(bytes: &[u8], date1904: bool, limits: &Limits) -> Result<DataTable, String> {
    match catch_unwind(AssertUnwindSafe(|| read_inner(bytes, date1904, limits))) {
        Ok(r) => r,
        Err(_) => Err(damaged("読み込みの途中で内部のエラーが起きました")),
    }
}

const MAGIC: &[u8; 4] = b"PAR1";

fn read_inner(bytes: &[u8], date1904: bool, limits: &Limits) -> Result<DataTable, String> {
    // The envelope: PAR1, the footer, its length, PAR1
    let len = bytes.len();
    if len < 12 || &bytes[..4] != MAGIC || &bytes[len - 4..] != MAGIC {
        return Err(not_parquet());
    }
    let footer_len = u32::from_le_bytes(bytes[len - 8..len - 4].try_into().expect("4 bytes")) as usize;
    if footer_len > len - 12 {
        return Err(damaged("終わりの管理情報の大きさが合いません"));
    }
    let footer_start = len - 8 - footer_len;
    if Walk::new(&bytes[footer_start..len - 8]).strukt(0).is_none() {
        return Err(damaged("終わりの管理情報が読めません"));
    }

    let mut reader = ParquetReader::new(Cursor::new(bytes));
    let meta = reader.get_metadata().map_err(polars_err)?.clone();
    let schema = reader.schema().map_err(polars_err)?;

    // Limits, from the metadata
    let cols = schema.len();
    if cols > limits.columns || meta.schema().columns().len() > limits.columns {
        return Err(too_many("列", "列", cols.max(meta.schema().columns().len()) as u64, limits.columns as u64));
    }
    let mut rows: usize = 0;
    for rg in &meta.row_groups {
        rows = rows.checked_add(rg.num_rows()).ok_or_else(|| damaged("行の数が合いません"))?;
    }
    if rows != meta.num_rows {
        return Err(damaged("行の数が合いません"));
    }
    if rows > limits.rows {
        return Err(too_many("行", "行", rows as u64, limits.rows as u64));
    }
    let cells = rows as u64 * cols as u64;
    if cells > limits.cells {
        return Err(too_many("セル", "個", cells, limits.cells));
    }
    let mut declared: u64 = 0;
    for rg in &meta.row_groups {
        for ch in rg.parquet_columns() {
            let n = u64::try_from(ch.uncompressed_size()).map_err(|_| damaged("列の大きさが負です"))?;
            declared = declared.saturating_add(n);
        }
    }
    if declared > limits.expanded_bytes {
        return Err(too_big(limits.expanded_bytes));
    }

    // A type that cannot be put into a sheet is refused before its data is
    // decoded. An empty array of the type goes through the same conversion.
    let ep = book::calc::excel_epoch(date1904);
    for (name, fl) in schema.iter() {
        column_values(new_empty_array(fl.dtype().clone()).as_ref(), name, ep)?;
    }

    // The page headers
    let mut real: u64 = 0;
    for rg in &meta.row_groups {
        for ch in rg.parquet_columns() {
            let start = ch.dictionary_page_offset().unwrap_or_else(|| ch.data_page_offset());
            let size = ch.compressed_size();
            let (start, size) = match (u64::try_from(start), u64::try_from(size)) {
                (Ok(a), Ok(b)) => (a, b),
                _ => return Err(damaged("列の位置が負です")),
            };
            let total = u64::try_from(ch.num_values()).map_err(|_| damaged("値の数が負です"))?;
            // A chunk with no value and no byte has no place in the file
            // (pyarrow writes offset 0 for such a column of a table without rows)
            if size == 0 && total == 0 {
                continue;
            }
            let end = start.checked_add(size).ok_or_else(|| damaged("列の位置が合いません"))?;
            if start < 4 || end > footer_start as u64 {
                return Err(damaged("列のデータがファイルの外にあります"));
            }
            let chunk = &bytes[start as usize..end as usize];
            if total > rg.num_rows() as u64 {
                return Err(damaged("列の値の数が行の数より多くなっています"));
            }
            real = real.saturating_add(scan_pages(chunk, total, rg.num_rows() as u64)?);
            if real > limits.expanded_bytes {
                return Err(too_big(limits.expanded_bytes));
            }
        }
    }

    let df = reader.finish().map_err(polars_err)?;
    let frame = df_to_frame(df)?;

    // The text that the rows refer to, which a dictionary page can multiply
    let mut text: u64 = 0;
    for chunk in &frame.chunks {
        for a in chunk {
            text = text.saturating_add(text_bytes(a.as_ref()));
        }
    }
    if text > limits.expanded_bytes {
        return Err(too_big(limits.expanded_bytes));
    }

    to_table(&frame, date1904)
}

/// Walks the pages of one column chunk by their headers, the way polars does
/// (it stops when the pages have given the values the chunk declares). Returns the
/// sum of the uncompressed sizes the headers declare.
fn scan_pages(chunk: &[u8], total_values: u64, rg_rows: u64) -> Result<u64, String> {
    let mut pos = 0usize;
    let mut seen = 0u64;
    let mut sum = 0u64;
    while seen < total_values {
        let mut w = Walk::new(&chunk[pos..]);
        let h = w.strukt(0).ok_or_else(|| damaged("ページの見出しが読めません"))?;
        let int = |id: i16| -> Option<i64> {
            h.iter().find_map(|(i, f)| match f {
                F::Int(v) if *i == id => Some(*v),
                _ => None,
            })
        };
        let sub_values = |id: i16| -> Option<i64> {
            h.iter().find_map(|(i, f)| match f {
                F::Struct(s) if *i == id => s.iter().find_map(|(j, g)| match g {
                    F::Int(v) if *j == 1 => Some(*v),
                    _ => None,
                }),
                _ => None,
            })
        };
        let kind = int(1).ok_or_else(|| damaged("ページの見出しに種類がありません"))?;
        let uncompressed = u64::try_from(int(2).ok_or_else(|| damaged("ページの見出しに大きさがありません"))?)
            .map_err(|_| damaged("ページの大きさが負です"))?;
        let compressed = u64::try_from(int(3).ok_or_else(|| damaged("ページの見出しに大きさがありません"))?)
            .map_err(|_| damaged("ページの大きさが負です"))?;
        let next = (pos as u64)
            .checked_add(w.p as u64)
            .and_then(|n| n.checked_add(compressed))
            .filter(|n| *n <= chunk.len() as u64)
            .ok_or_else(|| damaged("ページが列の外にあります"))?;
        sum = sum.saturating_add(uncompressed);
        match kind {
            // dictionary page: every entry takes at least one byte
            2 => {
                let n = sub_values(7).ok_or_else(|| damaged("辞書ページの見出しが読めません"))?;
                if u64::try_from(n).map_or(true, |n| n > uncompressed) {
                    return Err(damaged("辞書ページの値の数が大きさに合いません"));
                }
            }
            // data page, version 1 or 2
            0 | 3 => {
                let n = sub_values(if kind == 0 { 5 } else { 8 })
                    .ok_or_else(|| damaged("データページの見出しが読めません"))?;
                let n = u64::try_from(n).map_err(|_| damaged("ページの値の数が負です"))?;
                if n > rg_rows {
                    return Err(damaged("ページの値の数が行の数より多くなっています"));
                }
                seen += n;
            }
            _ => return Err(damaged("ページの種類が分かりません")),
        }
        pos = next as usize;
    }
    Ok(sum)
}

// ---- Thrift compact protocol, just enough to bound what a header declares ----

enum F {
    Int(i64),
    Struct(Vec<(i16, F)>),
    Other,
}

struct Walk<'a> {
    b: &'a [u8],
    p: usize,
}

/// The deepest nesting of structs and lists that a footer or a page header may have
const DEPTH: u32 = 32;

impl<'a> Walk<'a> {
    fn new(b: &'a [u8]) -> Walk<'a> {
        Walk { b, p: 0 }
    }

    fn left(&self) -> usize {
        self.b.len() - self.p
    }

    fn byte(&mut self) -> Option<u8> {
        let x = *self.b.get(self.p)?;
        self.p += 1;
        Some(x)
    }

    fn skip(&mut self, n: u64) -> Option<()> {
        if n > self.left() as u64 {
            return None;
        }
        self.p += n as usize;
        Some(())
    }

    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let x = self.byte()?;
            v |= ((x & 0x7f) as u64) << (7 * i);
            if x & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    fn zigzag(&mut self) -> Option<i64> {
        let v = self.varint()?;
        Some(((v >> 1) as i64) ^ -((v & 1) as i64))
    }

    /// A struct up to its stop byte: the field ids with the integers and the
    /// structs that they hold. Every count and length is checked against the bytes
    /// that are left (an element takes at least one byte).
    fn strukt(&mut self, depth: u32) -> Option<Vec<(i16, F)>> {
        if depth > DEPTH {
            return None;
        }
        let mut out = Vec::new();
        let mut id = 0i16;
        loop {
            let h = self.byte()?;
            if h == 0 {
                return Some(out);
            }
            let t = h & 15;
            id = match (h >> 4) as i16 {
                0 => i16::try_from(self.zigzag()?).ok()?,
                d => id.checked_add(d)?,
            };
            let v = self.value(t, depth)?;
            out.push((id, v));
        }
    }

    fn value(&mut self, t: u8, depth: u32) -> Option<F> {
        if depth > DEPTH {
            return None;
        }
        Some(match t {
            // a boolean field carries its value in the type
            1 | 2 => F::Other,
            3 => {
                self.skip(1)?;
                F::Other
            }
            4..=6 => F::Int(self.zigzag()?),
            7 => {
                self.skip(8)?;
                F::Other
            }
            8 => {
                let n = self.varint()?;
                self.skip(n)?;
                F::Other
            }
            9 | 10 => {
                let h = self.byte()?;
                let mut n = (h >> 4) as u64;
                if n == 15 {
                    n = self.varint()?;
                }
                if n > self.left() as u64 {
                    return None;
                }
                for _ in 0..n {
                    self.element(h & 15, depth)?;
                }
                F::Other
            }
            11 => {
                let n = self.varint()?;
                if n > 0 {
                    let kv = self.byte()?;
                    if n > self.left() as u64 {
                        return None;
                    }
                    for _ in 0..n {
                        self.element(kv >> 4, depth)?;
                        self.element(kv & 15, depth)?;
                    }
                }
                F::Other
            }
            12 => F::Struct(self.strukt(depth + 1)?),
            _ => return None,
        })
    }

    fn element(&mut self, t: u8, depth: u32) -> Option<()> {
        if t == 1 || t == 2 {
            // a boolean in a list takes a byte
            self.skip(1)
        } else {
            self.value(t, depth + 1).map(|_| ())
        }
    }
}

// ---- DataFrame <-> Frame ----------------------------------------------------

/// The arrow arrays of a data frame. `to_arrow` gives the logical types back
/// (a date as Date32, a categorical as a dictionary), which the physical chunks do not.
fn df_to_frame(df: DataFrame) -> Result<Frame, String> {
    let level = CompatLevel::newest();
    let mut cols: Vec<Series> = df.into_columns().into_iter().map(|c| c.take_materialized_series()).collect();
    // The chunks of a Frame run across the columns, so the columns must be cut the same way
    if cols.iter().any(|s| s.n_chunks() != cols[0].n_chunks()) {
        cols = cols.into_iter().map(|s| s.rechunk()).collect();
    }
    let mut fields = Vec::with_capacity(cols.len());
    let n = cols.first().map_or(0, |s| s.n_chunks());
    let mut chunks: Vec<Vec<Box<dyn Array>>> = (0..n).map(|_| Vec::with_capacity(cols.len())).collect();
    for s in &cols {
        fields.push(Field::new(s.name().clone(), s.dtype().to_arrow(level), true));
        for (i, chunk) in chunks.iter_mut().enumerate() {
            chunk.push(s.to_arrow(i, level));
        }
    }
    Ok(Frame { fields, chunks })
}

/// The bytes of text that the rows of one column refer to
fn text_bytes(a: &dyn Array) -> u64 {
    use ArrowDataType as T;
    match a.dtype() {
        T::Utf8View => a.as_any().downcast_ref::<Utf8ViewArray>().map_or(0, |s| s.total_bytes_len() as u64),
        T::Utf8 => a.as_any().downcast_ref::<Utf8Array<i32>>().map_or(0, |s| s.values().len() as u64),
        T::LargeUtf8 => a.as_any().downcast_ref::<Utf8Array<i64>>().map_or(0, |s| s.values().len() as u64),
        T::Dictionary(key, _, _) => {
            macro_rules! dict {
                ($k:ty) => {{
                    let d = a.as_any().downcast_ref::<DictionaryArray<$k>>().expect("Dictionary");
                    // the longest entry for every row: never less than the truth
                    d.keys().len() as u64 * longest(d.values().as_ref())
                }};
            }
            match key {
                IntegerType::Int8 => dict!(i8),
                IntegerType::Int16 => dict!(i16),
                IntegerType::Int32 => dict!(i32),
                IntegerType::Int64 => dict!(i64),
                IntegerType::UInt8 => dict!(u8),
                IntegerType::UInt16 => dict!(u16),
                IntegerType::UInt32 => dict!(u32),
                IntegerType::UInt64 => dict!(u64),
                _ => 0,
            }
        }
        _ => 0,
    }
}

fn longest(values: &dyn Array) -> u64 {
    use ArrowDataType as T;
    match values.dtype() {
        T::Utf8View => values
            .as_any()
            .downcast_ref::<Utf8ViewArray>()
            .map_or(0, |s| s.values_iter().map(|x| x.len() as u64).max().unwrap_or(0)),
        T::Utf8 => values
            .as_any()
            .downcast_ref::<Utf8Array<i32>>()
            .map_or(0, |s| s.values_iter().map(|x| x.len() as u64).max().unwrap_or(0)),
        T::LargeUtf8 => values
            .as_any()
            .downcast_ref::<Utf8Array<i64>>()
            .map_or(0, |s| s.values_iter().map(|x| x.len() as u64).max().unwrap_or(0)),
        _ => 0,
    }
}

// ---- the file of a sheet ----------------------------------------------------

use std::path::{Path, PathBuf};

use book::Sheet;

/// The folder of the workbook as a real path, and `path` under it, with the checks that keep
/// the file inside the folder. `create` makes the folders in between (one at a time, so that
/// a folder that is a link to somewhere else is found before anything is made there).
fn resolve_under(dir: &Path, path: &str, create: bool) -> Result<PathBuf, String> {
    book::check_data_path(path)?;
    let root = std::fs::canonicalize(dir).map_err(|e| format!("文書のフォルダーが開けません: {e}"))?;
    let mut cur = root.clone();
    let parts: Vec<&str> = path.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        let next = cur.join(part);
        let last = i + 1 == parts.len();
        if last {
            // The file itself may not exist yet. If it does, it must be inside the folder.
            if let Ok(real) = std::fs::canonicalize(&next) {
                if !real.starts_with(&root) {
                    return Err("文書のフォルダーの外を指しているので、使いません".into());
                }
            }
            return Ok(next);
        }
        if !next.exists() && create {
            std::fs::create_dir(&next).map_err(|e| format!("フォルダー「{part}」を作れません: {e}"))?;
        }
        match std::fs::canonicalize(&next) {
            Ok(real) if real.starts_with(&root) && real.is_dir() => cur = real,
            Ok(_) => return Err("文書のフォルダーの外を指しているので、使いません".into()),
            // A folder that is not there (reading): the file is not there either
            Err(_) => return Ok(next.join(parts[i + 1..].join("/"))),
        }
    }
    Ok(cur)
}

/// Writes the data of a large-table sheet to the file its `data_file` names, under `dir`
/// (the folder of the workbook file).
///
/// Returns `Ok(false)` and writes nothing for a sheet that is not a large table or has no
/// `data_file`, and for one whose data was not read when the book was opened (`missing`) and
/// that has no rows, so a file that is not there is not made empty by a save. The path is
/// checked ([`book::check_data_path`]), the folders in between are made, and a folder that
/// leads outside `dir` through a link is refused. The data goes to a temporary file in the
/// same folder and is renamed over the target, so a failure keeps the old file.
pub fn save_sheet_file(sheet: &Sheet, dir: &Path, date1904: bool) -> Result<bool, String> {
    let (Some(table), Some(f)) = (&sheet.data, &sheet.data_file) else { return Ok(false) };
    if f.missing && table.rows() == 0 {
        return Ok(false);
    }
    let why = |e: String| format!("シート「{}」のデータのファイル「{}」: {e}", sheet.name, f.path);
    let target = resolve_under(dir, &f.path, true).map_err(why)?;
    let parent = target.parent().ok_or_else(|| why("置き場がありません".into()))?;
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = parent.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&tmp).map_err(|e| format!("書けません: {e}"))?;
        let mut out = std::io::BufWriter::new(file);
        write(table, date1904, &mut out)?;
        out.flush().map_err(|e| format!("書けません: {e}"))?;
        drop(out);
        std::fs::rename(&tmp, &target).map_err(|e| format!("書けません: {e}"))
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(why(e));
    }
    Ok(true)
}

/// Reads the file that the `data_file` of a sheet names, under `dir`, and puts its data in the
/// sheet. Returns what could not be done or does not fit, one thing per line, each naming the
/// sheet and the file.
///
/// A path that [`book::check_data_path`] refuses, or that leads outside `dir` (also through a
/// link), is not read. A file that is not there, is too big ([`Limits::default`]), or cannot
/// be read leaves the sheet as it was, with `missing` still true. When the file is read, its
/// column names and kinds win, and the number formats come from the table the sheet has now
/// (the `[.columns]` table of the text) by column name; a column that the text has no format
/// for keeps the one the file gave it (a date). Columns that only one of the two has, and
/// columns of another kind, are reported. Then `missing` is false.
pub fn load_sheet_file(sheet: &mut Sheet, dir: &Path, date1904: bool) -> Vec<String> {
    let Some(f) = sheet.data_file.clone() else { return Vec::new() };
    let head = format!("シート「{}」のデータのファイル「{}」: ", sheet.name, f.path);
    let fail = |why: String| vec![format!("{head}{why}")];
    let target = match resolve_under(dir, &f.path, false) {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let meta = match std::fs::metadata(&target) {
        Ok(m) if m.is_file() => m,
        Ok(_) => return fail("ファイルではありません。シートは空で開きます".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return fail("ファイルがありません。シートは空で開きます".into())
        }
        Err(e) => return fail(format!("開けません: {e}。シートは空で開きます")),
    };
    let limit = Limits::default().expanded_bytes;
    if meta.len() > limit {
        return fail(too_big(limit));
    }
    let bytes = match std::fs::read(&target) {
        Ok(b) => b,
        Err(e) => return fail(format!("読めません: {e}。シートは空で開きます")),
    };
    let mut table = match read(&bytes, date1904) {
        Ok(t) => t,
        Err(e) => return fail(format!("{e}。シートは空で開きます")),
    };
    drop(bytes);
    let mut report = Vec::new();
    if let Some(old) = sheet.data.clone() {
        for c in 0..table.cols() {
            let name = table.name(c).unwrap_or_default().to_string();
            match old.col_index(&name) {
                Some(o) => {
                    if old.kind(o) != table.kind(c) {
                        let label = |k: Option<book::ColumnKind>| k.map_or("", |k| k.label());
                        report.push(format!(
                            "{head}列「{name}」の型は、ブックの表では{}ですが、ファイルでは{}です。ファイルのとおりに開きます",
                            label(old.kind(o)),
                            label(table.kind(c))
                        ));
                    }
                    if let Some(code) = old.format(o).and_then(|f| f.number_format.clone()) {
                        let mut fmt = table.format(c).cloned().unwrap_or_default();
                        fmt.number_format = Some(code);
                        let _ = table.set_format(c, fmt);
                    }
                }
                None => report.push(format!("{head}列「{name}」は、ブックの表の列の一覧にありません")),
            }
        }
        for c in 0..old.cols() {
            let name = old.name(c).unwrap_or_default();
            if table.col_index(name).is_none() {
                report.push(format!("{head}列「{name}」が、ファイルにありません"));
            }
        }
    }
    sheet.set_data(table);
    if let Some(f) = sheet.data_file.as_mut() {
        f.missing = false;
    }
    report
}

/// Reads the Parquet file that a `table::` line of a text document names, under `dir` (the
/// folder of the document), and gives its data. The message of an `Err` is for the person
/// to read, and it is what the table shows in place of its rows.
///
/// The path has the same checks as the file of a sheet ([`book::check_data_path`], a path that
/// leaves `dir` also through a link is refused) and the file has the same limits
/// ([`Limits::default`]).
pub fn load_data_table(dir: &Path, path: &str, date1904: bool) -> Result<DataTable, String> {
    let target = resolve_under(dir, path, false).map_err(|e| format!("{path}: {e}"))?;
    let meta = match std::fs::metadata(&target) {
        Ok(m) if m.is_file() => m,
        Ok(_) => return Err(format!("ファイルではありません: {path}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(format!("ファイルがありません: {path}")),
        Err(e) => return Err(format!("{path}: 開けません: {e}")),
    };
    let limit = Limits::default().expanded_bytes;
    if meta.len() > limit {
        return Err(format!("{path}: {}", too_big(limit)));
    }
    let bytes = std::fs::read(&target).map_err(|e| format!("{path}: 読めません: {e}"))?;
    read(&bytes, date1904).map_err(|e| format!("{path}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use book::datatable::{ColumnKind, ColumnSpec, ColumnValues};
    use book::Value;

    // ---- a counting allocator, so that a test can tell how much a read asks for

    mod counting {
        use std::alloc::{GlobalAlloc, Layout, System};
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        pub struct Counting;
        pub static CURRENT: AtomicUsize = AtomicUsize::new(0);
        pub static PEAK: AtomicUsize = AtomicUsize::new(0);
        pub static BIGGEST: AtomicUsize = AtomicUsize::new(0);

        unsafe impl GlobalAlloc for Counting {
            unsafe fn alloc(&self, l: Layout) -> *mut u8 {
                let now = CURRENT.fetch_add(l.size(), Relaxed) + l.size();
                PEAK.fetch_max(now, Relaxed);
                BIGGEST.fetch_max(l.size(), Relaxed);
                System.alloc(l)
            }
            unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
                let now = CURRENT.fetch_add(l.size(), Relaxed) + l.size();
                PEAK.fetch_max(now, Relaxed);
                BIGGEST.fetch_max(l.size(), Relaxed);
                System.alloc_zeroed(l)
            }
            unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
                CURRENT.fetch_sub(l.size(), Relaxed);
                System.dealloc(p, l)
            }
            unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
                if new > l.size() {
                    let now = CURRENT.fetch_add(new - l.size(), Relaxed) + new - l.size();
                    PEAK.fetch_max(now, Relaxed);
                    BIGGEST.fetch_max(new, Relaxed);
                } else {
                    CURRENT.fetch_sub(l.size() - new, Relaxed);
                }
                System.realloc(p, l, new)
            }
        }

        /// Starts a measurement: the peak and the biggest request count from here
        pub fn reset() {
            PEAK.store(CURRENT.load(Relaxed), Relaxed);
            BIGGEST.store(0, Relaxed);
        }
        pub fn peak_above_start(start: usize) -> usize {
            PEAK.load(Relaxed).saturating_sub(start)
        }
        pub fn current() -> usize {
            CURRENT.load(Relaxed)
        }
        pub fn biggest() -> usize {
            BIGGEST.load(Relaxed)
        }
    }

    #[global_allocator]
    static ALLOC: counting::Counting = counting::Counting;

    // ---- helpers

    fn num(v: &[Option<f64>]) -> ColumnValues {
        ColumnValues::Number(v.to_vec())
    }

    fn text(v: &[Option<&str>]) -> ColumnValues {
        ColumnValues::Text(v.iter().map(|x| x.map(|s| s.to_string())).collect())
    }

    fn with_format(name: &str, values: ColumnValues, code: &str) -> ColumnSpec {
        let mut s = ColumnSpec::new(name, values);
        s.fmt.number_format = Some(code.into());
        s
    }

    fn written(t: &DataTable) -> Vec<u8> {
        let mut out = Vec::new();
        write(t, false, &mut out).expect("write");
        out
    }

    fn cell(t: &DataTable, r: usize, c: usize) -> Value {
        t.value(r, c)
    }

    fn close(v: &Value, x: f64) -> bool {
        matches!(v, Value::Number(n) if (n - x).abs() < 1e-9)
    }

    /// A file as another tool writes it: polars' writer with the compression and the row group size given
    fn polars_file(df: &mut DataFrame, c: ParquetCompression, row_group: usize) -> Vec<u8> {
        let mut out = Vec::new();
        ParquetWriter::new(&mut out)
            .with_compression(c)
            .with_row_group_size(Some(row_group))
            .finish(df)
            .expect("polars writes");
        out
    }

    /// 50 rows of: whole numbers (with nulls), floats, repeating text (with nulls), booleans
    fn sample_df() -> DataFrame {
        let n = 50usize;
        let ints: Vec<Option<i64>> = (0..n).map(|i| if i % 7 == 3 { None } else { Some(i as i64 * 10 - 100) }).collect();
        let floats: Vec<Option<f64>> = (0..n).map(|i| Some(i as f64 + 0.25)).collect();
        let words = ["赤", "青", "緑", "Aqua"];
        let texts: Vec<Option<&str>> = (0..n).map(|i| if i % 11 == 5 { None } else { Some(words[i % 4]) }).collect();
        let bools: Vec<Option<bool>> = (0..n).map(|i| if i % 5 == 0 { None } else { Some(i % 2 == 0) }).collect();
        DataFrame::new(
            n,
            vec![
                Column::new("整数".into(), ints),
                Column::new("小数".into(), floats),
                Column::new("文字".into(), texts),
                Column::new("論理".into(), bools),
            ],
        )
        .unwrap()
    }

    fn check_sample(t: &DataTable) {
        assert_eq!((t.rows(), t.cols()), (50, 4));
        assert_eq!(t.names().collect::<Vec<_>>(), ["整数", "小数", "文字", "論理"]);
        let words = ["赤", "青", "緑", "Aqua"];
        for i in 0..50usize {
            if i % 7 == 3 {
                assert_eq!(cell(t, i, 0), Value::Empty, "row {i}");
            } else {
                assert_eq!(cell(t, i, 0), Value::Number(i as f64 * 10.0 - 100.0), "row {i}");
            }
            assert_eq!(cell(t, i, 1), Value::Number(i as f64 + 0.25));
            if i % 11 == 5 {
                assert_eq!(cell(t, i, 2), Value::Empty);
            } else {
                assert_eq!(cell(t, i, 2), Value::Text(words[i % 4].to_string()));
            }
            if i % 5 == 0 {
                assert_eq!(cell(t, i, 3), Value::Empty);
            } else {
                assert_eq!(cell(t, i, 3), Value::Bool(i % 2 == 0));
            }
        }
        assert_eq!(t.kind(2), Some(ColumnKind::Text));
        assert_eq!(t.kind(3), Some(ColumnKind::Logical));
    }

    // ---- round trip

    #[test]
    fn every_kind_of_column_comes_back_from_a_file() {
        let d = |y: f64| y; // a serial date
        let table = DataTable::from_columns(vec![
            ColumnSpec::new("whole", num(&[Some(1.0), None, Some(-3.0), Some(4_000_000_000.0)])),
            ColumnSpec::new("fraction", num(&[Some(0.5), Some(2.0), None, Some(-1.25)])),
            ColumnSpec::new("words", text(&[Some("a"), Some("b"), Some("a"), None])),
            ColumnSpec::new("flags", ColumnValues::Logical(vec![Some(true), None, Some(false), Some(true)])),
            with_format("day", num(&[Some(d(45306.0)), None, Some(d(45307.0)), Some(d(1.0))]), "yyyy/m/d"),
            with_format("moment", num(&[Some(45306.5), Some(45306.25), None, Some(45307.125)]), "yyyy/m/d h:mm"),
            with_format("clock", num(&[Some(0.25), Some(0.5), None, Some(0.999)]), "h:mm"),
            with_format("elapsed", num(&[Some(1.5), None, Some(0.04), Some(0.0)]), "[h]:mm:ss"),
            ColumnSpec::new("nothing", num(&[None, None, None, None])),
        ])
        .unwrap();
        let back = read(&written(&table), false).expect("read");
        assert_eq!((back.rows(), back.cols()), (4, 9));
        assert_eq!(back.names().collect::<Vec<_>>(), table.names().collect::<Vec<_>>());
        assert_eq!(cell(&back, 0, 0), Value::Number(1.0));
        assert_eq!(cell(&back, 1, 0), Value::Empty);
        assert_eq!(cell(&back, 3, 0), Value::Number(4_000_000_000.0));
        assert_eq!(cell(&back, 0, 1), Value::Number(0.5));
        assert_eq!(cell(&back, 2, 1), Value::Empty);
        assert_eq!(cell(&back, 0, 2), Value::Text("a".into()));
        assert_eq!(cell(&back, 3, 2), Value::Empty);
        assert_eq!(cell(&back, 0, 3), Value::Bool(true));
        assert_eq!(cell(&back, 1, 3), Value::Empty);
        assert_eq!(cell(&back, 2, 3), Value::Bool(false));
        // a whole date comes back as the same serial number with a date format
        assert_eq!(cell(&back, 0, 4), Value::Number(45306.0));
        assert_eq!(cell(&back, 1, 4), Value::Empty);
        assert_eq!(back.format(4).and_then(|f| f.number_format.as_deref()), Some("yyyy/m/d"));
        // a moment, a time and a duration become Timestamp columns: the values
        // come back (to the microsecond) and the format is the date-time one
        assert!(close(&cell(&back, 0, 5), 45306.5));
        assert!(close(&cell(&back, 3, 5), 45307.125));
        assert_eq!(back.format(5).and_then(|f| f.number_format.as_deref()), Some("yyyy/m/d h:mm"));
        for (c, want) in [(6usize, [0.25, 0.5, f64::NAN, 0.999]), (7, [1.5, f64::NAN, 0.04, 0.0])] {
            for (r, w) in want.iter().enumerate() {
                if w.is_nan() {
                    assert_eq!(cell(&back, r, c), Value::Empty);
                } else {
                    assert!(close(&cell(&back, r, c), *w), "col {c} row {r}: {:?}", cell(&back, r, c));
                }
            }
            assert_eq!(back.format(c).and_then(|f| f.number_format.as_deref()), Some("yyyy/m/d h:mm"));
        }
        // a column with nothing in it keeps its kind (a number column here)
        assert_eq!(back.kind(8), Some(ColumnKind::Number));
        assert_eq!(cell(&back, 2, 8), Value::Empty);
    }

    #[test]
    fn the_file_holds_the_types_that_other_tools_expect() {
        let table = DataTable::from_columns(vec![
            ColumnSpec::new("whole", num(&[Some(1.0), Some(2.0)])),
            ColumnSpec::new("fraction", num(&[Some(0.5), Some(2.0)])),
            ColumnSpec::new("words", text(&[Some("a"), Some("b")])),
            ColumnSpec::new("flags", ColumnValues::Logical(vec![Some(true), Some(false)])),
            with_format("day", num(&[Some(45306.0), Some(45307.0)]), "yyyy/m/d"),
            with_format("moment", num(&[Some(45306.5), Some(45307.0)]), "yyyy/m/d h:mm"),
        ])
        .unwrap();
        let bytes = written(&table);
        let df = ParquetReader::new(Cursor::new(&bytes[..])).finish().unwrap();
        let types: Vec<DataType> = df.columns().iter().map(|c| c.dtype().clone()).collect();
        assert_eq!(
            types,
            vec![
                DataType::Int64,
                DataType::Float64,
                DataType::String,
                DataType::Boolean,
                DataType::Date,
                DataType::Datetime(TimeUnit::Microseconds, None),
            ]
        );
    }

    #[test]
    fn a_whole_number_column_is_an_integer_column_at_the_time_of_writing() {
        let mut t = DataTable::from_columns(vec![ColumnSpec::new("n", num(&[Some(1.0), Some(2.0)]))]).unwrap();
        t.set(0, 0, &Value::Number(1.5)).unwrap();
        // now there is a fraction: the file written now holds Float64
        let df = ParquetReader::new(Cursor::new(&written(&t)[..])).finish().unwrap();
        assert_eq!(df.columns()[0].dtype(), &DataType::Float64);
    }

    #[test]
    fn a_table_with_no_rows_goes_through() {
        let table = DataTable::from_columns(vec![
            ColumnSpec::new("a", num(&[])),
            ColumnSpec::new("b", text(&[])),
        ])
        .unwrap();
        let back = read(&written(&table), false).expect("read");
        assert_eq!((back.rows(), back.cols()), (0, 2));
        assert_eq!(back.names().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn a_file_with_no_column_is_refused() {
        // A table has at least one column (DataTable::from_columns), so the
        // writer cannot make such a file; polars can
        let mut df = DataFrame::new(0, vec![]).unwrap();
        let bytes = polars_file(&mut df, ParquetCompression::Zstd(None), 10);
        let err = read(&bytes, false).unwrap_err();
        assert_eq!(err, "列が 1 つもありません。", "{err}");
    }

    #[test]
    fn text_that_repeats_is_kept_once_and_comes_back() {
        let words: Vec<Option<&str>> = (0..5000).map(|i| Some(["東京", "大阪", "名古屋"][i % 3])).collect();
        let table = DataTable::from_columns(vec![ColumnSpec::new("city", text(&words))]).unwrap();
        let bytes = written(&table);
        assert!(bytes.len() < 5000, "{} bytes", bytes.len());
        let back = read(&bytes, false).unwrap();
        assert_eq!(cell(&back, 4999, 0), Value::Text("大阪".into()));
    }

    #[test]
    fn the_1904_date_system_is_carried_through() {
        let table = DataTable::from_columns(vec![with_format("d", num(&[Some(100.0)]), "yyyy/m/d")]).unwrap();
        let mut out = Vec::new();
        write(&table, true, &mut out).unwrap();
        assert_eq!(cell(&read(&out, true).unwrap(), 0, 0), Value::Number(100.0));
        // read as a 1900 workbook, the same file is another number
        assert_ne!(cell(&read(&out, false).unwrap(), 0, 0), Value::Number(100.0));
    }

    // ---- files as other tools write them

    #[test]
    fn files_of_every_compression_and_several_row_groups_are_read() {
        let cases = [
            ("uncompressed", ParquetCompression::Uncompressed),
            ("snappy", ParquetCompression::Snappy),
            ("gzip", ParquetCompression::Gzip(None)),
            ("lz4", ParquetCompression::Lz4Raw),
            ("brotli", ParquetCompression::Brotli(None)),
            ("zstd", ParquetCompression::Zstd(None)),
        ];
        for (name, c) in cases {
            let mut df = sample_df();
            let bytes = polars_file(&mut df, c, 8);
            let mut reader = ParquetReader::new(Cursor::new(&bytes[..]));
            let meta = reader.get_metadata().unwrap().clone();
            assert!(meta.row_groups.len() >= 6, "{name}: {} row groups", meta.row_groups.len());
            // the text column is dictionary encoded (it has a dictionary page)
            let text_chunk = &meta.row_groups[0].parquet_columns()[2];
            assert!(text_chunk.dictionary_page_offset().is_some(), "{name}: dictionary page");
            let t = read(&bytes, false).unwrap_or_else(|e| panic!("{name}: {e}"));
            check_sample(&t);
        }
    }

    #[test]
    fn other_column_types_of_polars_are_read() {
        let n = 3;
        let cols = vec![
            Column::new("i8".into(), [Some(-1i8), None, Some(3)]),
            Column::new("u64".into(), [Some(1u64), Some(2), None]),
            Column::new("f32".into(), [Some(1.5f32), None, Some(2.5)]),
            Column::new("date".into(), [Some(19_000i32), None, Some(19_001)]).cast(&DataType::Date).unwrap(),
            Column::new("ms".into(), [Some(1_700_000_000_000i64), None, Some(1_700_000_060_000)])
                .cast(&DataType::Datetime(TimeUnit::Milliseconds, None))
                .unwrap(),
            Column::new("dur".into(), [Some(1_000_000i64), None, Some(90_000_000)])
                .cast(&DataType::Duration(TimeUnit::Microseconds))
                .unwrap(),
            Column::new("time".into(), [Some(3_600_000_000_000i64), None, Some(7_200_000_000_000)])
                .cast(&DataType::Time)
                .unwrap(),
        ];
        let mut df = DataFrame::new(n, cols).unwrap();
        let bytes = polars_file(&mut df, ParquetCompression::Snappy, 10);
        let t = read(&bytes, false).expect("read");
        assert_eq!(cell(&t, 0, 0), Value::Number(-1.0));
        assert_eq!(cell(&t, 2, 1), Value::Empty);
        assert_eq!(cell(&t, 0, 2), Value::Number(1.5));
        assert_eq!(cell(&t, 0, 3), Value::Number(19_000.0 + 25_569.0));
        assert!(close(&cell(&t, 0, 4), 1_700_000_000.0 / 86_400.0 + 25_569.0));
        assert!(close(&cell(&t, 2, 5), 90.0 / 86_400.0));
        assert!(close(&cell(&t, 2, 6), 2.0 / 24.0));
        assert_eq!(t.format(5).and_then(|f| f.number_format.as_deref()), Some("[h]:mm:ss"));
        assert_eq!(t.format(6).and_then(|f| f.number_format.as_deref()), Some("h:mm"));
    }

    #[test]
    fn a_nested_column_is_refused_with_its_name_and_type() {
        let list = Column::new(
            "items".into(),
            [Series::new("".into(), [1i32, 2]), Series::new("".into(), [3i32])],
        );
        let mut df = DataFrame::new(2, vec![Column::new("id".into(), [1i64, 2]), list]).unwrap();
        let err = read(&polars_file(&mut df, ParquetCompression::Zstd(None), 10), false).unwrap_err();
        assert!(err.contains("列「items」の型") && err.contains("はセルに置けません"), "{err}");

        let bin = Column::new("blob".into(), [&[1u8, 2][..], &[3u8][..]]);
        let mut df = DataFrame::new(2, vec![bin]).unwrap();
        let err = read(&polars_file(&mut df, ParquetCompression::Snappy, 10), false).unwrap_err();
        assert!(err.contains("列「blob」の型"), "{err}");

        let s = Series::new("n".into(), [1i32, 2]);
        let st = StructChunked::from_series("point".into(), 2, [s].iter()).unwrap().into_column();
        let mut df = DataFrame::new(2, vec![st]).unwrap();
        let err = read(&polars_file(&mut df, ParquetCompression::Zstd(None), 10), false).unwrap_err();
        assert!(err.contains("列「point」の型"), "{err}");
    }

    // ---- not a Parquet file

    #[test]
    fn a_file_that_is_not_parquet_is_an_error() {
        for bytes in [&b""[..], b"PAR1", b"hello, this is text", b"PAR1PAR1PAR1PAR1", &[0u8; 100][..]] {
            assert!(read(bytes, false).is_err());
        }
        let err = read(b"hello, this is text", false).unwrap_err();
        assert_eq!(err, "Parquet のファイルではありません。開きません");
    }

    #[test]
    fn a_file_cut_short_is_an_error_at_every_length() {
        let bytes = polars_file(&mut sample_df(), ParquetCompression::Zstd(None), 8);
        for n in 0..bytes.len() {
            assert!(read(&bytes[..n], false).is_err(), "cut at {n}");
        }
        assert!(read(&bytes, false).is_ok());
    }

    // ---- the limits

    #[test]
    fn the_default_limits_are_the_documented_ones() {
        let l = Limits::default();
        assert_eq!(l.expanded_bytes, 1 << 30);
        assert_eq!(l.columns, 16_384);
        assert_eq!(l.rows, 4_294_967_294);
    }

    fn five_by_twenty() -> Vec<u8> {
        let cols: Vec<ColumnSpec> = (0..5)
            .map(|c| ColumnSpec::new(format!("c{c}"), num(&(0..20).map(|i| Some((i * (c + 1)) as f64)).collect::<Vec<_>>())))
            .collect();
        written(&DataTable::from_columns(cols).unwrap())
    }

    #[test]
    fn a_file_with_too_many_columns_is_refused() {
        let bytes = five_by_twenty();
        let l = Limits { columns: 4, ..Limits::default() };
        assert_eq!(
            read_with_limits(&bytes, false, &l).unwrap_err(),
            "Parquet のファイルの列が 5 列あり、上限(4 列)を超えます。開きません"
        );
        assert!(read_with_limits(&bytes, false, &Limits { columns: 5, ..Limits::default() }).is_ok());
    }

    #[test]
    fn a_file_with_too_many_rows_is_refused() {
        let bytes = five_by_twenty();
        let l = Limits { rows: 19, ..Limits::default() };
        assert_eq!(
            read_with_limits(&bytes, false, &l).unwrap_err(),
            "Parquet のファイルの行が 20 行あり、上限(19 行)を超えます。開きません"
        );
        assert!(read_with_limits(&bytes, false, &Limits { rows: 20, ..Limits::default() }).is_ok());
    }

    #[test]
    fn a_file_with_too_many_cells_is_refused() {
        let bytes = five_by_twenty();
        let l = Limits { cells: 99, ..Limits::default() };
        assert_eq!(
            read_with_limits(&bytes, false, &l).unwrap_err(),
            "Parquet のファイルのセルが 100 個あり、上限(99 個)を超えます。開きません"
        );
        assert!(read_with_limits(&bytes, false, &Limits { cells: 100, ..Limits::default() }).is_ok());
    }

    #[test]
    fn a_file_that_expands_past_the_limit_is_refused_before_it_is_decoded() {
        let bytes = five_by_twenty();
        let l = Limits { expanded_bytes: 100, ..Limits::default() };
        assert_eq!(
            read_with_limits(&bytes, false, &l).unwrap_err(),
            "Parquet のファイルを展開した大きさが上限(100 バイト)を超えます。開きません"
        );
        assert_eq!(
            too_big(EXPANDED_LIMIT),
            book::zipguard::too_big().replace("ファイル", "Parquet のファイル")
        );
    }

    #[test]
    fn the_whole_row_limit_of_the_sheet_is_what_the_default_says() {
        // header row + rows must fit the u32 extent of a sheet
        assert_eq!(Limits::default().rows as u64 + 1, u32::MAX as u64);
    }

    /// The first page of the first column chunk (the only page of it), rewritten to
    /// declare `declared` uncompressed bytes. The file keeps its length: the
    /// compressed size in the header shrinks by what the bigger number takes, and
    /// the same bytes are cut off the end of the page data, so every offset in the
    /// footer stays right.
    fn lie_about_the_first_page(bytes: &[u8], declared: u64) -> Vec<u8> {
        let mut reader = ParquetReader::new(Cursor::new(bytes));
        let meta = reader.get_metadata().unwrap().clone();
        let ch = &meta.row_groups[0].parquet_columns()[0];
        let start = ch.dictionary_page_offset().unwrap_or_else(|| ch.data_page_offset()) as usize;
        let page_end = start + ch.compressed_size() as usize;
        let varint = |mut v: u64| {
            let mut o = Vec::new();
            loop {
                let b = (v & 0x7f) as u8;
                v >>= 7;
                if v == 0 {
                    o.push(b);
                    return o;
                }
                o.push(b | 0x80);
            }
        };
        let read_varint = |p: &mut usize| {
            let mut v = 0u64;
            let mut i = 0;
            loop {
                let b = bytes[*p];
                *p += 1;
                v |= ((b & 0x7f) as u64) << (7 * i);
                i += 1;
                if b & 0x80 == 0 {
                    return v;
                }
            }
        };
        let mut p = start;
        assert_eq!(bytes[p], 0x15, "field 1, i32");
        p += 1;
        assert_eq!(read_varint(&mut p), 0, "a data page (zigzag 0)");
        assert_eq!(bytes[p], 0x15, "field 2");
        p += 1;
        let u_start = p;
        read_varint(&mut p);
        let old_u_len = p - u_start;
        assert_eq!(bytes[p], 0x15, "field 3");
        p += 1;
        let c_start = p;
        let compressed = (read_varint(&mut p) >> 1) as usize;
        let old_c_len = p - c_start;
        let rest_start = p;
        let page_data_start = page_end - compressed;
        let new_u = varint(declared << 1);
        let new_compressed = compressed - (new_u.len() - old_u_len);
        let new_c = varint((new_compressed as u64) << 1);
        assert_eq!(new_c.len(), old_c_len, "the compressed size keeps its width");
        let mut out = bytes[..start].to_vec();
        out.extend([0x15u8, 0x00, 0x15]);
        out.extend(&new_u);
        out.push(0x15);
        out.extend(&new_c);
        out.extend(&bytes[rest_start..page_data_start]);
        out.extend(&bytes[page_data_start..page_data_start + new_compressed]);
        out.extend(&bytes[page_end..]);
        assert_eq!(out.len(), bytes.len());
        out
    }

    fn unique_floats(n: usize) -> DataTable {
        let v: Vec<Option<f64>> = (0..n).map(|i| Some(i as f64 * 1.000_001 + 0.1)).collect();
        DataTable::from_columns(vec![ColumnSpec::new("x", num(&v))]).unwrap()
    }

    /// Writes a one-column file, then rewrites the header of its first page (see
    /// [`lie_about_the_first_page`]) so that it declares `declared` bytes
    fn lying_file(declared: u64) -> Vec<u8> {
        let bytes = written(&unique_floats(2000));
        lie_about_the_first_page(&bytes, declared)
    }

    #[test]
    fn a_page_header_that_lies_about_its_size_is_refused() {
        let honest = written(&unique_floats(2000));
        assert!(read(&honest, false).is_ok());
        // 1.9 GB in the header of a page of 16 KB: the metadata says nothing is wrong
        let lie = lying_file(1_900_000_000);
        assert_eq!(lie.len(), honest.len());
        let err = read(&lie, false).unwrap_err();
        assert_eq!(err, too_big(EXPANDED_LIMIT));
    }

    #[test]
    fn a_footer_that_declares_a_list_longer_than_itself_is_refused() {
        // field 4 (row groups) is a list of two billion structs, in a footer of a few bytes
        let mut footer = vec![0x49u8, 0xFC];
        footer.extend([0x80, 0xA8, 0xD6, 0xB9, 0x07]); // varint 2,000,000,000
        footer.push(0x00);
        let mut file = b"PAR1".to_vec();
        file.extend(&footer);
        file.extend((footer.len() as u32).to_le_bytes());
        file.extend(b"PAR1");
        let err = read(&file, false).unwrap_err();
        assert_eq!(err, damaged("終わりの管理情報が読めません"));
    }

    // ---- ignored: what a lying file asks for, how long things take, mutated files

    /// What polars alone asks for when a page header lies (no check of ours in front)
    #[test]
    #[ignore]
    fn polars_alone_on_a_lying_page_header() {
        let lie = lying_file(1_900_000_000);
        let start = counting::current();
        counting::reset();
        let r = ParquetReader::new(Cursor::new(&lie[..])).finish();
        println!(
            "polars alone: {:?}; biggest single request {} bytes, peak above start {} bytes",
            r.as_ref().map(|d| d.height()).map_err(|e| e.to_string()),
            counting::biggest(),
            counting::peak_above_start(start)
        );
        counting::reset();
        let r = read(&lie, false);
        println!(
            "with the check: {:?}; biggest single request {} bytes",
            r.map(|t| t.rows()),
            counting::biggest()
        );
    }

    /// What polars alone does with a footer that declares a list of two billion structs.
    /// This may abort the process (an allocation that fails does not unwind)
    #[test]
    #[ignore]
    fn polars_alone_on_a_lying_footer() {
        let mut footer = vec![0x49u8, 0xFC];
        footer.extend([0x80, 0xA8, 0xD6, 0xB9, 0x07]);
        footer.push(0x00);
        let mut file = b"PAR1".to_vec();
        file.extend(&footer);
        file.extend((footer.len() as u32).to_le_bytes());
        file.extend(b"PAR1");
        counting::reset();
        let r = polars_parquet_metadata_only(&file);
        println!("polars alone on the footer: {r:?}; biggest single request {} bytes", counting::biggest());
    }

    fn polars_parquet_metadata_only(file: &[u8]) -> Result<usize, String> {
        let mut r = ParquetReader::new(Cursor::new(file));
        r.get_metadata().map(|m| m.row_groups.len()).map_err(|e| e.to_string())
    }

    fn big_table(rows: usize, cols: usize) -> DataTable {
        let mut specs = Vec::new();
        for c in 0..cols {
            let name = format!("c{c}");
            specs.push(match c % 5 {
                0 => ColumnSpec::new(name, num(&(0..rows).map(|i| Some(i as f64)).collect::<Vec<_>>())),
                1 => ColumnSpec::new(name, num(&(0..rows).map(|i| Some((i % 1000) as f64 * 1.37)).collect::<Vec<_>>())),
                2 => ColumnSpec::new(
                    name,
                    ColumnValues::Text((0..rows).map(|i| Some(format!("商品{}", i % 200))).collect()),
                ),
                3 => ColumnSpec::new(
                    name,
                    ColumnValues::Logical((0..rows).map(|i| if i % 13 == 0 { None } else { Some(i % 2 == 0) }).collect()),
                ),
                _ => with_format(&name, num(&(0..rows).map(|i| Some(45000.0 + (i % 700) as f64)).collect::<Vec<_>>()), "yyyy/m/d"),
            });
        }
        DataTable::from_columns(specs).unwrap()
    }

    #[test]
    #[ignore]
    fn size_and_time_of_100000_rows_by_10_columns() {
        let table = big_table(100_000, 10);
        let t = std::time::Instant::now();
        let mut out = Vec::new();
        write(&table, false, &mut out).unwrap();
        let w = t.elapsed();
        let t = std::time::Instant::now();
        let back = read(&out, false).unwrap();
        let r = t.elapsed();
        assert_eq!((back.rows(), back.cols()), (100_000, 10));
        println!(
            "100,000 rows x 10 columns: file {} bytes, write {:?}, read {:?}, table in memory {} bytes",
            out.len(),
            w,
            r,
            table.heap_bytes()
        );
    }

    /// A tiny xorshift, so that the mutations are the same every run
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    #[test]
    #[ignore]
    fn mutated_files_never_panic_hang_or_allocate_wildly() {
        let bases: Vec<(&str, Vec<u8>)> = vec![
            ("zstd", polars_file(&mut sample_df(), ParquetCompression::Zstd(None), 16)),
            ("snappy", polars_file(&mut sample_df(), ParquetCompression::Snappy, 16)),
            ("uncompressed", polars_file(&mut sample_df(), ParquetCompression::Uncompressed, 50)),
            ("gzip", polars_file(&mut sample_df(), ParquetCompression::Gzip(None), 25)),
        ];
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let (mut ok, mut err, mut panics) = (0usize, 0usize, Vec::new());
        let (mut slowest, mut most, mut biggest) = (std::time::Duration::ZERO, 0usize, 0usize);
        let mut cases = 0usize;
        for (name, base) in &bases {
            for case in 0..400 {
                let mut f = base.clone();
                let what = match rng.below(4) {
                    0 => {
                        let n = 1 + rng.below(3);
                        let mut at = vec![];
                        for _ in 0..n {
                            let i = rng.below(f.len());
                            f[i] ^= 1 << rng.below(8);
                            at.push(i);
                        }
                        format!("flip bits at {at:?}")
                    }
                    1 => {
                        let n = rng.below(f.len());
                        f.truncate(n);
                        format!("cut to {n}")
                    }
                    2 => {
                        // the footer region: where the sizes and the counts are
                        let tail = f.len().saturating_sub(300);
                        let i = tail + rng.below(f.len() - tail);
                        f[i] = rng.next() as u8;
                        format!("set byte {i} (in the footer)")
                    }
                    _ => {
                        // the start of the data, where the first page header is
                        let i = 4 + rng.below(40.min(f.len() - 4));
                        f[i] = rng.next() as u8;
                        format!("set byte {i} (first page header)")
                    }
                };
                cases += 1;
                let start = counting::current();
                counting::reset();
                let t = std::time::Instant::now();
                let r = read(&f, false);
                let took = t.elapsed();
                slowest = slowest.max(took);
                most = most.max(counting::peak_above_start(start));
                biggest = biggest.max(counting::biggest());
                match r {
                    Ok(_) => ok += 1,
                    Err(e) => {
                        err += 1;
                        if e.contains("内部のエラー") {
                            panics.push(format!("{name} #{case}: {what}"));
                        }
                    }
                }
            }
        }
        println!(
            "{cases} mutated files: {ok} read, {err} refused, {} panics (turned into errors); slowest {slowest:?}; \
             highest peak {most} bytes; biggest single request {biggest} bytes",
            panics.len()
        );
        for p in &panics {
            println!("  panic: {p}");
        }
        assert!(slowest < std::time::Duration::from_secs(10));
    }

    /// Reads every `.parquet` file of the folder named by `PARQUET_DIR` and
    /// prints what came out, to try files that other tools wrote.
    #[test]
    #[ignore]
    fn files_of_a_folder() {
        let Ok(dir) = std::env::var("PARQUET_DIR") else {
            println!("PARQUET_DIR is not set");
            return;
        };
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "parquet"))
            .collect();
        names.sort();
        for path in names {
            let bytes = std::fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            match read(&bytes, false) {
                Ok(t) => {
                    let cols: Vec<String> = (0..t.cols())
                        .map(|c| {
                            let code = t.format(c).and_then(|f| f.number_format.clone()).unwrap_or_default();
                            format!("{}:{}{}", t.name(c).unwrap_or(""), t.kind(c).map_or("", |k| k.label()), if code.is_empty() { String::new() } else { format!("({code})") })
                        })
                        .collect();
                    let first: Vec<String> = (0..t.cols()).map(|c| if t.rows() > 0 { t.value(0, c).display() } else { String::new() }).collect();
                    println!("{name}: {} rows; {}; first row: {}", t.rows(), cols.join(", "), first.join(" | "));
                }
                Err(e) => println!("{name}: ERROR {e}"),
            }
        }
    }

    // ---- files that pyarrow wrote (tests/data/parquet, made by make.py there)

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/parquet/").to_string() + name).unwrap()
    }

    fn format_of(t: &DataTable, c: usize) -> Option<String> {
        t.format(c).and_then(|f| f.number_format.as_deref().map(str::to_string))
    }

    #[test]
    fn files_that_pyarrow_wrote_are_read() {
        let names = [
            "pa_brotli", "pa_gzip", "pa_lz4", "pa_nodict", "pa_none", "pa_smallgroups", "pa_snappy", "pa_v2pages",
            "pa_zstd",
        ];
        for name in names {
            let t = read(&fixture(&format!("{name}.parquet")), false).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((t.rows(), t.cols()), (200, 7), "{name}");
            assert_eq!(t.names().collect::<Vec<_>>(), ["品名", "数量", "単価", "日付", "時刻", "済", "備考"], "{name}");
            let kinds: Vec<_> = (0..7).map(|c| t.kind(c).unwrap()).collect();
            use ColumnKind::{Logical, Number, Text};
            assert_eq!(kinds, [Text, Number, Number, Number, Number, Logical, Text], "{name}");
            let formats: Vec<_> = (0..7).map(|c| format_of(&t, c)).collect();
            let date = Some("yyyy/m/d".to_string());
            let moment = Some("yyyy/m/d h:mm".to_string());
            assert_eq!(formats, [None, None, None, date, moment, None, None], "{name}");
            for i in 0..200usize {
                assert_eq!(cell(&t, i, 0), Value::Text(format!("品目{}", i % 50)), "{name} row {i}");
                let qty = if i % 7 == 0 { Value::Empty } else { Value::Number(i as f64) };
                assert_eq!(cell(&t, i, 1), qty, "{name} row {i}");
                assert_eq!(cell(&t, i, 2), Value::Number(i as f64 * 1.5), "{name} row {i}");
                assert_eq!(cell(&t, i, 3), Value::Number(46023.0 + (i % 300) as f64), "{name} row {i}");
                assert!(close(&cell(&t, i, 4), 46023.0 + (9.0 * 60.0 + i as f64) / 1440.0), "{name} row {i}");
                assert_eq!(cell(&t, i, 5), Value::Bool(i % 2 == 0), "{name} row {i}");
                let memo = if i % 3 == 0 { Value::Text(format!("メモ {i}")) } else { Value::Empty };
                assert_eq!(cell(&t, i, 6), memo, "{name} row {i}");
            }
        }
    }

    #[test]
    fn the_types_of_a_pyarrow_file_come_out_as_numbers_and_text() {
        let t = read(&fixture("pa_types.parquet"), false).unwrap();
        assert_eq!((t.rows(), t.cols()), (2, 9));
        use ColumnKind::{Number, Text};
        let kinds: Vec<_> = (0..9).map(|c| t.kind(c).unwrap()).collect();
        assert_eq!(kinds, [Number, Text, Text, Number, Number, Number, Number, Number, Number]);
        assert_eq!(cell(&t, 0, 0), Value::Number(1.25));
        assert_eq!(cell(&t, 1, 0), Value::Empty);
        assert_eq!(cell(&t, 0, 1), Value::Text("a".into()));
        assert_eq!(cell(&t, 1, 2), Value::Text("y".into()));
        assert_eq!(cell(&t, 1, 3), Value::Number(-2.0));
        assert_eq!(cell(&t, 1, 4), Value::Number(2.0));
        assert_eq!(cell(&t, 0, 5), Value::Number(1.5));
        assert_eq!(cell(&t, 1, 5), Value::Empty);
        // 2026-01-01 09:00 UTC
        assert!(close(&cell(&t, 0, 6), 46023.375));
        assert_eq!(format_of(&t, 6).as_deref(), Some("yyyy/m/d h:mm"));
        // 9:30 as a part of a day
        assert!(close(&cell(&t, 0, 7), 9.5 / 24.0));
        assert_eq!(format_of(&t, 7).as_deref(), Some("h:mm"));
        // 30 hours
        assert!(close(&cell(&t, 0, 8), 1.25));
        assert_eq!(format_of(&t, 8).as_deref(), Some("[h]:mm:ss"));
        assert_eq!(cell(&t, 1, 8), Value::Empty);
    }

    #[test]
    fn a_pyarrow_file_with_no_rows_keeps_the_kinds_of_its_types() {
        let t = read(&fixture("pa_norows.parquet"), false).unwrap();
        assert_eq!((t.rows(), t.cols()), (0, 7));
        use ColumnKind::{Logical, Number, Text};
        let kinds: Vec<_> = (0..7).map(|c| t.kind(c).unwrap()).collect();
        assert_eq!(kinds, [Text, Number, Number, Number, Number, Logical, Text]);
        assert_eq!(format_of(&t, 3).as_deref(), Some("yyyy/m/d"));
        assert_eq!(format_of(&t, 4).as_deref(), Some("yyyy/m/d h:mm"));
    }

    #[test]
    fn a_pyarrow_file_with_a_list_is_refused_with_the_column_name() {
        let err = read(&fixture("pa_nested.parquet"), false).unwrap_err();
        assert!(err.contains("列「リスト」の型") && err.contains("はセルに置けません"), "{err}");
    }

    #[test]
    fn an_empty_column_is_written_with_the_type_of_its_kind() {
        let table = DataTable::from_columns(vec![
            ColumnSpec::new("text", text(&[None, None])),
            ColumnSpec::new("flag", ColumnValues::Logical(vec![None, None])),
            ColumnSpec::new("number", num(&[None, None])),
            with_format("day", num(&[None, None]), "yyyy/m/d"),
            with_format("moment", num(&[None, None]), "yyyy/m/d h:mm"),
        ])
        .unwrap();
        let bytes = written(&table);
        let df = ParquetReader::new(Cursor::new(&bytes[..])).finish().unwrap();
        let types: Vec<DataType> = df.columns().iter().map(|c| c.dtype().clone()).collect();
        assert_eq!(
            types,
            vec![
                DataType::String,
                DataType::Boolean,
                DataType::Float64,
                DataType::Date,
                DataType::Datetime(TimeUnit::Microseconds, None)
            ]
        );
        let back = read(&bytes, false).unwrap();
        let kinds: Vec<_> = (0..5).map(|c| back.kind(c).unwrap()).collect();
        use ColumnKind::{Logical, Number, Text};
        assert_eq!(kinds, [Text, Logical, Number, Number, Number]);
        assert_eq!(format_of(&back, 3).as_deref(), Some("yyyy/m/d"));
    }
}

#[cfg(test)]
mod sheet_file_tests {
    use super::*;
    use book::{ColumnKind, ColumnSpec, ColumnValues, DataFile, DataTable};

    /// A new empty folder under the temporary folder
    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pivot-sheet-file-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sheet(path: &str, missing: bool) -> Sheet {
        let mut s = Sheet::new("売上");
        let mut day = ColumnSpec::new("日付", ColumnValues::Number(vec![Some(46000.0), Some(46001.0)]));
        day.fmt.number_format = Some("yyyy/m/d".into());
        let mut amount = ColumnSpec::new("金額", ColumnValues::Number(vec![Some(1200.5), None]));
        amount.fmt.number_format = Some("#,##0".into());
        s.set_data(
            DataTable::from_columns(vec![
                day,
                amount,
                ColumnSpec::new("品名", ColumnValues::Text(vec![Some("ペン".into()), None])),
            ])
            .unwrap(),
        );
        s.data_file = Some(DataFile { path: path.into(), attrs: String::new(), missing });
        s
    }

    /// The sheet as the text brings it back: the columns with their formats, no rows
    fn columns_only(path: &str) -> Sheet {
        let full = sheet(path, false);
        let d = full.data.as_ref().unwrap();
        let specs = (0..d.cols())
            .map(|c| {
                let values = match d.kind(c).unwrap() {
                    ColumnKind::Number => ColumnValues::Number(Vec::new()),
                    ColumnKind::Text => ColumnValues::Text(Vec::new()),
                    ColumnKind::Logical => ColumnValues::Logical(Vec::new()),
                };
                let mut spec = ColumnSpec::new(d.name(c).unwrap(), values);
                spec.fmt.number_format = d.format(c).and_then(|f| f.number_format.clone());
                spec
            })
            .collect();
        let mut s = Sheet::new("売上");
        s.set_data(DataTable::from_columns(specs).unwrap());
        s.data_file = Some(DataFile { path: path.into(), attrs: String::new(), missing: true });
        s
    }

    #[test]
    fn a_sheet_file_makes_the_round_trip_with_a_folder_and_number_formats() {
        let dir = temp_dir("round");
        let s = sheet("data/2026/売上.parquet", false);
        assert_eq!(save_sheet_file(&s, &dir, false), Ok(true));
        assert!(dir.join("data/2026/売上.parquet").is_file());
        // No temporary file is left
        assert_eq!(std::fs::read_dir(dir.join("data/2026")).unwrap().count(), 1);
        let mut back = columns_only("data/2026/売上.parquet");
        assert!(load_sheet_file(&mut back, &dir, false).is_empty());
        let d = back.data.as_ref().unwrap();
        assert_eq!((d.rows(), d.cols()), (2, 3));
        assert!(!back.data_file.as_ref().unwrap().missing);
        assert_eq!(d.format(0).and_then(|f| f.number_format.as_deref()), Some("yyyy/m/d"));
        assert_eq!(d.format(1).and_then(|f| f.number_format.as_deref()), Some("#,##0"));
        assert_eq!(d.value(0, 1), book::Value::Number(1200.5));
        // Saving again over the file works
        assert_eq!(save_sheet_file(&back, &dir, false), Ok(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_format_of_the_text_wins_and_differences_are_reported() {
        let dir = temp_dir("diff");
        assert_eq!(save_sheet_file(&sheet("a.parquet", false), &dir, false), Ok(true));
        let mut s = Sheet::new("売上");
        let mut amount = ColumnSpec::new("金額", ColumnValues::Text(Vec::new()));
        amount.fmt.number_format = Some("0.00".into());
        s.set_data(
            DataTable::from_columns(vec![
                amount,
                ColumnSpec::new("日付", ColumnValues::Number(Vec::new())),
                ColumnSpec::new("消えた列", ColumnValues::Text(Vec::new())),
            ])
            .unwrap(),
        );
        s.data_file = Some(DataFile { path: "a.parquet".into(), attrs: String::new(), missing: true });
        let report = load_sheet_file(&mut s, &dir, false);
        let all = report.join("\n");
        assert!(all.contains("列「金額」の型") && all.contains("売上") && all.contains("a.parquet"), "{all}");
        assert!(all.contains("列「品名」") && all.contains("列「消えた列」が、ファイルにありません"), "{all}");
        let d = s.data.as_ref().unwrap();
        // The file's columns and order win; the text's format wins; a date keeps the file's
        assert_eq!(d.names().collect::<Vec<_>>(), ["日付", "金額", "品名"]);
        assert_eq!(d.kind(1), Some(ColumnKind::Number));
        assert_eq!(d.format(1).and_then(|f| f.number_format.as_deref()), Some("0.00"));
        assert_eq!(d.format(0).and_then(|f| f.number_format.as_deref()), Some("yyyy/m/d"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_file_opens_empty_and_stays_missing() {
        let dir = temp_dir("missing");
        let mut s = columns_only("none.parquet");
        let report = load_sheet_file(&mut s, &dir, false);
        assert_eq!(report.len(), 1);
        assert!(report[0].contains("売上") && report[0].contains("none.parquet") && report[0].contains("ありません"));
        assert!(s.data_file.as_ref().unwrap().missing);
        assert_eq!(s.data.as_ref().unwrap().rows(), 0);
        // A save does not write an empty file over it
        assert_eq!(save_sheet_file(&s, &dir, false), Ok(false));
        assert!(!dir.join("none.parquet").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_file_is_reported_and_stays_missing() {
        let dir = temp_dir("broken");
        std::fs::write(dir.join("b.parquet"), b"not a parquet file at all").unwrap();
        let mut s = columns_only("b.parquet");
        let report = load_sheet_file(&mut s, &dir, false);
        assert_eq!(report.len(), 1, "{report:?}");
        assert!(s.data_file.as_ref().unwrap().missing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_path_that_leaves_the_folder_is_refused() {
        let dir = temp_dir("dotdot");
        let outside = dir.join("outside.parquet");
        let inner = dir.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let s = sheet("../outside.parquet", false);
        assert!(save_sheet_file(&s, &inner, false).is_err());
        assert!(!outside.exists());
        let mut t = columns_only("../outside.parquet");
        assert_eq!(load_sheet_file(&mut t, &inner, false).len(), 1);
        for bad in ["/etc/x.parquet", "a\\b.parquet", "x.txt", "https://e/x.parquet"] {
            assert!(save_sheet_file(&sheet(bad, false), &inner, false).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_outside_is_refused() {
        let dir = temp_dir("link");
        let work = dir.join("work");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, work.join("link")).unwrap();
        // Writing
        assert!(save_sheet_file(&sheet("link/x.parquet", false), &work, false).is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        // Reading a file that is really there
        assert_eq!(save_sheet_file(&sheet("x.parquet", false), &outside, false), Ok(true));
        let mut t = columns_only("link/x.parquet");
        let report = load_sheet_file(&mut t, &work, false);
        assert_eq!(report.len(), 1, "{report:?}");
        assert!(t.data_file.as_ref().unwrap().missing);
        assert_eq!(t.data.as_ref().unwrap().rows(), 0);
        // A link to a file outside
        std::os::unix::fs::symlink(outside.join("x.parquet"), work.join("f.parquet")).unwrap();
        let mut u = columns_only("f.parquet");
        assert_eq!(load_sheet_file(&mut u, &work, false).len(), 1);
        assert!(save_sheet_file(&sheet("f.parquet", false), &work, false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_table_file_of_a_document_is_read_inside_its_folder_only() {
        let dir = temp_dir("doctable");
        assert_eq!(save_sheet_file(&sheet("data/売上.parquet", false), &dir, false), Ok(true));
        let d = load_data_table(&dir, "data/売上.parquet", false).unwrap();
        assert_eq!((d.rows(), d.cols()), (2, 3));
        assert_eq!(load_data_table(&dir, "data/無い.parquet", false).err().as_deref(), Some("ファイルがありません: data/無い.parquet"));
        for bad in ["../x.parquet", "/etc/x.parquet", "x.txt", "https://e/x.parquet"] {
            assert!(load_data_table(&dir, bad, false).is_err(), "{bad}");
        }
        std::fs::write(dir.join("broken.parquet"), b"not parquet at all").unwrap();
        assert!(load_data_table(&dir, "broken.parquet", false).unwrap_err().starts_with("broken.parquet: "));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sheet_that_is_not_a_large_table_or_has_no_file_is_not_written() {
        let dir = temp_dir("none");
        let mut s = sheet("a.parquet", false);
        s.data_file = None;
        assert_eq!(save_sheet_file(&s, &dir, false), Ok(false));
        assert_eq!(save_sheet_file(&Sheet::new("普通"), &dir, false), Ok(false));
        assert!(load_sheet_file(&mut Sheet::new("普通"), &dir, false).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

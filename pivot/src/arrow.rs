//! **Tables to and from Arrow**, the Python-free part (SEKKEI "決め: Python
//! との表のやり取りは Arrow", 2026-10-17; the Flet parts "決め: 表計算と文書の
//! 部品の名前と属性", 2026-10-18).
//!
//! A [`Frame`] is an Arrow table: fields and, per chunk, one array per
//! column. [`write`] puts one into a sheet, [`read`] makes one from a range
//! of cells, and [`to_ipc`] / [`from_ipc`] turn it into the bytes of an
//! Arrow IPC stream and back. `pysheet` hands a Frame to Python through the
//! Arrow C stream (`__arrow_c_stream__`); the Flet window sends the IPC
//! bytes over the data channel. Both use the same conversion here, so a
//! table means the same cells wherever it comes from.

use polars_arrow::array::{
    Array, BooleanArray, DictionaryArray, DictionaryKey, NullArray, PrimitiveArray, Utf8Array,
    Utf8ViewArray,
};
use polars_arrow::datatypes::{ArrowDataType, ArrowSchema, Field, IntegerType, TimeUnit};
use polars_arrow::io::ipc::read::{read_stream_metadata, StreamReader, StreamState};
use polars_arrow::io::ipc::write::{StreamWriter, WriteOptions};
use polars_arrow::record_batch::RecordBatchT;
use polars_arrow::types::NativeType;

use book::calc::excel_epoch;
use book::datatable::{ColumnKind, ColumnSpec, ColumnValues, DataTable};
use book::{Cell, Pos, Value};

/// Number formats put on a cell that states none, the same ones
/// `ws["A1"] = date` puts (`PySheet::__setitem__`)
const FMT_DATE: &str = "yyyy/m/d";
const FMT_DATETIME: &str = "yyyy/m/d h:mm";
const FMT_TIME: &str = "h:mm";
const FMT_DURATION: &str = "[h]:mm:ss";

/// A table as it comes through a stream: the fields and, per chunk, one
/// array per column
pub struct Frame {
    pub fields: Vec<Field>,
    pub chunks: Vec<Vec<Box<dyn Array>>>,
}

impl Frame {
    /// The number of rows over all chunks
    pub fn rows(&self) -> usize {
        self.chunks.iter().map(|c| c.first().map_or(0, |a| a.len())).sum()
    }
}

fn arrow_err(e: impl std::fmt::Display) -> String {
    format!("Arrow のデータが読めません: {e}")
}

/// Writes the table at `origin`, the column names first when `header`.
/// Formats stay as they are; a date format is put only on a cell that has
/// none. Returns (rows, columns) written, the header counted.
pub fn write(
    sheet: &mut book::Sheet,
    f: &Frame,
    origin: Pos,
    header: bool,
    date1904: bool,
) -> Result<(u32, u32), String> {
    let ep = excel_epoch(date1904);
    let mut row = origin.row;
    if header {
        for (c, fl) in f.fields.iter().enumerate() {
            put(sheet, Pos::new(row, origin.col + c as u32), Value::Text(fl.name.to_string()), None);
        }
        row += 1;
    }
    for chunk in &f.chunks {
        let n = chunk.first().map(|a| a.len()).unwrap_or(0);
        for (c, arr) in chunk.iter().enumerate() {
            let name = f.fields.get(c).map(|fl| fl.name.as_str()).unwrap_or("");
            let (vals, fmt) = column_values(arr.as_ref(), name, ep)?;
            let col = origin.col + c as u32;
            for (i, v) in vals.into_iter().enumerate() {
                put(sheet, Pos::new(row + i as u32, col), v, fmt);
            }
        }
        row += n as u32;
    }
    Ok((row - origin.row, f.fields.len() as u32))
}

/// Makes the table of a large-table sheet from the frame, column by column,
/// without cells. The kinds and the formats are those of [`write`]: integers,
/// floats, dates, date and time stamps, times and durations are number columns
/// (the last four with the number format and the serial number that a cell
/// gets), text is a text column, a boolean is a logical column, and a null is
/// empty. A float NaN is empty too (a table keeps no NaN; pandas uses NaN for
/// a missing value). The kind of a column comes from its Arrow type, so a column with no value keeps it (Null is text). A column type that
/// [`write`] refuses is refused with the same message.
pub fn to_table(f: &Frame, date1904: bool) -> Result<DataTable, String> {
    DataTable::from_columns(to_columns(f, date1904)?)
}

/// The columns of [`to_table`], before the table checks their names. An error
/// here is a column type that cannot be put into a sheet.
pub fn to_columns(f: &Frame, date1904: bool) -> Result<Vec<ColumnSpec>, String> {
    let ep = excel_epoch(date1904);
    let mut specs: Vec<ColumnSpec> = Vec::with_capacity(f.fields.len());
    for (c, fl) in f.fields.iter().enumerate() {
        let name = fl.name.to_string();
        let mut all: Vec<Value> = Vec::with_capacity(f.rows());
        let mut fmt = None;
        for chunk in &f.chunks {
            let Some(arr) = chunk.get(c) else { continue };
            let (vals, one) = column_values(arr.as_ref(), &name, ep)?;
            fmt = fmt.or(one);
            all.extend(vals);
        }
        // The kind comes from the Arrow type, not from the values: a column with
        // no value keeps the kind its type says
        let values = match kind_of(fl.dtype()) {
            ColumnKind::Number => ColumnValues::Number(
                all.into_iter()
                    .map(|v| if let Value::Number(x) = v { Some(x).filter(|x| !x.is_nan()) } else { None })
                    .collect(),
            ),
            ColumnKind::Logical => ColumnValues::Logical(
                all.into_iter().map(|v| if let Value::Bool(x) = v { Some(x) } else { None }).collect(),
            ),
            ColumnKind::Text => ColumnValues::Text(
                all.into_iter().map(|v| if let Value::Text(x) = v { Some(x) } else { None }).collect(),
            ),
        };
        let mut spec = ColumnSpec::new(name, values);
        if let Some(code) = fmt {
            spec.fmt.number_format = Some(code.into());
        }
        specs.push(spec);
    }
    Ok(specs)
}

/// The kind of column that an Arrow type makes: numbers, decimals, dates,
/// times and durations are number columns, a boolean is a logical column, and
/// text, a dictionary of text and Null are text columns.
fn kind_of(t: &ArrowDataType) -> ColumnKind {
    use ArrowDataType as T;
    match t {
        T::Boolean => ColumnKind::Logical,
        T::Dictionary(_, inner, _) => kind_of(inner),
        T::Null | T::Utf8 | T::LargeUtf8 | T::Utf8View => ColumnKind::Text,
        _ => ColumnKind::Number,
    }
}

/// Puts a value, keeping the cell's format; a date format only where the
/// cell states none
pub fn put(sheet: &mut book::Sheet, p: Pos, v: Value, date_fmt: Option<&str>) {
    let mut fmt = sheet.get(p).map(|c| c.fmt.clone()).unwrap_or_default();
    if fmt.number_format.is_none() && !matches!(v, Value::Empty) {
        if let Some(df) = date_fmt {
            fmt.number_format = Some(df.into());
        }
    }
    sheet.set(p, Cell { formula: None, value: v, fmt });
}

fn prim<T: NativeType>(a: &dyn Array, f: impl Fn(T) -> f64) -> Vec<Value> {
    let p = a.as_any().downcast_ref::<PrimitiveArray<T>>().expect("the dtype names this array");
    p.iter().map(|x| x.map_or(Value::Empty, |x| Value::Number(f(*x)))).collect()
}

fn text(s: Option<&str>) -> Value {
    match s {
        // An empty string is an empty cell, as `ws["A1"] = ""` is
        Some(s) if !s.trim().is_empty() => Value::Text(s.to_string()),
        _ => Value::Empty,
    }
}

/// Seconds per unit of a time type
fn per_sec(u: &TimeUnit) -> f64 {
    match u {
        TimeUnit::Second => 1.0,
        TimeUnit::Millisecond => 1e3,
        TimeUnit::Microsecond => 1e6,
        TimeUnit::Nanosecond => 1e9,
    }
}

/// The cells of one column, and the number format that suits them
pub(crate) fn column_values(a: &dyn Array, name: &str, ep: i64) -> Result<(Vec<Value>, Option<&'static str>), String> {
    use ArrowDataType as T;
    let n = a.len();
    let epf = ep as f64;
    Ok(match a.dtype() {
        T::Null => (vec![Value::Empty; n], None),
        T::Boolean => {
            let b = a.as_any().downcast_ref::<BooleanArray>().expect("Boolean");
            (b.iter().map(|x| x.map_or(Value::Empty, Value::Bool)).collect(), None)
        }
        T::Int8 => (prim::<i8>(a, |x| x as f64), None),
        T::Int16 => (prim::<i16>(a, |x| x as f64), None),
        T::Int32 => (prim::<i32>(a, |x| x as f64), None),
        T::Int64 => (prim::<i64>(a, |x| x as f64), None),
        T::Int128 => (prim::<i128>(a, |x| x as f64), None),
        T::UInt8 => (prim::<u8>(a, |x| x as f64), None),
        T::UInt16 => (prim::<u16>(a, |x| x as f64), None),
        T::UInt32 => (prim::<u32>(a, |x| x as f64), None),
        T::UInt64 => (prim::<u64>(a, |x| x as f64), None),
        T::Float32 => (prim::<f32>(a, |x| x as f64), None),
        T::Float64 => (prim::<f64>(a, |x| x), None),
        T::Decimal(_, scale) => {
            let d = 10f64.powi(*scale as i32);
            (prim::<i128>(a, move |x| x as f64 / d), None)
        }
        T::Decimal32(_, scale) => {
            let d = 10f64.powi(*scale as i32);
            (prim::<i32>(a, move |x| x as f64 / d), None)
        }
        T::Decimal64(_, scale) => {
            let d = 10f64.powi(*scale as i32);
            (prim::<i64>(a, move |x| x as f64 / d), None)
        }
        // Days since 1970 → the workbook's serial date
        T::Date32 => (prim::<i32>(a, move |x| x as f64 + epf), Some(FMT_DATE)),
        T::Date64 => (prim::<i64>(a, move |x| x as f64 / 86_400_000.0 + epf), Some(FMT_DATETIME)),
        T::Timestamp(unit, zone) => {
            let ps = per_sec(unit);
            let zone = zone.as_ref().map(|z| z.to_string());
            let f = move |x: i64| {
                let mut secs = x as f64 / ps;
                // A zoned moment is written as the clock time of its zone
                if let Some(z) = &zone {
                    secs += book::tz::offset_secs(z, secs.floor() as i64) as f64;
                }
                secs / 86_400.0 + epf
            };
            (prim::<i64>(a, f), Some(FMT_DATETIME))
        }
        T::Time32(unit) => {
            let ps = per_sec(unit);
            (prim::<i32>(a, move |x| x as f64 / ps / 86_400.0), Some(FMT_TIME))
        }
        T::Time64(unit) => {
            let ps = per_sec(unit);
            (prim::<i64>(a, move |x| x as f64 / ps / 86_400.0), Some(FMT_TIME))
        }
        T::Duration(unit) => {
            let ps = per_sec(unit);
            (prim::<i64>(a, move |x| x as f64 / ps / 86_400.0), Some(FMT_DURATION))
        }
        T::Utf8 => {
            let s = a.as_any().downcast_ref::<Utf8Array<i32>>().expect("Utf8");
            (s.iter().map(text).collect(), None)
        }
        T::LargeUtf8 => {
            let s = a.as_any().downcast_ref::<Utf8Array<i64>>().expect("LargeUtf8");
            (s.iter().map(text).collect(), None)
        }
        T::Utf8View => {
            let s = a.as_any().downcast_ref::<Utf8ViewArray>().expect("Utf8View");
            (s.iter().map(text).collect(), None)
        }
        // Categorical and Enum come as a dictionary: decode it
        T::Dictionary(key, _, _) => match key {
            IntegerType::Int8 => dict::<i8>(a, name, ep)?,
            IntegerType::Int16 => dict::<i16>(a, name, ep)?,
            IntegerType::Int32 => dict::<i32>(a, name, ep)?,
            IntegerType::Int64 => dict::<i64>(a, name, ep)?,
            IntegerType::UInt8 => dict::<u8>(a, name, ep)?,
            IntegerType::UInt16 => dict::<u16>(a, name, ep)?,
            IntegerType::UInt32 => dict::<u32>(a, name, ep)?,
            IntegerType::UInt64 => dict::<u64>(a, name, ep)?,
            other => return Err(unsupported(name, &format!("Dictionary({other:?})"))),
        },
        other => return Err(unsupported(name, &format!("{other:?}"))),
    })
}

fn unsupported(name: &str, dtype: &str) -> String {
    format!("列「{name}」の型 {dtype} はセルに置けません")
}

fn dict<K: DictionaryKey>(a: &dyn Array, name: &str, ep: i64) -> Result<(Vec<Value>, Option<&'static str>), String> {
    let d = a.as_any().downcast_ref::<DictionaryArray<K>>().expect("Dictionary");
    let (vals, fmt) = column_values(d.values().as_ref(), name, ep)?;
    let out = d
        .keys()
        .iter()
        .map(|k| match k {
            Some(k) => (*k).try_into().ok().and_then(|i: usize| vals.get(i).cloned()).unwrap_or(Value::Empty),
            None => Value::Empty,
        })
        .collect();
    Ok((out, fmt))
}

// ---- reading ---------------------------------------------------------------

/// Does this number format show a date, a time, or both? Quoted text and
/// the bracket parts (`[Red]`, `[$-411]`) say nothing; `[h]` says time.
fn date_tokens(code: &str) -> (bool, bool) {
    let mut date = false;
    let mut time = false;
    let mut quoted = false;
    let mut bracket = false;
    let mut prev = '\0';
    for c in code.chars() {
        if quoted {
            quoted = c != '"';
        } else if c == '"' {
            quoted = true;
        } else if bracket {
            if c == ']' {
                bracket = false;
            } else if matches!(c, 'h' | 'H' | 's' | 'S') {
                time = true;
            }
        } else if c == '[' {
            bracket = true;
        } else if prev == '\\' {
            // an escaped character
        } else {
            match c {
                'y' | 'Y' | 'd' | 'D' | 'e' | 'g' | 'E' | 'G' => date = true,
                'h' | 'H' | 's' | 'S' => time = true,
                _ => {}
            }
        }
        prev = c;
    }
    (date, time)
}

/// What one column holds, read off its cells
#[derive(Default)]
struct Seen {
    num: bool,
    integral: bool,
    date: bool,
    time: bool,
    boolean: bool,
    text: bool,
    zone: Option<Option<String>>,
}

impl Seen {
    fn note(&mut self, v: &Value, code: Option<&str>) {
        match v {
            Value::Empty => {}
            Value::Number(n) => {
                if !self.num {
                    self.integral = true;
                }
                self.num = true;
                self.integral &= n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15;
                if let Some(c) = code {
                    let (d, t) = date_tokens(c);
                    self.date |= d;
                    self.time |= t;
                }
            }
            Value::Bool(_) => self.boolean = true,
            Value::Text(_) | Value::Error(_) => self.text = true,
            Value::Zoned { zone, .. } => {
                self.zone = Some(match &self.zone {
                    None => Some(zone.clone()),
                    Some(Some(z)) if z == zone => Some(zone.clone()),
                    _ => None,
                })
            }
        }
    }
}

/// Reads the cells `a..=b` as a table. With `header`, the first row names
/// the columns (an empty cell names its column `column_N`).
pub fn read(sheet: &book::Sheet, a: Pos, b: Pos, header: bool, date1904: bool) -> Frame {
    let ep = excel_epoch(date1904);
    let first = if header { a.row + 1 } else { a.row };
    let len = (b.row + 1).saturating_sub(first) as usize;
    let mut fields = Vec::new();
    let mut arrays: Vec<Box<dyn Array>> = Vec::new();
    for (i, col) in (a.col..=b.col).enumerate() {
        let name = if header {
            match sheet.value(Pos::new(a.row, col)) {
                Value::Empty => format!("column_{i}"),
                v => v.display(),
            }
        } else {
            format!("column_{i}")
        };
        let cells: Vec<(Value, Option<String>)> = (first..=b.row)
            .map(|r| {
                let p = Pos::new(r, col);
                // A large-table sheet has no cells: its formats come from `cell_view`
                let code = if sheet.data.is_some() {
                    sheet.cell_view(p).and_then(|c| c.fmt.number_format)
                } else {
                    sheet.get(p).and_then(|c| c.fmt.number_format.clone())
                };
                (sheet.value(p), code)
            })
            .collect();
        let mut seen = Seen::default();
        for (v, code) in &cells {
            seen.note(v, code.as_deref());
        }
        let (dtype, arr): (ArrowDataType, Box<dyn Array>) = column_array(&cells, &seen, ep, date1904);
        fields.push(Field::new(name.into(), dtype, true));
        arrays.push(arr);
    }
    let chunks = if arrays.is_empty() { Vec::new() } else { vec![arrays] };
    let _ = len;
    Frame { fields, chunks }
}

/// Makes the frame of a large-table sheet's table from its columns, without
/// going through cells. The column types are those of [`read`] on the same
/// cells: Int64 when every number is whole, Float64 otherwise, Date32 or
/// Timestamp when the column's number format shows a date or a time, Boolean,
/// and LargeUtf8 for text. A column with nothing in it is typed by its kind
/// (Float64, Boolean, LargeUtf8, or a date or a date-time by its number format).
pub fn read_table(d: &DataTable, date1904: bool) -> Frame {
    let ep = excel_epoch(date1904);
    let mut fields = Vec::with_capacity(d.cols());
    let mut arrays: Vec<Box<dyn Array>> = Vec::with_capacity(d.cols());
    for c in 0..d.cols() {
        let name = d.name(c).unwrap_or_default().to_string();
        let (dtype, arr): (ArrowDataType, Box<dyn Array>) = if let Some(nums) = d.number_slice(c) {
            let (mut any, mut integral) = (false, true);
            for x in nums.iter().filter(|x| !x.is_nan()) {
                any = true;
                integral &= x.fract() == 0.0 && x.abs() < 9.007_199_254_740_992e15;
            }
            let (date, time) = d
                .format(c)
                .and_then(|f| f.number_format.as_deref())
                .map_or((false, false), date_tokens);
            let some = |x: &f64| if x.is_nan() { None } else { Some(*x) };
            // A column with no value is typed by its kind and its number format, like
            // one with values: Float64, or a date or a date-time
            if date && integral && !time {
                let a: PrimitiveArray<i32> = nums.iter().map(|x| some(x).map(|x| (x as i64 - ep) as i32)).collect();
                (ArrowDataType::Date32, a.to(ArrowDataType::Date32).boxed())
            } else if date || time {
                let dt = ArrowDataType::Timestamp(TimeUnit::Microsecond, None);
                let a: PrimitiveArray<i64> = nums
                    .iter()
                    .map(|x| some(x).map(|x| ((x - ep as f64) * 86_400.0 * 1e6).round() as i64))
                    .collect();
                (dt.clone(), a.to(dt).boxed())
            } else if integral && any {
                let a: PrimitiveArray<i64> = nums.iter().map(|x| some(x).map(|x| x as i64)).collect();
                (ArrowDataType::Int64, a.boxed())
            } else {
                let a: PrimitiveArray<f64> = nums.iter().map(some).collect();
                (ArrowDataType::Float64, a.boxed())
            }
        } else if let Some(flags) = d.logical_slice(c) {
            let a: BooleanArray = flags.iter().map(|f| if *f == 0 { None } else { Some(*f == 2) }).collect();
            (ArrowDataType::Boolean, a.boxed())
        } else {
            let (codes, words) = d.text_codes(c).expect("a column holds numbers, logical values or text");
            let a: Utf8Array<i64> =
                codes.iter().map(|k| if *k == 0 { None } else { Some(&*words[*k as usize - 1]) }).collect();
            (ArrowDataType::LargeUtf8, a.boxed())
        };
        fields.push(Field::new(name.into(), dtype, true));
        arrays.push(arr);
    }
    Frame { fields, chunks: vec![arrays] }
}

fn column_array(
    cells: &[(Value, Option<String>)],
    seen: &Seen,
    ep: i64,
    date1904: bool,
) -> (ArrowDataType, Box<dyn Array>) {
    let n = cells.len();
    let kinds = seen.num as u8 + seen.boolean as u8 + seen.text as u8 + seen.zone.is_some() as u8;
    if kinds == 0 {
        return (ArrowDataType::Null, NullArray::new(ArrowDataType::Null, n).boxed());
    }
    if kinds == 1 && seen.num {
        let nums = cells.iter().map(|(v, _)| match v {
            Value::Number(x) => Some(*x),
            _ => None,
        });
        if seen.date && seen.integral && !seen.time {
            let a: PrimitiveArray<i32> = nums.map(|x| x.map(|x| (x as i64 - ep) as i32)).collect();
            return (ArrowDataType::Date32, a.to(ArrowDataType::Date32).boxed());
        }
        if seen.date || seen.time {
            let dt = ArrowDataType::Timestamp(TimeUnit::Microsecond, None);
            let a: PrimitiveArray<i64> =
                nums.map(|x| x.map(|x| ((x - ep as f64) * 86_400.0 * 1e6).round() as i64)).collect();
            return (dt.clone(), a.to(dt).boxed());
        }
        if seen.integral {
            let a: PrimitiveArray<i64> = nums.map(|x| x.map(|x| x as i64)).collect();
            return (ArrowDataType::Int64, a.boxed());
        }
        let a: PrimitiveArray<f64> = nums.collect();
        return (ArrowDataType::Float64, a.boxed());
    }
    if kinds == 1 && seen.boolean {
        let a: BooleanArray = cells
            .iter()
            .map(|(v, _)| match v {
                Value::Bool(b) => Some(*b),
                _ => None,
            })
            .collect();
        return (ArrowDataType::Boolean, a.boxed());
    }
    if let (1, Some(Some(zone))) = (kinds, &seen.zone) {
        let dt = ArrowDataType::Timestamp(TimeUnit::Microsecond, Some(zone.as_str().into()));
        let a: PrimitiveArray<i64> = cells
            .iter()
            .map(|(v, _)| match v {
                Value::Zoned { unix, .. } => Some((unix * 1e6).round() as i64),
                _ => None,
            })
            .collect();
        return (dt.clone(), a.to(dt).boxed());
    }
    // Text, or a mix: the cells as they show
    let a: Utf8Array<i64> = cells
        .iter()
        .map(|(v, code)| match v {
            Value::Empty => None,
            Value::Number(_) => Some(book::format_value(v, code.as_deref(), date1904)),
            v => Some(v.display()),
        })
        .collect();
    (ArrowDataType::LargeUtf8, a.boxed())
}

// ---- IPC bytes --------------------------------------------------------------

/// The table as the bytes of an Arrow IPC stream (uncompressed). A column
/// name met twice gets `_1`, `_2`, … after it: a schema keeps one field
/// per name.
pub fn to_ipc(f: &Frame) -> Result<Vec<u8>, String> {
    let mut seen = std::collections::HashSet::new();
    let mut fields = Vec::with_capacity(f.fields.len());
    for fl in &f.fields {
        let mut name = fl.name.to_string();
        let mut n = 0;
        while !seen.insert(name.clone()) {
            n += 1;
            name = format!("{}_{n}", fl.name);
        }
        let mut fl = fl.clone();
        fl.name = name.as_str().into();
        fields.push(fl);
    }
    let schema: ArrowSchema = fields.iter().map(|fl| (fl.name.clone(), fl.clone())).collect();
    let schema = std::sync::Arc::new(schema);
    let mut out = Vec::new();
    let mut w = StreamWriter::new(&mut out, WriteOptions { compression: None });
    w.start(&schema, None).map_err(arrow_err)?;
    for chunk in &f.chunks {
        let h = chunk.first().map_or(0, |a| a.len());
        let rb = RecordBatchT::try_new(h, schema.clone(), chunk.iter().map(|a| a.to_boxed()).collect())
            .map_err(arrow_err)?;
        w.write(&rb, None).map_err(arrow_err)?;
    }
    w.finish().map_err(arrow_err)?;
    drop(w);
    Ok(out)
}

/// The table in the bytes of an Arrow IPC stream
pub fn from_ipc(bytes: &[u8]) -> Result<Frame, String> {
    let mut cur = std::io::Cursor::new(bytes);
    let meta = read_stream_metadata(&mut cur).map_err(arrow_err)?;
    let fields: Vec<Field> = meta.schema.iter_values().cloned().collect();
    let mut chunks = Vec::new();
    for st in StreamReader::new(cur, meta, None) {
        match st.map_err(arrow_err)? {
            StreamState::Some(rb) => chunks.push(rb.into_arrays()),
            StreamState::Waiting => break,
        }
    }
    Ok(Frame { fields, chunks })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet with every kind of cell value comes back from the IPC bytes
    /// as the same cells
    #[test]
    fn a_range_goes_through_ipc_and_lands_as_the_same_cells() {
        let mut a = book::Sheet::default();
        let header = ["id", "name", "price", "done", "day"];
        for (c, h) in header.iter().enumerate() {
            a.set(Pos::new(0, c as u32), Cell::input(h));
        }
        for r in 1..=5u32 {
            a.set(Pos::new(r, 0), Cell::input(&r.to_string()));
            a.set(Pos::new(r, 1), Cell::input(&format!("商品{r}")));
            a.set(Pos::new(r, 2), Cell::input(&format!("{}.5", r * 10)));
            a.set(Pos::new(r, 3), Cell::input(if r % 2 == 0 { "TRUE" } else { "FALSE" }));
        }
        // a date column: a serial number with a date format
        for r in 1..=5u32 {
            let mut c = Cell::input(&(45000 + r).to_string());
            c.fmt.number_format = Some("yyyy/m/d".into());
            a.set(Pos::new(r, 4), c);
        }
        // an empty cell in the middle
        a.set(Pos::new(3, 1), Cell::input(""));
        let f = read(&a, Pos::new(0, 0), Pos::new(5, 4), true, false);
        assert_eq!(f.rows(), 5);
        let bytes = to_ipc(&f).unwrap();
        let g = from_ipc(&bytes).unwrap();
        assert_eq!(g.rows(), 5);
        assert_eq!(g.fields.len(), 5);
        let mut b = book::Sheet::default();
        let (rows, cols) = write(&mut b, &g, Pos::new(1, 1), true, false).unwrap();
        assert_eq!((rows, cols), (6, 5));
        for r in 0..=5u32 {
            for c in 0..5u32 {
                let x = a.value(Pos::new(r, c));
                let y = b.value(Pos::new(r + 1, c + 1));
                assert_eq!(x, y, "cell ({r},{c})");
            }
        }
        assert_eq!(b.get(Pos::new(2, 5)).and_then(|c| c.fmt.number_format.clone()).as_deref(), Some("yyyy/m/d"));
    }

    fn prim_array<T: NativeType>(v: Vec<Option<T>>, dt: ArrowDataType) -> Box<dyn Array> {
        PrimitiveArray::<T>::from(v).to(dt).boxed()
    }

    /// One column of every type that `write` takes, with nulls
    fn every_type() -> Frame {
        use ArrowDataType as T;
        let cols: Vec<(&str, Box<dyn Array>)> = vec![
            ("i8", prim_array(vec![Some(1i8), None, Some(-3)], T::Int8)),
            ("i32", prim_array(vec![Some(1i32), Some(2), None], T::Int32)),
            ("u64", prim_array(vec![None, Some(2u64), Some(3)], T::UInt64)),
            ("f32", prim_array(vec![Some(1.5f32), None, Some(2.25)], T::Float32)),
            ("f64", prim_array(vec![Some(0.1f64), Some(2.0), None], T::Float64)),
            ("dec", prim_array(vec![Some(12345i128), None, Some(7)], T::Decimal(10, 2))),
            ("date", prim_array(vec![Some(20_000i32), Some(20_001), None], T::Date32)),
            ("date64", prim_array(vec![Some(86_400_000i64 * 20_000), None, Some(0)], T::Date64)),
            ("ts", prim_array(vec![Some(1_700_000_000_000_000i64), None, Some(5)], T::Timestamp(TimeUnit::Microsecond, None))),
            (
                "tz",
                prim_array(
                    vec![Some(1_700_000_000_000i64), Some(0), None],
                    T::Timestamp(TimeUnit::Millisecond, Some("Asia/Tokyo".into())),
                ),
            ),
            ("t32", prim_array(vec![Some(3_600i32), None, Some(60)], T::Time32(TimeUnit::Second))),
            ("t64", prim_array(vec![Some(3_600_000_000_000i64), Some(1), None], T::Time64(TimeUnit::Nanosecond))),
            ("dur", prim_array(vec![Some(90_000i64), None, Some(1)], T::Duration(TimeUnit::Millisecond))),
            ("flag", BooleanArray::from(vec![Some(true), None, Some(false)]).boxed()),
            ("s32", Utf8Array::<i32>::from(vec![Some("りんご"), Some(""), None]).boxed()),
            ("s64", Utf8Array::<i64>::from(vec![None, Some("a"), Some("a")]).boxed()),
            ("none", NullArray::new(T::Null, 3).boxed()),
            ("blank", Utf8Array::<i32>::from(vec![None::<&str>, Some("  "), None]).boxed()),
        ];
        Frame {
            fields: cols.iter().map(|(n, a)| Field::new((*n).into(), a.dtype().clone(), true)).collect(),
            chunks: vec![cols.into_iter().map(|(_, a)| a).collect()],
        }
    }

    /// A large-table sheet made from the frame holds what the cells hold:
    /// the same values and, where there is a value, the same number format
    #[test]
    fn a_table_from_a_frame_holds_what_the_cells_hold() {
        let f = every_type();
        for d1904 in [false, true] {
            let mut cells = book::Sheet::default();
            write(&mut cells, &f, Pos::new(0, 0), true, d1904).unwrap();
            let mut big = book::Sheet::default();
            big.set_data(to_table(&f, d1904).unwrap());
            assert_eq!(cells.extent(), big.extent());
            let (rows, cols) = cells.extent();
            for r in 0..rows {
                for c in 0..cols {
                    let p = Pos::new(r, c);
                    assert_eq!(cells.value(p), big.value(p), "value at {}", p.a1());
                    if r > 0 && !cells.value(p).is_empty() {
                        let nf = |s: &book::Sheet| s.cell_view(p).and_then(|x| x.fmt.number_format);
                        assert_eq!(nf(&cells), nf(&big), "format at {}", p.a1());
                    }
                }
            }
        }
        // The kinds
        let t = to_table(&f, false).unwrap();
        let kind = |n: &str| t.kind(t.col_index(n).unwrap()).unwrap();
        use book::datatable::ColumnKind as K;
        assert_eq!(kind("i32"), K::Number);
        assert_eq!(kind("date"), K::Number);
        assert_eq!(kind("dur"), K::Number);
        assert_eq!(kind("flag"), K::Logical);
        assert_eq!(kind("s32"), K::Text);
        // All null, or only blank texts, is a text column with nothing in it
        assert_eq!(kind("none"), K::Text);
        assert_eq!(kind("blank"), K::Text);
    }

    /// A column type that the cells refuse is refused the same way
    #[test]
    fn a_type_that_cells_refuse_is_refused_the_same() {
        let a = polars_arrow::array::BinaryArray::<i32>::from_slice([b"a", b"b"]).boxed();
        let f = Frame {
            fields: vec![Field::new("バイト".into(), a.dtype().clone(), true)],
            chunks: vec![vec![a]],
        };
        let want = write(&mut book::Sheet::default(), &f, Pos::new(0, 0), true, false).unwrap_err();
        assert_eq!(to_table(&f, false).err().unwrap(), want);
        assert!(want.contains("バイト"));
    }

    #[test]
    fn names_that_a_table_cannot_have_are_refused() {
        let col = |n: &str| Field::new(n.into(), ArrowDataType::Int64, true);
        let a = || prim_array(vec![Some(1i64)], ArrowDataType::Int64);
        let f = Frame { fields: vec![col("x"), col("x")], chunks: vec![vec![a(), a()]] };
        assert_eq!(to_table(&f, false).err().unwrap(), "列の名前「x」が、1 番目と 2 番目で重複しています。");
        let f = Frame { fields: vec![col("")], chunks: vec![vec![a()]] };
        assert_eq!(to_table(&f, false).err().unwrap(), "1 番目の列の名前が空です。");
    }

    /// A cell keeps a float NaN; a table keeps none, so a NaN is an empty value there
    #[test]
    fn a_nan_is_empty_in_a_table() {
        let a = prim_array(vec![Some(1.0f64), Some(f64::NAN), None], ArrowDataType::Float64);
        let f = Frame { fields: vec![Field::new("率".into(), ArrowDataType::Float64, true)], chunks: vec![vec![a]] };
        let mut cells = book::Sheet::default();
        write(&mut cells, &f, Pos::new(0, 0), true, false).unwrap();
        assert!(matches!(cells.value(Pos::new(2, 0)), Value::Number(x) if x.is_nan()));
        let t = to_table(&f, false).unwrap();
        assert_eq!(t.value(0, 0), Value::Number(1.0));
        assert_eq!(t.value(1, 0), Value::Empty);
        assert_eq!(t.value(2, 0), Value::Empty);
    }

    /// Makes the Arrow stream of 100,000 rows x 10 columns (4 text, 5 number,
    /// 1 logical) at the path in `LARGE_FRAME_OUT`, for timing from Python.
    #[test]
    #[ignore]
    fn make_a_large_frame_for_timing() {
        let Ok(path) = std::env::var("LARGE_FRAME_OUT") else { return };
        let n = 100_000usize;
        let mut fields = Vec::new();
        let mut cols: Vec<Box<dyn Array>> = Vec::new();
        for c in 0..4 {
            let v: Vec<Option<String>> = (0..n).map(|r| Some(format!("項目{}", (r * (c + 3)) % 500))).collect();
            let a: Utf8Array<i32> = v.iter().map(|x| x.as_deref()).collect();
            fields.push(Field::new(format!("文字{c}").into(), ArrowDataType::Utf8, true));
            cols.push(a.boxed());
        }
        for c in 0..5 {
            let v: Vec<Option<f64>> = (0..n).map(|r| Some((r * (c + 1)) as f64 * 0.25)).collect();
            fields.push(Field::new(format!("数{c}").into(), ArrowDataType::Float64, true));
            cols.push(prim_array(v, ArrowDataType::Float64));
        }
        let b: BooleanArray = (0..n).map(|r| Some(r % 3 == 0)).collect();
        fields.push(Field::new("済".into(), ArrowDataType::Boolean, true));
        cols.push(b.boxed());
        let f = Frame { fields, chunks: vec![cols] };
        std::fs::write(path, to_ipc(&f).unwrap()).unwrap();
    }

    /// Frames that come in several chunks are joined
    #[test]
    fn chunks_are_joined() {
        let one = |v: Vec<Option<i64>>, s: Vec<Option<&str>>| -> Vec<Box<dyn Array>> {
            vec![prim_array(v, ArrowDataType::Int64), Utf8Array::<i32>::from(s).boxed()]
        };
        let f = Frame {
            fields: vec![Field::new("n".into(), ArrowDataType::Int64, true), Field::new("s".into(), ArrowDataType::Utf8, true)],
            chunks: vec![one(vec![Some(1), None], vec![Some("a"), None]), one(vec![Some(3)], vec![Some("c")])],
        };
        let t = to_table(&f, false).unwrap();
        assert_eq!(t.rows(), 3);
        assert_eq!(t.value(1, 0), Value::Empty);
        assert_eq!(t.value(2, 0), Value::Number(3.0));
        assert_eq!(t.value(2, 1), Value::Text("c".into()));
    }

    /// Reading the table from its columns gives the frame that reading the
    /// same cells gives
    #[test]
    fn the_table_is_read_as_the_cells_are() {
        let f = every_type();
        // The format of a column comes from its first cell with a value, so
        // the cells are made from the table, not from the frame
        let mut cells = book::Sheet::default();
        let mut big = book::Sheet::default();
        big.set_data(to_table(&f, false).unwrap());
        let (rows, cols) = big.extent();
        for r in 0..rows {
            for c in 0..cols {
                let p = Pos::new(r, c);
                if let Some(x) = big.cell_view(p) {
                    cells.set(p, x);
                }
            }
        }
        assert!(cells.data.is_none());
        let from_cells = read(&cells, Pos::new(0, 0), Pos::new(rows - 1, cols - 1), true, false);
        let from_table = read_table(big.data.as_ref().unwrap(), false);
        assert_eq!(from_cells.fields.len(), from_table.fields.len());
        // A column with no value is the one difference: cells carry no kind, so
        // reading cells gives Null, and the table gives the type of its kind
        let empty: Vec<usize> =
            from_cells.fields.iter().enumerate().filter(|(_, f)| f.dtype == ArrowDataType::Null).map(|(i, _)| i).collect();
        for (a, b) in from_cells.fields.iter().zip(&from_table.fields) {
            if a.dtype == ArrowDataType::Null {
                assert_eq!(b.dtype, ArrowDataType::LargeUtf8, "type of {}", a.name);
            } else {
                assert_eq!((&a.name, &a.dtype), (&b.name, &b.dtype), "type of {}", a.name);
            }
        }
        let without = |f: &Frame| {
            let keep = |i: &usize| !empty.contains(i);
            Frame {
                fields: f.fields.iter().enumerate().filter(|(i, _)| keep(i)).map(|(_, x)| x.clone()).collect(),
                chunks: f
                    .chunks
                    .iter()
                    .map(|k| k.iter().enumerate().filter(|(i, _)| keep(i)).map(|(_, a)| a.clone()).collect())
                    .collect(),
            }
        };
        assert!(to_ipc(&without(&from_cells)).unwrap() == to_ipc(&without(&from_table)).unwrap());
        // `read` of the large-table sheet itself goes through the same values
        let again = read(&big, Pos::new(0, 0), Pos::new(rows - 1, cols - 1), true, false);
        assert!(to_ipc(&without(&again)).unwrap() == to_ipc(&without(&from_table)).unwrap());
    }

    #[test]
    fn a_repeated_column_name_is_kept_apart() {
        let mut a = book::Sheet::default();
        a.set(Pos::new(0, 0), Cell::input("x"));
        a.set(Pos::new(0, 1), Cell::input("x"));
        a.set(Pos::new(1, 0), Cell::input("1"));
        a.set(Pos::new(1, 1), Cell::input("2"));
        let f = read(&a, Pos::new(0, 0), Pos::new(1, 1), true, false);
        let g = from_ipc(&to_ipc(&f).unwrap()).unwrap();
        let names: Vec<String> = g.fields.iter().map(|f| f.name.to_string()).collect();
        assert_eq!(names, ["x", "x_1"]);
    }

    #[test]
    fn bytes_that_are_not_ipc_are_refused() {
        assert!(from_ipc(b"not arrow").is_err());
    }
}

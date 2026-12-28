//! A table with many rows, kept in columns instead of cells.
//!
//! A table of tens of thousands of rows is data, not a form. As cells it
//! costs about 0.8 KB a cell. Here each column holds one kind of value in one
//! vector, so a number costs 8 bytes, a logical value 1 byte, and a text 4
//! bytes plus one copy of the text for the whole column.
//!
//! Representation (chosen for memory, measured by the ignored test
//! `a_large_table_costs_little_memory` in `book/src/datatable_tests.rs`):
//!
//! - number: `Vec<f64>`, NaN means empty. A NaN is refused when written, so
//!   it cannot be taken for a value.
//! - text: a dictionary (`Vec<Arc<str>>` plus a lookup map) and a `Vec<u32>`
//!   of codes. Code 0 is empty. Texts that repeat (names, categories) are
//!   stored once. Words that nothing uses any more stay in the dictionary
//!   until the table is rebuilt.
//! - logical: `Vec<u8>`, 0 empty, 1 false, 2 true.
//!
//! A date is a number column whose format is a date format, as in a cell.
//!
//! The sheet side (`Sheet::data`, the conversions to and from cells) is in
//! the second half of this file.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use crate::{Book, Cell, CellFormat, Pos, Sheet, TableDef, Value};

mod rows;

/// What a column holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    Number,
    Text,
    Logical,
}

impl ColumnKind {
    /// The name used in messages (Excel's words).
    pub fn label(self) -> &'static str {
        match self {
            ColumnKind::Number => "数値",
            ColumnKind::Text => "文字列",
            ColumnKind::Logical => "論理値",
        }
    }
}

/// The values of one column, for building a table. `None` is empty.
#[derive(Debug, Clone, PartialEq)]
pub enum ColumnValues {
    Number(Vec<Option<f64>>),
    Text(Vec<Option<String>>),
    Logical(Vec<Option<bool>>),
}

impl ColumnValues {
    pub fn kind(&self) -> ColumnKind {
        match self {
            ColumnValues::Number(_) => ColumnKind::Number,
            ColumnValues::Text(_) => ColumnKind::Text,
            ColumnValues::Logical(_) => ColumnKind::Logical,
        }
    }
    pub fn len(&self) -> usize {
        match self {
            ColumnValues::Number(v) => v.len(),
            ColumnValues::Text(v) => v.len(),
            ColumnValues::Logical(v) => v.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A column to build a table from: its name, its format, its values.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnSpec {
    pub name: String,
    pub fmt: CellFormat,
    pub values: ColumnValues,
}

impl ColumnSpec {
    pub fn new(name: impl Into<String>, values: ColumnValues) -> ColumnSpec {
        ColumnSpec { name: name.into(), fmt: CellFormat::default(), values }
    }
}

#[derive(Debug, Clone, Default)]
struct TextStore {
    /// 0 = empty, n = `words[n - 1]`
    codes: Vec<u32>,
    words: Vec<Arc<str>>,
    index: HashMap<Arc<str>, u32>,
}

impl TextStore {
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(c) = self.index.get(s) {
            return *c;
        }
        let w: Arc<str> = Arc::from(s);
        self.words.push(w.clone());
        let code = self.words.len() as u32;
        self.index.insert(w, code);
        code
    }
}

#[derive(Debug, Clone)]
enum Store {
    Number(Vec<f64>),
    Text(TextStore),
    Logical(Vec<u8>),
}

#[derive(Debug, Clone)]
struct Column {
    name: String,
    fmt: CellFormat,
    store: Store,
}

impl Column {
    fn kind(&self) -> ColumnKind {
        match self.store {
            Store::Number(_) => ColumnKind::Number,
            Store::Text(_) => ColumnKind::Text,
            Store::Logical(_) => ColumnKind::Logical,
        }
    }

    fn get(&self, row: usize) -> Value {
        match &self.store {
            Store::Number(v) => match v.get(row) {
                Some(n) if !n.is_nan() => Value::Number(*n),
                _ => Value::Empty,
            },
            Store::Text(t) => match t.codes.get(row) {
                Some(c) if *c != 0 => Value::Text(t.words[*c as usize - 1].to_string()),
                _ => Value::Empty,
            },
            Store::Logical(v) => match v.get(row) {
                Some(1) => Value::Bool(false),
                Some(2) => Value::Bool(true),
                _ => Value::Empty,
            },
        }
    }

    fn empty_column(name: String, kind: ColumnKind, rows: usize) -> Column {
        let store = match kind {
            ColumnKind::Number => Store::Number(vec![f64::NAN; rows]),
            ColumnKind::Text => Store::Text(TextStore { codes: vec![0; rows], ..Default::default() }),
            ColumnKind::Logical => Store::Logical(vec![0; rows]),
        };
        Column { name, fmt: CellFormat::default(), store }
    }

    /// Put a value that has been checked against the kind.
    fn put(&mut self, row: usize, v: &Value) {
        match (&mut self.store, v) {
            (Store::Number(d), Value::Number(n)) => d[row] = *n,
            (Store::Number(d), _) => d[row] = f64::NAN,
            (Store::Text(t), Value::Text(s)) => {
                let c = t.intern(s);
                t.codes[row] = c;
            }
            (Store::Text(t), _) => t.codes[row] = 0,
            (Store::Logical(d), Value::Bool(b)) => d[row] = if *b { 2 } else { 1 },
            (Store::Logical(d), _) => d[row] = 0,
        }
    }

    fn insert_rows(&mut self, at: usize, n: usize) {
        match &mut self.store {
            Store::Number(d) => d.splice(at..at, std::iter::repeat_n(f64::NAN, n)).for_each(drop),
            Store::Text(t) => t.codes.splice(at..at, std::iter::repeat_n(0u32, n)).for_each(drop),
            Store::Logical(d) => d.splice(at..at, std::iter::repeat_n(0u8, n)).for_each(drop),
        }
    }

    fn delete_rows(&mut self, at: usize, n: usize) {
        match &mut self.store {
            Store::Number(d) => d.drain(at..at + n).for_each(drop),
            Store::Text(t) => t.codes.drain(at..at + n).for_each(drop),
            Store::Logical(d) => d.drain(at..at + n).for_each(drop),
        }
    }

    fn heap_bytes(&self) -> usize {
        self.name.len()
            + match &self.store {
                Store::Number(d) => d.capacity() * 8,
                Store::Logical(d) => d.capacity(),
                Store::Text(t) => {
                    // codes + the words (once) + the Arc header + the map entries
                    t.codes.capacity() * 4
                        + t.words.iter().map(|w| w.len() + 16).sum::<usize>()
                        + t.words.capacity() * 16
                        + t.index.capacity() * 24
                }
            }
    }
}

fn value_label(v: &Value) -> &'static str {
    match v {
        Value::Empty => "空",
        Value::Number(_) => "数値",
        Value::Text(_) => "文字列",
        Value::Bool(_) => "論理値",
        Value::Error(_) => "エラー値",
        Value::Zoned { .. } => "時間帯つきの時刻",
    }
}

fn kind_of(v: &Value) -> Option<ColumnKind> {
    match v {
        Value::Number(_) => Some(ColumnKind::Number),
        Value::Text(_) => Some(ColumnKind::Text),
        Value::Bool(_) => Some(ColumnKind::Logical),
        _ => None,
    }
}

/// Why a value cannot be put in any column, or `None` when it can (an empty
/// value always can).
fn unfit_value(v: &Value) -> Option<String> {
    match v {
        Value::Error(e) => Some(format!("エラー値({e})")),
        Value::Zoned { .. } => Some("時間帯つきの時刻".into()),
        Value::Number(n) if n.is_nan() => Some("数値として扱えない値".into()),
        _ => None,
    }
}

/// A table kept in columns. All columns have the same number of rows.
#[derive(Debug, Clone)]
pub struct DataTable {
    cols: Vec<Column>,
    rows: usize,
}

/// The store for column values. A number that is not finite is empty (NaN).
fn store_of(values: ColumnValues) -> Store {
    match values {
        ColumnValues::Number(v) => {
            Store::Number(v.into_iter().map(|x| x.filter(|n| n.is_finite()).unwrap_or(f64::NAN)).collect())
        }
        ColumnValues::Text(v) => {
            let mut t = TextStore { codes: Vec::with_capacity(v.len()), ..Default::default() };
            for x in v {
                let c = match x {
                    Some(s) => t.intern(&s),
                    None => 0,
                };
                t.codes.push(c);
            }
            Store::Text(t)
        }
        ColumnValues::Logical(v) => Store::Logical(v.into_iter().map(|x| x.map_or(0u8, |b| if b { 2 } else { 1 })).collect()),
    }
}

/// Do two stores hold the same values (texts compared by their words)?
fn same_store(a: &Store, b: &Store) -> bool {
    match (a, b) {
        (Store::Number(x), Store::Number(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p == q || (p.is_nan() && q.is_nan()))
        }
        (Store::Logical(x), Store::Logical(y)) => x == y,
        (Store::Text(x), Store::Text(y)) => {
            fn word(t: &TextStore, c: u32) -> Option<&str> {
                if c == 0 { None } else { Some(&*t.words[c as usize - 1]) }
            }
            x.codes.len() == y.codes.len()
                && x.codes.iter().zip(&y.codes).all(|(p, q)| word(x, *p) == word(y, *q))
        }
        _ => false,
    }
}

fn check_names<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for (i, n) in names.enumerate() {
        if n.is_empty() {
            return Err(format!("{} 番目の列の名前が空です。", i + 1));
        }
        if let Some(j) = seen.insert(n, i) {
            return Err(format!("列の名前「{n}」が、{} 番目と {} 番目で重複しています。", j + 1, i + 1));
        }
    }
    Ok(())
}

impl DataTable {
    /// Build a table from typed columns. The columns must be at least one,
    /// have names that are not empty and not repeated, and have the same
    /// number of rows.
    pub fn from_columns(specs: Vec<ColumnSpec>) -> Result<DataTable, String> {
        if specs.is_empty() {
            return Err("列が 1 つもありません。".into());
        }
        check_names(specs.iter().map(|s| s.name.as_str()))?;
        let rows = specs[0].values.len();
        for s in &specs {
            if s.values.len() != rows {
                return Err(format!(
                    "列「{}」は {} 行ですが、列「{}」は {} 行です。列の行数をそろえてください。",
                    s.name,
                    s.values.len(),
                    specs[0].name,
                    rows
                ));
            }
        }
        let mut cols = Vec::with_capacity(specs.len());
        for s in specs {
            let store = match s.values {
                ColumnValues::Number(v) => {
                    let mut d = Vec::with_capacity(v.len());
                    for (r, x) in v.into_iter().enumerate() {
                        match x {
                            Some(n) if n.is_nan() => {
                                return Err(format!(
                                    "列「{}」の {} 行目は、数値として扱えない値です。",
                                    s.name,
                                    r + 1
                                ))
                            }
                            Some(n) => d.push(n),
                            None => d.push(f64::NAN),
                        }
                    }
                    Store::Number(d)
                }
                ColumnValues::Text(v) => {
                    let mut t = TextStore { codes: Vec::with_capacity(v.len()), ..Default::default() };
                    for x in v {
                        let c = match x {
                            Some(s) => t.intern(&s),
                            None => 0,
                        };
                        t.codes.push(c);
                    }
                    Store::Text(t)
                }
                ColumnValues::Logical(v) => Store::Logical(
                    v.into_iter().map(|x| x.map_or(0u8, |b| if b { 2 } else { 1 })).collect(),
                ),
            };
            cols.push(Column { name: s.name, fmt: s.fmt, store });
        }
        Ok(DataTable { cols, rows })
    }

    /// Build a table from rows of values. The kind of a column is the kind of
    /// its values that are not empty; a column that is all empty is text.
    pub fn from_rows<I>(names: I, rows: &[Vec<Value>]) -> Result<DataTable, String>
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        let names: Vec<String> = names.into_iter().map(Into::into).collect();
        if names.is_empty() {
            return Err("列が 1 つもありません。".into());
        }
        check_names(names.iter().map(|s| s.as_str()))?;
        for (r, row) in rows.iter().enumerate() {
            if row.len() != names.len() {
                return Err(format!(
                    "{} 行目は {} 列ですが、列の名前は {} 個です。",
                    r + 1,
                    row.len(),
                    names.len()
                ));
            }
        }
        let mut cols = Vec::with_capacity(names.len());
        for (c, name) in names.into_iter().enumerate() {
            let mut kind: Option<(ColumnKind, usize)> = None;
            for (r, row) in rows.iter().enumerate() {
                let v = &row[c];
                if v.is_empty() {
                    continue;
                }
                if let Some(why) = unfit_value(v) {
                    return Err(format!("列「{name}」の {} 行目は{why}なので、大きな表には入れられません。", r + 1));
                }
                let k = kind_of(v).expect("the other kinds were refused above");
                match kind {
                    None => kind = Some((k, r)),
                    Some((k0, r0)) if k0 != k => {
                        return Err(format!(
                            "列「{name}」の {} 行目は{}ですが、この列は {} 行目から{}です。1 つの列には、1 種類の値だけを入れられます。",
                            r + 1,
                            value_label(v),
                            r0 + 1,
                            k0.label()
                        ));
                    }
                    Some(_) => {}
                }
            }
            let kind = kind.map_or(ColumnKind::Text, |k| k.0);
            let mut col = Column::empty_column(name, kind, rows.len());
            for (r, row) in rows.iter().enumerate() {
                col.put(r, &row[c]);
            }
            cols.push(col);
        }
        Ok(DataTable { cols, rows: rows.len() })
    }

    /// The number of data rows (the header is not counted).
    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols.len()
    }

    pub fn name(&self, col: usize) -> Option<&str> {
        self.cols.get(col).map(|c| c.name.as_str())
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.cols.iter().map(|c| c.name.as_str())
    }

    /// The column with this name.
    pub fn col_index(&self, name: &str) -> Option<usize> {
        self.cols.iter().position(|c| c.name == name)
    }

    pub fn kind(&self, col: usize) -> Option<ColumnKind> {
        self.cols.get(col).map(|c| c.kind())
    }

    /// The format of the column (a date column has a date format).
    pub fn format(&self, col: usize) -> Option<&CellFormat> {
        self.cols.get(col).map(|c| &c.fmt)
    }

    /// The value at a data row (0 is the first row under the header). A place
    /// outside the table is empty.
    pub fn value(&self, row: usize, col: usize) -> Value {
        self.cols.get(col).map_or(Value::Empty, |c| c.get(row))
    }

    /// The numbers of a number column, one for each row; NaN means empty.
    /// `None` when the column is not a number column.
    pub fn number_slice(&self, col: usize) -> Option<&[f64]> {
        match &self.cols.get(col)?.store {
            Store::Number(d) => Some(d),
            _ => None,
        }
    }

    /// The values of a logical column, one for each row: 0 empty, 1 false,
    /// 2 true. `None` when the column is not a logical column.
    pub fn logical_slice(&self, col: usize) -> Option<&[u8]> {
        match &self.cols.get(col)?.store {
            Store::Logical(d) => Some(d),
            _ => None,
        }
    }

    /// The texts of a text column: a code for each row (0 empty, n is the
    /// text `words[n - 1]`) and the words. `None` when the column is not a
    /// text column.
    pub fn text_codes(&self, col: usize) -> Option<(&[u32], &[Arc<str>])> {
        match &self.cols.get(col)?.store {
            Store::Text(t) => Some((&t.codes, &t.words)),
            _ => None,
        }
    }

    /// About how many bytes the table holds on the heap. For measuring.
    pub fn heap_bytes(&self) -> usize {
        self.cols.iter().map(|c| c.heap_bytes()).sum()
    }

    // ---- writes: every one checks first and changes nothing when it refuses

    /// Put a value. A value of another kind than the column's is refused;
    /// an empty value always fits.
    pub fn set(&mut self, row: usize, col: usize, v: &Value) -> Result<(), String> {
        self.check(row, col, v)?;
        self.cols[col].put(row, v);
        Ok(())
    }

    /// The test of [`DataTable::set`] without the write: would this value be taken?
    pub fn check(&self, row: usize, col: usize, v: &Value) -> Result<(), String> {
        if row >= self.rows || col >= self.cols.len() {
            return Err(format!(
                "データの {} 行目、{} 列目は、表の外です(表は {} 行 × {} 列です)。",
                row + 1,
                col + 1,
                self.rows,
                self.cols.len()
            ));
        }
        let c = &self.cols[col];
        if !v.is_empty() {
            if let Some(why) = unfit_value(v) {
                return Err(format!("列「{}」には、{why}は入れられません。", c.name));
            }
            let k = kind_of(v).expect("the other kinds were refused above");
            if k != c.kind() {
                return Err(format!(
                    "列「{}」は{}の列なので、{}は入れられません。",
                    c.name,
                    c.kind().label(),
                    value_label(v)
                ));
            }
        }
        Ok(())
    }

    /// Replace the column with this name, or append it when there is none
    /// (`=df(...)` writes its columns here). The kind of the column may change.
    /// An existing column keeps its format unless `fmt` is given. A number that
    /// is not finite (NaN, infinity) becomes empty. Returns whether anything
    /// changed. The values must be as many as the rows.
    pub fn set_column(&mut self, name: &str, values: ColumnValues, fmt: Option<CellFormat>) -> Result<bool, String> {
        if name.is_empty() {
            return Err("列の名前が空です。".into());
        }
        if values.len() != self.rows {
            return Err(format!("列「{name}」は {} 行ですが、表は {} 行です。", values.len(), self.rows));
        }
        let store = store_of(values);
        match self.cols.iter().position(|c| c.name == name) {
            Some(i) => {
                let c = &mut self.cols[i];
                let mut changed = !same_store(&c.store, &store);
                if changed {
                    c.store = store;
                }
                if let Some(f) = fmt {
                    if c.fmt != f {
                        c.fmt = f;
                        changed = true;
                    }
                }
                Ok(changed)
            }
            None => {
                self.cols.push(Column { name: name.to_string(), fmt: fmt.unwrap_or_default(), store });
                Ok(true)
            }
        }
    }

    /// Does the column with this name already hold exactly these values (the
    /// test of [`DataTable::set_column`] without the write)?
    pub fn column_is(&self, name: &str, values: &ColumnValues) -> bool {
        let Some(c) = self.cols.iter().find(|c| c.name == name) else { return false };
        values.len() == self.rows && same_store(&c.store, &store_of(values.clone()))
    }

    /// Give a column another name (not empty, not the name of another column).
    pub fn rename_col(&mut self, col: usize, name: &str) -> Result<(), String> {
        if col >= self.cols.len() {
            return Err(format!("{} 列目は、表の外です(表は {} 列です)。", col + 1, self.cols.len()));
        }
        if name.is_empty() {
            return Err("列の名前が空です。".into());
        }
        if let Some(j) = self.cols.iter().position(|c| c.name == name) {
            if j != col {
                return Err(format!("列の名前「{name}」は、{} 列目と重複します。", j + 1));
            }
        }
        self.cols[col].name = name.to_string();
        Ok(())
    }

    pub fn set_format(&mut self, col: usize, fmt: CellFormat) -> Result<(), String> {
        match self.cols.get_mut(col) {
            Some(c) => {
                c.fmt = fmt;
                Ok(())
            }
            None => Err(format!("{} 列目は、表の外です(表は {} 列です)。", col + 1, self.cols.len())),
        }
    }

    /// Insert `n` empty rows before data row `at` (`at == rows()` appends).
    pub fn insert_rows(&mut self, at: usize, n: usize) -> Result<(), String> {
        if at > self.rows {
            return Err(format!("データの {} 行目は、表の外です(表は {} 行です)。", at + 1, self.rows));
        }
        for c in &mut self.cols {
            c.insert_rows(at, n);
        }
        self.rows += n;
        Ok(())
    }

    /// Delete `n` rows from data row `at`.
    pub fn delete_rows(&mut self, at: usize, n: usize) -> Result<(), String> {
        if at.checked_add(n).is_none_or(|e| e > self.rows) {
            return Err(format!(
                "データの {} 行目から {} 行は削除できません(表は {} 行です)。",
                at + 1,
                n,
                self.rows
            ));
        }
        for c in &mut self.cols {
            c.delete_rows(at, n);
        }
        self.rows -= n;
        Ok(())
    }

    /// Insert an empty column of a kind before column `at` (`at == cols()`
    /// appends).
    pub fn insert_col(&mut self, at: usize, name: &str, kind: ColumnKind) -> Result<(), String> {
        if at > self.cols.len() {
            return Err(format!("{} 列目は、表の外です(表は {} 列です)。", at + 1, self.cols.len()));
        }
        if name.is_empty() {
            return Err("列の名前が空です。".into());
        }
        if let Some(j) = self.cols.iter().position(|c| c.name == name) {
            return Err(format!("列の名前「{name}」は、{} 列目と重複します。", j + 1));
        }
        self.cols.insert(at, Column::empty_column(name.to_string(), kind, self.rows));
        Ok(())
    }

    /// Delete a column. The last column cannot be deleted.
    pub fn delete_col(&mut self, col: usize) -> Result<(), String> {
        if col >= self.cols.len() {
            return Err(format!("{} 列目は、表の外です(表は {} 列です)。", col + 1, self.cols.len()));
        }
        if self.cols.len() == 1 {
            return Err("最後の列は削除できません。".into());
        }
        self.cols.remove(col);
        Ok(())
    }

    /// Delete `n` columns from `col` on, all or nothing. The last column cannot be deleted,
    /// so the columns cannot all go.
    pub fn delete_cols(&mut self, col: usize, n: usize) -> Result<(), String> {
        if col.checked_add(n).is_none_or(|e| e > self.cols.len()) {
            return Err(format!("{} 列目から {} 列は削除できません(表は {} 列です)。", col + 1, n, self.cols.len()));
        }
        if n >= self.cols.len() {
            return Err("最後の列は削除できません。".into());
        }
        self.cols.drain(col..col + n);
        Ok(())
    }

    /// Does the place of the sheet that shows the table hold a value? Row 0 is the header.
    /// Nothing is built, so a walk down a column of a million rows stays cheap.
    pub fn sheet_has_value(&self, p: Pos) -> bool {
        let (r, c) = (p.row as usize, p.col as usize);
        let Some(col) = self.cols.get(c) else { return false };
        if r == 0 {
            return true;
        }
        match &col.store {
            Store::Number(v) => v.get(r - 1).is_some_and(|n| !n.is_nan()),
            Store::Text(t) => t.codes.get(r - 1).is_some_and(|c| *c != 0),
            Store::Logical(v) => v.get(r - 1).is_some_and(|b| *b != 0),
        }
    }

    /// What the status bar tells about a selection, for the data rows `r0..=r1` of one column:
    /// how many values there are, how many of them are numbers, and the smallest, the largest
    /// and the sum of the numbers. Nothing is built for each row.
    pub fn column_stats(&self, col: usize, r0: usize, r1: usize) -> (u64, u64, f64, f64, f64) {
        let Some(c) = self.cols.get(col) else { return (0, 0, 0.0, 0.0, 0.0) };
        let r1 = r1.min(self.rows.saturating_sub(1));
        if self.rows == 0 || r0 > r1 {
            return (0, 0, 0.0, 0.0, 0.0);
        }
        match &c.store {
            Store::Number(v) => {
                let (mut n, mut mn, mut mx, mut sum) = (0u64, f64::INFINITY, f64::NEG_INFINITY, 0.0);
                for x in &v[r0..=r1] {
                    if !x.is_nan() {
                        n += 1;
                        mn = mn.min(*x);
                        mx = mx.max(*x);
                        sum += *x;
                    }
                }
                if n == 0 { (0, 0, 0.0, 0.0, 0.0) } else { (n, n, mn, mx, sum) }
            }
            Store::Text(t) => (t.codes[r0..=r1].iter().filter(|c| **c != 0).count() as u64, 0, 0.0, 0.0, 0.0),
            Store::Logical(v) => (v[r0..=r1].iter().filter(|b| **b != 0).count() as u64, 0, 0.0, 0.0, 0.0),
        }
    }

    /// The value at a place of the sheet that shows the table: row 0 is the
    /// header, rows 1 and on are data.
    pub(crate) fn sheet_value(&self, p: Pos) -> Value {
        let (r, c) = (p.row as usize, p.col as usize);
        if r == 0 {
            self.cols.get(c).map_or(Value::Empty, |x| Value::Text(x.name.clone()))
        } else {
            self.value(r - 1, c)
        }
    }
}

// ---- the sheet side

fn outside_message(p: Pos, rows: usize, cols: usize) -> String {
    format!(
        "セル {} は、大きな表の外です。このシートは、1 行目の見出しと、その下の {} 行 × {} 列のデータだけを持ちます。",
        p.a1(),
        rows,
        cols
    )
}

/// Where a large table's data is kept: the `table::` line of a .sheet.adoc.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DataFile {
    /// The path of the Parquet file, relative to the folder of the workbook file, `/` between folders
    pub path: String,
    /// What is between `[` and `]` on the `table::` line, kept as written (later `source=`)
    pub attrs: String,
    /// The data was not read when the book was opened (no file, refused, or unreadable).
    /// A save then keeps the `table::` line and does not write an empty file over it.
    pub missing: bool,
}

/// Check the path of a data file (the `table::` line). It must stay inside the folder of
/// the workbook file, so a document that is handed over cannot make the reader open
/// another file. Returns the reason, in plain words, when it is refused.
pub fn check_data_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("データのファイルの名前が空です。".into());
    }
    if path.starts_with('/') {
        return Err(format!("「{path}」は、/ で始まっています。文書のフォルダーの中の名前にしてください。"));
    }
    if path.contains('\\') {
        return Err(format!("「{path}」に、\\ が入っています。フォルダーの区切りには / を使ってください。"));
    }
    if path.contains(':') {
        return Err(format!("「{path}」に、: が入っています。URL やドライブの名前は使えません。"));
    }
    if path.chars().any(|c| c.is_control()) {
        return Err("データのファイルの名前に、制御文字が入っています。".into());
    }
    for part in path.split('/') {
        if part.is_empty() {
            return Err(format!("「{path}」に、空のフォルダー名があります。"));
        }
        if part == ".." || part == "." {
            return Err(format!("「{path}」に、{part} が入っています。文書のフォルダーの外は指せません。"));
        }
    }
    if !path.to_ascii_lowercase().ends_with(".parquet") {
        return Err(format!("「{path}」の拡張子が .parquet ではありません。"));
    }
    Ok(())
}

/// The file name a large table gets when the user has not chosen one:
/// `{book stem}-{sheet name}.parquet`. The characters that a file name cannot
/// have (`\/:*?"<>|` and control characters) become `_`.
pub fn default_data_path(book_stem: &str, sheet: &str) -> String {
    fn safe(s: &str) -> String {
        s.chars()
            .map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c })
            .collect()
    }
    format!("{}-{}.parquet", safe(book_stem), safe(sheet))
}

impl Sheet {
    /// Is this a large-table sheet (its table is kept in columns)?
    pub fn is_data(&self) -> bool {
        self.data.is_some()
    }

    /// Make this sheet the sheet of a large table.
    ///
    /// Cleared, because they belong to single cells and the sheet has none:
    /// `cells`, `merges`, `style_of`, `rich_runs`, `phonetics`, `links`,
    /// `link_tips`, `link_display`, `comments`, `comment_keep`, `comment_vml`,
    /// `spills`, `spilled`, `cse`, `dim`, `seen`, and every table definition (one is made
    /// for this table). Left as they are: column widths, row heights, hidden,
    /// outline and collapsed rows and columns, freeze panes, the sheet's
    /// filter, conditional formats, validations, defined names, print and
    /// page settings, shapes, images, protection.
    pub fn set_data(&mut self, table: DataTable) {
        self.cells.clear();
        self.merges.clear();
        self.style_of.clear();
        self.rich_runs.clear();
        self.phonetics.clear();
        self.phonetic_look.clear();
        self.links.clear();
        self.link_tips.clear();
        self.link_display.clear();
        self.comments.clear();
        self.comment_keep.clear();
        self.comment_vml.clear();
        self.spills.clear();
        self.spilled.clear();
        self.cse.clear();
        self.dim = None;
        self.seen = None;
        self.data = Some(Arc::new(table));
        self.sync_data_table();
    }

    /// Change the table with a function. The table of the sheet is kept in
    /// step afterwards (its range in `tables`). Refused when the sheet is not
    /// a large-table sheet.
    pub fn edit_data<R>(&mut self, f: impl FnOnce(&mut DataTable) -> Result<R, String>) -> Result<R, String> {
        let Some(arc) = self.data.as_mut() else {
            return Err("このシートは、大きな表のシートではありません。".into());
        };
        let r = f(Arc::make_mut(arc));
        self.sync_data_table();
        r
    }

    /// Keep the one `TableDef` of the table in step with the data.
    fn sync_data_table(&mut self) {
        let Some(d) = &self.data else { return };
        let def = TableDef {
            name: self.name.clone(),
            // An empty style name: drawn and written without a table style
            style: Some(String::new()),
            a: Pos::new(0, 0),
            b: Pos::new(d.rows() as u32, d.cols().saturating_sub(1) as u32),
            header: true,
            totals: false,
            banded_rows: false,
            filter: false,
            ..Default::default()
        };
        self.tables.clear();
        self.tables.push(def);
    }

    /// Give the sheet another name. A large-table sheet keeps its table's name
    /// the same as the sheet's.
    pub fn rename(&mut self, name: &str) {
        self.name = name.to_string();
        self.sync_data_table();
    }

    /// The same as [`Sheet::set`] for a large-table sheet, with the reason
    /// when the cell is not taken. On an ordinary sheet it never refuses.
    ///
    /// - inside the data: the value is put when it fits the column; the
    ///   format of the cell is not kept (the column has one)
    /// - on row 0: a text renames the column
    /// - a formula, or a place outside the table: refused
    pub fn set_checked(&mut self, p: Pos, c: Cell) -> Result<(), String> {
        let Some(d) = &self.data else {
            self.set(p, c);
            return Ok(());
        };
        let (rows, cols) = (d.rows(), d.cols());
        if p.col as usize >= cols || p.row as usize > rows {
            return Err(outside_message(p, rows, cols));
        }
        if c.formula.is_some() {
            return Err(format!(
                "セル {} に数式は入れられません。大きな表のシートには、値だけを入れられます。",
                p.a1()
            ));
        }
        if p.row == 0 {
            return match &c.value {
                Value::Text(t) => self.edit_data(|d| d.rename_col(p.col as usize, t)),
                _ => Err(format!("セル {} は見出しです。見出しには、文字列を入力してください。", p.a1())),
            };
        }
        self.edit_data(|d| d.set(p.row as usize - 1, p.col as usize, &c.value))
            .map_err(|e| format!("セル {} に値を入れられません。{e}", p.a1()))
    }

    /// The test of several [`Sheet::set_checked`] calls without any write: the reason of the
    /// first cell that would be refused, or `Ok` when every one is taken. The cells are
    /// taken in order, so a header that is renamed twice is judged against the earlier
    /// rename. On an ordinary sheet it never refuses.
    pub fn check_put(&self, items: &[(Pos, &Cell)]) -> Result<(), String> {
        let Some(d) = &self.data else { return Ok(()) };
        let (rows, cols) = (d.rows(), d.cols());
        // The names as they stand after the header cells before the one being judged
        let mut names: Option<Vec<String>> = None;
        for (p, c) in items {
            let p = *p;
            if p.col as usize >= cols || p.row as usize > rows {
                return Err(outside_message(p, rows, cols));
            }
            if c.formula.is_some() {
                return Err(format!(
                    "セル {} に数式は入れられません。大きな表のシートには、値だけを入れられます。",
                    p.a1()
                ));
            }
            if p.row == 0 {
                let Value::Text(t) = &c.value else {
                    return Err(format!("セル {} は見出しです。見出しには、文字列を入力してください。", p.a1()));
                };
                let names = names.get_or_insert_with(|| d.names().map(str::to_string).collect());
                if t.is_empty() {
                    return Err("列の名前が空です。".into());
                }
                if let Some(j) = names.iter().position(|n| n == t) {
                    if j != p.col as usize {
                        return Err(format!("列の名前「{t}」は、{} 列目と重複します。", j + 1));
                    }
                }
                names[p.col as usize] = t.clone();
            } else {
                d.check(p.row as usize - 1, p.col as usize, &c.value)
                    .map_err(|e| format!("セル {} に値を入れられません。{e}", p.a1()))?;
            }
        }
        Ok(())
    }

    /// Puts several cells on a large-table sheet, all or nothing: [`Sheet::check_put`] is
    /// asked first, and nothing is written when it refuses. The table is kept in step
    /// once, not for each cell. On an ordinary sheet the cells are set.
    pub fn put_all(&mut self, items: Vec<(Pos, Cell)>) -> Result<(), String> {
        if self.data.is_none() {
            for (p, c) in items {
                self.set(p, c);
            }
            return Ok(());
        }
        {
            let refs: Vec<(Pos, &Cell)> = items.iter().map(|(p, c)| (*p, c)).collect();
            self.check_put(&refs)?;
        }
        self.edit_data(|d| {
            for (p, c) in &items {
                if p.row == 0 {
                    if let Value::Text(t) = &c.value {
                        d.rename_col(p.col as usize, t)?;
                    }
                } else {
                    d.set(p.row as usize - 1, p.col as usize, &c.value)?;
                }
            }
            Ok(())
        })
    }

    /// The cell as the screen and the writers see it. On a large-table sheet
    /// it is made of the value and the column's format (the header row has a
    /// plain format); a place that holds nothing is `None`, as on an ordinary
    /// sheet. On an ordinary sheet it is a clone of the cell.
    pub fn cell_view(&self, p: Pos) -> Option<Cell> {
        let Some(d) = &self.data else {
            return self.cells.get(&p).cloned();
        };
        if p.col as usize >= d.cols() || p.row as usize > d.rows() {
            return None;
        }
        let value = d.sheet_value(p);
        let fmt = if p.row == 0 { CellFormat::default() } else { d.format(p.col as usize).cloned().unwrap_or_default() };
        if value.is_empty() && fmt.is_plain() {
            return None;
        }
        Some(Cell { formula: None, value, fmt })
    }

    /// Turn an ordinary sheet that has the shape of a table into a
    /// large-table sheet.
    ///
    /// The shape: row 1 is a header of texts that are not empty and not
    /// repeated, from A1 without a gap; every column below holds one kind of
    /// value; no merged cells, formulas, comments, links, furigana or rich
    /// text; nothing outside the rectangle of the header and the rows under
    /// it; no table definition other than one that already is this table. The
    /// format of a column is the format of its first data cell (the header's
    /// format and the formats of the other cells are not kept). When it
    /// refuses, the sheet is not changed.
    pub fn to_data(&mut self) -> Result<(), String> {
        if self.data.is_some() {
            return Err("このシートは、すでに大きな表のシートです。".into());
        }
        if let Some((a, b)) = self.merges.first() {
            return Err(format!("セルの結合があります({}:{})。大きな表のシートでは、セルを結合できません。", a.a1(), b.a1()));
        }
        if !self.comments.is_empty() {
            return Err("セルにコメントがあります。大きな表のシートでは、セルのコメントを持てません。".into());
        }
        if !self.links.is_empty() {
            return Err("セルにハイパーリンクがあります。大きな表のシートでは、セルのリンクを持てません。".into());
        }
        if !self.phonetics.is_empty() {
            return Err("セルにふりがながあります。大きな表のシートでは、セルのふりがなを持てません。".into());
        }
        if !self.rich_runs.is_empty() {
            return Err("セルの中に書式が混じった文字列があります。大きな表のシートでは、文字ごとの書式を持てません。".into());
        }
        if let Some((p, _)) = self.cells.iter().find(|(_, c)| c.formula.is_some()) {
            return Err(format!("セル {} に数式があります。大きな表のシートでは、数式を持てません。", p.a1()));
        }

        // The header: texts from A1 without a gap
        let mut ncols = 0u32;
        while let Some(Cell { value: Value::Text(t), .. }) = self.cells.get(&Pos::new(0, ncols)) {
            if t.is_empty() {
                break;
            }
            ncols += 1;
        }
        if ncols == 0 {
            return Err("1 行目(A1 から)に、見出しがありません。見出しは、文字列で A1 から並べてください。".into());
        }
        let mut names: Vec<(&str, u32)> = Vec::new();
        for c in 0..ncols {
            let Some(Cell { value: Value::Text(t), .. }) = self.cells.get(&Pos::new(0, c)) else { unreachable!("counted above") };
            if let Some((_, j)) = names.iter().find(|(n, _)| n == t) {
                return Err(format!(
                    "見出し「{t}」が、{} と {} で重複しています。",
                    Pos::new(0, *j).a1(),
                    Pos::new(0, c).a1()
                ));
            }
            names.push((t, c));
        }
        // Nothing outside the rectangle; the kind of each column
        let mut kinds: Vec<Option<(ColumnKind, Pos)>> = vec![None; ncols as usize];
        let mut last_row = 0u32;
        for (p, c) in &self.cells {
            if p.col >= ncols {
                return Err(if p.row == 0 {
                    format!(
                        "1 行目の見出しが、{} で途切れています。見出しは、A1 から切れ目なく並べてください(セル {} に値があります)。",
                        Pos::new(0, ncols).a1(),
                        p.a1()
                    )
                } else {
                    format!(
                        "セル {} が、見出しの右にあります。大きな表のシートは、見出しの列の外にセルを持てません。",
                        p.a1()
                    )
                });
            }
            if p.row == 0 {
                continue;
            }
            last_row = last_row.max(p.row);
            if c.value.is_empty() {
                continue;
            }
            let name = names[p.col as usize].0;
            if let Some(why) = unfit_value(&c.value) {
                return Err(format!("セル {} は{why}です。大きな表のシートには入れられません。", p.a1()));
            }
            let k = kind_of(&c.value).expect("the other kinds were refused above");
            match kinds[p.col as usize] {
                None => kinds[p.col as usize] = Some((k, *p)),
                Some((k0, p0)) if k0 != k => {
                    return Err(format!(
                        "セル {} は{}ですが、列「{name}」は {} から{}です。1 つの列には、1 種類の値だけを入れられます。",
                        p.a1(),
                        value_label(&c.value),
                        p0.a1(),
                        k0.label()
                    ));
                }
                Some(_) => {}
            }
        }
        // A table definition that is not this table
        let rect_b = Pos::new(last_row, ncols - 1);
        for t in &self.tables {
            if !(t.name == self.name && t.a == Pos::new(0, 0) && t.b == rect_b && t.header && !t.totals) {
                return Err(format!(
                    "テーブル「{}」({}:{})があります。大きな表のシートは、シート全体を 1 つの表にします。",
                    t.name,
                    t.a.a1(),
                    t.b.a1()
                ));
            }
        }

        // Build the columns, in one pass over the cells
        let nrows = last_row as usize;
        let mut specs: Vec<ColumnSpec> = names
            .iter()
            .enumerate()
            .map(|(c, (name, _))| {
                let values = match kinds[c].map_or(ColumnKind::Text, |k| k.0) {
                    ColumnKind::Number => ColumnValues::Number(vec![None; nrows]),
                    ColumnKind::Text => ColumnValues::Text(vec![None; nrows]),
                    ColumnKind::Logical => ColumnValues::Logical(vec![None; nrows]),
                };
                ColumnSpec { name: name.to_string(), fmt: CellFormat::default(), values }
            })
            .collect();
        for (p, cell) in &self.cells {
            if p.row == 0 {
                continue;
            }
            let (r, c) = (p.row as usize - 1, p.col as usize);
            if p.row == 1 {
                specs[c].fmt = cell.fmt.clone();
            }
            match (&mut specs[c].values, &cell.value) {
                (ColumnValues::Number(v), Value::Number(n)) => v[r] = Some(*n),
                (ColumnValues::Text(v), Value::Text(s)) => v[r] = Some(s.clone()),
                (ColumnValues::Logical(v), Value::Bool(b)) => v[r] = Some(*b),
                _ => {}
            }
        }
        let table = DataTable::from_columns(specs)?;
        self.set_data(table);
        Ok(())
    }

    /// The reverse of [`Sheet::to_data`]: the header and the values go back
    /// to cells, each with its column's format, and `data` becomes `None`.
    /// The table definition stays (the formulas of other sheets that name the
    /// table need it).
    pub fn data_to_cells(&mut self) {
        let Some(d) = self.data.take() else { return };
        self.data_file = None;
        for c in 0..d.cols() {
            let head = Cell { formula: None, value: Value::Text(d.name(c).unwrap_or_default().to_string()), fmt: CellFormat::default() };
            self.cells.insert(Pos::new(0, c as u32), head);
            let fmt = d.format(c).cloned().unwrap_or_default();
            for r in 0..d.rows() {
                let value = d.value(r, c);
                if value.is_empty() && fmt.is_plain() {
                    continue;
                }
                self.cells.insert(Pos::new(r as u32 + 1, c as u32), Cell { formula: None, value, fmt: fmt.clone() });
            }
        }
    }

    // ---- inserting and deleting rows and columns of a large-table sheet.
    // Row 0 is the header, so a row can only go in at row 1 or below, and the
    // header row cannot be deleted. A request that does not fit is dropped.

    /// Each of these returns whether the table took the change, so the caller moves the
    /// heights and widths only when it did.
    pub(crate) fn data_insert_row(&mut self, at: u32) -> bool {
        at >= 1 && self.edit_data(|d| d.insert_rows((at as usize - 1).min(d.rows()), 1)).is_ok()
    }

    pub(crate) fn data_remove_row(&mut self, at: u32) -> bool {
        at >= 1 && self.edit_data(|d| d.delete_rows(at as usize - 1, 1)).is_ok()
    }

    pub(crate) fn data_insert_col(&mut self, at: u32) -> bool {
        self.edit_data(|d| {
            // A name that is not taken yet: 列1, 列2, ...
            let name = (1..).map(|i| format!("列{i}")).find(|n| d.col_index(n).is_none()).expect("endless");
            d.insert_col((at as usize).min(d.cols()), &name, ColumnKind::Text)
        })
        .is_ok()
    }

    pub(crate) fn data_remove_col(&mut self, at: u32) -> bool {
        self.edit_data(|d| d.delete_col(at as usize)).is_ok()
    }
}

impl Sheet {
    /// The sheet with the table turned back into cells, for a writer that
    /// knows only cells. Borrowed (nothing is copied) for an ordinary sheet.
    pub fn expanded(&self) -> Cow<'_, Sheet> {
        if self.data.is_none() {
            return Cow::Borrowed(self);
        }
        let mut s = self.clone();
        s.data_to_cells();
        Cow::Owned(s)
    }
}

impl Book {
    /// Is there a large-table sheet?
    pub fn has_data(&self) -> bool {
        self.sheets.iter().any(|s| s.data.is_some())
    }

    /// The book with every large-table sheet turned back into cells, for a
    /// writer that knows only cells. It is borrowed (nothing is copied) when
    /// the book has no large-table sheet. The book itself keeps its tables
    /// in columns.
    pub fn expanded(&self) -> Cow<'_, Book> {
        if !self.has_data() {
            return Cow::Borrowed(self);
        }
        let mut b = self.clone();
        for s in &mut b.sheets {
            s.data_to_cells();
        }
        Cow::Owned(b)
    }
}

#[cfg(test)]
#[path = "datatable_tests.rs"]
mod tests;

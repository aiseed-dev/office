//! `=df(...)` computed with Rust polars, one column at a time.
//!
//! The tree read by `df_syntax.rs` becomes a polars expression. A column
//! definition is one `with_column` and one `collect` on a frame that holds the
//! columns the right side names, so a polars error belongs to one definition.
//! A constant (`税率 = 0.1`) is evaluated once over a frame of one row.
//!
//! Data in: the data rows of an ordinary table become one Series for each
//! column (all numbers: Float64; all texts: String; all logical values:
//! Boolean; a mix: String of the shown values; errors and empty cells: null).
//! A large table is read straight from its `DataTable`.
//!
//! Data out: [`ColumnValues`], which `df.rs` writes to the cells or queues for
//! the large-table sheet. Dates are serial numbers (Float64) throughout; a
//! result of type Date or Datetime is turned back into a serial number.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use polars::prelude::*;

use super::df_syntax::{Ast, BinOp, UnOp};
use crate::grid::Grid;
use crate::{ColumnValues, Pos, Sheet, TableDef, Value};

/// What went wrong with one definition.
pub(super) enum DfErr {
    /// A mistake in the definition itself; the message is shown as it is
    Static(String),
    /// polars refused to compute it; the first line of its message
    Polars(String),
}

impl From<String> for DfErr {
    fn from(s: String) -> DfErr {
        DfErr::Static(s)
    }
}

fn first_line(e: &PolarsError) -> String {
    e.to_string().lines().next().unwrap_or_default().trim().to_string()
}

/// The result of a column definition.
pub(super) struct Computed {
    pub values: ColumnValues,
    /// The result was a Date or a Datetime
    pub is_date: bool,
}

/// Where the columns of a table come from.
enum Src {
    /// A table of the sheet that holds the df
    Own(TableDef),
    /// A table of another sheet (`others[idx]`)
    Other(usize, TableDef),
}

struct TableData {
    src: Src,
    rows: usize,
    /// The columns read or computed so far
    cols: HashMap<String, Series>,
}

/// Which kind of table a name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Where {
    /// An ordinary table of the sheet that holds the df
    Own,
    /// A large table of another sheet
    OtherLarge,
    /// An ordinary table of another sheet
    OtherOrdinary,
}

/// The state of one `apply`: the tables read so far, with the columns the
/// definitions have computed in place of the old ones.
pub(super) struct Engine {
    tables: HashMap<String, TableData>,
    date1904: bool,
}

/// Days from 1970-01-01 to the day with serial number 0.
fn epoch_offset(date1904: bool) -> f64 {
    if date1904 { 24107.0 } else { 25569.0 }
}

/// Whether a number format shows a day: a year, a day or an era outside `"…"` and `[…]`
fn shows_a_day(format: &str) -> bool {
    let (mut end, mut plain) = (None, String::new());
    for c in format.chars() {
        match (end, c) {
            (Some(e), _) if c == e => end = None,
            (Some(_), _) => {}
            (None, '"') => end = Some('"'),
            (None, '[') => end = Some(']'),
            _ => plain.push(c),
        }
    }
    plain != "General" && plain.contains(['y', 'd', 'e'])
}

/// An expression as dates. The number of a cell (Float64) is a serial number. A whole number
/// that polars made counts the days since 1970 in `.cast(pl.Date)`; the `.dt` methods read it
/// as a serial number too (`whole`).
fn as_dates(e: Expr, date1904: bool, whole: bool) -> Expr {
    let read = move |c: Column| {
        // Text is read as if it was typed into a cell (`2026/1/5`)
        if let Ok(t) = c.str() {
            // A number, an amount, a percentage or a time is not a date
            let day = |t: &str| {
                let t = super::typed::interpret(t, date1904)?;
                shows_a_day(t.format.as_deref()?).then(|| (t.value - epoch_offset(date1904)).floor() as i32)
            };
            let days: Int32Chunked = t.iter().map(|t| t.and_then(day)).collect();
            return days.into_series().with_name(c.name().clone()).cast(&DataType::Date).map(Column::from);
        }
        if !(c.dtype().is_float() || whole && c.dtype().is_primitive_numeric()) {
            return c.cast(&DataType::Date);
        }
        let days = c.cast(&DataType::Float64)?;
        let off = epoch_offset(date1904);
        let days: Int32Chunked = days.f64()?.iter().map(|n| n.filter(|n| n.is_finite()).map(|n| (n - off).floor() as i32)).collect();
        days.into_series().with_name(c.name().clone()).cast(&DataType::Date).map(Column::from)
    };
    e.map(read, |_, f| Ok(Field::new(f.name().clone(), DataType::Date)))
}

/// An expression as text. A number is written as its cell shows it: 3 and not "3.0"
fn as_text(e: Expr) -> Expr {
    let read = |c: Column| {
        if !c.dtype().is_float() {
            return c.cast(&DataType::String);
        }
        let v = c.cast(&DataType::Float64)?;
        let shown: StringChunked =
            v.f64()?.iter().map(|n| n.map(|n| if n.is_finite() { Value::Number(n).display() } else { n.to_string() })).collect();
        Ok(Column::from(shown.into_series().with_name(c.name().clone())))
    };
    e.map(read, |_, f| Ok(Field::new(f.name().clone(), DataType::String)))
}

fn header_col(grid: &dyn Grid, t: &TableDef, col: &str) -> Option<u32> {
    (t.a.col..=t.b.col).find(|c| grid.value(Pos::new(t.a.row, *c)).display() == col)
}

fn series_of_values(name: &str, vals: &[Value]) -> Series {
    let (mut num, mut text, mut logical) = (false, false, false);
    for v in vals {
        match v {
            Value::Number(_) => num = true,
            Value::Bool(_) => logical = true,
            Value::Text(_) | Value::Zoned { .. } => text = true,
            Value::Empty | Value::Error(_) => {}
        }
    }
    let name: PlSmallStr = name.into();
    match (num, text, logical) {
        (_, false, false) => Float64Chunked::from_iter_options(
            name,
            vals.iter().map(|v| if let Value::Number(n) = v { Some(*n) } else { None }),
        )
        .into_series(),
        (false, true, false) => StringChunked::from_iter_options(
            name,
            vals.iter().map(|v| match v {
                Value::Empty | Value::Error(_) => None,
                v => Some(v.display()),
            }),
        )
        .into_series(),
        (false, false, true) => BooleanChunked::from_iter_options(
            name,
            vals.iter().map(|v| if let Value::Bool(b) = v { Some(*b) } else { None }),
        )
        .into_series(),
        // A mix: the shown values
        _ => StringChunked::from_iter_options(
            name,
            vals.iter().map(|v| match v {
                Value::Empty | Value::Error(_) => None,
                v => Some(v.display()),
            }),
        )
        .into_series(),
    }
}

/// A result column as a Series again (what a later definition reads). Numbers
/// that are not finite are errors in the cells, so they read as null.
pub(super) fn series_of_column(name: &str, c: &ColumnValues) -> Series {
    let name: PlSmallStr = name.into();
    match c {
        ColumnValues::Number(v) => Float64Chunked::from_iter_options(
            name,
            v.iter().map(|x| x.filter(|n| n.is_finite())),
        )
        .into_series(),
        ColumnValues::Text(v) => StringChunked::from_iter_options(name, v.iter().map(|x| x.as_deref())).into_series(),
        ColumnValues::Logical(v) => BooleanChunked::from_iter_options(name, v.iter().copied()).into_series(),
    }
}

fn series_of_data(d: &crate::DataTable, col: usize, name: &str) -> Option<Series> {
    let pname: PlSmallStr = name.into();
    if let Some(v) = d.number_slice(col) {
        return Some(
            Float64Chunked::from_iter_options(pname, v.iter().map(|x| if x.is_nan() { None } else { Some(*x) }))
                .into_series(),
        );
    }
    if let Some((codes, words)) = d.text_codes(col) {
        return Some(
            StringChunked::from_iter_options(
                pname,
                codes.iter().map(|c| if *c == 0 { None } else { Some(&*words[*c as usize - 1]) }),
            )
            .into_series(),
        );
    }
    let v = d.logical_slice(col)?;
    Some(
        BooleanChunked::from_iter_options(
            pname,
            v.iter().map(|b| match b {
                1 => Some(false),
                2 => Some(true),
                _ => None,
            }),
        )
        .into_series(),
    )
}

/// A Series as column values. A Date or a Datetime becomes serial numbers.
pub(super) fn column_of_series(s: &Series, date1904: bool) -> Result<(ColumnValues, bool), String> {
    let cast = |dt: &DataType| s.cast(dt).map_err(|e| first_line(&e));
    let floats = |s: &Series| -> Result<Vec<Option<f64>>, String> {
        let f = s.cast(&DataType::Float64).map_err(|e| first_line(&e))?;
        Ok(f.f64().map_err(|e| first_line(&e))?.iter().collect())
    };
    Ok(match s.dtype() {
        DataType::Null => (ColumnValues::Number(vec![None; s.len()]), false),
        DataType::Boolean => {
            (ColumnValues::Logical(s.bool().map_err(|e| first_line(&e))?.iter().collect()), false)
        }
        DataType::String => (
            ColumnValues::Text(s.str().map_err(|e| first_line(&e))?.iter().map(|x| x.map(str::to_string)).collect()),
            false,
        ),
        DataType::Date => {
            let off = epoch_offset(date1904);
            (ColumnValues::Number(floats(s)?.into_iter().map(|x| x.map(|d| d + off)).collect()), true)
        }
        DataType::Datetime(unit, _) => {
            let per_day = match unit {
                TimeUnit::Nanoseconds => 86_400_000_000_000.0,
                TimeUnit::Microseconds => 86_400_000_000.0,
                TimeUnit::Milliseconds => 86_400_000.0,
            };
            let off = epoch_offset(date1904);
            (
                ColumnValues::Number(floats(s)?.into_iter().map(|x| x.map(|d| d / per_day + off)).collect()),
                true,
            )
        }
        dt if dt.is_primitive_numeric() => (ColumnValues::Number(floats(s)?), false),
        _ => {
            let t = cast(&DataType::String)?;
            (
                ColumnValues::Text(t.str().map_err(|e| first_line(&e))?.iter().map(|x| x.map(str::to_string)).collect()),
                false,
            )
        }
    })
}

/// The cell values of result column values. A number that cannot be shown is
/// an error value: NaN is #NUM!, infinity (a division by zero) is #DIV/0!.
pub(super) fn values_of_column(c: &ColumnValues) -> Vec<Value> {
    match c {
        ColumnValues::Number(v) => v
            .iter()
            .map(|x| match x {
                None => Value::Empty,
                Some(n) if n.is_nan() => Value::Error("#NUM!".into()),
                Some(n) if n.is_infinite() => Value::Error("#DIV/0!".into()),
                Some(n) => Value::Number(*n),
            })
            .collect(),
        ColumnValues::Text(v) => v.iter().map(|x| x.clone().map_or(Value::Empty, Value::Text)).collect(),
        ColumnValues::Logical(v) => v.iter().map(|x| x.map_or(Value::Empty, Value::Bool)).collect(),
    }
}

fn dtype_of(ast: &Ast) -> Result<DataType, String> {
    let n = match ast {
        Ast::Dtype(n) | Ast::Str(n) => n.as_str(),
        _ => return Err("型は pl.Int64 のように書きます".into()),
    };
    Ok(match n {
        "Int8" => DataType::Int8,
        "Int16" => DataType::Int16,
        "Int32" => DataType::Int32,
        "Int64" => DataType::Int64,
        "UInt8" => DataType::UInt8,
        "UInt16" => DataType::UInt16,
        "UInt32" => DataType::UInt32,
        "UInt64" => DataType::UInt64,
        "Float32" => DataType::Float32,
        "Float64" => DataType::Float64,
        "String" | "Utf8" => DataType::String,
        "Boolean" => DataType::Boolean,
        "Date" => DataType::Date,
        other => return Err(format!("型 {other} は使えません")),
    })
}

fn value_lit(v: &Value) -> Expr {
    match v {
        Value::Number(n) => lit(*n),
        Value::Text(s) => lit(s.clone()),
        Value::Bool(b) => lit(*b),
        _ => lit(NULL),
    }
}

fn num_of(a: &Ast) -> Option<f64> {
    if let Ast::Num(n) = a { Some(*n) } else { None }
}

/// What a name means in a definition: the cell's constants, then the defined
/// names of the sheet, then a cell address.
fn name_value(sheet: &Sheet, consts: Option<&HashMap<String, Value>>, n: &str) -> Option<Value> {
    if let Some(v) = consts.and_then(|c| c.get(n)) {
        return Some(v.clone());
    }
    if let Some(d) = sheet.names.iter().find(|d| d.name.eq_ignore_ascii_case(n)) {
        // `Sheet1!$B$2` and `B2:C3` both mean the first cell
        let first = d.range.split(':').next().unwrap_or_default();
        let first = first.rsplit('!').next().unwrap_or_default();
        return Pos::parse(first).map(|p| sheet.value(p));
    }
    let letters = n.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let shaped = n.chars().all(|c| c.is_ascii_alphanumeric() || c == '$')
        && (1..=3).contains(&letters)
        && n.chars().filter(|c| c.is_ascii_digit()).count() <= 7;
    if shaped {
        return Pos::parse(n).map(|p| sheet.value(p));
    }
    None
}

impl Engine {
    pub(super) fn new(date1904: bool) -> Engine {
        Engine { tables: HashMap::new(), date1904 }
    }

    /// Find a table by name: the sheet's own tables first, then the others.
    fn table(&mut self, sheet: &Sheet, others: &[&dyn Grid], name: &str) -> Option<&mut TableData> {
        if !self.tables.contains_key(name) {
            let td = if let Some(t) = sheet.tables.iter().find(|t| t.name == name) {
                let rows = ordinary_rows(t);
                TableData { src: Src::Own(t.clone()), rows, cols: HashMap::new() }
            } else {
                let (i, t) = others
                    .iter()
                    .enumerate()
                    .find_map(|(i, g)| g.tables().iter().find(|t| t.name == name).map(|t| (i, t)))?;
                let rows = match others[i].data() {
                    Some(d) => d.rows(),
                    None => ordinary_rows(t),
                };
                TableData { src: Src::Other(i, t.clone()), rows, cols: HashMap::new() }
            };
            self.tables.insert(name.to_string(), td);
        }
        self.tables.get_mut(name)
    }

    /// Where a table is, `None` when there is no such table.
    pub(super) fn kind(&mut self, sheet: &Sheet, others: &[&dyn Grid], name: &str) -> Option<(Where, TableDef)> {
        let t = self.table(sheet, others, name)?;
        Some(match &t.src {
            Src::Own(d) => (Where::Own, d.clone()),
            Src::Other(i, d) => (if others[*i].data().is_some() { Where::OtherLarge } else { Where::OtherOrdinary }, d.clone()),
        })
    }

    /// Does the table have this column now (before the definitions are run)?
    pub(super) fn has_column(&mut self, sheet: &Sheet, others: &[&dyn Grid], table: &str, col: &str) -> bool {
        let Some(t) = self.table(sheet, others, table) else { return false };
        if t.cols.contains_key(col) {
            return true;
        }
        match &t.src {
            Src::Own(d) => header_col(sheet, d, col).is_some(),
            Src::Other(i, d) => match others[*i].data() {
                Some(data) => data.col_index(col).is_some(),
                None => header_col(others[*i], d, col).is_some(),
            },
        }
    }

    /// The number of data rows of a table.
    pub(super) fn rows(&mut self, sheet: &Sheet, others: &[&dyn Grid], table: &str) -> usize {
        self.table(sheet, others, table).map_or(0, |t| t.rows)
    }

    /// One column of a table: what a definition computed, or what the table holds.
    fn column(&mut self, sheet: &Sheet, others: &[&dyn Grid], table: &str, col: &str) -> Result<Series, String> {
        let missing = || format!("{table}[{col}] が見つかりません");
        let Some(t) = self.table(sheet, others, table) else {
            return Err(format!("表 {table} が見つかりません"));
        };
        if let Some(s) = t.cols.get(col) {
            return Ok(s.clone());
        }
        let rows = t.rows;
        let s = match &t.src {
            Src::Own(d) => {
                let c = header_col(sheet, d, col).ok_or_else(missing)?;
                load_cells(sheet, d, c, col, rows)
            }
            Src::Other(i, d) => match others[*i].data() {
                Some(data) => {
                    let c = data.col_index(col).ok_or_else(missing)?;
                    series_of_data(data, c, col).ok_or_else(missing)?
                }
                None => {
                    let c = header_col(others[*i], d, col).ok_or_else(missing)?;
                    load_cells(others[*i], d, c, col, rows)
                }
            },
        };
        let t = self.tables.get_mut(table).expect("just found");
        t.cols.insert(col.to_string(), s.clone());
        Ok(s)
    }

    /// Keep a computed column, so that the definitions after it read it.
    pub(super) fn store(&mut self, table: &str, col: &str, c: &ColumnValues) {
        if let Some(t) = self.tables.get_mut(table) {
            t.cols.insert(col.to_string(), series_of_column(col, c));
        }
    }

    /// A frame of the named columns of one table (the height is the table's).
    fn frame(&mut self, sheet: &Sheet, others: &[&dyn Grid], table: &str, names: &[String]) -> Result<DataFrame, String> {
        let rows = self.rows(sheet, others, table);
        let mut cols: Vec<Column> = Vec::new();
        for n in names {
            if cols.iter().any(|c| c.name().as_str() == n) {
                continue;
            }
            cols.push(self.column(sheet, others, table, n)?.into_column());
        }
        // A definition that names no column still needs the height of the table
        if cols.is_empty() {
            cols.push(Series::full_null("__rows__".into(), rows, &DataType::Boolean).into_column());
        }
        DataFrame::new(rows, cols).map_err(|e| first_line(&e))
    }

    /// Compute the column definition `rhs` for a column of `own`.
    pub(super) fn run_column(
        &mut self,
        sheet: &Sheet,
        others: &[&dyn Grid],
        own: &str,
        rhs: &Ast,
        consts: Option<&HashMap<String, Value>>,
    ) -> Result<Computed, DfErr> {
        // The columns of the own table that the right side reads
        let mut names: Vec<String> = Vec::new();
        rhs.walk(&mut |a| {
            if let Ast::Col { table, col } = a {
                if table.as_deref().is_none_or(|t| t == own) {
                    names.push(col.clone());
                }
            }
        });
        let frame = self.frame(sheet, others, own, &names)?;
        let rows = frame.height();
        let expr = {
            let mut b = Builder { eng: self, sheet, others, consts, own };
            b.expr(rhs, false, 0)?
        };
        let out = run_lazy(frame, expr)?;
        let out = if out.len() == rows {
            out
        } else if out.len() == 1 {
            out.new_from_index(0, rows)
        } else {
            return Err(DfErr::Polars(format!("{} 行の答えが出ました(表は {} 行です)", out.len(), rows)));
        };
        let (values, is_date) = column_of_series(&out, self.date1904)?;
        Ok(Computed { values, is_date })
    }

    /// Compute the right side of a constant once.
    pub(super) fn run_const(
        &mut self,
        sheet: &Sheet,
        others: &[&dyn Grid],
        rhs: &Ast,
        consts: Option<&HashMap<String, Value>>,
    ) -> Result<Value, DfErr> {
        let expr = {
            let mut b = Builder { eng: self, sheet, others, consts, own: "" };
            b.expr(rhs, false, 0)?
        };
        let frame = DataFrame::new(1, vec![Column::new("__row__".into(), [0i32])])
            .map_err(|e| DfErr::Polars(first_line(&e)))?;
        let out = run_lazy(frame, expr)?;
        let (values, _) = column_of_series(&out, self.date1904)?;
        let mut v = values_of_column(&values);
        if v.is_empty() {
            return Ok(Value::Empty);
        }
        Ok(v.swap_remove(0))
    }
}

fn ordinary_rows(t: &TableDef) -> usize {
    let r0 = t.a.row + 1;
    let r1 = if t.totals { t.b.row.saturating_sub(1) } else { t.b.row };
    if r1 < r0 { 0 } else { (r1 - r0 + 1) as usize }
}

fn load_cells(grid: &dyn Grid, t: &TableDef, col: u32, name: &str, rows: usize) -> Series {
    let r0 = t.a.row + 1;
    let vals: Vec<Value> = (0..rows as u32).map(|i| grid.value(Pos::new(r0 + i, col))).collect();
    series_of_values(name, &vals)
}

/// Run `expr` as a new column on the frame and take that column out.
fn run_lazy(frame: DataFrame, expr: Expr) -> Result<Series, DfErr> {
    const OUT: &str = "__df_out__";
    let r = catch_unwind(AssertUnwindSafe(|| {
        frame.lazy().with_column(expr.alias(OUT)).select([col(OUT)]).collect()
    }));
    match r {
        Ok(Ok(df)) => {
            let c = df.column(OUT).map_err(|e| DfErr::Polars(first_line(&e)))?;
            Ok(c.as_materialized_series().clone())
        }
        Ok(Err(e)) => Err(DfErr::Polars(first_line(&e))),
        Err(_) => Err(DfErr::Polars("polars が途中で止まりました".into())),
    }
}

/// Turns the tree into a polars expression.
struct Builder<'a> {
    eng: &'a mut Engine,
    sheet: &'a Sheet,
    others: &'a [&'a dyn Grid],
    consts: Option<&'a HashMap<String, Value>>,
    /// The table of the column being defined ("" for a constant)
    own: &'a str,
}

const LOOKUP_ONLY: &str = "別の表の列は、.replace_strict(...)、.replace(...)、.is_in(...) の中でだけ使えます";

impl Builder<'_> {
    /// `in_lookup`: inside the arguments of `.replace_strict(...)`, `.replace(...)`
    /// and `.is_in(...)`, where a column of another table is allowed.
    fn expr(&mut self, a: &Ast, in_lookup: bool, depth: usize) -> Result<Expr, DfErr> {
        // The tree of a long chain (`1 + 1 + ... + 1`) is deeper than its brackets;
        // this bounds the recursion here and in polars for the 2 MiB stack of a thread
        if depth > 100 {
            return Err("式の入れ子が深すぎます".to_string().into());
        }
        let d = depth + 1;
        Ok(match a {
            Ast::Num(n) => lit(*n),
            Ast::Str(s) => lit(s.clone()),
            Ast::Bool(b) => lit(*b),
            Ast::Null => lit(NULL),
            Ast::List(items) => lit(self.list(items)?),
            Ast::Dtype(n) => return Err(format!("型 pl.{n} は .cast(...) の中で使います").into()),
            Ast::Ident(n) => match name_value(self.sheet, self.consts, n) {
                Some(v) => value_lit(&v),
                None => return Err(format!("名前 {n} が見つかりません").into()),
            },
            Ast::Col { table, col: c } => {
                let tb = table.as_deref().unwrap_or(self.own);
                if tb == self.own && !self.own.is_empty() {
                    Expr::Column(c.as_str().into())
                } else if tb.is_empty() {
                    return Err("名前の右辺には列を書けません".to_string().into());
                } else if in_lookup {
                    let s = self.eng.column(self.sheet, self.others, tb, c)?;
                    lit(s.with_name("".into()))
                } else {
                    return Err(format!("{LOOKUP_ONLY}({tb}[{c}])").into());
                }
            }
            Ast::Unary(op, x) => {
                let e = self.expr(x, in_lookup, d)?;
                match op {
                    UnOp::Neg => -e,
                    UnOp::Pos => e,
                    UnOp::Not => e.not(),
                }
            }
            Ast::Bin(op, x, y) => {
                let l = self.expr(x, in_lookup, d)?;
                let r = self.expr(y, in_lookup, d)?;
                match op {
                    BinOp::Add => l + r,
                    BinOp::Sub => l - r,
                    BinOp::Mul => l * r,
                    BinOp::Div => l / r,
                    BinOp::FloorDiv => l.floor_div(r),
                    BinOp::Rem => l % r,
                    BinOp::Pow => l.pow(r),
                    BinOp::Eq => l.eq(r),
                    BinOp::Ne => l.neq(r),
                    BinOp::Lt => l.lt(r),
                    BinOp::Le => l.lt_eq(r),
                    BinOp::Gt => l.gt(r),
                    BinOp::Ge => l.gt_eq(r),
                    BinOp::And => l.and(r),
                    BinOp::Or => l.or(r),
                }
            }
            Ast::When { branches, otherwise } => {
                let mut tail = match otherwise {
                    Some(o) => self.expr(o, in_lookup, d)?,
                    None => lit(NULL),
                };
                for (c, v) in branches.iter().rev() {
                    let c = self.expr(c, in_lookup, d)?;
                    let v = self.expr(v, in_lookup, d)?;
                    tail = when(c).then(v).otherwise(tail);
                }
                tail
            }
            Ast::Call { recv, ns, name, args, kwargs } => {
                self.call(recv, *ns, name, args, kwargs, in_lookup, d)?
            }
        })
    }

    /// A list of constants as a Series (`[1, 2, 3]`, `["a", "b"]`).
    fn list(&mut self, items: &[Ast]) -> Result<Series, DfErr> {
        let mut nums: Vec<Option<f64>> = Vec::new();
        let mut strs: Vec<Option<String>> = Vec::new();
        let mut bools: Vec<Option<bool>> = Vec::new();
        for it in items {
            match it {
                Ast::Num(n) => nums.push(Some(*n)),
                Ast::Str(s) => strs.push(Some(s.clone())),
                Ast::Bool(b) => bools.push(Some(*b)),
                _ => return Err("[ ] の中には、数・文字列・True/False を書きます".to_string().into()),
            }
        }
        let kinds = [!nums.is_empty(), !strs.is_empty(), !bools.is_empty()].iter().filter(|k| **k).count();
        if kinds > 1 {
            return Err("[ ] の中は、同じ種類の値にそろえます".to_string().into());
        }
        Ok(if !strs.is_empty() {
            StringChunked::from_iter_options("".into(), strs.iter().map(|x| x.as_deref())).into_series()
        } else if !bools.is_empty() {
            BooleanChunked::from_iter_options("".into(), bools.into_iter()).into_series()
        } else {
            Float64Chunked::from_iter_options("".into(), nums.into_iter()).into_series()
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn call(
        &mut self,
        recv: &Ast,
        ns: Option<&'static str>,
        name: &str,
        args: &[Ast],
        kwargs: &[(String, Ast)],
        in_lookup: bool,
        d: usize,
    ) -> Result<Expr, DfErr> {
        let lookup = in_lookup || matches!(name, "replace_strict" | "replace" | "is_in") && ns.is_none();
        // A positional argument, or the keyword with the same meaning
        let arg = |i: usize, kw: &str| -> Option<&Ast> {
            args.get(i).or_else(|| kwargs.iter().find(|(k, _)| k == kw).map(|(_, v)| v))
        };
        let want = |i: usize, kw: &str| -> Result<&Ast, DfErr> {
            arg(i, kw).ok_or_else(|| DfErr::Static(format!(".{name}() には引数 {kw} が要ります")))
        };
        let flag = |i: usize, kw: &str| -> Result<bool, DfErr> {
            match arg(i, kw) {
                None => Ok(false),
                Some(Ast::Bool(b)) => Ok(*b),
                Some(_) => Err(DfErr::Static(format!("{kw} には True か False を書きます"))),
            }
        };
        let int = |i: usize, kw: &str, default: Option<i64>| -> Result<i64, DfErr> {
            match arg(i, kw) {
                None => default.ok_or_else(|| DfErr::Static(format!(".{name}() には引数 {kw} が要ります"))),
                Some(a) => num_of(a)
                    .filter(|n| n.fract() == 0.0)
                    .map(|n| n as i64)
                    .ok_or_else(|| DfErr::Static(format!("{kw} には整数を書きます"))),
            }
        };
        let text = |i: usize, kw: &str| -> Result<Option<String>, DfErr> {
            match arg(i, kw) {
                None => Ok(None),
                Some(Ast::Str(s)) => Ok(Some(s.clone())),
                Some(_) => Err(DfErr::Static(format!("{kw} には文字列を書きます"))),
            }
        };

        // The date methods read a serial number as a date
        let date_base = |e: Expr, eng: &Engine| -> Expr { as_dates(e, eng.date1904, true) };

        let mut e = self.expr(recv, in_lookup, d)?;
        macro_rules! sub {
            ($i:expr, $kw:expr) => {{
                let a = want($i, $kw)?;
                self.expr(a, lookup, d)?
            }};
        }
        Ok(match (ns, name) {
            (None, "sum") => e.sum(),
            (None, "mean") => e.mean(),
            (None, "min") => e.min(),
            (None, "max") => e.max(),
            (None, "median") => e.median(),
            (None, "count") => e.count(),
            (None, "len") => e.len(),
            (None, "first") => e.first(),
            (None, "last") => e.last(),
            (None, "std") => e.std(int(0, "ddof", Some(1))? as u8),
            (None, "var") => e.var(int(0, "ddof", Some(1))? as u8),
            (None, "n_unique") => e.n_unique(),
            (None, "cum_sum") => e.cum_sum(flag(0, "reverse")?),
            (None, "cum_max") => e.cum_max(flag(0, "reverse")?),
            (None, "cum_min") => e.cum_min(flag(0, "reverse")?),
            (None, "cum_prod") => e.cum_prod(flag(0, "reverse")?),
            (None, "cum_count") => e.cum_count(flag(0, "reverse")?),
            (None, "round") => {
                let n = match arg(0, "n").or_else(|| kwargs.iter().find(|(k, _)| k == "decimals").map(|(_, v)| v)) {
                    None => 0,
                    Some(a) => num_of(a)
                        .filter(|n| n.fract() == 0.0 && *n >= 0.0)
                        .map(|n| n as u32)
                        .ok_or_else(|| DfErr::Static("n には 0 以上の整数を書きます".into()))?,
                };
                let mode = match text(1, "mode")?.as_deref() {
                    None | Some("half_to_even") => RoundMode::HalfToEven,
                    Some("half_away_from_zero") => RoundMode::HalfAwayFromZero,
                    Some("to_zero") => RoundMode::ToZero,
                    Some(m) => {
                        return Err(format!("mode {m} は使えません(half_to_even か half_away_from_zero)").into())
                    }
                };
                e.round(n, mode)
            }
            (None, "floor") => e.floor(),
            (None, "ceil") => e.ceil(),
            (None, "abs") => e.abs(),
            (None, "sqrt") => e.sqrt(),
            (None, "exp") => e.exp(),
            (None, "sign") => e.sign(),
            (None, "log") => {
                let base = match arg(0, "base") {
                    None => lit(std::f64::consts::E),
                    Some(a) => self.expr(a, lookup, d)?,
                };
                e.log(base)
            }
            (None, "pow") => {
                let x = sub!(0, "exponent");
                e.pow(x)
            }
            (None, "clip") => {
                let lo = sub!(0, "lower_bound");
                let hi = sub!(1, "upper_bound");
                e.clip(lo, hi)
            }
            (None, "fill_null") => {
                let v = sub!(0, "value");
                e.fill_null(v)
            }
            (None, "fill_nan") => {
                let v = sub!(0, "value");
                e.fill_nan(v)
            }
            (None, "is_null") => e.is_null(),
            (None, "is_not_null") => e.is_not_null(),
            (None, "cast") => match dtype_of(want(0, "dtype")?)? {
                DataType::Date => as_dates(e, self.eng.date1904, false),
                DataType::String => as_text(e),
                t => e.cast(t),
            },
            (None, "is_in") => {
                let x = sub!(0, "other");
                e.is_in(x.implode(true), false)
            }
            (None, "is_between") => {
                let lo = sub!(0, "lower_bound");
                let hi = sub!(1, "upper_bound");
                let closed = match text(2, "closed")?.as_deref() {
                    None | Some("both") => ClosedInterval::Both,
                    Some("left") => ClosedInterval::Left,
                    Some("right") => ClosedInterval::Right,
                    Some("none") => ClosedInterval::None,
                    Some(c) => return Err(format!("closed {c} は使えません").into()),
                };
                e.is_between(lo, hi, closed)
            }
            (None, "replace") => {
                let old = sub!(0, "old");
                let new = sub!(1, "new");
                e.replace(old, new)
            }
            (None, "replace_strict") => {
                let old = sub!(0, "old");
                let new = sub!(1, "new");
                let default = match kwargs.iter().find(|(k, _)| k == "default") {
                    Some((_, a)) => Some(self.expr(a, lookup, d)?),
                    None => None,
                };
                e.replace_strict(old, new, default, None::<DataType>)
            }
            (None, "diff") => e.diff(lit(int(0, "n", Some(1))?), polars::series::ops::NullBehavior::Ignore),
            (None, "shift") => e.shift(lit(int(0, "n", Some(1))?)),
            (None, "rank") => {
                let method = match text(0, "method")?.as_deref() {
                    None | Some("average") => RankMethod::Average,
                    Some("min") => RankMethod::Min,
                    Some("max") => RankMethod::Max,
                    Some("dense") => RankMethod::Dense,
                    Some("ordinal") => RankMethod::Ordinal,
                    Some(m) => return Err(format!("method {m} は使えません").into()),
                };
                e.rank(RankOptions { method, descending: flag(1, "descending")? }, None)
            }
            (Some("str"), "len_chars") => e.str().len_chars(),
            (Some("str"), "to_uppercase") => e.str().to_uppercase(),
            (Some("str"), "to_lowercase") => e.str().to_lowercase(),
            (Some("str"), "strip_chars") => {
                let m = match arg(0, "characters") {
                    None => lit(NULL),
                    Some(a) => self.expr(a, lookup, d)?,
                };
                e.str().strip_chars(m)
            }
            (Some("str"), "slice") => {
                let off = lit(int(0, "offset", None)?);
                let len = match arg(1, "length") {
                    None | Some(Ast::Null) => lit(NULL),
                    Some(_) => lit(int(1, "length", None)?),
                };
                e.str().slice(off, len)
            }
            (Some("str"), "starts_with") => {
                let p = sub!(0, "prefix");
                e.str().starts_with(p)
            }
            (Some("str"), "ends_with") => {
                let p = sub!(0, "suffix");
                e.str().ends_with(p)
            }
            // As in Python polars, the pattern is a regular expression unless
            // `literal=True`
            (Some("str"), "contains") => {
                let p = sub!(0, "pattern");
                if flag(1, "literal")? {
                    e.str().contains_literal(p)
                } else {
                    e.str().contains(p, true)
                }
            }
            (Some("str"), "replace") => {
                let (p, v) = (sub!(0, "pattern"), sub!(1, "value"));
                e.str().replace(p, v, flag(2, "literal")?)
            }
            (Some("str"), "replace_all") => {
                let (p, v) = (sub!(0, "pattern"), sub!(1, "value"));
                e.str().replace_all(p, v, flag(2, "literal")?)
            }
            (Some("str"), "zfill") => e.str().zfill(lit(int(0, "length", None)? as u64)),
            (Some("str"), "pad_start") => {
                let n = int(0, "length", None)? as u64;
                let ch = text(1, "fill_char")?.unwrap_or_else(|| " ".into());
                let mut it = ch.chars();
                let (Some(c), None) = (it.next(), it.next()) else {
                    return Err("fill_char には 1 文字を書きます".to_string().into());
                };
                e.str().pad_start(lit(n), c)
            }
            (Some("dt"), m) => {
                e = date_base(e, self.eng);
                match m {
                    "year" => e.dt().year(),
                    "month" => e.dt().month(),
                    "day" => e.dt().day(),
                    "weekday" => e.dt().weekday(),
                    "ordinal_day" => e.dt().ordinal_day(),
                    "quarter" => e.dt().quarter(),
                    _ => {
                        let f = text(0, "format")?.ok_or_else(|| DfErr::Static("strftime には書式を書きます".into()))?;
                        e.dt().strftime(&f)
                    }
                }
            }
            (ns, name) => {
                let shown = ns.map_or(format!(".{name}"), |n| format!(".{n}.{name}"));
                return Err(format!("df で使えない操作です({shown})").into());
            }
        })
    }
}

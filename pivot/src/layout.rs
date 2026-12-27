//! The layout of a pivot table and the snapshot it is saved from.
//!
//! The cells are arranged by the rules of the tabular form of SpreadsheetML (ECMA-376 Part 1,
//! 18.10), as Excel and Euro-Office arrange the same settings, so that a refresh there leaves
//! the cells as they are:
//!
//! - a column per row field. A repeated label is left empty, or repeated when the setting is to
//!   repeat all item labels (`fillDownLabels` of the x14 extension);
//! - a subtotal line after each item of the first row field, a blank line after that
//!   (`defaultSubtotal`, `insertBlankRow`);
//! - with column fields, a line with the caption of the data field and the names of the column
//!   fields, then one line per column field;
//! - totals are made from the records, not by adding up the lines above;
//! - dates grouped by month or quarter have the years as an outer field (`rangePr` with `par`).

use std::collections::{HashMap, HashSet};

use book::pivot::{date_of, serial_of, CacheField, CacheGroup, CacheValue, FieldItems, LayoutItem, Snapshot};
use book::Value;
use polars::prelude::*;

use crate::{Grid, Spec, KIND_BLANK, KIND_DATA, KIND_HEAD, KIND_LABEL, KIND_SUB, KIND_TOTAL};

mod build;
pub use build::build;

/// The percent format of "show values as % of grand total" (built-in number format 10,
/// ECMA-376 18.8.30)
const PERCENT: &str = "0.00%";

/// The texts that the layout writes by itself, in the language of the person who places it.
/// The defaults are those of Euro-Office in English
#[derive(Debug, Clone)]
pub struct Names {
    pub blank: String,
    /// The name of the field of years that a month or quarter grouping adds
    pub years: String,
    /// The word before the number of a quarter
    pub quarter: String,
    pub months: [String; 12],
    /// The first group of a numeric grouping when there are empty cells
    pub or: String,
}

impl Default for Names {
    fn default() -> Self {
        let m = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        Names {
            blank: "(blank)".into(),
            years: "Years".into(),
            quarter: "Qtr".into(),
            months: m.map(String::from),
            or: "{} or {}".into(),
        }
    }
}

/// One placed cell: its value and the number format it needs
#[derive(Debug, Clone, Default)]
pub struct PCell {
    pub value: Value,
    pub fmt: Option<String>,
}

impl PCell {
    fn text(s: impl Into<String>) -> PCell {
        let s: String = s.into();
        PCell { value: if s.is_empty() { Value::Empty } else { Value::Text(s) }, fmt: None }
    }
    /// The text shown
    pub fn show(&self, date1904: bool) -> String {
        match &self.value {
            Value::Empty => String::new(),
            v => match &self.fmt {
                Some(f) => book::format_value(v, Some(f), date1904),
                None => v.display(),
            },
        }
    }
}

/// The source table: the headings and the columns of values
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub head: Vec<String>,
    /// One list of values per column, all of the same length
    pub columns: Vec<Vec<CacheValue>>,
    /// The number format of each column
    pub formats: Vec<Option<String>>,
    pub date1904: bool,
}

/// What a layout gives: the cells, the kind of each line and the snapshot for a file. No
/// snapshot when the settings cannot be written as a pivot table of SpreadsheetML
#[derive(Debug, Clone, Default)]
pub struct Built {
    pub cells: Vec<Vec<PCell>>,
    pub kinds: Vec<char>,
    pub snap: Option<Snapshot>,
}

impl Built {
    /// The cells as texts
    pub fn grid(&self, date1904: bool) -> Grid {
        Grid {
            rows: self.cells.iter().map(|r| r.iter().map(|c| c.show(date1904)).collect()).collect(),
            kinds: self.kinds.clone(),
        }
    }
}

/// The number of a column of a numeric or date value
fn number(v: &CacheValue) -> Option<f64> {
    match v {
        CacheValue::Number(n) | CacheValue::Date(n) => Some(*n),
        _ => None,
    }
}

/// The distinct values of a column in the order they come, and the index of each row. Texts that
/// differ only in case are one item, as in Excel
fn distinct(values: &[CacheValue]) -> (Vec<CacheValue>, Vec<u32>) {
    let mut items: Vec<CacheValue> = Vec::new();
    let mut seen: HashMap<String, u32> = HashMap::new();
    let index = values
        .iter()
        .map(|v| {
            let key = match v {
                CacheValue::Missing => "m".to_string(),
                CacheValue::Number(n) => format!("n{}", n.to_bits()),
                CacheValue::Date(n) => format!("d{}", n.to_bits()),
                CacheValue::Bool(b) => format!("b{b}"),
                CacheValue::Error(e) => format!("e{e}"),
                CacheValue::Text(s) => format!("s{}", s.to_lowercase()),
            };
            *seen.entry(key).or_insert_with(|| {
                items.push(v.clone());
                items.len() as u32 - 1
            })
        })
        .collect();
    (items, index)
}

/// `2026-08-05` and `2026/08/05` written as texts, as the serial number of the day
fn text_date(s: &str, date1904: bool) -> Option<f64> {
    let mut it = s.trim().split(['-', '/']);
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.trim().parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d) && it.next().is_none()).then(|| serial_of(y, m, d, date1904))
}

fn general(v: f64) -> String {
    Value::Number(v).display()
}

/// The group items of a numeric grouping (`CT_RangePr` with `groupBy="range"`) and the group of
/// each item: before `start`, the ranges of `width`, after `end`
fn number_groups(items: &[CacheValue], width: f64, names: &Names) -> (CacheGroup, Vec<u32>) {
    let nums: Vec<f64> = items.iter().filter_map(number).collect();
    let min = nums.iter().copied().fold(f64::INFINITY, f64::min);
    let max = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let start = if min.is_finite() { (min / width).floor() * width } else { 0.0 };
    let mut end = if max.is_finite() { max } else { start };
    if start >= end {
        end = start + 1.0;
    }
    // The upper bound of a range of whole numbers is one less than the next start
    let whole = width.fract() == 0.0 && start.fract() == 0.0 && end.fract() == 0.0 && nums.iter().all(|n| n.fract() == 0.0);
    let fix = if whole { -1.0 } else { 0.0 };
    let blank = items.iter().any(|v| matches!(v, CacheValue::Missing));
    let first = format!("<{}", general(start));
    let mut labels = vec![if blank { names.or.replacen("{}", &first, 1).replacen("{}", &names.blank, 1) } else { first }];
    let mut cur = start;
    let mut next = start + width;
    // A limit on the number of groups, so that a tiny width cannot take all the memory
    while next < end - 1e-9 && labels.len() < 10_000 {
        labels.push(format!("{}-{}", general(cur), general(next + fix)));
        cur = next;
        next += width;
    }
    let last = if (next - end).abs() <= 1e-9 { next } else { next + fix };
    labels.push(format!("{}-{}", general(cur), general(last)));
    labels.push(format!(">{}", general(next)));
    let ranges = labels.len() as u32 - 2;
    let of = items
        .iter()
        .map(|v| match number(v) {
            Some(n) => (((n - start) / width + 1e-9).floor() as i64).clamp(0, ranges as i64 - 1) as u32 + 1,
            None => 0,
        })
        .collect();
    (CacheGroup { by: "range".into(), base: 0, par: None, start, end, interval: width, items: labels }, of)
}

/// The group items of a date grouping by `months`, `quarters` or `years`
fn date_groups(items: &[CacheValue], by: &str, names: &Names, date1904: bool) -> (CacheGroup, Vec<u32>) {
    let nums: Vec<f64> = items.iter().filter_map(number).collect();
    let min = nums.iter().copied().fold(f64::INFINITY, f64::min);
    let max = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let start = if min.is_finite() { min.floor() } else { 0.0 };
    let end = if max.is_finite() { max.floor() + 1.0 } else { start + 1.0 };
    let day = |s: f64| {
        let (y, m, d) = date_of(s, date1904);
        format!("{y}/{m}/{d}")
    };
    let mut first = format!("<{}", day(start));
    let (first_year, last_year) = (date_of(start, date1904).0, date_of(end, date1904).0);
    let mut labels: Vec<String> = match by {
        "months" => names.months.to_vec(),
        "quarters" => (1..=4).map(|q| format!("{}{q}", names.quarter)).collect(),
        _ => (first_year..=last_year).map(|y| y.to_string()).collect(),
    };
    // A blank date is in the first group; Euro-Office names that group after the blank
    if by == "years" && items.iter().any(|v| matches!(v, CacheValue::Missing)) {
        first = names.blank.clone();
    }
    labels.insert(0, first);
    labels.push(format!(">{}", day(end)));
    let of = items
        .iter()
        .map(|v| match number(v) {
            Some(n) => {
                let (y, m, _) = date_of(n, date1904);
                match by {
                    "months" => m,
                    "quarters" => m.div_ceil(3),
                    _ => (y - first_year) as u32 + 1,
                }
            }
            None => 0,
        })
        .collect();
    (CacheGroup { by: by.into(), base: 0, par: None, start, end, interval: 1.0, items: labels }, of)
}

/// One field while the layout is made
struct Field {
    cache: CacheField,
    /// The item of each row of the source
    index: Vec<u32>,
    /// The group of each row, for a grouped field
    group: Option<Vec<u32>>,
}

impl Field {
    /// What is shown for the item `i` (of the group items of a grouped field)
    fn label(&self, i: u32, names: &Names) -> PCell {
        if let Some(g) = &self.cache.group {
            return PCell::text(g.items.get(i as usize).cloned().unwrap_or_default());
        }
        match self.cache.items.get(i as usize) {
            Some(CacheValue::Missing) | None => PCell::text(names.blank.clone()),
            Some(CacheValue::Text(s)) => PCell { value: Value::Text(s.clone()), fmt: None },
            Some(CacheValue::Date(n)) => PCell {
                value: Value::Number(*n),
                fmt: Some(self.cache.fmt.clone().unwrap_or_else(|| "yyyy/m/d".into())),
            },
            Some(CacheValue::Number(n)) => PCell { value: Value::Number(*n), fmt: self.cache.fmt.clone() },
            Some(v) => PCell { value: v.value(), fmt: None },
        }
    }

    /// The texts that name the item `i` in the filter settings
    fn names_of(&self, i: u32, names: &Names, date1904: bool) -> Vec<String> {
        let label = self.label(i, names);
        let mut out = vec![label.show(date1904), label.value.display()];
        if self.cache.group.is_none() && matches!(self.cache.items.get(i as usize), Some(CacheValue::Missing)) {
            // Also the words that earlier versions and other languages write for the blank
            out.extend(["", "(空白)", "（空白）", "(blank)"].map(String::from));
        }
        out
    }

    /// The items in the order shown
    fn shown_order(&self) -> Vec<u32> {
        match &self.cache.group {
            Some(g) => (0..g.items.len() as u32).collect(),
            None => {
                let mut v: Vec<u32> = (0..self.cache.items.len() as u32).collect();
                v.sort_by(|a, b| book::pivot::order(&self.cache.items[*a as usize], &self.cache.items[*b as usize]));
                v
            }
        }
    }

    fn item_of(&self, row: usize) -> u32 {
        match &self.group {
            Some(g) => g[row],
            None => self.index[row],
        }
    }
}

/// The sums of the values of one set of records
#[derive(Debug, Clone, Default)]
struct Sums {
    sum: f64,
    numbers: u32,
    filled: u32,
    min: Option<f64>,
    max: Option<f64>,
    mean: Option<f64>,
    median: Option<f64>,
}

/// Aggregates the records `rows` by the positions in `keys` (polars)
fn gather(keys: &[&[u32]], values: &[Option<f64>], filled: &[u32], rows: &[usize]) -> Result<HashMap<Vec<u32>, Sums>, String> {
    let err = |e: PolarsError| format!("cannot aggregate: {e}");
    let mut out = HashMap::new();
    if rows.is_empty() {
        return Ok(out);
    }
    let names: Vec<String> = (0..keys.len()).map(|i| format!("k{i}")).collect();
    let mut cols: Vec<Column> = keys
        .iter()
        .zip(&names)
        .map(|(k, n)| Column::new(n.as_str().into(), rows.iter().map(|&r| k[r]).collect::<Vec<u32>>()))
        .collect();
    cols.push(Column::new("v".into(), rows.iter().map(|&r| values[r]).collect::<Vec<Option<f64>>>()));
    cols.push(Column::new("c".into(), rows.iter().map(|&r| filled[r]).collect::<Vec<u32>>()));
    let df = DataFrame::new(rows.len(), cols).map_err(err)?;
    let exprs = [
        col("v").sum().alias("sum"),
        col("v").count().alias("numbers"),
        col("c").sum().alias("filled"),
        col("v").min().alias("min"),
        col("v").max().alias("max"),
        col("v").mean().alias("mean"),
        col("v").median().alias("median"),
    ];
    let lazy = df.lazy();
    let got = if names.is_empty() {
        lazy.select(exprs).collect()
    } else {
        lazy.group_by(names.iter().map(|n| col(n.as_str())).collect::<Vec<_>>()).agg(exprs).collect()
    }
    .map_err(err)?;
    let num = |name: &str, i: usize| -> Option<f64> {
        match got.column(name).ok()?.get(i).ok()? {
            AnyValue::Null => None,
            v => v.try_extract::<f64>().ok(),
        }
    };
    for i in 0..got.height() {
        let key: Vec<u32> = names.iter().map(|n| num(n, i).unwrap_or(0.0) as u32).collect();
        out.insert(
            key,
            Sums {
                sum: num("sum", i).unwrap_or(0.0),
                numbers: num("numbers", i).unwrap_or(0.0) as u32,
                filled: num("filled", i).unwrap_or(0.0) as u32,
                min: num("min", i),
                max: num("max", i),
                mean: num("mean", i),
                median: num("median", i),
            },
        );
    }
    Ok(out)
}

/// The function of a setting of `agg`
pub fn agg_kind(agg: &str) -> Result<&'static str, String> {
    Ok(match agg {
        "sum" | "" => "sum",
        "count" => "count",
        "mean" | "avg" | "average" => "mean",
        "min" | "minimum" => "min",
        "max" | "maximum" => "max",
        "median" => "median",
        other => {
            return Err(format!(
                "集計の仕方に「{other}」はありません。使えるのは \
                 sum / count / mean / min / max / median"
            ))
        }
    })
}

/// The aggregated values of every set of records that the layout asks for: the first `l` row
/// fields, with or without the column fields
struct Totals {
    agg: &'static str,
    maps: HashMap<(usize, bool), HashMap<Vec<u32>, Sums>>,
    errors: HashMap<(usize, bool), HashMap<Vec<u32>, String>>,
}

impl Totals {
    fn value(&self, l: usize, across: bool, key: &[u32]) -> Option<Value> {
        let s = self.maps.get(&(l, across))?.get(key)?;
        if self.agg != "count" {
            if let Some(e) = self.errors.get(&(l, across)).and_then(|m| m.get(key)) {
                return Some(Value::Error(e.clone()));
            }
        }
        // Records whose values are all blank leave the cell empty, as Euro-Office does (the
        // records of a combination that has none give no cell at all)
        if s.filled == 0 && s.numbers == 0 {
            return Some(Value::Empty);
        }
        Some(match self.agg {
            "count" => Value::Number(s.filled as f64),
            "mean" => match s.mean {
                Some(v) if s.numbers > 0 => Value::Number(v),
                _ => Value::Error("#DIV/0!".into()),
            },
            "min" => Value::Number(s.min.unwrap_or(0.0)),
            "max" => Value::Number(s.max.unwrap_or(0.0)),
            "median" => Value::Number(s.median?),
            _ => Value::Number(s.sum),
        })
    }
}

fn compare(v: f64, op: &str, th: f64) -> bool {
    match op {
        ">" => v > th,
        ">=" => v >= th,
        "<" => v < th,
        "<=" => v <= th,
        "=" => (v - th).abs() <= 1e-9 * th.abs().max(1.0),
        _ => true,
    }
}

/// A line of the data area: how many row fields name it, and their positions
struct Line {
    kind: char,
    key: Vec<u32>,
    /// The leading members that the line shares with the line of data before it
    same: usize,
}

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

/// Makes the cells and the snapshot of a pivot table
pub fn build(src: &Source, spec: &Spec) -> Result<Built, String> {
    let names = &spec.names;
    if spec.rows.is_empty() {
        return Err("行に並べる見出しがありません".into());
    }
    for name in spec.rows.iter().chain(spec.cols.iter()).chain([&spec.value]) {
        if !src.head.contains(name) {
            return Err(format!("「{name}」という見出しが表にありません"));
        }
    }
    let agg = agg_kind(&spec.agg)?;
    if !matches!(spec.show_as.as_str(), "" | "total" | "running_total" | "difference") {
        return Err(format!(
            "計算の種類に「{}」はありません。使えるのは total / running_total / difference",
            spec.show_as
        ));
    }
    let count = src.columns.first().map(|c| c.len()).unwrap_or(0);
    // Whether the settings can be written as a pivot table of SpreadsheetML
    let mut standard = !spec.rows.iter().any(|r| spec.cols.contains(r)) && count > 0;

    // The fields of the cache: the columns of the source, their names made distinct
    let mut fields: Vec<Field> = Vec::new();
    for (i, column) in src.columns.iter().enumerate() {
        let (items, index) = distinct(column);
        let base = src.head[i].clone();
        let mut name = base.clone();
        let mut k = 2;
        while fields.iter().any(|f| f.cache.name.eq_ignore_ascii_case(&name)) {
            name = format!("{base}{k}");
            k += 1;
        }
        let fmt = src.formats.get(i).cloned().flatten();
        fields.push(Field { cache: CacheField { name, items, fmt, group: None, database: true }, index, group: None });
    }
    let column_of = |name: &str| src.head.iter().position(|h| h == name);

    // Grouping: the grouped column keeps its items; a month or quarter grouping adds the years
    let mut expanded: HashMap<usize, Vec<usize>> = HashMap::new();
    for (name, unit) in &spec.group_by {
        // The words that earlier versions wrote for the units
        let unit = match unit.as_str() {
            "月" => "months",
            "四半期" => "quarters",
            "年" => "years",
            other => other,
        };
        let Some(i) = column_of(name) else { continue };
        if !spec.rows.contains(name) && !spec.cols.contains(name) || expanded.contains_key(&i) {
            continue;
        }
        let mut items = fields[i].cache.items.clone();
        let width = unit.strip_prefix("幅:").and_then(|s| s.trim().parse::<f64>().ok());
        if width.is_none() {
            // Dates typed as texts are grouped here, but a file cannot group them
            for v in items.iter_mut() {
                if let CacheValue::Text(s) = v {
                    if let Some(n) = text_date(s, src.date1904) {
                        *v = CacheValue::Date(n);
                        standard = false;
                    }
                }
            }
        }
        let usable = items.iter().all(|v| match v {
            CacheValue::Missing => true,
            CacheValue::Date(_) => width.is_none(),
            CacheValue::Number(_) => width.is_some(),
            _ => false,
        });
        match width {
            Some(w) if w > 0.0 => {
                let (mut g, of) = number_groups(&items, w, names);
                g.base = i as u32;
                if !usable {
                    standard = false;
                    // What is not a number stays as a group of its own
                    let mut of = of;
                    for (k, v) in items.iter().enumerate() {
                        if !matches!(v, CacheValue::Number(_) | CacheValue::Date(_) | CacheValue::Missing) {
                            g.items.push(v.value().display());
                            of[k] = g.items.len() as u32 - 1;
                        }
                    }
                    fields[i].group = Some(fields[i].index.iter().map(|&x| of[x as usize]).collect());
                } else {
                    fields[i].group = Some(fields[i].index.iter().map(|&x| of[x as usize]).collect());
                }
                fields[i].cache.group = Some(g);
                expanded.insert(i, vec![i]);
            }
            Some(_) => {}
            None if matches!(unit, "months" | "quarters" | "years") => {
                let (mut g, of) = date_groups(&items, unit, names, src.date1904);
                g.base = i as u32;
                let mut of = of;
                if !usable {
                    standard = false;
                    for (k, v) in items.iter().enumerate() {
                        if !matches!(v, CacheValue::Date(_) | CacheValue::Missing) {
                            g.items.push(v.value().display());
                            of[k] = g.items.len() as u32 - 1;
                        }
                    }
                }
                let groups: Vec<u32> = fields[i].index.iter().map(|&x| of[x as usize]).collect();
                if unit == "years" {
                    fields[i].group = Some(groups);
                    fields[i].cache.group = Some(g);
                    expanded.insert(i, vec![i]);
                } else {
                    let (mut yg, yof) = date_groups(&items, "years", names, src.date1904);
                    yg.base = i as u32;
                    let years = fields.len();
                    g.par = Some(years as u32);
                    fields[i].group = Some(groups);
                    fields[i].cache.group = Some(g);
                    let mut name = names.years.clone();
                    let mut k = 2;
                    while fields.iter().any(|f| f.cache.name.eq_ignore_ascii_case(&name)) {
                        name = format!("{}{k}", names.years);
                        k += 1;
                    }
                    let ygroups = fields[i].index.iter().map(|&x| yof[x as usize]).collect();
                    fields.push(Field {
                        cache: CacheField { name, items: Vec::new(), fmt: None, group: Some(yg), database: false },
                        index: Vec::new(),
                        group: Some(ygroups),
                    });
                    expanded.insert(i, vec![years, i]);
                }
            }
            None => {}
        }
    }
    let expand = |list: &[String]| -> Vec<usize> {
        list.iter()
            .filter_map(|n| column_of(n))
            .flat_map(|i| expanded.get(&i).cloned().unwrap_or_else(|| vec![i]))
            .collect()
    };
    let rows_f = expand(&spec.rows);
    let cols_f = expand(&spec.cols);
    let value_col = column_of(&spec.value).ok_or("no value column")?;
    let n = rows_f.len();

    // The items of every field on an axis or with hidden values, and the records that stay
    let mut listed: Vec<usize> = rows_f.iter().chain(cols_f.iter()).copied().collect();
    for (name, hidden) in &spec.hide {
        if let Some(i) = column_of(name) {
            if !hidden.is_empty() && !listed.contains(&i) {
                listed.push(i);
            }
        }
    }
    let mut lists: HashMap<usize, FieldItems> = HashMap::new();
    for &f in &listed {
        let hidden: HashSet<&str> = spec
            .hide
            .iter()
            .filter(|(name, _)| column_of(name) == Some(f))
            .flat_map(|(_, v)| v.iter().map(String::as_str))
            .collect();
        // The items are listed in the order they are shown, as a program that reads the file
        // keeps that order
        let mut order = fields[f].shown_order();
        if spec.sort == "labels_z_2" && rows_f.contains(&f) {
            order.reverse();
        }
        let items = order
            .into_iter()
            .map(|i| (i, !hidden.is_empty() && fields[f].names_of(i, names, src.date1904).iter().any(|t| hidden.contains(t.as_str()))))
            .collect();
        lists.insert(f, FieldItems { field: f as u32, items });
    }
    // The position of each row in the order of each axis field
    let axis: Vec<usize> = rows_f.iter().chain(cols_f.iter()).copied().collect();
    let pos: Vec<Vec<u32>> = axis
        .iter()
        .map(|&f| {
            let list = &lists[&f];
            let mut at = vec![0u32; list.items.len()];
            for (p, (i, _)) in list.items.iter().enumerate() {
                at[*i as usize] = p as u32;
            }
            (0..count).map(|r| at[fields[f].item_of(r) as usize]).collect()
        })
        .collect();
    let mut kept: Vec<usize> = (0..count)
        .filter(|&r| axis.iter().enumerate().all(|(a, &f)| !lists[&f].items[pos[a][r] as usize].1))
        .collect();

    // The value of each row
    let column = &src.columns[value_col];
    let values: Vec<Option<f64>> = column.iter().map(number).collect();
    let filled: Vec<u32> = column.iter().map(|v| !matches!(v, CacheValue::Missing) as u32).collect();
    let row_keys: Vec<&[u32]> = pos[..n].iter().map(|v| v.as_slice()).collect();
    let col_keys: Vec<&[u32]> = pos[n..].iter().map(|v| v.as_slice()).collect();

    // The value filter keeps the items of the innermost row field whose value meets the condition
    if let Some((op, th)) = &spec.vfilter {
        let each = gather(&row_keys, &values, &filled, &kept)?;
        let t = Totals { agg, maps: HashMap::from([((n, false), each)]), errors: HashMap::new() };
        kept.retain(|&r| {
            let key: Vec<u32> = row_keys.iter().map(|k| k[r]).collect();
            matches!(t.value(n, false, &key), Some(Value::Number(v)) if compare(v, op, *th))
        });
        standard &= matches!(op.as_str(), ">" | ">=" | "<" | "<=" | "=");
    }

    let mut totals = Totals { agg, maps: HashMap::new(), errors: HashMap::new() };
    for l in 0..=n {
        for across in [false, true] {
            if across && cols_f.is_empty() {
                continue;
            }
            let mut keys: Vec<&[u32]> = row_keys[..l].to_vec();
            if across {
                keys.extend(&col_keys);
            }
            totals.maps.insert((l, across), gather(&keys, &values, &filled, &kept)?);
            let mut errors = HashMap::new();
            for &r in &kept {
                if let CacheValue::Error(e) = &column[r] {
                    errors.entry(keys.iter().map(|k| k[r]).collect::<Vec<u32>>()).or_insert_with(|| e.clone());
                }
            }
            totals.errors.insert((l, across), errors);
        }
    }

    // The order of the row items: by label, or by the value of each level
    let by_value = match spec.sort.as_str() {
        "largest_value_first" => Some(true),
        "smallest_value_first" => Some(false),
        _ => None,
    };
    let mut row_tuples: Vec<Vec<u32>> = totals.maps[&(n, false)].keys().cloned().collect();
    row_tuples.sort_by(|a, b| {
        for l in 0..n {
            if a[l] == b[l] {
                continue;
            }
            if let Some(largest) = by_value {
                let v = |k: &[u32]| match totals.value(l + 1, false, &k[..=l]) {
                    Some(Value::Number(v)) => v,
                    _ => f64::NEG_INFINITY,
                };
                let c = v(a).total_cmp(&v(b));
                if c != std::cmp::Ordering::Equal {
                    return if largest { c.reverse() } else { c };
                }
            }
            return a[l].cmp(&b[l]);
        }
        std::cmp::Ordering::Equal
    });
    let mut col_tuples: Vec<Vec<u32>> = Vec::new();
    if !cols_f.is_empty() {
        col_tuples = totals.maps[&(0, true)].keys().cloned().collect();
        col_tuples.sort();
    }

    // The lines of the data area
    let subtotals = spec.subtotals && n >= 2;
    let blanks = spec.blank_rows && n >= 2;
    let mut lines: Vec<Line> = Vec::new();
    let mut before: Option<Vec<u32>> = None;
    for (i, key) in row_tuples.iter().enumerate() {
        let same = before.as_ref().map(|b| (0..n - 1).take_while(|&l| b[l] == key[l]).count()).unwrap_or(0);
        lines.push(Line { kind: KIND_DATA, key: key.clone(), same });
        before = Some(key.clone());
        if row_tuples.get(i + 1).is_none_or(|next| next[0] != key[0]) {
            if subtotals {
                lines.push(Line { kind: KIND_SUB, key: vec![key[0]], same: 0 });
            }
            if blanks {
                lines.push(Line { kind: KIND_BLANK, key: vec![key[0]], same: 0 });
            }
        }
    }
    if spec.totals && !row_tuples.is_empty() {
        lines.push(Line { kind: KIND_TOTAL, key: Vec::new(), same: 0 });
    }

    // The columns of the data area: (positions of the column items, None for the grand total)
    let mut columns: Vec<Option<Vec<u32>>> = Vec::new();
    if cols_f.is_empty() {
        columns.push(None);
    } else {
        columns.extend(col_tuples.iter().cloned().map(Some));
        if spec.totals && !col_tuples.is_empty() {
            columns.push(None);
        }
    }

    // The values
    let raw = |line: &Line, col: &Option<Vec<u32>>| -> Option<Value> {
        let l = line.key.len();
        match col {
            Some(c) => {
                let mut key = line.key.clone();
                key.extend(c);
                totals.value(l, true, &key)
            }
            None => totals.value(l, false, &line.key),
        }
    };
    let grand = match totals.value(0, false, &[]) {
        Some(Value::Number(v)) => v,
        _ => 0.0,
    };
    let mut table: Vec<Vec<PCell>> = vec![vec![PCell::default(); columns.len()]; lines.len()];
    for (j, col) in columns.iter().enumerate() {
        // The running total and the difference go along the innermost row field
        let mut base: Option<Vec<u32>> = None;
        let mut acc = 0.0;
        let mut prev: Option<f64> = None;
        for (i, line) in lines.iter().enumerate() {
            if line.kind == KIND_BLANK {
                continue;
            }
            let v = raw(line, col);
            table[i][j] = match spec.show_as.as_str() {
                "total" => match v {
                    // A percentage counts an empty sum as nothing
                    Some(Value::Empty) if grand != 0.0 => PCell { value: Value::Number(0.0), fmt: Some(PERCENT.into()) },
                    Some(Value::Empty) => PCell::default(),
                    Some(Value::Number(v)) if grand != 0.0 => PCell { value: Value::Number(v / grand), fmt: Some(PERCENT.into()) },
                    Some(Value::Number(_)) => PCell { value: Value::Error("#DIV/0!".into()), fmt: None },
                    Some(e) => PCell { value: e, fmt: None },
                    None => PCell::default(),
                },
                "running_total" | "difference" if line.kind == KIND_DATA => {
                    let parent = line.key[..n - 1].to_vec();
                    if base.as_ref() != Some(&parent) {
                        base = Some(parent);
                        acc = 0.0;
                        prev = None;
                    }
                    // Records with blank values count as nothing
                    let now = match v {
                        Some(Value::Number(v)) => Some(v),
                        Some(Value::Empty) => Some(0.0),
                        _ => None,
                    };
                    let value = if spec.show_as == "running_total" {
                        acc += now.unwrap_or(0.0);
                        Value::Number(acc)
                    } else {
                        let d = match (now, prev) {
                            (Some(v), Some(p)) => Value::Number(v - p),
                            _ => Value::Empty,
                        };
                        prev = now;
                        d
                    };
                    PCell { value, fmt: None }
                }
                "running_total" | "difference" => PCell::default(),
                _ => PCell { value: v.unwrap_or_default(), fmt: None },
            };
        }
    }

    // The cells
    let caption = if spec.caption.is_empty() {
        format!("{} / {}", if spec.agg_label.is_empty() { &spec.agg } else { &spec.agg_label }, spec.value)
    } else {
        spec.caption.clone()
    };
    let m = cols_f.len();
    let width = if m == 0 { n + 1 } else { (n + columns.len()).max(n + m) };
    let item = |f: usize, p: u32| -> PCell { fields[f].label(lists[&f].items[p as usize].0, names) };
    let mut cells: Vec<Vec<PCell>> = Vec::new();
    let mut kinds: Vec<char> = Vec::new();
    let mut head = vec![PCell::default(); width];
    for (l, &f) in rows_f.iter().enumerate() {
        head[l] = PCell::text(fields[f].cache.name.clone());
    }
    if m == 0 {
        head[n] = PCell::text(caption.clone());
        cells.push(head);
        kinds.push(KIND_HEAD);
    } else {
        let mut top = vec![PCell::default(); width];
        top[0] = PCell::text(caption.clone());
        for (l, &f) in cols_f.iter().enumerate() {
            top[n + l] = PCell::text(fields[f].cache.name.clone());
        }
        cells.push(top);
        kinds.push(KIND_LABEL);
        for l in 0..m {
            let mut row = if l + 1 == m { head.clone() } else { vec![PCell::default(); width] };
            let mut prev: Option<&Vec<u32>> = None;
            for (j, col) in columns.iter().enumerate() {
                match col {
                    Some(key) => {
                        if prev.is_none_or(|p| p[..=l] != key[..=l]) {
                            row[n + j] = item(cols_f[l], key[l]);
                        }
                        prev = Some(key);
                    }
                    None if l == 0 => row[n + j] = PCell::text(spec.grand_label.clone()),
                    None => {}
                }
            }
            cells.push(row);
            kinds.push(KIND_HEAD);
        }
    }
    let header_lines = cells.len() as u32;
    for (i, line) in lines.iter().enumerate() {
        let mut row = vec![PCell::default(); width];
        match line.kind {
            KIND_DATA => {
                for l in 0..n {
                    if l >= line.same || !spec.compact {
                        row[l] = item(rows_f[l], line.key[l]);
                    }
                }
            }
            KIND_SUB => {
                let label = item(rows_f[0], line.key[0]).show(src.date1904);
                row[0] = PCell::text(spec.subtotal_label.replace("{}", &label));
            }
            KIND_TOTAL => row[0] = PCell::text(spec.grand_label.clone()),
            _ => {}
        }
        for (j, c) in table[i].iter().enumerate() {
            row[n + j] = c.clone();
        }
        cells.push(row);
        kinds.push(line.kind);
    }

    let snap = standard.then(|| {
        // `rowItems` and `colItems` (18.10.1.84, 18.10.1.15)
        let mut row_items = Vec::new();
        for line in &lines {
            row_items.push(match line.kind {
                KIND_DATA => LayoutItem { t: 'd', r: line.same as u32, x: line.key[line.same..].to_vec() },
                KIND_SUB => LayoutItem { t: 's', r: 0, x: vec![line.key[0]] },
                KIND_BLANK => LayoutItem { t: 'b', r: 0, x: vec![line.key[0]] },
                _ => LayoutItem { t: 'g', r: 0, x: vec![0] },
            });
        }
        let mut col_items = Vec::new();
        let mut prev: Option<&Vec<u32>> = None;
        for col in &columns {
            col_items.push(match col {
                Some(key) => {
                    let same = prev.map(|p| (0..m - 1).take_while(|&l| p[l] == key[l]).count()).unwrap_or(0);
                    prev = Some(key);
                    LayoutItem { t: 'd', r: same as u32, x: key[same..].to_vec() }
                }
                None if m == 0 => LayoutItem { t: 'd', r: 0, x: Vec::new() },
                None => LayoutItem { t: 'g', r: 0, x: vec![0] },
            });
        }
        let database = fields.iter().filter(|f| f.cache.database).count();
        Snapshot {
            records: (0..count).map(|r| fields[..database].iter().map(|f| f.index[r]).collect()).collect(),
            rows: rows_f.iter().map(|&f| f as u32).collect(),
            cols: cols_f.iter().map(|&f| f as u32).collect(),
            value: value_col as u32,
            caption: caption.clone(),
            grand_label: spec.grand_label.clone(),
            items: {
                let mut v: Vec<FieldItems> = lists.values().cloned().collect();
                v.sort_by_key(|l| l.field);
                v
            },
            row_items,
            col_items,
            first_data_row: if m == 0 { 1 } else { header_lines },
            first_data_col: n as u32,
            date1904: src.date1904,
            settings: Default::default(),
            fields: fields.iter().map(|f| f.cache.clone()).collect(),
        }
    });
    // Without data there is nothing for a pivot table of a file to show
    let snap = snap.filter(|_| !row_tuples.is_empty());
    Ok(Built { cells, kinds, snap })
}

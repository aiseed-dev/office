//! What a pivot table holds besides its settings ([`crate::PivotDef`]): the snapshot of the
//! source data and of the layout that was placed in the cells (ECMA-376 Part 1, 18.10), and the
//! parts of the file it was read from.

use std::sync::Arc;

use crate::Pos;

/// One value of the pivot cache (the elements `m`, `n`, `b`, `e`, `s` and `d` of 18.10.1)
#[derive(Debug, Clone, PartialEq)]
pub enum CacheValue {
    /// `m`: no value
    Missing,
    Number(f64),
    Bool(bool),
    Error(String),
    Text(String),
    /// `d`: a serial date-time of the workbook (the number the cell holds)
    Date(f64),
}

impl CacheValue {
    /// The same value as the cell holds it (the form that the filter settings name)
    pub fn value(&self) -> crate::Value {
        match self {
            CacheValue::Missing => crate::Value::Empty,
            CacheValue::Number(n) | CacheValue::Date(n) => crate::Value::Number(*n),
            CacheValue::Bool(b) => crate::Value::Bool(*b),
            CacheValue::Error(e) => crate::Value::Error(e.clone()),
            CacheValue::Text(s) => crate::Value::Text(s.clone()),
        }
    }
}

/// The order of the items of a field: numbers and dates, texts (without regard to case, kana in
/// dictionary order), FALSE and TRUE, errors, the blank last
pub fn order(a: &CacheValue, b: &CacheValue) -> std::cmp::Ordering {
    use CacheValue as V;
    fn class(v: &CacheValue) -> u8 {
        match v {
            V::Number(_) | V::Date(_) => 0,
            V::Text(_) => 1,
            V::Bool(_) => 2,
            V::Error(_) => 3,
            V::Missing => 4,
        }
    }
    match (a, b) {
        (V::Text(x), V::Text(y)) => {
            crate::kana_order::kana_key(x, true).cmp(&crate::kana_order::kana_key(y, true)).then_with(|| x.cmp(y))
        }
        (V::Bool(x), V::Bool(y)) => x.cmp(y),
        (V::Error(x), V::Error(y)) => x.cmp(y),
        (V::Number(x) | V::Date(x), V::Number(y) | V::Date(y)) => x.total_cmp(y),
        _ => class(a).cmp(&class(b)),
    }
}

/// Days from 1970-01-01 of a date (proleptic Gregorian)
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The day of the serial number 0, counted from 1970-01-01
fn epoch(date1904: bool) -> i64 {
    if date1904 {
        days_from_civil(1904, 1, 1)
    } else {
        days_from_civil(1899, 12, 30)
    }
}

pub fn serial_of(y: i64, m: u32, d: u32, date1904: bool) -> f64 {
    (days_from_civil(y, m, d) - epoch(date1904)) as f64
}

/// Year, month and day of a serial number
pub fn date_of(serial: f64, date1904: bool) -> (i64, u32, u32) {
    civil_from_days(serial.floor() as i64 + epoch(date1904))
}

/// The grouping of a cache field (`fieldGroup` 18.10.1.42 with `rangePr` 18.10.1.78)
#[derive(Debug, Clone, PartialEq)]
pub struct CacheGroup {
    /// `range`, `months`, `quarters` or `years` (`ST_GroupBy`)
    pub by: String,
    /// The index of the field whose values are grouped
    pub base: u32,
    /// The index of the field that groups this one further (the years of a month grouping)
    pub par: Option<u32>,
    /// `startNum` and `endNum`, or the serial numbers of `startDate` and `endDate`
    pub start: f64,
    pub end: f64,
    /// `groupInterval` of a numeric grouping
    pub interval: f64,
    /// `groupItems`: the labels, the first one for values before `start` and the last one for
    /// values after `end`
    pub items: Vec<String>,
}

/// One `cacheField` (18.10.1.3)
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CacheField {
    pub name: String,
    /// The distinct values of the column (`sharedItems` 18.10.1.90), in the order they come.
    /// Empty for a field that only groups another one
    pub items: Vec<CacheValue>,
    /// The number format of the column
    pub fmt: Option<String>,
    pub group: Option<CacheGroup>,
    /// False for a field that is not a column of the source (`databaseField`)
    pub database: bool,
}

/// A field as the pivot table arranges it (`pivotField` 18.10.1.69)
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FieldItems {
    /// The index of the cache field
    pub field: u32,
    /// The items in the order shown: (index into the items or the group items, hidden)
    pub items: Vec<(u32, bool)>,
}

/// One `i` of `rowItems` and `colItems` (18.10.1.44)
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutItem {
    /// `d` data, `s` subtotal (`default`), `b` blank line, `g` grand total
    pub t: char,
    /// How many leading members are those of the item before
    pub r: u32,
    /// The members, as positions in [`FieldItems::items`]
    pub x: Vec<u32>,
}

/// The snapshot of a pivot table as it was placed in the cells: the cache it was made from and
/// the layout
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub fields: Vec<CacheField>,
    /// One row per source row, one index into `items` per database field
    pub records: Vec<Vec<u32>>,
    /// The cache fields on the rows and columns, outermost first
    pub rows: Vec<u32>,
    pub cols: Vec<u32>,
    pub value: u32,
    /// The caption of the data field
    pub caption: String,
    /// The label of the grand total row and column
    pub grand_label: String,
    /// The items of every field that is on an axis or has hidden values
    pub items: Vec<FieldItems>,
    pub row_items: Vec<LayoutItem>,
    pub col_items: Vec<LayoutItem>,
    /// Rows and columns before the data (`location`)
    pub first_data_row: u32,
    pub first_data_col: u32,
    pub date1904: bool,
    /// The settings the cells were made from (a setting changed afterwards is not in the cells
    /// until the table is refreshed)
    pub settings: Box<crate::PivotDef>,
}

/// A pivot cache definition of a file, with its records
#[derive(Debug, Clone, PartialEq)]
pub struct CacheFile {
    /// The name of the part in the file that was read
    pub part: String,
    /// The text of the definition
    pub xml: String,
    /// The records part: name and bytes
    pub records: Option<(String, Vec<u8>)>,
    /// `cacheId` of `pivotCaches` in the workbook (18.10.1.67), by which slicers name the cache
    pub id: u32,
}

/// The parts of a pivot table that was read and has not been changed since: a save writes them
/// as they were, with the places brought up to date
#[derive(Debug, Clone, PartialEq)]
pub struct PivotFile {
    pub part: String,
    pub xml: String,
    pub cache: Arc<CacheFile>,
    /// The settings as they were read. A setting that differs makes the table be written anew
    pub read: Box<crate::PivotDef>,
}

/// A pivot table of a file that [`crate::PivotDef`] cannot express. It is carried as it is
/// (only its places follow the edits) and it is never refreshed
#[derive(Debug, Clone, PartialEq)]
pub struct CarriedPivot {
    pub part: String,
    pub xml: String,
    pub cache: Option<Arc<CacheFile>>,
    /// The sheet the table is on, and its `location`
    pub sheet: String,
    pub at: Option<(Pos, Pos)>,
    /// `worksheetSource` (18.10.1.98): the sheet and the range, or a name
    pub src_sheet: Option<String>,
    pub src: Option<(Pos, Pos)>,
}

/// The sheet and the range that a table or a defined name gives now, for the source of a pivot
/// table on the sheet `host` (`worksheetSource/@name`). A table gives its headings and data
pub fn named_range(book: &crate::Book, host: &str, name: &str) -> Option<(String, Pos, Pos)> {
    for s in &book.sheets {
        if let Some(t) = s.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name)) {
            let mut b = t.b;
            if t.totals && b.row > t.a.row {
                b.row -= 1;
            }
            return Some((s.name.clone(), t.a, b));
        }
    }
    // A name of the sheet goes before a name of the workbook. A name is kept with the sheet it
    // refers to
    let named = |scoped: bool| {
        book.sheets.iter().find_map(|s| {
            let n = s.names.iter().find(|n| n.name.eq_ignore_ascii_case(name) && n.scoped == scoped && (!scoped || s.name == host))?;
            let cells = n.range.trim_start_matches('=').replace('$', "");
            let cells = cells.rsplit('!').next()?.to_string();
            let (a, b) = cells.split_once(':').unwrap_or((&cells, &cells));
            Some((s.name.clone(), Pos::parse(a)?, Pos::parse(b)?))
        })
    };
    named(true).or_else(|| named(false))
}

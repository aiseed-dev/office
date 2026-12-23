//! Pivot tables as the parts of SpreadsheetML (ECMA-376 Part 1, 18.10): the table
//! (`pivotTableDefinition` 18.10.1.73), its cache (`pivotCacheDefinition` 18.10.1.67) and the
//! records of the cache (`pivotCacheRecords` 18.10.1.68).
//!
//! A table that this program made or refreshed is written from the snapshot of what is in its
//! cells ([`book::pivot::Snapshot`]). A table that was read and not changed is written with the
//! parts it was read from, with `location/@ref` and `worksheetSource` brought up to date. A
//! table of a file that [`book::PivotDef`] cannot express is carried in the same way and is never
//! made again.

use std::collections::HashSet;
use std::io::{Read, Seek};
use std::sync::Arc;

use book::pivot::{CacheFile, CacheGroup, CacheValue, CarriedPivot, LayoutItem, PivotFile, Snapshot};
use book::{Book, PivotDef, Pos};
use quick_xml::events::Event;
use quick_xml::Reader;

use super::write::esc;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RNS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
/// The x14 extension of `pivotField` (`fillDownLabels`, "repeat all item labels")
const EXT_X14_FIELD: &str = "{2946ED86-A175-432a-8AC1-64E0C546D7DE}";
/// Our own extension of `pivotTableDefinition`: what the standard cannot say
const EXT_OURS: &str = "{8B2E8A5C-5C1E-4E37-9B0B-2C7C0A1D6F41}";
const OURS: &str = "https://github.com/aiseed-dev/officework/pivot";
const CT_TABLE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml";
const CT_CACHE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml";
const CT_RECORDS: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml";

/// `baseItem` of "the previous item" (18.10.1.22 `dataField`)
const PREVIOUS: u32 = 1_048_828;

const BUILT_IN_STYLES: [(&str, &str); 4] = [
    ("", "PivotStyleMedium2"),
    ("orange", "PivotStyleMedium3"),
    ("grey", "PivotStyleMedium4"),
    ("green", "PivotStyleMedium7"),
];

fn a_range(a: Pos, b: Pos) -> String {
    if a == b {
        a.a1()
    } else {
        format!("{}:{}", a.a1(), b.a1())
    }
}

fn parse_range(s: &str) -> Option<(Pos, Pos)> {
    let s = s.replace('$', "");
    let (a, b) = s.split_once(':').unwrap_or((&s, &s));
    Some((Pos::parse(a)?, Pos::parse(b)?))
}

// ---------------------------------------------------------------------------------------------
// Writing

/// `d` of a serial date-time (`xsd:dateTime`)
fn date_text(serial: f64, date1904: bool) -> String {
    let mut secs = (serial.rem_euclid(1.0) * 86_400.0).round() as u32;
    let mut day = serial.floor();
    if secs >= 86_400 {
        secs = 0;
        day += 1.0;
    }
    let (y, m, d) = book::pivot::date_of(day, date1904);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

fn value_xml(v: &CacheValue, date1904: bool) -> String {
    match v {
        CacheValue::Missing => "<m/>".into(),
        CacheValue::Number(n) => format!("<n v=\"{n}\"/>"),
        CacheValue::Bool(b) => format!("<b v=\"{}\"/>", *b as u8),
        CacheValue::Error(e) => format!("<e v=\"{}\"/>", esc(super::write::excel_error(e))),
        CacheValue::Text(s) => format!("<s v=\"{}\"/>", super::write::esc_xstring(s)),
        CacheValue::Date(n) => format!("<d v=\"{}\"/>", date_text(*n, date1904)),
    }
}

/// Whether the items of a database field are listed in `sharedItems` (the records then name
/// them by index): a field that the table arranges, that is grouped, or that has other than
/// numbers and dates
fn listed(snap: &Snapshot, i: usize) -> bool {
    let f = &snap.fields[i];
    f.group.is_some()
        || snap.items.iter().any(|l| l.field as usize == i)
        || f.items.iter().any(|v| !matches!(v, CacheValue::Number(_) | CacheValue::Date(_) | CacheValue::Missing))
}

/// `sharedItems` (18.10.1.90) with what it says of the values
fn shared_items(items: &[CacheValue], list: bool, date1904: bool) -> String {
    let has = |f: fn(&CacheValue) -> bool| items.iter().any(f);
    let text = has(|v| matches!(v, CacheValue::Text(_) | CacheValue::Bool(_) | CacheValue::Error(_)));
    let blank = has(|v| matches!(v, CacheValue::Missing));
    let number = has(|v| matches!(v, CacheValue::Number(_)));
    let date = has(|v| matches!(v, CacheValue::Date(_)));
    let mut a = String::new();
    if !text && !blank {
        a.push_str(" containsSemiMixedTypes=\"0\"");
    }
    if date && !text && !blank && !number {
        a.push_str(" containsNonDate=\"0\"");
    }
    if date {
        a.push_str(" containsDate=\"1\"");
    }
    if !text {
        a.push_str(" containsString=\"0\"");
    }
    if blank {
        a.push_str(" containsBlank=\"1\"");
    }
    if (text as u8 + number as u8 + date as u8) > 1 {
        a.push_str(" containsMixedTypes=\"1\"");
    }
    if number {
        a.push_str(" containsNumber=\"1\"");
        let nums: Vec<f64> = items.iter().filter_map(|v| if let CacheValue::Number(n) = v { Some(*n) } else { None }).collect();
        if nums.iter().all(|n| n.fract() == 0.0) {
            a.push_str(" containsInteger=\"1\"");
        }
        if !date {
            let min = nums.iter().copied().fold(f64::INFINITY, f64::min);
            let max = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            a.push_str(&format!(" minValue=\"{min}\" maxValue=\"{max}\""));
        }
    }
    if date {
        let all: Vec<f64> = items.iter().filter_map(|v| if let CacheValue::Date(n) = v { Some(*n) } else { None }).collect();
        let min = all.iter().copied().fold(f64::INFINITY, f64::min);
        let max = all.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        a.push_str(&format!(" minDate=\"{}\" maxDate=\"{}\"", date_text(min, date1904), date_text(max, date1904)));
    }
    if items.iter().any(|v| matches!(v, CacheValue::Text(s) if s.chars().count() > 255)) {
        a.push_str(" longText=\"1\"");
    }
    if list {
        let inner: String = items.iter().map(|v| value_xml(v, date1904)).collect();
        format!("<sharedItems{a} count=\"{}\">{inner}</sharedItems>", items.len())
    } else {
        format!("<sharedItems{a}/>")
    }
}

/// The number format id written for a field: the built-in id of a date (14) or of the general
/// format
fn field_fmt_id(items: &[CacheValue]) -> u32 {
    if items.iter().any(|v| matches!(v, CacheValue::Date(_))) {
        14
    } else {
        0
    }
}

fn group_xml(g: &CacheGroup, date1904: bool) -> String {
    let par = g.par.map(|p| format!(" par=\"{p}\"")).unwrap_or_default();
    let range = if g.by == "range" {
        format!("<rangePr autoStart=\"0\" startNum=\"{}\" endNum=\"{}\" groupInterval=\"{}\"/>", g.start, g.end, g.interval)
    } else {
        format!(
            "<rangePr groupBy=\"{}\" startDate=\"{}\" endDate=\"{}\"/>",
            g.by,
            date_text(g.start, date1904),
            date_text(g.end, date1904)
        )
    };
    let items: String = g.items.iter().map(|s| format!("<s v=\"{}\"/>", super::write::esc_xstring(s))).collect();
    format!("<fieldGroup{par} base=\"{}\">{range}<groupItems count=\"{}\">{items}</groupItems></fieldGroup>", g.base, g.items.len())
}

fn worksheet_source(d: &PivotDef) -> String {
    if d.source_name.is_empty() {
        format!("<worksheetSource ref=\"{}\" sheet=\"{}\"/>", a_range(d.src.0, d.src.1), esc(d.source_sheet()))
    } else {
        format!("<worksheetSource name=\"{}\"/>", esc(&d.source_name))
    }
}

fn cache_xml(d: &PivotDef, snap: &Snapshot) -> String {
    let fields: String = snap
        .fields
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let name = super::write::esc_xstring(&f.name);
            let database = if f.database { "" } else { " databaseField=\"0\"" };
            let items = if f.database { shared_items(&f.items, listed(snap, i), snap.date1904) } else { String::new() };
            let group = f.group.as_ref().map(|g| group_xml(g, snap.date1904)).unwrap_or_default();
            format!(
                "<cacheField name=\"{name}\" numFmtId=\"{}\"{database}>{items}{group}</cacheField>",
                field_fmt_id(&f.items)
            )
        })
        .collect();
    // A median cannot be said by the standard: a refresh elsewhere would replace the values
    // by sums, so it is not offered
    let refresh = if snap.settings.agg == "median" { " enableRefresh=\"0\"" } else { "" };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <pivotCacheDefinition xmlns=\"{NS}\" xmlns:r=\"{RNS}\" r:id=\"rId1\"{refresh} refreshedBy=\"officework\" \
         createdVersion=\"6\" refreshedVersion=\"6\" minRefreshableVersion=\"3\" recordCount=\"{}\">\
         <cacheSource type=\"worksheet\">{}</cacheSource><cacheFields count=\"{}\">{fields}</cacheFields></pivotCacheDefinition>",
        snap.records.len(),
        worksheet_source(d),
        snap.fields.len()
    )
}

fn records_xml(snap: &Snapshot) -> String {
    let inline: Vec<bool> = (0..snap.records.first().map_or(0, |r| r.len())).map(|i| !listed(snap, i)).collect();
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<pivotCacheRecords xmlns=\"{NS}\" xmlns:r=\"{RNS}\" count=\"{}\">",
        snap.records.len()
    );
    for r in &snap.records {
        out.push_str("<r>");
        for (i, &x) in r.iter().enumerate() {
            if inline[i] {
                out.push_str(&value_xml(&snap.fields[i].items[x as usize], snap.date1904));
            } else {
                out.push_str(&format!("<x v=\"{x}\"/>"));
            }
        }
        out.push_str("</r>");
    }
    out.push_str("</pivotCacheRecords>");
    out
}

fn layout_item(i: &LayoutItem) -> String {
    let t = match i.t {
        's' => " t=\"default\"",
        'b' => " t=\"blank\"",
        'g' => " t=\"grand\"",
        _ => "",
    };
    let r = if i.r > 0 { format!(" r=\"{}\"", i.r) } else { String::new() };
    let x: String = i
        .x
        .iter()
        .map(|&v| if v == 0 { "<x/>".to_string() } else { format!("<x v=\"{v}\"/>") })
        .collect();
    if x.is_empty() {
        format!("<i{t}{r}/>")
    } else {
        format!("<i{t}{r}>{x}</i>")
    }
}

fn ours_ext(chart_at: Option<Pos>, settings: &PivotDef) -> String {
    let mut a = String::new();
    if settings.agg == "median" {
        a.push_str(" agg=\"median\"");
    }
    if let Some(p) = chart_at {
        a.push_str(&format!(" chartAt=\"{}\"", p.a1()));
    }
    if !settings.subtotal_caption.is_empty() {
        a.push_str(&format!(" subtotalLabel=\"{}\"", esc(&settings.subtotal_caption)));
    }
    if a.is_empty() {
        return String::new();
    }
    format!("<ext uri=\"{EXT_OURS}\" xmlns:ow=\"{OURS}\"><ow:pivot{a}/></ext>")
}

/// The subtotal function of `dataField` (18.18.17 `ST_DataConsolidateFunction`)
fn subtotal_of(agg: &str) -> Option<&'static str> {
    match agg {
        "count" => Some("count"),
        "mean" | "avg" | "average" => Some("average"),
        "min" | "minimum" => Some("min"),
        "max" | "maximum" => Some("max"),
        _ => None,
    }
}

fn filter_type(op: &str) -> Option<(&'static str, &'static str)> {
    Some(match op {
        ">" => ("valueGreaterThan", "greaterThan"),
        ">=" => ("valueGreaterThanOrEqual", "greaterThanOrEqual"),
        "<" => ("valueLessThan", "lessThan"),
        "<=" => ("valueLessThanOrEqual", "lessThanOrEqual"),
        "=" => ("valueEqual", "equal"),
        _ => return None,
    })
}

fn table_xml(d: &PivotDef, snap: &Snapshot, cache_id: u32) -> String {
    let s = &*snap.settings;
    let (a, b) = (d.dest, Pos::new(d.dest.row + d.size.0 - 1, d.dest.col + d.size.1 - 1));
    let innermost = snap.rows.last().copied().unwrap_or(0);
    let list_of = |f: u32| snap.items.iter().find(|l| l.field == f);
    let mut fields = String::new();
    for (i, cf) in snap.fields.iter().enumerate() {
        let f = i as u32;
        let on_row = snap.rows.contains(&f);
        let on_col = snap.cols.contains(&f);
        let mut attrs = String::new();
        if on_row {
            attrs.push_str(" axis=\"axisRow\"");
        } else if on_col {
            attrs.push_str(" axis=\"axisCol\"");
        }
        if f == snap.value {
            attrs.push_str(" dataField=\"1\"");
        }
        if (on_row || on_col) && cf.group.is_none() && field_fmt_id(&cf.items) != 0 {
            attrs.push_str(&format!(" numFmtId=\"{}\"", field_fmt_id(&cf.items)));
        }
        attrs.push_str(" compact=\"0\" outline=\"0\" showAll=\"0\"");
        // Subtotals only after the items of the first row field, and blank lines there too
        let first = snap.rows.first() == Some(&f);
        let subtotal = first && s.subtotals;
        if !subtotal {
            attrs.push_str(" defaultSubtotal=\"0\"");
        }
        if first && s.blank_rows && snap.rows.len() >= 2 {
            attrs.push_str(" insertBlankRow=\"1\"");
        }
        let mut sort_scope = String::new();
        if on_row {
            match s.sort.as_str() {
                "labels_z" => attrs.push_str(" sortType=\"ascending\""),
                "labels_z_2" => attrs.push_str(" sortType=\"descending\""),
                "largest_value_first" | "smallest_value_first" => {
                    attrs.push_str(if s.sort == "largest_value_first" { " sortType=\"descending\"" } else { " sortType=\"ascending\"" });
                    sort_scope = "<autoSortScope><pivotArea dataOnly=\"0\" outline=\"0\" fieldPosition=\"0\"><references count=\"1\">\
                                  <reference field=\"4294967294\" count=\"1\" selected=\"0\"><x v=\"0\"/></reference>\
                                  </references></pivotArea></autoSortScope>"
                        .into();
                }
                _ => {}
            }
        }
        if s.vfilter.is_some() && f == innermost {
            attrs.push_str(" measureFilter=\"1\"");
        }
        let mut inner = String::new();
        if let Some(list) = list_of(f) {
            let mut items: String = list
                .items
                .iter()
                .map(|&(x, hidden)| format!("<item x=\"{x}\"{}/>", if hidden { " h=\"1\"" } else { "" }))
                .collect();
            let mut count = list.items.len();
            if subtotal {
                items.push_str("<item t=\"default\"/>");
                count += 1;
            }
            inner.push_str(&format!("<items count=\"{count}\">{items}</items>"));
        }
        inner.push_str(&sort_scope);
        // "Repeat all item labels"
        if on_row && !s.compact {
            inner.push_str(&format!(
                "<extLst><ext uri=\"{EXT_X14_FIELD}\" xmlns:x14=\"{X14}\"><x14:pivotField fillDownLabels=\"1\"/></ext></extLst>"
            ));
        }
        if inner.is_empty() {
            fields.push_str(&format!("<pivotField{attrs}/>"));
        } else {
            fields.push_str(&format!("<pivotField{attrs}>{inner}</pivotField>"));
        }
    }
    let axis = |tag: &str, list: &[u32]| {
        if list.is_empty() {
            return String::new();
        }
        let f: String = list.iter().map(|x| format!("<field x=\"{x}\"/>")).collect();
        format!("<{tag} count=\"{}\">{f}</{tag}>", list.len())
    };
    let items = |tag: &str, list: &[LayoutItem]| {
        let i: String = list.iter().map(layout_item).collect();
        format!("<{tag} count=\"{}\">{i}</{tag}>", list.len())
    };
    let mut data = format!("<dataField name=\"{}\" fld=\"{}\"", super::write::esc_xstring(&snap.caption), snap.value);
    if let Some(f) = subtotal_of(&s.agg) {
        data.push_str(&format!(" subtotal=\"{f}\""));
    }
    match s.show_as.as_str() {
        "total" => data.push_str(" showDataAs=\"percentOfTotal\" baseField=\"0\" baseItem=\"0\" numFmtId=\"10\""),
        "running_total" => data.push_str(&format!(" showDataAs=\"runTotal\" baseField=\"{innermost}\" baseItem=\"0\"")),
        "difference" => data.push_str(&format!(" showDataAs=\"difference\" baseField=\"{innermost}\" baseItem=\"{PREVIOUS}\"")),
        _ => data.push_str(" baseField=\"0\" baseItem=\"0\""),
    }
    data.push_str("/>");
    let style = BUILT_IN_STYLES.iter().find(|(k, _)| *k == d.style).map(|(_, v)| v.to_string()).unwrap_or_else(|| d.style.clone());
    let style = format!(
        "<pivotTableStyleInfo name=\"{}\" showRowHeaders=\"1\" showColHeaders=\"1\" showRowStripes=\"0\" showColStripes=\"0\" showLastColumn=\"1\"/>",
        esc(&style)
    );
    let filters = match s.vfilter.as_ref().and_then(|(op, th)| filter_type(op).map(|t| (t, th))) {
        Some(((kind, op), th)) => format!(
            "<filters count=\"1\"><filter fld=\"{innermost}\" type=\"{kind}\" evalOrder=\"-1\" id=\"1\" iMeasureFld=\"0\">\
             <autoFilter ref=\"A1\"><filterColumn colId=\"0\"><customFilters><customFilter operator=\"{op}\" val=\"{th}\"/>\
             </customFilters></filterColumn></autoFilter></filter></filters>"
        ),
        None => String::new(),
    };
    let ext = ours_ext(d.chart_at, s);
    let ext = if ext.is_empty() { ext } else { format!("<extLst>{ext}</extLst>") };
    let grand = if s.grand_caption.is_empty() {
        String::new()
    } else {
        format!(" grandTotalCaption=\"{}\"", super::write::esc_xstring(&s.grand_caption))
    };
    let totals = if s.totals { "" } else { " rowGrandTotals=\"0\" colGrandTotals=\"0\"" };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <pivotTableDefinition xmlns=\"{NS}\" name=\"{}\" cacheId=\"{cache_id}\" applyNumberFormats=\"0\" applyBorderFormats=\"0\" \
         applyFontFormats=\"0\" applyPatternFormats=\"0\" applyAlignmentFormats=\"0\" applyWidthHeightFormats=\"1\" \
         dataCaption=\"Values\"{grand} updatedVersion=\"6\" minRefreshableVersion=\"3\" useAutoFormatting=\"1\" \
         itemPrintTitles=\"1\" createdVersion=\"6\" indent=\"0\" compact=\"0\" compactData=\"0\" multipleFieldFilters=\"0\"{totals}>\
         <location ref=\"{}\" firstHeaderRow=\"1\" firstDataRow=\"{}\" firstDataCol=\"{}\"/>\
         <pivotFields count=\"{}\">{fields}</pivotFields>{}{}{}{}<dataFields count=\"1\">{data}</dataFields>{style}{filters}{ext}\
         </pivotTableDefinition>",
        super::write::esc_xstring(&d.name),
        a_range(a, b),
        snap.first_data_row,
        snap.first_data_col,
        snap.fields.len(),
        axis("rowFields", &snap.rows),
        items("rowItems", &snap.row_items),
        axis("colFields", &snap.cols),
        items("colItems", &snap.col_items),
    )
}

/// The attribute `name` of the first element `tag` of `xml` replaced by `value`, when the
/// element has the attribute
fn set_attr_of(xml: &str, tag: &str, name: &str, value: &str) -> String {
    let Some(start) = find_tag(xml, tag) else { return xml.to_string() };
    let Some(len) = xml[start..].find('>') else { return xml.to_string() };
    let el = &xml[start..start + len];
    for q in ['"', '\''] {
        let key = format!(" {name}={q}");
        if let Some(i) = el.find(&key) {
            let from = start + i + key.len();
            let Some(to) = xml[from..].find(q) else { break };
            return format!("{}{}{}", &xml[..from], value, &xml[from + to..]);
        }
    }
    xml.to_string()
}

/// The start of the element `tag` (with or without a prefix)
fn find_tag(xml: &str, tag: &str) -> Option<usize> {
    let mut at = 0;
    while let Some(i) = xml[at..].find('<').map(|k| at + k) {
        let rest = &xml[i + 1..];
        let end = rest.find([' ', '/', '>', '\n', '\r', '\t'])?;
        if rest[..end].rsplit(':').next() == Some(tag) && !rest.starts_with('/') {
            return Some(i);
        }
        at = i + 1;
    }
    None
}

/// `location/@ref` of a table part as it is now
fn placed(xml: &str, a: Pos, b: Pos) -> String {
    set_attr_of(xml, "location", "ref", &a_range(a, b))
}

/// `worksheetSource` of a cache part as it is now
fn sourced(xml: &str, sheet: &str, range: Option<(Pos, Pos)>) -> String {
    let mut out = set_attr_of(xml, "worksheetSource", "sheet", &esc(sheet));
    if let Some((a, b)) = range {
        out = set_attr_of(&out, "worksheetSource", "ref", &a_range(a, b));
    }
    out
}

/// The rows and columns of a range
fn extent(r: (Pos, Pos)) -> (u32, u32) {
    (r.1.row - r.0.row + 1, r.1.col - r.0.col + 1)
}

/// Whether the pivot table `d` can be written as parts of SpreadsheetML. One that cannot
/// (its cells are from an earlier version of this program, its source is gone, or rows were put
/// inside it) is kept in the part `xl/joPivot.xml` until it is refreshed
pub(super) fn has_parts(d: &PivotDef) -> bool {
    if d.size.0 == 0 || d.size.1 == 0 {
        return false;
    }
    if let Some(f) = &d.file {
        // Settings changed without a refresh are not in the cells; the parts of the file
        // still describe the cells
        return location_of(&f.xml).map(extent) == Some(d.size);
    }
    match &d.snap {
        Some(s) => d.size == (s.first_data_row + s.row_items.len() as u32, width_of(s)),
        None => false,
    }
}

fn width_of(s: &Snapshot) -> u32 {
    let data = s.first_data_col + s.col_items.len() as u32;
    data.max(s.first_data_col + s.cols.len() as u32)
}

fn location_of(xml: &str) -> Option<(Pos, Pos)> {
    let start = find_tag(xml, "location")?;
    let el = &xml[start..start + xml[start..].find('>')?];
    let at = el.find(" ref=\"")? + 6;
    parse_range(el[at..].split('"').next()?)
}

/// The pivot parts of a save
#[derive(Default)]
pub(super) struct Out {
    /// Parts to write
    pub parts: Vec<(String, Vec<u8>)>,
    /// `Override`s of `[Content_Types].xml`
    pub content_types: String,
    /// The relationships of the workbook for the caches
    pub book_rels: String,
    /// The `pivotCache` elements of the workbook
    pub caches: String,
    /// For each sheet, the relationships to its pivot tables
    pub sheet_rels: Vec<String>,
}

/// The cache of one table while the parts are collected
struct Cache {
    /// The part name of the original, for the caches of tables that were read
    origin: Option<String>,
    part: String,
    id: u32,
    rid: String,
}

/// Makes the parts of the pivot tables of `book`. `taken` are the names of the parts that are
/// carried, `ids` the cache ids of the caches that stay with them
pub(super) fn parts(book: &Book, taken: &HashSet<String>, ids: &HashSet<u32>) -> Out {
    let mut out = Out { sheet_rels: vec![String::new(); book.sheets.len()], ..Default::default() };
    let mut used: HashSet<String> = taken.clone();
    let mut used_ids: HashSet<u32> = ids.clone();
    let held_ids = book
        .pivots
        .iter()
        .filter_map(|d| d.file.as_ref().map(|f| f.cache.id))
        .chain(book.carried_pivots.iter().filter_map(|c| c.cache.as_ref().map(|c| c.id)))
        .collect::<HashSet<u32>>();
    let mut caches: Vec<Cache> = Vec::new();
    let free = |used: &mut HashSet<String>, want: Option<&str>, dir: &str, stem: &str| -> String {
        if let Some(w) = want {
            if used.insert(w.to_string()) {
                return w.to_string();
            }
        }
        let mut n = 1;
        loop {
            let name = format!("{dir}/{stem}{n}.xml");
            if used.insert(name.clone()) {
                return name;
            }
            n += 1;
        }
    };
    let mut table_rid = 0;

    // Adds a table and, the first time its cache is seen, the cache
    let mut add = |out: &mut Out, si: usize, origin_table: Option<&str>, origin_cache: Option<&Arc<CacheFile>>, new_cache: Option<(String, String)>, table: Box<dyn FnOnce(u32) -> String + '_>, source: Option<(&str, Option<(Pos, Pos)>)>| {
        let part = free(&mut used, origin_table, "xl/pivotTables", "pivotTable");
        let origin = origin_cache.map(|c| c.part.clone());
        let found = caches.iter().position(|c| origin.is_some() && c.origin == origin);
        let k = match found {
            Some(k) => k,
            None => {
                let part = free(&mut used, origin.as_deref(), "xl/pivotCache", "pivotCacheDefinition");
                let mut id = origin_cache.map(|c| c.id).unwrap_or(0);
                if id == 0 || used_ids.contains(&id) {
                    id = 1;
                    while used_ids.contains(&id) || (origin_cache.is_none() && held_ids.contains(&id)) {
                        id += 1;
                    }
                }
                used_ids.insert(id);
                let rid = format!("rIdPC{}", caches.len() + 1);
                let file = part.rsplit('/').next().unwrap_or("").to_string();
                let (definition, records) = match (origin_cache, new_cache) {
                    (Some(c), _) => {
                        let xml = match source {
                            Some((sheet, range)) => sourced(&c.xml, sheet, range),
                            None => c.xml.clone(),
                        };
                        (xml, c.records.clone())
                    }
                    (None, Some((definition, records))) => {
                        let name = free(&mut used, None, "xl/pivotCache", "pivotCacheRecords");
                        (definition, Some((name, records.into_bytes())))
                    }
                    _ => unreachable!("a cache comes from a file or from a snapshot"),
                };
                if let Some((name, bytes)) = records {
                    // The name the definition's relationship gives the records
                    used.insert(name.clone());
                    let target = name.rsplit('/').next().unwrap_or("").to_string();
                    let id = records_rid(&definition).unwrap_or_else(|| "rId1".into());
                    out.parts.push((
                        format!("xl/pivotCache/_rels/{file}.rels"),
                        rels(&[(&id, "pivotCacheRecords", &target)]).into_bytes(),
                    ));
                    out.content_types.push_str(&format!("<Override PartName=\"/{name}\" ContentType=\"{CT_RECORDS}\"/>"));
                    out.parts.push((name, bytes));
                }
                out.content_types.push_str(&format!("<Override PartName=\"/{part}\" ContentType=\"{CT_CACHE}\"/>"));
                out.parts.push((part.clone(), definition.into_bytes()));
                out.book_rels.push_str(&format!(
                    "<Relationship Id=\"{rid}\" Type=\"{RNS}/pivotCacheDefinition\" Target=\"pivotCache/{file}\"/>"
                ));
                out.caches.push_str(&format!("<pivotCache cacheId=\"{id}\" r:id=\"{rid}\"/>"));
                caches.push(Cache { origin, part, id, rid });
                caches.len() - 1
            }
        };
        let cache = &caches[k];
        let _ = &cache.rid;
        let file = part.rsplit('/').next().unwrap_or("").to_string();
        let target = format!("../pivotCache/{}", cache.part.rsplit('/').next().unwrap_or(""));
        out.parts.push((
            format!("xl/pivotTables/_rels/{file}.rels"),
            rels(&[("rId1", "pivotCacheDefinition", &target)]).into_bytes(),
        ));
        out.content_types.push_str(&format!("<Override PartName=\"/{part}\" ContentType=\"{CT_TABLE}\"/>"));
        out.parts.push((part, table(cache.id).into_bytes()));
        table_rid += 1;
        out.sheet_rels[si].push_str(&format!(
            "<Relationship Id=\"rIdPT{table_rid}\" Type=\"{RNS}/pivotTable\" Target=\"../pivotTables/{file}\"/>"
        ));
    };

    let sheet_at = |name: &str| book.sheets.iter().position(|s| s.name == name);
    // Tables with parts of a file go first, so that they keep their names and cache ids
    let mut order: Vec<&PivotDef> = book.pivots.iter().filter(|d| has_parts(d)).collect();
    order.sort_by_key(|d| d.file.is_none());
    for d in order {
        let Some(si) = sheet_at(&d.sheet) else { continue };
        let end = Pos::new(d.dest.row + d.size.0 - 1, d.dest.col + d.size.1 - 1);
        if let Some(f) = &d.file {
            let xml = placed(&f.xml, d.dest, end);
            let xml = if d.chart_at == f.read.chart_at { xml } else { with_ours(&xml, d.chart_at, &f.read) };
            add(
                &mut out,
                si,
                Some(&f.part),
                Some(&f.cache),
                None,
                Box::new(move |id| set_attr_of(&xml, "pivotTableDefinition", "cacheId", &id.to_string())),
                Some((d.source_sheet(), Some(d.src))),
            );
        } else if let Some(snap) = &d.snap {
            add(
                &mut out,
                si,
                None,
                None,
                Some((cache_xml(d, snap), records_xml(snap))),
                Box::new(move |id| table_xml(d, snap, id)),
                None,
            );
        }
    }
    for c in &book.carried_pivots {
        let Some(si) = sheet_at(&c.sheet) else { continue };
        let Some(cache) = &c.cache else { continue };
        let xml = match c.at {
            Some((a, b)) => placed(&c.xml, a, b),
            None => c.xml.clone(),
        };
        add(
            &mut out,
            si,
            Some(&c.part),
            Some(cache),
            None,
            Box::new(move |id| set_attr_of(&xml, "pivotTableDefinition", "cacheId", &id.to_string())),
            c.src_sheet.as_deref().map(|s| (s, c.src)),
        );
    }
    out
}

/// The table part with our extension made again (the chart of the table was put on or taken off)
fn with_ours(xml: &str, chart_at: Option<Pos>, read: &PivotDef) -> String {
    let mut out = xml.to_string();
    if let Some(a) = out.find(&format!("<ext uri=\"{EXT_OURS}\"")) {
        if let Some(b) = out[a..].find("</ext>") {
            out.replace_range(a..a + b + 6, "");
        }
    }
    out = out.replace("<extLst></extLst>", "");
    let ext = ours_ext(chart_at, read);
    if ext.is_empty() {
        return out;
    }
    // The extension list of the definition is the last element of it
    if let Some(end) = out.rfind("</pivotTableDefinition>") {
        let head = out[..end].trim_end();
        if head.ends_with("</extLst>") {
            let at = head.len() - "</extLst>".len();
            out.insert_str(at, &ext);
        } else {
            out.insert_str(end, &format!("<extLst>{ext}</extLst>"));
        }
    }
    out
}

/// The `r:id` by which a cache definition names its records
fn records_rid(xml: &str) -> Option<String> {
    let tree = parse(xml)?;
    tree.attrs.iter().find(|(k, _)| k == "r:id" || k.ends_with(":id")).map(|(_, v)| v.clone())
}

fn rels(list: &[(&str, &str, &str)]) -> String {
    let inner: String = list
        .iter()
        .map(|(id, kind, target)| format!("<Relationship Id=\"{id}\" Type=\"{RNS}/{kind}\" Target=\"{target}\"/>"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{inner}</Relationships>"
    )
}

/// The workbook with `pivotCache` elements `caches` in `pivotCaches` (18.2.27
/// `workbook`: after `calcPr`, `oleSize` and `customWorkbookViews`), and without those of the
/// relationships `gone`
pub(super) fn patch_workbook(workbook: &str, caches: &str, gone: &HashSet<String>) -> String {
    let mut inner = String::new();
    let mut out = workbook.to_string();
    if let Some(a) = find_tag(&out, "pivotCaches") {
        let head = out[a..].find('>').map(|k| a + k + 1).unwrap_or(a);
        let (body_end, end) = if out[..head].ends_with("/>") {
            (head, head)
        } else {
            let close = out[a..].find("pivotCaches>").and_then(|_| out[head..].find("pivotCaches>")).map(|k| head + k + "pivotCaches>".len());
            let Some(end) = close else { return out };
            (out[..end].rfind("</").unwrap_or(head), end)
        };
        // Those that stay: caches that no pivot table of a sheet named
        let body = &out[head..body_end.max(head)];
        let mut at = 0;
        while let Some(i) = find_tag(&body[at..], "pivotCache").map(|k| at + k) {
            let Some(len) = body[i..].find("/>") else { break };
            let el = &body[i..i + len + 2];
            if !gone.iter().any(|id| el.contains(&format!("\"{id}\""))) {
                inner.push_str(el);
            }
            at = i + len + 2;
        }
        out.replace_range(a..end, "");
    }
    inner.push_str(caches);
    if inner.is_empty() {
        return out;
    }
    let block = format!("<pivotCaches>{inner}</pivotCaches>");
    let at = ["smartTagPr", "smartTagTypes", "webPublishing", "fileRecoveryPr", "webPublishObjects", "extLst"]
        .iter()
        .filter_map(|t| find_tag(&out, t).filter(|&i| !inside_alternate(&out, i)))
        .min()
        .or_else(|| out.rfind("</workbook>").or_else(|| out.rfind("</x:workbook>")));
    if let Some(at) = at {
        out.insert_str(at, &block);
    }
    out
}

/// Whether the position is inside an `mc:AlternateContent`
fn inside_alternate(xml: &str, at: usize) -> bool {
    xml[..at].matches("<mc:AlternateContent").count() > xml[..at].matches("</mc:AlternateContent>").count()
}

// ---------------------------------------------------------------------------------------------
// Reading

/// An element with its attributes (names as written) and children
#[derive(Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    fn flag(&self, name: &str, default: bool) -> bool {
        self.attr(name).map(|v| v == "1" || v == "true").unwrap_or(default)
    }
    fn num(&self, name: &str) -> Option<f64> {
        self.attr(name)?.parse().ok()
    }
    fn index(&self, name: &str, default: u32) -> u32 {
        self.attr(name).and_then(|v| v.parse().ok()).unwrap_or(default)
    }
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
    /// Whether every attribute is one of `allowed` (namespace declarations and revision ids
    /// say nothing of the table)
    fn only(&self, allowed: &[&str]) -> bool {
        self.attrs.iter().all(|(k, _)| {
            allowed.contains(&k.as_str()) || k == "xmlns" || k.starts_with("xmlns:") || k.starts_with("xr") || k == "mc:Ignorable"
        })
    }
    /// Whether every child is one of `allowed`
    fn holds(&self, allowed: &[&str]) -> bool {
        self.children.iter().all(|c| allowed.contains(&c.name.as_str()))
    }
}

/// The tree of an XML text, with local element names
fn parse(xml: &str) -> Option<Node> {
    let mut r = Reader::from_str(xml.trim_start_matches('\u{feff}'));
    let mut stack = vec![Node::default()];
    loop {
        let open = |e: &quick_xml::events::BytesStart| {
            let local = String::from_utf8_lossy(e.local_name().as_ref()).to_string();
            let attrs = e
                .attributes()
                .flatten()
                .map(|a| {
                    let key = String::from_utf8_lossy(a.key.as_ref()).to_string();
                    let value = a.unescape_value().map(|v| v.to_string()).unwrap_or_default();
                    (key, value)
                })
                .collect();
            Node { name: local, attrs, children: Vec::new() }
        };
        match r.read_event().ok()? {
            Event::Start(e) => stack.push(open(&e)),
            Event::Empty(e) => {
                let n = open(&e);
                stack.last_mut()?.children.push(n);
            }
            Event::End(_) => {
                let n = stack.pop()?;
                stack.last_mut()?.children.push(n);
            }
            Event::Eof => break,
            _ => {}
        }
        if stack.len() > 64 {
            return None;
        }
    }
    stack.pop()?.children.pop()
}

/// A pivot table as the reader found it: the table part and its cache
pub(super) struct Found {
    /// The place of the sheet it is on
    pub sheet: usize,
    pub part: String,
    pub xml: String,
    pub cache: Option<Arc<CacheFile>>,
}

fn text<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<String> {
    let mut s = String::new();
    zip.by_name(name).ok()?.read_to_string(&mut s).ok()?;
    Some(s)
}

/// The part that the target of a relationship of a part in the folder `dir` names
fn target_of(dir: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut out: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                out.pop();
            }
            "." | "" => {}
            s => out.push(s),
        }
    }
    out.join("/")
}

fn rels_of(part: &str) -> String {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    format!("{dir}/_rels/{file}.rels")
}

/// The targets of the relationships of the kind `kind` in the relationship part `rels` of a part
/// in the folder `dir`
fn targets(rels: &str, dir: &str, kind: &str) -> Vec<(String, String)> {
    super::read::parse_rels(rels)
        .into_iter()
        .filter(|(_, ty, _, external)| !external && ty.rsplit('/').next() == Some(kind))
        .map(|(id, _, target, _)| (id, target_of(dir, &target)))
        .collect()
}

/// The pivot tables that the sheets of a file name (`paths` are the sheet parts in the order of
/// the sheets), and the names of those that a slicer or a timeline filters
pub(super) fn find<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, paths: &[String]) -> (Vec<Found>, HashSet<String>) {
    let workbook = text(zip, "xl/workbook.xml").unwrap_or_default();
    let book_rels = text(zip, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let definitions = targets(&book_rels, "xl", "pivotCacheDefinition");
    let ids: Vec<(String, u32)> = parse(&workbook)
        .and_then(|w| {
            let list = w.child("pivotCaches")?;
            Some(
                list.all("pivotCache")
                    .filter_map(|c| {
                        let id = c.attr("cacheId")?.parse().ok()?;
                        let rid = c.attrs.iter().find(|(k, _)| k.ends_with(":id"))?.1.clone();
                        let part = definitions.iter().find(|(r, _)| *r == rid)?.1.clone();
                        Some((part, id))
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    let mut caches: Vec<Arc<CacheFile>> = Vec::new();
    let mut found = Vec::new();
    for (si, path) in paths.iter().enumerate() {
        let Some(rels) = text(zip, &rels_of(path)) else { continue };
        let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        for (_, part) in targets(&rels, dir, "pivotTable") {
            let Some(xml) = text(zip, &part) else { continue };
            let folder = part.rsplit_once('/').map(|(d, _)| d).unwrap_or("").to_string();
            let cache_part = text(zip, &rels_of(&part))
                .and_then(|r| targets(&r, &folder, "pivotCacheDefinition").into_iter().next())
                .map(|(_, p)| p);
            let cache = cache_part.and_then(|p| {
                if let Some(c) = caches.iter().find(|c| c.part == p) {
                    return Some(c.clone());
                }
                let xml = text(zip, &p)?;
                let folder = p.rsplit_once('/').map(|(d, _)| d).unwrap_or("").to_string();
                let records = text(zip, &rels_of(&p))
                    .and_then(|r| targets(&r, &folder, "pivotCacheRecords").into_iter().next())
                    .and_then(|(_, name)| {
                        let mut bytes = Vec::new();
                        zip.by_name(&name).ok()?.read_to_end(&mut bytes).ok()?;
                        Some((name, bytes))
                    });
                let id = ids.iter().find(|(q, _)| *q == p).map(|(_, id)| *id).unwrap_or(0);
                let c = Arc::new(CacheFile { part: p, xml, records, id });
                caches.push(c.clone());
                Some(c)
            });
            found.push(Found { sheet: si, part, xml, cache });
        }
    }
    let mut sliced = HashSet::new();
    let slicers: Vec<String> = zip
        .file_names()
        .filter(|n| n.starts_with("xl/slicerCaches/") || n.starts_with("xl/timelineCaches/"))
        .map(str::to_string)
        .collect();
    for name in slicers {
        let Some(tree) = text(zip, &name).and_then(|x| parse(&x)) else { continue };
        for list in tree.all("pivotTables") {
            sliced.extend(list.all("pivotTable").filter_map(|p| p.attr("name").map(str::to_string)));
        }
    }
    (found, sliced)
}

/// What the reader takes of an original file, so that a save does not carry it a second time
#[derive(Default)]
pub(super) struct Claimed {
    /// Part names: the tables of the sheets, their caches and records, and their relationships
    pub parts: HashSet<String>,
    /// The relationships of the workbook to those caches
    pub rids: HashSet<String>,
}

/// The pivot parts that the sheets of the original name. `sheet_rels` are the relationship parts
/// of all its sheets, `parts` the other parts of the file
pub(super) fn claimed(sheet_rels: &[&String], parts: &[(String, Vec<u8>)]) -> Claimed {
    let text_of = |name: &str| -> String {
        parts.iter().find(|(n, _)| n == name).map(|(_, b)| String::from_utf8_lossy(b).to_string()).unwrap_or_default()
    };
    let mut out = Claimed::default();
    let mut caches = HashSet::new();
    for rels in sheet_rels {
        for (_, table) in targets(rels, "xl/worksheets", "pivotTable") {
            let folder = table.rsplit_once('/').map(|(d, _)| d).unwrap_or("").to_string();
            let of_table = rels_of(&table);
            for (_, cache) in targets(&text_of(&of_table), &folder, "pivotCacheDefinition") {
                caches.insert(cache);
            }
            out.parts.insert(of_table);
            out.parts.insert(table);
        }
    }
    for (rid, cache) in targets(&text_of("xl/_rels/workbook.xml.rels"), "xl", "pivotCacheDefinition") {
        if caches.contains(&cache) {
            out.rids.insert(rid);
        }
    }
    for cache in caches {
        let folder = cache.rsplit_once('/').map(|(d, _)| d).unwrap_or("").to_string();
        let of_cache = rels_of(&cache);
        for (_, records) in targets(&text_of(&of_cache), &folder, "pivotCacheRecords") {
            out.parts.insert(records);
        }
        out.parts.insert(of_cache);
        out.parts.insert(cache);
    }
    out
}

/// The cache ids of the `pivotCache` elements of a workbook that stay
pub(super) fn ids_that_stay(workbook: &str, gone: &HashSet<String>) -> HashSet<u32> {
    parse(workbook)
        .and_then(|w| {
            let list = w.child("pivotCaches")?;
            Some(
                list.all("pivotCache")
                    .filter(|c| !c.attrs.iter().any(|(k, v)| k.ends_with(":id") && gone.contains(v)))
                    .filter_map(|c| c.attr("cacheId")?.parse().ok())
                    .collect(),
            )
        })
        .unwrap_or_default()
}

/// Puts the pivot tables of a file into the book: into `pivots` those that [`book::PivotDef`]
/// expresses completely, into `carried_pivots` the others. `sliced` are the names of the pivot
/// tables that slicers or timelines filter. No cell is changed
pub(super) fn take(book: &mut Book, found: Vec<Found>, sliced: &HashSet<String>) {
    let mut defs: Vec<PivotDef> = Vec::new();
    for f in found {
        let sheet = book.sheets[f.sheet].name.clone();
        let def = f
            .cache
            .as_ref()
            .and_then(|c| express(book, &sheet, &f.xml, c))
            .filter(|d| !sliced.contains(&d.name));
        match def {
            Some(mut d) => {
                let cache = f.cache.clone().unwrap();
                let read = Box::new(d.clone());
                d.file = Some(Arc::new(PivotFile { part: f.part, xml: f.xml, cache, read }));
                defs.push(d);
            }
            None => book.carried_pivots.push(carried(&sheet, f)),
        }
    }
    // The standard form goes before the settings in our own part
    let areas: Vec<(String, Pos, (u32, u32))> = defs
        .iter()
        .map(|d| (d.sheet.clone(), d.dest, d.size))
        .chain(book.carried_pivots.iter().filter_map(|c| c.at.map(|at| (c.sheet.clone(), at.0, extent(at)))))
        .collect();
    book.pivots.retain(|d| {
        !areas.iter().any(|(sheet, at, size)| {
            *sheet == d.sheet
                && d.dest.row < at.row + size.0
                && at.row < d.dest.row + d.size.0.max(1)
                && d.dest.col < at.col + size.1
                && at.col < d.dest.col + d.size.1.max(1)
        })
    });
    book.pivots.extend(defs);
}

fn carried(sheet: &str, f: Found) -> CarriedPivot {
    let source = f
        .cache
        .as_ref()
        .and_then(|c| parse(&c.xml))
        .and_then(|t| {
            let w = t.child("cacheSource")?.child("worksheetSource")?;
            Some((w.attr("sheet").map(str::to_string), w.attr("ref").and_then(parse_range)))
        });
    let (src_sheet, src) = source.unwrap_or_default();
    CarriedPivot {
        part: f.part,
        at: location_of(&f.xml),
        xml: f.xml,
        cache: f.cache,
        sheet: sheet.to_string(),
        src_sheet,
        src,
    }
}

/// A cache field as read
struct Field {
    name: String,
    items: Vec<CacheValue>,
    group: Option<Group>,
}

struct Group {
    by: String,
    base: usize,
    par: Option<usize>,
    interval: f64,
    items: Vec<String>,
}

fn read_value(n: &Node, date1904: bool) -> Option<CacheValue> {
    Some(match n.name.as_str() {
        "m" => CacheValue::Missing,
        "n" => CacheValue::Number(n.num("v")?),
        "b" => CacheValue::Bool(n.flag("v", false)),
        "e" => CacheValue::Error(n.attr("v")?.to_string()),
        "s" => CacheValue::Text(super::read::xstring(n.attr("v")?)),
        "d" => {
            let v = n.attr("v")?;
            let (date, time) = v.split_once('T').unwrap_or((v, "00:00:00"));
            let mut p = date.split('-');
            let (y, m, d) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
            let mut t = time.trim_end_matches('Z').split(':').map(|x| x.parse::<f64>().unwrap_or(0.0));
            let secs = t.next().unwrap_or(0.0) * 3600.0 + t.next().unwrap_or(0.0) * 60.0 + t.next().unwrap_or(0.0);
            CacheValue::Date(book::pivot::serial_of(y, m, d, date1904) + secs / 86_400.0)
        }
        _ => return None,
    })
}

fn read_cache(tree: &Node, date1904: bool) -> Option<Vec<Field>> {
    if !tree.holds(&["cacheSource", "cacheFields", "extLst"]) {
        return None;
    }
    let mut out = Vec::new();
    for f in tree.child("cacheFields")?.all("cacheField") {
        if f.attr("formula").is_some() || !f.holds(&["sharedItems", "fieldGroup", "extLst"]) {
            return None;
        }
        let items = match f.child("sharedItems") {
            Some(s) => s.children.iter().map(|c| read_value(c, date1904)).collect::<Option<Vec<_>>>()?,
            None => Vec::new(),
        };
        let group = match f.child("fieldGroup") {
            // A field that only names its group (`par`) has no grouping of its own
            Some(g) if g.child("rangePr").is_some() => {
                if !g.holds(&["rangePr", "groupItems"]) {
                    return None;
                }
                let range = g.child("rangePr")?;
                let by = range.attr("groupBy").unwrap_or("range").to_string();
                if !matches!(by.as_str(), "range" | "months" | "quarters" | "years") {
                    return None;
                }
                Some(Group {
                    by,
                    base: g.index("base", out.len() as u32) as usize,
                    par: g.attr("par").and_then(|v| v.parse().ok()),
                    interval: range.num("groupInterval").unwrap_or(1.0),
                    items: g.child("groupItems")?.children.iter().map(|c| c.attr("v").map(super::read::xstring)).collect::<Option<Vec<_>>>()?,
                })
            }
            Some(g) if g.child("discretePr").is_some() => return None,
            _ => None,
        };
        out.push(Field { name: super::read::xstring(f.attr("name")?), items, group });
    }
    Some(out)
}

/// The settings of the table part `xml` with the cache `cache`, or None when anything of it is
/// not something that [`book::PivotDef`] says
fn express(book: &Book, sheet: &str, xml: &str, cache: &CacheFile) -> Option<PivotDef> {
    let t = parse(xml)?;
    let c = parse(&cache.xml)?;
    if t.name != "pivotTableDefinition" || c.name != "pivotCacheDefinition" {
        return None;
    }
    if !t.only(&[
        "name", "cacheId", "dataCaption", "rowGrandTotals", "colGrandTotals", "grandTotalCaption", "outline", "outlineData",
        "compact", "compactData", "dataOnRows", "applyNumberFormats", "applyBorderFormats", "applyFontFormats",
        "applyPatternFormats", "applyAlignmentFormats", "applyWidthHeightFormats", "useAutoFormatting", "itemPrintTitles",
        "createdVersion", "updatedVersion", "minRefreshableVersion", "indent", "multipleFieldFilters", "preserveFormatting",
        "enableDrill", "showDrill", "showDataTips", "showMemberPropertyTips", "showCalcMbrs", "rowHeaderCaption",
        "colHeaderCaption", "fieldListSortAscending", "customListSort", "showMissing", "disableFieldList",
        "enableWizard", "enableFieldProperties", "printDrill", "immersive", "showMultipleLabel", "showDropZones",
        "chartFormat", "asteriskTotals", "visualTotals", "editData", "fieldPrintTitles", "pageWrap", "pageOverThenDown",
    ]) || !t.holds(&[
        "location", "pivotFields", "rowFields", "rowItems", "colFields", "colItems", "dataFields", "pivotTableStyleInfo",
        "filters", "extLst",
    ]) || t.flag("compact", true) || t.flag("compactData", true) || !t.flag("showMissing", true)
    {
        return None;
    }
    let (a, b) = parse_range(t.child("location")?.attr("ref")?)?;

    let source = c.child("cacheSource")?;
    if source.attr("type") != Some("worksheet") || c.attr("upgradeOnRefresh").is_some_and(|v| v == "1") {
        return None;
    }
    let w = source.child("worksheetSource")?;
    if !w.only(&["ref", "sheet", "name"]) {
        return None;
    }
    let (source_sheet, src, source_name) = match w.attr("name") {
        Some(name) => {
            let (s, x, y) = book::pivot_named_range(book, sheet, name)?;
            (s, (x, y), name.to_string())
        }
        None => (w.attr("sheet")?.to_string(), parse_range(w.attr("ref")?)?, String::new()),
    };
    let data = book.sheets.iter().find(|s| s.name == source_sheet)?;
    if data.data.is_some() {
        return None;
    }
    let fields = read_cache(&c, book.date1904)?;
    let pivot_fields: Vec<&Node> = t.child("pivotFields")?.all("pivotField").collect();
    if pivot_fields.len() != fields.len() {
        return None;
    }
    // The headings of the source must be the names of the cache, as a refresh finds the columns
    let columns: Vec<String> = (src.0.col..=src.1.col)
        .map(|col| {
            data.get(Pos::new(src.0.row, col))
                .map(|x| book::format_value(&x.value, x.fmt.number_format.as_deref(), book.date1904))
                .unwrap_or_default()
        })
        .collect();

    // A field as the settings name it: the grouped field by the column it groups
    let base_of = |i: usize| fields[i].group.as_ref().map(|g| g.base).unwrap_or(i);
    let name_of = |i: usize| -> Option<String> {
        let name = &fields.get(base_of(i))?.name;
        columns.contains(name).then(|| name.clone())
    };
    let axis = |tag: &str| -> Option<Vec<usize>> {
        match t.child(tag) {
            Some(list) => list
                .all("field")
                .map(|f| f.attr("x")?.parse::<usize>().ok().filter(|&i| i < fields.len()))
                .collect(),
            None => Some(Vec::new()),
        }
    };
    let rows = axis("rowFields")?;
    let cols = axis("colFields")?;
    if rows.is_empty() {
        return None;
    }
    // Month and quarter groups have their years just before them
    let mut group_by: Vec<(String, String)> = Vec::new();
    let mut names = |list: &[usize]| -> Option<Vec<String>> {
        let mut out = Vec::new();
        let mut k = 0;
        while k < list.len() {
            let i = list[k];
            let name = name_of(i)?;
            match &fields[i].group {
                None => out.push(name),
                Some(g) if g.base == i => {
                    let unit = match g.by.as_str() {
                        "range" => format!("幅:{}", book::Value::Number(g.interval).display()),
                        "years" => "years".into(),
                        _ => return None,
                    };
                    group_by.push((name.clone(), unit));
                    out.push(name);
                }
                Some(g) => {
                    // The years of a month or quarter grouping, followed by the field itself
                    let next = *list.get(k + 1)?;
                    let inner = fields[next].group.as_ref()?;
                    if g.by != "years" || g.base != next || inner.par != Some(i) || !matches!(inner.by.as_str(), "months" | "quarters") {
                        return None;
                    }
                    group_by.push((name.clone(), inner.by.clone()));
                    out.push(name);
                    k += 1;
                }
            }
            k += 1;
        }
        Some(out)
    };
    let rows_sel = names(&rows)?;
    let cols_sel = names(&cols)?;
    // A grouped field that is not on an axis would lose its grouping
    for (i, f) in fields.iter().enumerate() {
        if f.group.is_some() && !rows.contains(&i) && !cols.contains(&i) {
            return None;
        }
    }

    let data_fields: Vec<&Node> = t.child("dataFields")?.all("dataField").collect();
    if data_fields.len() != 1 {
        return None;
    }
    let df = data_fields[0];
    if !df.only(&["name", "fld", "subtotal", "showDataAs", "baseField", "baseItem", "numFmtId"]) || !df.holds(&["extLst"]) {
        return None;
    }
    let value_field = df.index("fld", u32::MAX) as usize;
    let value = name_of(value_field)?;
    let innermost = *rows.last()?;
    let mut agg = match df.attr("subtotal").unwrap_or("sum") {
        "sum" => "sum",
        "count" => "count",
        "average" => "mean",
        "max" => "max",
        "min" => "min",
        _ => return None,
    }
    .to_string();
    let along = df.index("baseField", u32::MAX) as usize == innermost;
    let show_as = match df.attr("showDataAs").unwrap_or("normal") {
        "normal" => "",
        "percentOfTotal" if df.index("numFmtId", 10) == 10 => "total",
        "runTotal" if along && df.index("numFmtId", 0) == 0 => "running_total",
        "difference" if along && df.index("baseItem", 0) == PREVIOUS && df.index("numFmtId", 0) == 0 => "difference",
        _ => return None,
    };
    if show_as != "total" && df.index("numFmtId", 0) != 0 {
        return None;
    }

    let totals = t.flag("rowGrandTotals", true);
    if !cols.is_empty() && t.flag("colGrandTotals", true) != totals {
        return None;
    }

    // The fields: subtotals, blank lines, repeated labels, hidden items, sorting
    let allowed = [
        "axis", "dataField", "showAll", "compact", "outline", "defaultSubtotal", "insertBlankRow", "sortType", "name",
        "numFmtId", "includeNewItemsInFilter", "measureFilter", "subtotalTop", "multipleItemSelectionAllowed",
        "dragToRow", "dragToCol", "dragToPage", "dragToData", "dragOff", "showDropDowns", "topAutoShow",
        "hideNewItems", "insertPageBreak", "nonAutoSortDefault", "itemPageCount", "rankBy", "autoShow",
    ];
    let mut hide: Vec<(String, Vec<String>)> = Vec::new();
    let mut sorts: Vec<String> = Vec::new();
    let mut fills: Vec<(usize, bool)> = Vec::new();
    for (i, pf) in pivot_fields.iter().enumerate() {
        let on_row = rows.iter().position(|&r| r == i);
        let on_col = cols.iter().position(|&r| r == i);
        let expected_axis = if on_row.is_some() {
            Some("axisRow")
        } else if on_col.is_some() {
            Some("axisCol")
        } else {
            None
        };
        if !pf.only(&allowed) || !pf.holds(&["items", "autoSortScope", "extLst"]) || pf.attr("axis") != expected_axis {
            return None;
        }
        if pf.attr("name").is_some_and(|n| n != fields[i].name) {
            return None;
        }
        if expected_axis.is_some() && (pf.flag("compact", true) || pf.flag("outline", true)) {
            return None;
        }
        // Subtotals: the first row field may have them; the innermost field of an axis shows
        // none whatever it says; no other field may
        let subtotal = pf.flag("defaultSubtotal", true);
        let shows = |place: Option<usize>, len: usize| place.is_some_and(|k| k + 1 < len);
        if subtotal && (shows(on_row, rows.len()) && on_row != Some(0) || shows(on_col, cols.len())) {
            return None;
        }
        if pf.flag("insertBlankRow", false) && on_row.is_some_and(|k| k != 0 && k + 1 < rows.len()) {
            return None;
        }
        let mut fill = false;
        if let Some(list) = pf.child("extLst") {
            for ext in list.all("ext") {
                let x = ext.child("pivotField")?;
                if !x.only(&["fillDownLabels", "ignore"]) || x.flag("ignore", false) {
                    return None;
                }
                fill = x.flag("fillDownLabels", false);
            }
        }
        if let Some(k) = on_row {
            fills.push((k, fill));
        }
        // Items
        if let Some(items) = pf.child("items") {
            let mut order = Vec::new();
            let mut hidden = Vec::new();
            for item in items.all("item") {
                if !item.only(&["x", "h", "t", "sd", "m"]) || !item.flag("sd", true) {
                    return None;
                }
                match item.attr("t") {
                    Some("default") => continue,
                    Some(_) => return None,
                    None => {}
                }
                let x = item.index("x", 0) as usize;
                let value = match &fields[i].group {
                    Some(g) => CacheValue::Text(g.items.get(x)?.clone()),
                    None => fields[i].items.get(x)?.clone(),
                };
                if item.flag("h", false) {
                    hidden.push(value.value().display());
                }
                order.push(value);
            }
            // A hand-made order of the items is not a setting here
            let wrong = if pf.attr("sortType") == Some("descending") && pf.child("autoSortScope").is_none() {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
            if fields[i].group.is_none() && order.windows(2).any(|w| book::pivot::order(&w[0], &w[1]) == wrong) {
                return None;
            }
            if !hidden.is_empty() {
                hide.push((name_of(i)?, hidden));
            }
        }
        // Sorting
        let sort_type = pf.attr("sortType").unwrap_or("manual");
        let by_value = match pf.child("autoSortScope") {
            Some(scope) => {
                let area = scope.child("pivotArea")?;
                let refs: Vec<&Node> = area.child("references")?.all("reference").collect();
                if refs.len() != 1 || refs[0].attr("field") != Some("4294967294") {
                    return None;
                }
                true
            }
            None => false,
        };
        let sort = match (sort_type, by_value) {
            ("manual", false) => "",
            ("ascending", false) => "labels_z",
            ("descending", false) => "labels_z_2",
            ("ascending", true) => "smallest_value_first",
            ("descending", true) => "largest_value_first",
            _ => return None,
        };
        if on_row.is_some() {
            sorts.push(sort.to_string());
        } else if on_col.is_some() && !matches!(sort, "" | "labels_z") {
            return None;
        }
    }
    // "Repeat all item labels" shows on the row fields before the innermost one
    fills.sort();
    let shown = if fills.len() > 1 { &fills[..fills.len() - 1] } else { &fills[..] };
    if sorts.windows(2).any(|w| w[0] != w[1]) || shown.windows(2).any(|w| w[0].1 != w[1].1) {
        return None;
    }
    let compact = !shown.first().is_some_and(|f| f.1);
    let first = pivot_fields[rows[0]];
    let subtotals = first.flag("defaultSubtotal", true);
    let blank_rows = first.flag("insertBlankRow", false);

    // Filters: one value filter on the innermost row field
    let mut vfilter = None;
    if let Some(filters) = t.child("filters") {
        for f in filters.all("filter") {
            if vfilter.is_some() || f.index("fld", u32::MAX) as usize != innermost || f.index("iMeasureFld", 0) != 0 {
                return None;
            }
            let op = match f.attr("type")? {
                "valueGreaterThan" => ">",
                "valueGreaterThanOrEqual" => ">=",
                "valueLessThan" => "<",
                "valueLessThanOrEqual" => "<=",
                "valueEqual" => "=",
                _ => return None,
            };
            let column = f.child("autoFilter")?.child("filterColumn")?;
            let th = match (column.child("customFilters"), column.child("filters")) {
                (Some(custom), _) => {
                    let list: Vec<&Node> = custom.all("customFilter").collect();
                    if list.len() != 1 {
                        return None;
                    }
                    list[0].num("val")?
                }
                (None, Some(plain)) => plain.child("filter")?.num("val")?,
                _ => return None,
            };
            vfilter = Some((op.to_string(), th));
        }
    }

    let style = match t.child("pivotTableStyleInfo") {
        Some(s) => {
            if s.flag("showRowStripes", false) || s.flag("showColStripes", false) || !s.flag("showRowHeaders", true) || !s.flag("showColHeaders", true)
            {
                return None;
            }
            let name = s.attr("name").unwrap_or("");
            BUILT_IN_STYLES.iter().find(|(_, v)| *v == name).map(|(k, _)| k.to_string()).unwrap_or_else(|| name.to_string())
        }
        None => String::new(),
    };

    let mut chart_at = None;
    let mut subtotal_caption = String::new();
    if let Some(list) = t.child("extLst") {
        for ext in list.all("ext") {
            if ext.attr("uri") == Some(EXT_OURS) {
                let p = ext.child("pivot")?;
                if p.attr("agg") == Some("median") {
                    agg = "median".into();
                }
                chart_at = p.attr("chartAt").and_then(Pos::parse);
                subtotal_caption = p.attr("subtotalLabel").unwrap_or("").to_string();
            } else {
                // The extensions of Excel and Euro-Office that hold no setting of this kind
                let inner = ext.child("pivotTableDefinition")?;
                if !inner.only(&["hideValuesRow", "EnabledDrills", "SubtotalsOnTopDefault", "autoFilterMode"]) || !inner.children.is_empty() {
                    return None;
                }
            }
        }
    }
    // A median is written as a sum that cannot be refreshed elsewhere; without our extension
    // (another program saved the file) the kind of the values is not known
    if c.attr("enableRefresh").is_some_and(|v| v == "0" || v == "false") && agg != "median" {
        return None;
    }

    Some(PivotDef {
        sheet: sheet.to_string(),
        source: if source_sheet == sheet { String::new() } else { source_sheet },
        source_name,
        src,
        rows_sel,
        cols_sel,
        value,
        agg,
        totals,
        subtotals,
        blank_rows,
        compact,
        dest: a,
        size: extent((a, b)),
        hide,
        style,
        chart_at,
        name: super::read::xstring(t.attr("name")?),
        caption: super::read::xstring(df.attr("name").unwrap_or("")),
        grand_caption: super::read::xstring(t.attr("grandTotalCaption").unwrap_or("")),
        subtotal_caption,
        vfilter,
        group_by,
        show_as: show_as.to_string(),
        sort: sorts.first().cloned().unwrap_or_default(),
        snap: None,
        file: None,
    })
}

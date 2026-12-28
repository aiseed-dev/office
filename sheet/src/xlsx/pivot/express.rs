//! The settings of a pivot table of the file. Everything that [`book::PivotDef`] has no word for
//! makes the answer `None`: such a table is kept as the file has it

use super::*;
use super::super::read;

/// The settings of the table part `xml` with the cache `cache`, or None when anything of it is
/// not something that [`book::PivotDef`] says
pub(super) fn express(book: &Book, sheet: &str, xml: &str, cache: &CacheFile) -> Option<PivotDef> {
    let t = parse(xml)?;
    let c = parse(&cache.xml)?;
    if t.name != "pivotTableDefinition" || c.name != "pivotCacheDefinition" || !known_table(&t) {
        return None;
    }
    let corners = parse_range(t.child("location")?.attr("ref")?)?;
    let source = source_of(book, sheet, &c)?;
    let columns = headings(book, &source)?;
    let fields = read_cache(&c, book.date1904)?;
    let pivot_fields: Vec<&Node> = t.child("pivotFields")?.all("pivotField").collect();
    if pivot_fields.len() != fields.len() {
        return None;
    }
    let axes = Axes { rows: axis(&t, "rowFields", fields.len())?, cols: axis(&t, "colFields", fields.len())?, fields, columns };
    let innermost = *axes.rows.last()?;
    let mut group_by = Vec::new();
    let rows_sel = axes.names(&axes.rows, &mut group_by)?;
    let cols_sel = axes.names(&axes.cols, &mut group_by)?;
    // A grouped field that is not on an axis would lose its grouping
    let on_axis = |i: &usize| axes.rows.contains(i) || axes.cols.contains(i);
    if axes.fields.iter().enumerate().any(|(i, f)| f.group.is_some() && !on_axis(&i)) {
        return None;
    }
    let shown = values(&t, &axes, innermost)?;
    let totals = t.flag("rowGrandTotals", true);
    if !axes.cols.is_empty() && t.flag("colGrandTotals", true) != totals {
        return None;
    }
    let looks = field_looks(&axes, &pivot_fields)?;
    let vfilter = match t.child("filters") {
        Some(list) => value_filter(list, innermost)?,
        None => None,
    };
    let style = match t.child("pivotTableStyleInfo") {
        Some(s) => style_of(s)?,
        None => String::new(),
    };
    let ours = extensions(&t)?;
    let agg = if ours.median { "median" } else { shown.agg };
    // A median is written as a sum that cannot be refreshed elsewhere; without our extension
    // (another program saved the file) the kind of the values is not known
    if c.attr("enableRefresh").is_some_and(|v| v == "0" || v == "false") && !ours.median {
        return None;
    }
    let first = pivot_fields[axes.rows[0]];
    Some(PivotDef {
        sheet: sheet.to_string(),
        source: if source.sheet == sheet { String::new() } else { source.sheet },
        source_name: source.name,
        src: source.cells,
        rows_sel,
        cols_sel,
        value: shown.value,
        agg: agg.to_string(),
        totals,
        subtotals: first.flag("defaultSubtotal", true),
        blank_rows: first.flag("insertBlankRow", false),
        compact: !looks.repeats_labels,
        dest: corners.0,
        size: extent(corners),
        hide: looks.hide,
        style,
        chart_at: ours.chart_at,
        name: read::xstring(t.attr("name")?),
        caption: read::xstring(shown.caption),
        grand_caption: read::xstring(t.attr("grandTotalCaption").unwrap_or("")),
        subtotal_caption: ours.subtotal_caption,
        vfilter,
        group_by,
        show_as: shown.show_as.to_string(),
        sort: looks.sort.to_string(),
        snap: None,
        file: None,
    })
}

/// Whether the table has only attributes and parts that say nothing else or that are read here
fn known_table(t: &Node) -> bool {
    t.only(&[
        "name", "cacheId", "dataCaption", "rowGrandTotals", "colGrandTotals", "grandTotalCaption", "outline", "outlineData",
        "compact", "compactData", "dataOnRows", "applyNumberFormats", "applyBorderFormats", "applyFontFormats",
        "applyPatternFormats", "applyAlignmentFormats", "applyWidthHeightFormats", "useAutoFormatting", "itemPrintTitles",
        "createdVersion", "updatedVersion", "minRefreshableVersion", "indent", "multipleFieldFilters", "preserveFormatting",
        "enableDrill", "showDrill", "showDataTips", "showMemberPropertyTips", "showCalcMbrs", "rowHeaderCaption",
        "colHeaderCaption", "fieldListSortAscending", "customListSort", "showMissing", "disableFieldList",
        "enableWizard", "enableFieldProperties", "printDrill", "immersive", "showMultipleLabel", "showDropZones",
        "chartFormat", "asteriskTotals", "visualTotals", "editData", "fieldPrintTitles", "pageWrap", "pageOverThenDown",
    ]) && t.holds(&[
        "location", "pivotFields", "rowFields", "rowItems", "colFields", "colItems", "dataFields", "pivotTableStyleInfo",
        "filters", "extLst",
    ]) && !t.flag("compact", true)
        && !t.flag("compactData", true)
        && t.flag("showMissing", true)
}

/// The cells that the table is made from
struct Source {
    sheet: String,
    cells: (Pos, Pos),
    /// The defined name or the table that the file gives instead of the cells
    name: String,
}

fn source_of(book: &Book, sheet: &str, c: &Node) -> Option<Source> {
    let source = c.child("cacheSource")?;
    if source.attr("type") != Some("worksheet") || c.attr("upgradeOnRefresh").is_some_and(|v| v == "1") {
        return None;
    }
    let w = source.child("worksheetSource")?;
    if !w.only(&["ref", "sheet", "name"]) {
        return None;
    }
    Some(match w.attr("name") {
        Some(name) => {
            let (s, x, y) = book::pivot_named_range(book, sheet, name)?;
            Source { sheet: s, cells: (x, y), name: name.to_string() }
        }
        None => Source { sheet: w.attr("sheet")?.to_string(), cells: parse_range(w.attr("ref")?)?, name: String::new() },
    })
}

/// The headings of the source. They must be the names of the cache, as a refresh finds the
/// columns by them
fn headings(book: &Book, source: &Source) -> Option<Vec<String>> {
    let data = book.sheets.iter().find(|s| s.name == source.sheet).filter(|s| s.data.is_none())?;
    let (a, z) = source.cells;
    let text = |col| {
        let cell = data.get(Pos::new(a.row, col));
        cell.map(|x| book::format_value(&x.value, x.fmt.number_format.as_deref(), book.date1904)).unwrap_or_default()
    };
    Some((a.col..=z.col).map(text).collect())
}

/// The numbers of the fields on an axis
fn axis(t: &Node, tag: &str, fields: usize) -> Option<Vec<usize>> {
    let Some(list) = t.child(tag) else { return Some(Vec::new()) };
    list.all("field").map(|f| f.attr("x")?.parse::<usize>().ok().filter(|i| *i < fields)).collect()
}

struct Axes {
    rows: Vec<usize>,
    cols: Vec<usize>,
    fields: Vec<Field>,
    columns: Vec<String>,
}

impl Axes {
    /// A field as the settings name it: the grouped field by the column it groups
    fn name_of(&self, i: usize) -> Option<String> {
        let f = self.fields.get(i)?;
        let name = &self.fields.get(f.group.as_ref().map_or(i, |g| g.base))?.name;
        self.columns.contains(name).then(|| name.clone())
    }

    /// The names of the fields of an axis, with their groupings put into `group_by`. Month and
    /// quarter groups have their years just before them
    fn names(&self, list: &[usize], group_by: &mut Vec<(String, String)>) -> Option<Vec<String>> {
        let mut out = Vec::new();
        let mut k = 0;
        while k < list.len() {
            let i = list[k];
            let name = self.name_of(i)?;
            if let Some(g) = &self.fields[i].group {
                let unit = if g.base == i {
                    match g.by.as_str() {
                        "range" => format!("幅:{}", book::Value::Number(g.interval).display()),
                        "years" => "years".into(),
                        _ => return None,
                    }
                } else {
                    // The years of a month or quarter grouping, followed by the field itself
                    k += 1;
                    let next = *list.get(k)?;
                    let inner = self.fields[next].group.as_ref()?;
                    if g.by != "years" || g.base != next || inner.par != Some(i) || !matches!(inner.by.as_str(), "months" | "quarters") {
                        return None;
                    }
                    inner.by.clone()
                };
                group_by.push((name.clone(), unit));
            }
            out.push(name);
            k += 1;
        }
        Some(out)
    }
}

/// What the table shows: the one field of values
struct Values<'a> {
    value: String,
    agg: &'static str,
    show_as: &'static str,
    caption: &'a str,
}

fn values<'a>(t: &'a Node, axes: &Axes, innermost: usize) -> Option<Values<'a>> {
    let list: Vec<&Node> = t.child("dataFields")?.all("dataField").collect();
    let [df] = list[..] else { return None };
    if !df.only(&["name", "fld", "subtotal", "showDataAs", "baseField", "baseItem", "numFmtId"]) || !df.holds(&["extLst"]) {
        return None;
    }
    let agg = match df.attr("subtotal").unwrap_or("sum") {
        "sum" => "sum",
        "count" => "count",
        "average" => "mean",
        "max" => "max",
        "min" => "min",
        _ => return None,
    };
    let along = df.index("baseField", u32::MAX) as usize == innermost;
    let plain = df.index("numFmtId", 0) == 0;
    let show_as = match df.attr("showDataAs").unwrap_or("normal") {
        "percentOfTotal" if df.index("numFmtId", 10) == 10 => "total",
        "normal" if plain => "",
        "runTotal" if along && plain => "running_total",
        "difference" if along && df.index("baseItem", 0) == PREVIOUS && plain => "difference",
        _ => return None,
    };
    let value = axes.name_of(df.index("fld", u32::MAX) as usize)?;
    Some(Values { value, agg, show_as, caption: df.attr("name").unwrap_or("") })
}

/// What the fields say about subtotals, repeated labels, hidden items and sorting
struct Looks {
    hide: Vec<(String, Vec<String>)>,
    sort: &'static str,
    repeats_labels: bool,
}

fn field_looks(axes: &Axes, pivot_fields: &[&Node]) -> Option<Looks> {
    let mut hide = Vec::new();
    let mut sorts = Vec::new();
    let mut fills = Vec::new();
    for (i, pf) in pivot_fields.iter().enumerate() {
        let on_row = axes.rows.iter().position(|r| *r == i);
        let on_col = axes.cols.iter().position(|r| *r == i);
        if !known_field(pf, &axes.fields[i].name, on_row, on_col) || !same_subtotals(pf, axes, on_row, on_col) {
            return None;
        }
        let fill = repeats_labels(pf)?;
        if let Some(k) = on_row {
            fills.push((k, fill));
        }
        if let Some(items) = pf.child("items") {
            let hidden = hidden_items(pf, items, &axes.fields[i])?;
            if !hidden.is_empty() {
                hide.push((axes.name_of(i)?, hidden));
            }
        }
        let sort = sorting(pf)?;
        if on_row.is_some() {
            sorts.push(sort);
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
    Some(Looks { hide, sort: sorts.first().copied().unwrap_or_default(), repeats_labels: shown.first().is_some_and(|f| f.1) })
}

fn known_field(pf: &Node, name: &str, on_row: Option<usize>, on_col: Option<usize>) -> bool {
    let axis = match (on_row, on_col) {
        (Some(_), _) => Some("axisRow"),
        (None, Some(_)) => Some("axisCol"),
        _ => None,
    };
    pf.only(&[
        "axis", "dataField", "showAll", "compact", "outline", "defaultSubtotal", "insertBlankRow", "sortType", "name",
        "numFmtId", "includeNewItemsInFilter", "measureFilter", "subtotalTop", "multipleItemSelectionAllowed",
        "dragToRow", "dragToCol", "dragToPage", "dragToData", "dragOff", "showDropDowns", "topAutoShow",
        "hideNewItems", "insertPageBreak", "nonAutoSortDefault", "itemPageCount", "rankBy", "autoShow",
    ]) && pf.holds(&["items", "autoSortScope", "extLst"])
        && pf.attr("axis") == axis
        && pf.attr("name").is_none_or(|n| n == name)
        && (axis.is_none() || !pf.flag("compact", true) && !pf.flag("outline", true))
}

/// The first row field may have subtotals; the innermost field of an axis shows none whatever it
/// says; no other field may. So it is with the blank lines
fn same_subtotals(pf: &Node, axes: &Axes, on_row: Option<usize>, on_col: Option<usize>) -> bool {
    let shows = |place: Option<usize>, len: usize| place.is_some_and(|k| k + 1 < len);
    let below_first = on_row != Some(0) && shows(on_row, axes.rows.len());
    let subtotal = pf.flag("defaultSubtotal", true) && (below_first || shows(on_col, axes.cols.len()));
    !subtotal && !(pf.flag("insertBlankRow", false) && below_first)
}

/// Whether the labels of a field are repeated on every line
fn repeats_labels(pf: &Node) -> Option<bool> {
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
    Some(fill)
}

/// The hidden items of a field. An order of the items made by hand is not a setting here
fn hidden_items(pf: &Node, items: &Node, field: &Field) -> Option<Vec<String>> {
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
        let value = match &field.group {
            Some(g) => CacheValue::Text(g.items.get(x)?.clone()),
            None => field.items.get(x)?.clone(),
        };
        if item.flag("h", false) {
            hidden.push(value.value().display());
        }
        order.push(value);
    }
    let descending = pf.attr("sortType") == Some("descending") && pf.child("autoSortScope").is_none();
    let wrong = if descending { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
    let by_hand = field.group.is_none() && order.windows(2).any(|w| book::pivot::order(&w[0], &w[1]) == wrong);
    (!by_hand).then_some(hidden)
}

fn sorting(pf: &Node) -> Option<&'static str> {
    if let Some(scope) = pf.child("autoSortScope") {
        // By the values, and not by those of one column
        let refs: Vec<&Node> = scope.child("pivotArea")?.child("references")?.all("reference").collect();
        if refs.len() != 1 || refs[0].attr("field") != Some("4294967294") {
            return None;
        }
        return match pf.attr("sortType") {
            Some("ascending") => Some("smallest_value_first"),
            Some("descending") => Some("largest_value_first"),
            _ => None,
        };
    }
    match pf.attr("sortType").unwrap_or("manual") {
        "manual" => Some(""),
        "ascending" => Some("labels_z"),
        "descending" => Some("labels_z_2"),
        _ => None,
    }
}

/// The filter by value on the innermost row field. The outer `None` is a filter that is not a
/// setting here
#[allow(clippy::option_option)]
fn value_filter(list: &Node, innermost: usize) -> Option<Option<(String, f64)>> {
    let filters: Vec<&Node> = list.all("filter").collect();
    let f = match filters[..] {
        [] => return Some(None),
        [f] => f,
        _ => return None,
    };
    if f.index("fld", u32::MAX) as usize != innermost || f.index("iMeasureFld", 0) != 0 {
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
    let limit = match column.child("customFilters") {
        Some(custom) => {
            let list: Vec<&Node> = custom.all("customFilter").collect();
            let [one] = list[..] else { return None };
            one.num("val")?
        }
        None => column.child("filters")?.child("filter")?.num("val")?,
    };
    Some(Some((op.to_string(), limit)))
}

fn style_of(s: &Node) -> Option<String> {
    if s.flag("showRowStripes", false) || s.flag("showColStripes", false) || !s.flag("showRowHeaders", true) || !s.flag("showColHeaders", true) {
        return None;
    }
    let name = s.attr("name").unwrap_or("");
    let built_in = BUILT_IN_STYLES.iter().find(|(_, v)| *v == name);
    Some(built_in.map_or(name, |(k, _)| k).to_string())
}

/// What our own extension of the table says
#[derive(Default)]
struct Ours {
    median: bool,
    chart_at: Option<Pos>,
    subtotal_caption: String,
}

fn extensions(t: &Node) -> Option<Ours> {
    let mut ours = Ours::default();
    let Some(list) = t.child("extLst") else { return Some(ours) };
    for ext in list.all("ext") {
        if ext.attr("uri") == Some(EXT_OURS) {
            let p = ext.child("pivot")?;
            ours.median |= p.attr("agg") == Some("median");
            ours.chart_at = p.attr("chartAt").and_then(Pos::parse);
            ours.subtotal_caption = p.attr("subtotalLabel").unwrap_or("").to_string();
        } else {
            // The extensions of Excel and Euro-Office that hold no setting of this kind
            let inner = ext.child("pivotTableDefinition")?;
            if !inner.only(&["hideValuesRow", "EnabledDrills", "SubtotalsOnTopDefault", "autoFilterMode"]) || !inner.children.is_empty() {
                return None;
            }
        }
    }
    Some(ours)
}

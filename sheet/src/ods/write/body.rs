//! The `table:table` element of a sheet: its columns, its rows and what stands before and after them.
use super::*;
use book::{CondKind, CondMore, CondVo, CondVoKind};

/// The data validations: each range and the name of its rule
type Rules = Vec<((Pos, Pos), String)>;
/// Comments, pictures and shapes go inside the cell they are anchored to: (comment, drawing
/// objects) by cell
type Extras = HashMap<Pos, (String, String)>;

pub(super) fn sheet_body(sh: &Sheet, book: &Book, st: &mut Styles, out: &mut String, rep: &mut WriteReport) {
    let mut vals: Rules = Vec::new();
    for v in &sh.validations {
        match st.validation(&sh.name, v) {
            Some(n) => vals.push((v.range, n)),
            None => rep.note("data_validation", 1),
        }
    }
    let page = page_layout(sh, book);
    let ta = st.table(sh.hidden, sh.rtl, page);
    let _ = write!(out, r#"<table:table table:name="{}" table:style-name="{ta}""#, esc(&sh.name));
    if !sh.print_areas.is_empty() {
        let ranges: Vec<String> = sh.print_areas.iter().map(|&r| address(sh, r)).collect();
        let _ = write!(out, r#" table:print-ranges="{}""#, esc(&ranges.join(" ")));
    }
    protection(sh, out);
    let mut extras = extras(sh, st, rep);
    kept_objects(sh, &mut extras, st, out);
    let (last_row, last_col) = used(sh, &vals, &extras);
    columns(sh, book, last_col, st, out);
    Rows { sh, last_row, last_col, covered: covered_cells(sh), starts: merge_sizes(sh), extras, vals }.write(st, out);
    conditional(sh, st, out, rep);
    // Names that only this sheet uses
    let mut local: String = sh.names.iter().filter(|n| n.scoped).map(|n| named_range_xml(&sh.name, n)).collect();
    let si = book.sheets.iter().position(|s| std::ptr::eq(s, sh));
    for n in book::raw_names(book).iter().filter(|n| n.sheet.is_some() && n.sheet == si) {
        local.push_str(&named_expression_xml(book, n));
    }
    if !local.is_empty() {
        let _ = write!(out, "<table:named-expressions>{local}</table:named-expressions>");
    }
    out.push_str("</table:table>");
    if sh.print_title_rows.is_some_and(|(a, b)| a >= last_row || b >= last_row) {
        rep.note("title rows past the used range", 1);
    }
}

/// `Sheet1.A1:Sheet1.B2`
fn address(sh: &Sheet, (a, b): (Pos, Pos)) -> String {
    let q = quote_sheet(&sh.name);
    format!("{q}.{}:{q}.{}", a.a1(), b.a1())
}

fn within(range: Option<(u32, u32)>, x: u32) -> bool {
    range.is_some_and(|(a, b)| x >= a && x <= b)
}

/// The end of the start tag of the table, with the protection of the sheet and what it allows,
/// in LibreOffice's extension (sc/source/filter/xml/xmlexprt.cxx)
fn protection(sh: &Sheet, out: &mut String) {
    if !sh.protected {
        out.push('>');
        return;
    }
    out.push_str(r#" table:protected="true""#);
    if let Some((key, alg)) = sh.protect_key.as_ref().and_then(|k| k.ods.as_ref()) {
        let _ = write!(out, r#" table:protection-key="{}" table:protection-key-digest-algorithm="{}""#, esc(key), esc(alg));
    }
    out.push_str("><loext:table-protection");
    let a = &sh.protect_allow;
    for (on, key) in [
        (a.select_locked, "select-protected-cells"),
        (a.select_unlocked, "select-unprotected-cells"),
        (a.insert_cols, "insert-columns"),
        (a.insert_rows, "insert-rows"),
        (a.delete_cols, "delete-columns"),
        (a.delete_rows, "delete-rows"),
    ] {
        if on {
            let _ = write!(out, r#" loext:{key}="true""#);
        }
    }
    out.push_str("/>");
}

fn extras(sh: &Sheet, st: &mut Styles, rep: &mut WriteReport) -> Extras {
    let mut extras = Extras::new();
    for (p, t) in &sh.comments {
        extras.entry(*p).or_default().0 = super::super::drawing::comment_xml(t);
    }
    for i in sh.images.iter().chain(&sh.images_new) {
        // A picture whose file could not be read has nothing to put in the package
        if i.data.is_empty() {
            rep.note("shape", 1);
            continue;
        }
        let href = st.picture(&i.data);
        let style = st.graphic(r#"draw:stroke="none" draw:fill="none""#.to_string(), "");
        extras.entry(i.at).or_default().1.push_str(&super::super::drawing::image_xml(i, &href, &style));
    }
    // (A kept one is shown only: `kept_objects` writes the original node)
    for shp in sh.shapes.iter().chain(&sh.shapes_new).filter(|s| !s.kept) {
        let props = super::super::drawing::shape_graphic(shp, &mut st.defs);
        let style = st.graphic(props, match (shp.text_fmt.vertical, shp.text_fmt.upright) {
            (_, true) => r#"style:writing-mode="tb-rl""#,
            (true, _) => r#"loext:writing-mode="tb-rl90""#,
            _ => "",
        });
        let words = shape_text(shp, st);
        if let Some(f) = shp.text_fmt.font.as_ref().filter(|f| !st.fonts.contains(f)) {
            st.fonts.push(f.clone());
        }
        match super::super::drawing::shape_xml(shp, &sh.name, &style, &words) {
            Some(x) => extras.entry(shp.at).or_default().1.push_str(&x),
            None => rep.note("shape", 1),
        }
    }
    extras
}

/// Kept objects (charts) get folders numbered across the workbook, so
/// two never share a name; the page-anchored ones go in table:shapes,
/// which comes before the columns
fn kept_objects(sh: &Sheet, extras: &mut Extras, st: &mut Styles, out: &mut String) {
    let mut on_page = String::new();
    for k in &sh.kept_objects {
        let xml = st.keep(k);
        match k.at {
            Some(at) => extras.entry(at).or_default().1.push_str(&xml),
            None => on_page.push_str(&xml),
        }
    }
    if !on_page.is_empty() {
        let _ = write!(out, "<table:shapes>{on_page}</table:shapes>");
    }
}

/// How far the sheet is used: the numbers of rows and columns
fn used(sh: &Sheet, vals: &Rules, extras: &Extras) -> (u32, u32) {
    let cells = extras.keys().chain(sh.cells.keys()).chain(vals.iter().map(|((_, b), _)| b)).chain(sh.merges.iter().map(|(_, b)| b));
    let (mut rows, mut cols) = cells.fold((0, 0), |(r, c), p| (r.max(p.row + 1), c.max(p.col + 1)));
    let of_cols = sh.col_mm.keys().chain(&sh.col_hidden).chain(&sh.col_breaks).chain(sh.col_fmt.keys());
    for c in of_cols.chain(sh.print_title_cols.iter().map(|(_, b)| b)) {
        cols = cols.max(c + 1);
    }
    let of_rows = sh.row_height.keys().chain(&sh.row_hidden).chain(&sh.row_breaks);
    for r in of_rows.chain(sh.print_title_rows.iter().map(|(_, b)| b)) {
        rows = rows.max(r + 1);
    }
    (rows.min(MAX_ROWS), cols.min(MAX_COLS))
}

/// The columns: runs of the same width and visibility become one element. Title columns repeat at
/// the left of each printed page; runs do not cross their edges
fn columns(sh: &Sheet, book: &Book, last_col: u32, st: &mut Styles, out: &mut String) {
    let key = |c: u32| {
        (sh.col_width_mm(c, &book.col_basis), sh.col_hidden.contains(&c), sh.col_breaks.contains(&c), sh.col_fmt.get(&c).or(sh.base_fmt.as_ref()))
    };
    let titles = sh.print_title_cols;
    let begins = |c: u32| titles.is_some_and(|(a, _)| a == c);
    let mut c = 0;
    while c < last_col {
        let k = key(c);
        let same = |x: &u32| key(*x) == k && within(titles, *x) == within(titles, c) && !begins(*x);
        let n = 1 + (c + 1..last_col).take_while(same).count() as u32;
        if begins(c) {
            out.push_str("<table:table-header-columns>");
        }
        column(out, st, k.0, k.1, k.2, k.3, n);
        if titles.is_some_and(|(_, b)| b == c + n - 1) {
            out.push_str("</table:table-header-columns>");
        }
        c += n;
    }
    if last_col < MAX_COLS {
        column(out, st, sh.col_width_mm(u32::MAX, &book.col_basis), false, false, None, MAX_COLS - last_col);
    }
}

/// The merged cells: the first cell of each to its numbers of rows and columns
fn merge_sizes(sh: &Sheet) -> HashMap<Pos, (u32, u32)> {
    sh.merges.iter().map(|(a, b)| (*a, (b.row - a.row + 1, b.col - a.col + 1))).collect()
}

struct Rows<'a> {
    sh: &'a Sheet,
    last_row: u32,
    last_col: u32,
    covered: std::collections::HashSet<Pos>,
    starts: HashMap<Pos, (u32, u32)>,
    extras: Extras,
    vals: Rules,
}

impl Rows<'_> {
    fn write(&self, st: &mut Styles, out: &mut String) {
        // Title rows repeat at the top of each printed page
        let titles = self.sh.print_title_rows;
        let events = self.events();
        let mut r = 0;
        while r < self.last_row {
            if titles.is_some_and(|(a, _)| a == r) {
                out.push_str("<table:table-header-rows>");
            }
            let cells = self.cells(r, st);
            let n = self.repeats(r, &cells, &events, st);
            let attrs = row_attrs(self.sh, r, st);
            let _ = write!(out, "<table:table-row{attrs}");
            if n > 1 {
                let _ = write!(out, r#" table:number-rows-repeated="{n}""#);
            }
            out.push('>');
            match cells {
                Some(x) => out.push_str(&x),
                None => {
                    let _ = write!(out, r#"<table:table-cell table:number-columns-repeated="{MAX_COLS}"/>"#);
                }
            }
            out.push_str("</table:table-row>");
            if titles.is_some_and(|(_, b)| b == r + n - 1) {
                out.push_str("</table:table-header-rows>");
            }
            r += n;
        }
        if self.last_row < MAX_ROWS {
            // The rows to the end take the sheet's default height when it has one
            let style = match self.sh.default_row_height {
                Some(h) => format!(r#" table:style-name="{}""#, st.row(h, true, false)),
                None => String::new(),
            };
            let _ = write!(
                out,
                r#"<table:table-row{style} table:number-rows-repeated="{}"><table:table-cell table:number-columns-repeated="{MAX_COLS}"/></table:table-row>"#,
                MAX_ROWS - self.last_row
            );
        }
    }

    fn cells(&self, r: u32, st: &mut Styles) -> Option<String> {
        row_cells(self.sh, r, self.last_col, &self.covered, &self.starts, &self.extras, &self.vals, st)
    }

    /// The rows where something starts or stops. A row that is not one of
    /// them is written the same as the row before it
    fn events(&self) -> std::collections::BTreeSet<u32> {
        let sh = self.sh;
        let cells = sh.cells.keys().chain(&self.covered).chain(self.extras.keys()).map(|p| p.row);
        let heights = sh.row_height.keys().chain(sh.row_height_auto.keys());
        let marks = heights.chain(&sh.row_hidden).chain(&sh.filter_hidden).chain(&sh.row_breaks).copied();
        let mut events: std::collections::BTreeSet<u32> = cells.chain(marks).flat_map(|x| [x, x + 1]).collect();
        events.extend(self.vals.iter().flat_map(|((a, b), _)| [a.row, b.row + 1]));
        events.extend(sh.print_title_rows.iter().flat_map(|(a, b)| [*a, b + 1]));
        events
    }

    /// The number of rows from `r` that are written once with a repeat count: rows with no cells
    /// of their own, written the same (empty, or only under a validation rule)
    fn repeats(&self, r: u32, cells: &Option<String>, events: &std::collections::BTreeSet<u32>, st: &mut Styles) -> u32 {
        let (sh, titles) = (self.sh, self.sh.print_title_rows);
        let no_cells = |x: u32| sh.cells.range(Pos::new(x, 0)..Pos::new(x + 1, 0)).next().is_none();
        if !no_cells(r) {
            return 1;
        }
        let mut x = r + 1;
        while x < self.last_row {
            if !events.contains(&x) {
                x = events.range(x..).next().copied().unwrap_or(self.last_row).min(self.last_row);
                continue;
            }
            let same = no_cells(x)
                && row_attrs(sh, x, st) == row_attrs(sh, r, st)
                && within(titles, x) == within(titles, r)
                && self.cells(x, st) == *cells
                && !titles.is_some_and(|(a, _)| a == x);
            if !same {
                break;
            }
            x += 1;
        }
        x - r
    }
}

/// Conditional formats, in LibreOffice's calcext extension: one
/// conditional-format per range, in the order of the rules
fn conditional(sh: &Sheet, st: &mut Styles, out: &mut String, rep: &mut WriteReport) {
    if sh.cond.is_empty() {
        return;
    }
    out.push_str("<calcext:conditional-formats>");
    // Neighbouring rules on the same range share one conditional-format:
    // LibreOffice draws a range's rules together only then
    for rules in sh.cond.chunk_by(|a, b| a.range == b.range) {
        let range = rules[0].range;
        let _ = write!(out, r#"<calcext:conditional-format calcext:target-range-address="{}">"#, esc(&address(sh, range)));
        let base = esc(&format!("{}.{}", quote_sheet(&sh.name), range.0.a1()));
        for rule in rules {
            condition(rule, &base, st, out, rep);
        }
        out.push_str("</calcext:conditional-format>");
    }
    out.push_str("</calcext:conditional-formats>");
}

fn condition(rule: &book::CondRule, base: &str, st: &mut Styles, out: &mut String, rep: &mut WriteReport) {
    // A bar or a scale with its own points (`Graded`) writes their types
    let (kind, points) = match &rule.kind {
        CondKind::Graded(b, v) => (&**b, v.clone()),
        k => (k, k.default_vos()),
    };
    let opts = &rule.look.opts;
    let hidden = if opts.hide_value { r#" calcext:show-value="false""# } else { "" };
    match kind {
        CondKind::Bar(c) => {
            let ends = entry(points.first(), None) + &entry(points.last(), None);
            data_bar(c, opts, hidden, &ends, out);
            // The border, the direction and the colours of the negative border have no place in ODF
            if opts.bar.as_ref().is_some_and(|x| {
                x.border || x.border_color.is_some() || x.neg_border_color.is_some() || x.neg_border_own || x.direction.is_some()
            }) {
                rep.note("conditional_formatting", 1);
            }
        }
        CondKind::Scale(lo, mid, hi) => {
            out.push_str("<calcext:color-scale>");
            out.push_str(&entry(points.first(), Some(lo)));
            if let Some(m) = mid {
                out.push_str(&entry(points.get(1), Some(m)));
            }
            out.push_str(&entry(points.last(), Some(hi)));
            out.push_str("</calcext:color-scale>");
        }
        CondKind::Icons(name) => {
            // The points of the rule (Excel's even shares unless the rule has its own)
            let _ = write!(out, r#"<calcext:icon-set calcext:icon-set-type="{}"{hidden}>"#, esc(name));
            // ODF has no reversed icon set
            if opts.reverse {
                rep.note("conditional_formatting", 1);
            }
            out.extend(points.iter().map(|v| entry(Some(v), None)));
            out.push_str("</calcext:icon-set>");
        }
        CondKind::More(CondMore::Period(per)) => {
            let style = st.cond_style(&rule.look);
            let _ = write!(out, r#"<calcext:date-is calcext:date="{}" calcext:style="{style}" calcext:base-cell-address="{base}"/>"#, date_is_name(*per));
        }
        kind => {
            if let Some(v) = super::super::cond::value_of(kind) {
                let style = st.cond_style(&rule.look);
                let _ = write!(
                    out,
                    r#"<calcext:condition calcext:apply-style-name="{style}" calcext:value="{}" calcext:base-cell-address="{base}"/>"#,
                    esc(&v)
                );
            }
        }
    }
}

/// A data bar. The lengths, the value, the gradient, the negative colour and the axis
/// have a place in ODF
fn data_bar(colour: &str, opts: &book::CondOpts, hidden: &str, ends: &str, out: &mut String) {
    let c = colour.to_ascii_lowercase();
    let ext = opts.bar.as_deref().cloned().unwrap_or_default();
    let neg = match (&ext.neg_fill, ext.neg_same_fill) {
        (Some(n), false) => n.to_ascii_lowercase(),
        _ => c.clone(),
    };
    let axis = match ext.axis.as_deref() {
        Some("automatic") => String::new(),
        a => format!(r#" calcext:axis-position="{}""#, a.unwrap_or("none")),
    };
    let axis_color = ext.axis_color.as_deref().unwrap_or("000000").to_ascii_lowercase();
    let gradient = if ext.solid { r#" calcext:gradient="false""# } else { "" };
    let (min, max) = (opts.min_len.unwrap_or(10), opts.max_len.unwrap_or(90));
    let _ = write!(
        out,
        r##"<calcext:data-bar{hidden}{gradient} calcext:min-length="{min}" calcext:max-length="{max}" calcext:negative-color="#{neg}"{axis} calcext:positive-color="#{c}" calcext:axis-color="#{axis_color}">{ends}</calcext:data-bar>"##
    );
}

/// A point of a bar or an icon set, or with a colour of a scale
fn entry(v: Option<&CondVo>, colour: Option<&str>) -> String {
    let kind = match v.map(|v| v.kind) {
        Some(CondVoKind::Min) | None => "minimum",
        Some(CondVoKind::Max) => "maximum",
        Some(CondVoKind::Num) => "number",
        Some(CondVoKind::Percent) => "percent",
        Some(CondVoKind::Formula) => "formula",
        Some(CondVoKind::Percentile) => "percentile",
    };
    let val = v.map(|v| esc(&v.val)).filter(|v| !v.is_empty()).unwrap_or_else(|| "0".into());
    match colour {
        Some(c) => format!(r##"<calcext:color-scale-entry calcext:value="{val}" calcext:type="{kind}" calcext:color="#{}"/>"##, c.to_ascii_lowercase()),
        None => format!(r#"<calcext:formatting-entry calcext:value="{val}" calcext:type="{kind}"/>"#),
    }
}

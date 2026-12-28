//! Reading the body of an ods (`content.xml`): the state between the elements, and what each
//! element does with it

use quick_xml::events::BytesEnd;

use super::*;

/// The other parts of the file, and the text of the part itself
pub(super) struct Given<'a> {
    pub xml: &'a str,
    pub styles: &'a Styles,
    pub cells: &'a CellStyles,
    pub pages: &'a super::super::page::Pages,
    pub drawing: &'a Drawing<'a>,
    /// The look of a cell with no style of its own: empty cells in this look are not kept
    pub plain: CellFormat,
}

/// The state of the reading: the sheet, the row and the cell that are open, and what waits for
/// the end of the sheet or of the file
#[derive(Default)]
pub(super) struct BodyReader {
    /// The first row inside `table:table-header-rows`: the print title rows
    header_rows_from: Option<u32>,
    /// The same for `table:table-header-columns`: the print title columns
    header_cols_from: Option<u32>,
    /// Names for the whole workbook, put on the sheet they point at once all sheets are read
    pending_names: Vec<(String, book::DefinedName)>,
    /// Names for a constant or a formula: (sheet, name, formula)
    raw_names: Vec<(Option<String>, String, String)>,
    /// Excel tables, kept by LibreOffice as named database ranges after the sheets: (sheet,
    /// table)
    pending_tables: Vec<(String, book::TableDef)>,
    in_db_range: bool,
    /// A column's default cell style, for cells that name none
    col_style: HashMap<u32, String>,
    rest_style: Option<String>,
    in_body: bool,
    sheet: Option<Sheet>,
    row: u32,
    col: u32,
    /// The row being read: its repeat count and the cells it got, so a repeated row with
    /// content can be copied
    row_repeat: u32,
    row_cells: Vec<(u32, Cell)>,
    cell: Option<Pending>,
    /// Text of the cell: paragraphs joined with line breaks
    text: String,
    paras: usize,
    /// The cell's text as runs (span style, text), and the spans open now
    runs: Vec<(Option<String>, String)>,
    spans: Vec<String>,
    depth_p: usize,
    /// A comment, picture or shape being read, and the cell it is anchored to (None: the page,
    /// inside `table:shapes`). Its paragraphs are its own, not the cell's
    cap: Option<(super::super::drawing::Capture, Option<Pos>)>,
    in_shapes: bool,
    /// Data validation: the rules by name, the one being read, the message being read in it
    /// (help?, shown, title, type, text, paragraphs), and the blocks of cells of this sheet
    /// that name a rule
    rules: HashMap<String, book::Validation>,
    rule_base: HashMap<String, book::Pos>,
    rule_now: Option<(String, book::Validation)>,
    msg: Option<(bool, bool, String, String, String, usize)>,
    val_cells: Vec<(String, (Pos, Pos))>,
    cond: condfmt::CondReader,
    /// Objects anchored to the page, placed on a cell once the sheet's columns and rows are
    /// known
    on_page: Vec<super::super::drawing::Capture>,
    /// Stacking order of the sheet's objects, the first at the bottom
    z: u32,
    null_date: Option<(i64, i64, i64)>,
}

impl BodyReader {
    pub fn new() -> Self {
        BodyReader { row_repeat: 1, ..Default::default() }
    }

    /// Inside a comment, a picture or a shape
    pub fn capturing(&self) -> bool {
        self.cap.is_some()
    }

    /// An event inside a comment, a picture or a shape. When its element has ended (at `to`) it
    /// is placed
    pub fn captured(&mut self, g: &Given<'_>, ev: &quick_xml::Result<Event<'_>>, to: usize, rep: &mut Report) {
        if let Some((c, _)) = self.cap.as_mut() {
            let done = match ev {
                Ok(e) => c.feed(e),
                Err(_) => true,
            };
            if done {
                let (mut c, at) = self.cap.take().expect("capturing");
                c.read_tree(&g.xml[c.raw_start..to]);
                // An embedded object (a chart) and a Fontwork shape are kept as written
                if c.object.is_some() || c.fontwork {
                    if let Some(sh) = self.sheet.as_mut() {
                        let raw = &g.xml[c.raw_start..to];
                        sh.kept_objects.push(g.drawing.keep(&c, raw, g.xml, at));
                    }
                    // A Fontwork shape is also shown, as plain text. The
                    // kept node is what is written (see `SheetShape::kept`)
                    if c.fontwork {
                        match (at, self.sheet.as_mut()) {
                            (Some(at), Some(sh)) => g.drawing.place(c, at, None, sh, &mut self.z, rep),
                            _ => self.on_page.push(c),
                        }
                    }
                    return;
                }
                match (at, self.sheet.as_mut()) {
                    (Some(at), Some(sh)) => g.drawing.place(c, at, None, sh, &mut self.z, rep),
                    _ => self.on_page.push(c),
                }
            }
        }
    }

    /// An element begins, or (`empty`) stands without content; it goes from `from` to `to`
    pub fn start(&mut self, g: &Given<'_>, e: &BytesStart<'_>, empty: bool, from: usize, to: usize, rep: &mut Report) {
        let name = e.name();
        let name = name.as_ref();
        if !self.in_body {
            if name == b"office:spreadsheet" {
                self.in_body = true;
            }
            return;
        }
        match name {
            b"table:null-date" => {
                self.null_date = attr(e, "table:date-value").and_then(|d| ymd(&d));
            }
            b"table:table" => self.sheet_start(e, g),
            // What a protected sheet allows; without this element
            // LibreOffice allows selecting cells and nothing else
            // (sc/source/filter/xml/xmlsubti.cxx)
            b"loext:table-protection" | b"table:table-protection" | b"officeooo:table-protection" => self.protection(e),
            b"table:table-column" => self.column(e, g),
            b"table:table-header-rows" if !empty => self.header_rows_from = Some(self.row),
            b"table:table-header-columns" if !empty => self.header_cols_from = Some(self.col),
            b"table:table-row" => self.row_start(e, empty, g),
            b"table:table-cell" | b"table:covered-table-cell" => self.cell_start(e, empty, name == b"table:covered-table-cell", g, rep),
            b"text:p" | b"text:h" if self.cell.is_some() => {
                if self.paras > 0 {
                    self.text.push('\n');
                    run_push(&mut self.runs, &[], "\n");
                }
                self.paras += 1;
                if !empty {
                    self.depth_p += 1;
                }
            }
            b"text:s" if self.depth_p > 0 => {
                let n = attr(e, "text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
                let sp: String = std::iter::repeat_n(' ', n).collect();
                self.text.push_str(&sp);
                run_push(&mut self.runs, &self.spans, &sp);
            }
            b"text:tab" if self.depth_p > 0 => {
                self.text.push('\t');
                run_push(&mut self.runs, &self.spans, "\t");
            }
            b"text:line-break" if self.depth_p > 0 => {
                self.text.push('\n');
                run_push(&mut self.runs, &self.spans, "\n");
            }
            b"text:span" if self.depth_p > 0 && !empty => self.spans.push(attr(e, "text:style-name").unwrap_or_default()),
            // A cell keeps one link; a place in the workbook is
            // written `#Sheet.A1` and kept as `#Sheet!A1`, as in an xlsx
            b"text:a" if self.depth_p > 0 => self.link(e),
            b"table:shapes" if !empty => self.in_shapes = true,
            // Comments, pictures, charts and shapes: read on their own,
            // their paragraphs kept out of the cell
            n if n == b"office:annotation" || n.starts_with(b"draw:") => self.object(e, empty, from, to, g, rep),
            b"table:named-range" => self.named(e, rep),
            b"table:named-expression" => self.named_expression(e, rep),
            // Data validation rules, kept by name until cells use them
            b"table:content-validation" => self.rule(e, empty, rep),
            b"table:help-message" | b"table:error-message" if self.rule_now.is_some() => self.message(e, empty, name == b"table:help-message"),
            b"text:p" if self.msg.is_some() => {
                if let Some(m) = self.msg.as_mut() {
                    if m.5 > 0 {
                        m.4.push('\n');
                    }
                    m.5 += 1;
                }
            }
            // Conditional formats (LibreOffice's calcext extension)
            n if n.starts_with(b"calcext:") => self.cond.start(e, empty, g.cells, self.sheet.as_mut(), rep),
            // A named range of data with filter buttons: an Excel
            // table as LibreOffice writes it. `__Anonymous_Sheet_DB__`
            // ranges hold a sheet's own autofilter, which the model
            // does not have
            b"table:database-range" => self.db_range(e, empty, rep),
            // Sorting and filter conditions kept with a range
            b"table:subtotal-rules" if self.in_db_range => {
                rep_note(rep, std::str::from_utf8(name).unwrap_or("?"));
            }
            b"table:data-pilot-tables"
            | b"table:table-row-group"
            | b"table:table-column-group" => {
                rep_note(rep, std::str::from_utf8(name).unwrap_or("?"));
            }
            _ => {}
        }
    }

    /// Text between elements
    pub fn text(&mut self, t: quick_xml::events::BytesText<'_>) {
        if let Some(m) = self.msg.as_mut() {
            m.4.push_str(&t.unescape().unwrap_or_default());
        }
        if self.depth_p > 0 {
            let t = t.unescape().unwrap_or_default();
            self.text.push_str(&t);
            run_push(&mut self.runs, &self.spans, &t);
        }
    }

    /// An element ends
    pub fn end(&mut self, g: &Given<'_>, e: &BytesEnd<'_>, rep: &mut Report, book: &mut Book) {
        match e.name().as_ref() {
            b"table:shapes" => self.in_shapes = false,
            b"table:help-message" | b"table:error-message" => close_msg(&mut self.msg, &mut self.rule_now),
            b"table:content-validation" => {
                if let Some((name, rule)) = self.rule_now.take() {
                    self.rules.insert(name, rule);
                }
            }
            n if n.starts_with(b"calcext:") => self.cond.end(n, self.sheet.as_mut(), rep),
            b"text:p" | b"text:h" if self.depth_p > 0 => self.depth_p -= 1,
            b"text:span" if self.depth_p > 0 => {
                self.spans.pop();
            }
            b"table:table-cell" | b"table:covered-table-cell" => self.cell_end(g),
            b"table:table-row" => self.row_end(),
            b"table:table-header-columns" => {
                if let (Some(from), Some(sh)) = (self.header_cols_from.take(), self.sheet.as_mut()) {
                    if self.col > from {
                        sh.print_title_cols = Some((from, self.col - 1));
                    }
                }
            }
            b"table:table-header-rows" => {
                if let (Some(from), Some(sh)) = (self.header_rows_from.take(), self.sheet.as_mut()) {
                    if self.row > from {
                        sh.print_title_rows = Some((from, self.row - 1));
                    }
                }
            }
            b"table:table" => self.sheet_end(g, rep, book),
            b"table:database-range" => self.in_db_range = false,
            _ => {}
        }
    }

    /// All sheets are read: the names, tables and filters go to theirs
    pub fn finish(self, xml: &str, rep: &mut Report, book: &mut Book) {
        for (on, n) in self.pending_names {
            match book.sheets.iter_mut().find(|s| s.name == on) {
                Some(sh) => sh.names.push(n),
                None => rep_note(rep, "table:named-range"),
            }
        }
        let names = self
            .raw_names
            .into_iter()
            .map(|(on, name, body)| book::RawName { name, sheet: on.and_then(|n| book.sheets.iter().position(|s| s.name == n)), body })
            .collect();
        book::keep_raw_names(book, names);
        for (on, t) in self.pending_tables {
            match book.sheets.iter_mut().find(|s| s.name == on) {
                Some(sh) => sh.tables.push(t),
                None => rep_note(rep, "table:database-range"),
            }
        }
        // The filter and the sort of the database ranges
        for d in super::super::filter::parse(xml) {
            let Some(sh) = book.sheets.iter_mut().find(|s| s.name == d.sheet) else { continue };
            // Rows a filter hides are the filter's: `table:visibility="filter"` is read as
            // `filter_hidden` already; a file that marks them `collapse` keeps them manual
            if d.name.starts_with("__Anonymous_Sheet_DB__") {
                sh.filter = Some(d.filter);
            } else if sh.tables.iter().any(|t| t.name == d.name) {
                sh.table_filters.insert(d.name, d.filter);
            }
        }
        if self.null_date == Some((1904, 1, 1)) {
            book.date1904 = true;
        }
    }

    /// A sheet begins
    fn sheet_start(&mut self, e: &BytesStart<'_>, g: &Given<'_>) {
        let mut sh = Sheet::new(&attr(e, "table:name").unwrap_or_default());
        if let Some(st) = attr(e, "table:style-name") {
            sh.hidden = g.styles.hidden_tables.contains(&st);
            sh.rtl = g.styles.rtl_tables.contains(&st);
            if let Some(m) = g.styles.table_master.get(&st) {
                g.pages.apply(m, &mut sh);
            }
        }
        if let Some(v) = attr(e, "table:print-ranges") {
            sh.print_areas = super::super::page::print_ranges(&v);
        }
        // A password is not kept: the model protects without one
        sh.protected = attr(e, "table:protected").as_deref() == Some("true");
        // The password key of the protection (SHA-256 or SHA-1 of the password)
        sh.protect_key = attr(e, "table:protection-key").map(|k| book::ProtectKey {
            xlsx: Vec::new(),
            ods: Some((k, attr(e, "table:protection-key-digest-algorithm").unwrap_or_else(|| "http://www.w3.org/2000/09/xmldsig#sha1".into()))),
        });
        self.sheet = Some(sh);
        self.row = 0;
        self.col = 0;
        self.col_style.clear();
        self.rest_style = None;
    }

    /// What a protected sheet allows; without this element LibreOffice allows selecting cells
    /// and nothing else (sc/source/filter/xml/xmlsubti.cxx)
    fn protection(&mut self, e: &BytesStart<'_>) {
        if let Some(sh) = self.sheet.as_mut() {
            let on = |k: &str| {
                ["loext", "table", "officeooo"].iter().any(|ns| attr(e, &format!("{ns}:{k}")).as_deref() == Some("true"))
            };
            let a = &mut sh.protect_allow;
            a.select_locked = on("select-protected-cells");
            a.select_unlocked = on("select-unprotected-cells");
            a.insert_cols = on("insert-columns");
            a.insert_rows = on("insert-rows");
            a.delete_cols = on("delete-columns");
            a.delete_rows = on("delete-rows");
        }
    }

    /// A column, or several of one look
    fn column(&mut self, e: &BytesStart<'_>, g: &Given<'_>) {
        if let Some(sh) = self.sheet.as_mut() {
            let n = repeat(e, "table:number-columns-repeated");
            let cs = attr(e, "table:style-name");
            if cs.as_ref().is_some_and(|s| g.styles.col_break.contains(s)) {
                sh.col_breaks.push(self.col);
            }
            let w = cs.and_then(|s| g.styles.col_mm.get(&s).copied());
            let hidden = attr(e, "table:visibility").is_some_and(|v| v != "visible");
            let dstyle = attr(e, "table:default-cell-style-name");
            if n > SPREAD_LIMIT {
                self.rest_style = dstyle.clone();
                if let Some(w) = w {
                    sh.default_col_mm.get_or_insert(w);
                }
            } else {
                for c in self.col..self.col + n {
                    if let Some(d) = &dstyle {
                        self.col_style.insert(c, d.clone());
                    }
                    if let Some(w) = w {
                        sh.col_mm.insert(c, w);
                    }
                    if hidden {
                        sh.col_hidden.insert(c);
                    }
                }
            }
            self.col = self.col.saturating_add(n);
        }
    }

    /// A row begins
    fn row_start(&mut self, e: &BytesStart<'_>, empty: bool, g: &Given<'_>) {
        self.col = 0;
        self.row_repeat = repeat(e, "table:number-rows-repeated");
        self.row_cells.clear();
        if let Some(sh) = self.sheet.as_mut() {
            let rs = attr(e, "table:style-name");
            // A repeated row with a break is one break at its
            // first row: LibreOffice writes rows with breaks
            // one by one
            if rs.as_ref().is_some_and(|s| g.styles.row_break.contains(s)) {
                sh.row_breaks.push(self.row);
            }
            let h = rs.and_then(|s| g.styles.row_pt.get(&s).copied());
            let vis = attr(e, "table:visibility");
            // The rows to the end of the sheet are not spread
            // out; their height is the sheet's default, as with
            // the columns
            if self.row_repeat > SPREAD_LIMIT {
                if let Some((pt, _)) = h {
                    sh.default_row_height.get_or_insert(pt);
                }
            } else {
                for rr in self.row..self.row + self.row_repeat {
                    if let Some((pt, optimal)) = h {
                        sh.row_height.insert(rr, pt);
                        if optimal {
                            sh.row_height_auto.insert(rr, pt);
                        }
                    }
                    match vis.as_deref() {
                        Some("collapse") => {
                            sh.row_hidden.insert(rr);
                        }
                        Some("filter") => {
                            sh.filter_hidden.insert(rr);
                        }
                        _ => {}
                    }
                }
            }
        }
        if empty {
            self.row = self.row.saturating_add(self.row_repeat);
        }
    }

    /// A cell begins
    fn cell_start(&mut self, e: &BytesStart<'_>, empty: bool, covered: bool, g: &Given<'_>, rep: &mut Report) {
        // The cells a validation rule covers, as a block
        if let Some(v) = attr(e, "table:content-validation-name") {
            let n = repeat(e, "table:number-columns-repeated");
            let rows = self.row_repeat.min(MAX_ROW - self.row);
            self.val_cells.push((v, (Pos::new(self.row, self.col), Pos::new(self.row + rows - 1, self.col + n - 1))));
        }
        let style = attr(e, "table:style-name")
            .or_else(|| self.col_style.get(&self.col).cloned())
            .or_else(|| self.rest_style.clone().filter(|_| !self.col_style.contains_key(&self.col)));
        let fmt = style.map(|s| g.cells.format(&s));
        let mut p = start_cell(e, covered, self.null_date, rep);
        if let Some(f) = fmt {
            if p.cell.fmt.number_format.is_some() && f.number_format.is_none() {
                // Keep the placeholder date or time format
                let keep = p.cell.fmt.number_format.take();
                p.cell.fmt = CellFormat { number_format: keep, ..f };
            } else {
                p.cell.fmt = f;
            }
            // The last row of the sheet, written on its own after the empty rest,
            // only repeats the styles of the columns
            if p.cell.fmt != g.plain && self.row + self.row_repeat < MAX_ROW {
                p.styled = true;
            }
        }
        if empty {
            finish_cell(p, self.row, &mut self.col, &mut self.row_cells, self.sheet.as_mut());
        } else {
            self.cell = Some(p);
            self.text.clear();
            self.runs.clear();
            self.spans.clear();
            self.paras = 0;
        }
    }

    /// A cell keeps one link; a place in the workbook is written `#Sheet.A1` and kept as
    /// `#Sheet!A1`, as in an xlsx
    fn link(&mut self, e: &BytesStart<'_>) {
        if let (Some(p), Some(h)) = (self.cell.as_mut(), attr(e, "xlink:href")) {
            if p.link.is_none() {
                p.tip = attr(e, "office:title").filter(|t| !t.is_empty());
                p.link = Some(match h.strip_prefix('#').and_then(|l| super::super::write::split_place(l, '.')) {
                    Some((on, at)) => format!("#{on}!{at}"),
                    None => h,
                });
            }
        }
    }

    /// Comments, pictures, charts and shapes: read on their own, their paragraphs kept out of
    /// the cell
    fn object(&mut self, e: &BytesStart<'_>, empty: bool, from: usize, to: usize, g: &Given<'_>, rep: &mut Report) {
        if let Some(mut c) = super::super::drawing::Capture::start(e) {
            c.raw_start = from;
            let at = (!self.in_shapes).then(|| Pos::new(self.row, self.col));
            if empty {
                c.read_tree(&g.xml[from..to]);
                match (at, self.sheet.as_mut()) {
                    (Some(at), Some(sh)) => g.drawing.place(c, at, None, sh, &mut self.z, rep),
                    _ => self.on_page.push(c),
                }
            } else {
                self.cap = Some((c, at));
            }
        }
    }

    /// A name for a range of cells
    fn named(&mut self, e: &BytesStart<'_>, rep: &mut Report) {
        let nm = attr(e, "table:name").unwrap_or_default();
        let addr = attr(e, "table:cell-range-address").unwrap_or_default();
        // Print areas and title rows come from their own
        // attributes; LibreOffice also writes them as names
        if !nm.starts_with("_xlnm.") {
            let own = self.sheet.as_ref().map(|s| s.name.clone());
            match name_target(&addr, attr(e, "table:base-cell-address").as_deref(), own.as_deref()) {
                // The model holds one block of cells, and a name of a sheet on that sheet only. It
                // reads a range without any `$` as an absolute one. The rest is kept as a formula
                Some((on, range))
                    if !is_cells(&range.replace('$', "")) || !range.contains('$') || own.as_ref().is_some_and(|o| *o != on) =>
                {
                    self.raw_names.push((own, nm, format!("{}!{range}", book::quote_sheet(&on))));
                }
                Some((on, range)) => {
                    let whole = range.matches('$').count() == 2 * range.split(':').count();
                    let range = if whole { range.replace('$', "") } else { range };
                    let n = book::DefinedName { name: nm, range, scoped: own.is_some() };
                    match self.sheet.as_mut() {
                        Some(sh) => sh.names.push(n),
                        None => self.pending_names.push((on, n)),
                    }
                }
                None => rep_note(rep, "table:named-range"),
            }
        }
    }

    /// A name for a constant or a formula. The sheets are numbered when all of them are read
    fn named_expression(&mut self, e: &BytesStart<'_>, rep: &mut Report) {
        let nm = attr(e, "table:name").unwrap_or_default();
        if nm.starts_with("_xlnm.") {
            return;
        }
        let to_a1 = super::super::formula::to_a1;
        // LibreOffice writes the expression without the `of:=` of a formula
        let body = attr(e, "table:expression").and_then(|x| to_a1(&x).or_else(|| to_a1(&format!("of:={x}"))));
        let (_, base) = base_cell(attr(e, "table:base-cell-address").as_deref());
        let body = body.map(|b| match book::offset_refs(&b, -(base.row as i64), -(base.col as i64)) {
            moved if moved.matches("#REF!").count() == b.matches("#REF!").count() => moved,
            _ => b,
        });
        match body {
            Some(body) if !nm.is_empty() && !body.trim().is_empty() => {
                let on = self.sheet.as_ref().map(|s| s.name.clone());
                self.raw_names.push((on, nm, body));
            }
            _ => rep_note(rep, "table:named-expression"),
        }
    }

    /// Data validation rules, kept by name until cells use them
    fn rule(&mut self, e: &BytesStart<'_>, empty: bool, rep: &mut Report) {
        let name = attr(e, "table:name").unwrap_or_default();
        let parsed = attr(e, "table:condition").as_deref().and_then(super::super::valid::parse);
        if parsed.is_none() && attr(e, "table:condition").is_some() {
            rep_note(rep, "table:content-validation");
        }
        let (kind, op, f1, f2) = parsed.unwrap_or_default();
        // The cell the relative references of the condition are written for
        let base = attr(e, "table:base-cell-address").and_then(|a| {
            let one = a.rsplit('.').next().unwrap_or_default().replace('$', "");
            book::Pos::parse(&one)
        });
        if let Some(p) = base {
            self.rule_base.insert(name.clone(), p);
        }
        let rule = book::Validation {
            range: Default::default(),
            formula: f1,
            kind,
            op,
            formula2: f2,
            input_msg: None,
            error_msg: None,
            allow_blank: attr(e, "table:allow-empty-cell").as_deref() != Some("false"),
            hide_arrow: attr(e, "table:display-list").as_deref() == Some("none"),
        };
        if empty {
            self.rules.insert(name, rule);
        } else {
            self.rule_now = Some((name, rule));
        }
    }

    /// The message of a data validation rule
    fn message(&mut self, e: &BytesStart<'_>, empty: bool, help: bool) {
        let shown = attr(e, "table:display").as_deref() != Some("false");
        let title = attr(e, "table:title").unwrap_or_default();
        let kind = attr(e, "table:message-type").unwrap_or_else(|| "stop".into());
        self.msg = Some((help, shown, title, kind, String::new(), 0));
        if empty {
            close_msg(&mut self.msg, &mut self.rule_now);
        }
    }

    /// A named range of data with filter buttons: an Excel table as LibreOffice writes it.
    /// `__Anonymous_Sheet_DB__` ranges hold a sheet's own autofilter, which the model does not
    /// have
    fn db_range(&mut self, e: &BytesStart<'_>, empty: bool, rep: &mut Report) {
        let name = attr(e, "table:name").unwrap_or_default();
        let range = attr(e, "table:target-range-address").and_then(|a| named_range(&a));
        match range {
            Some((on, r)) if !name.starts_with("__Anonymous_Sheet_DB__") => {
                let (a, b) = r.split_once(':').unwrap_or((&r, &r));
                if let (Some(a), Some(b)) = (Pos::parse(a), Pos::parse(b)) {
                    let t = book::TableDef {
                        name,
                        a,
                        b,
                        header: attr(e, "table:contains-header").as_deref() != Some("false"),
                        filter: attr(e, "table:display-filter-buttons").as_deref() == Some("true"),
                        ..Default::default()
                    };
                    self.pending_tables.push((on, t));
                }
            }
            // A sheet's own AutoFilter: read apart (`filter::parse`)
            _ if name.starts_with("__Anonymous_Sheet_DB__") => {}
            _ => rep_note(rep, "table:database-range"),
        }
        self.in_db_range = !empty;
    }

    /// A cell ends: its text and the looks in it
    fn cell_end(&mut self, g: &Given<'_>) {
        if let Some(mut p) = self.cell.take() {
            if self.paras > 0 {
                fill_text(&mut p, &self.text);
            }
            if self.runs.iter().any(|(st, _)| st.is_some()) {
                // Neighbouring runs that look the same are one run:
                // two text styles may say the same thing
                let mut merged: Vec<book::RichRun> = Vec::new();
                for (st, t) in self.runs.drain(..) {
                    let r = match st {
                        Some(st) => g.cells.run(&st, t),
                        None => book::RichRun { text: t, ..Default::default() },
                    };
                    // A line break has no look of its own: it goes
                    // with the run before it
                    let only_breaks = r.text.chars().all(|c| c == '\n');
                    match merged.last_mut() {
                        Some(last) if only_breaks || same_look(last, &r) => last.text.push_str(&r.text),
                        _ => merged.push(r),
                    }
                }
                if merged.iter().any(|r| !same_look(r, &book::RichRun::default())) {
                    p.runs = Some(merged);
                }
            }
            finish_cell(p, self.row, &mut self.col, &mut self.row_cells, self.sheet.as_mut());
        }
    }

    /// A row ends
    fn row_end(&mut self) {
        // A repeated row with content is copied to every row it covers
        if let Some(sh) = self.sheet.as_mut() {
            // Rows that only carry styles are not copied past
            // the limit for styled cells, for the same reason
            let content = self.row_cells.iter().any(|(_, c)| c.formula.is_some() || !c.value.is_empty());
            let copies = if content {
                self.row_repeat.min(SPREAD_LIMIT)
            } else if self.row_repeat > STYLE_SPREAD_LIMIT {
                1
            } else {
                self.row_repeat
            };
            for k in 1..copies {
                for (c, cl) in &self.row_cells {
                    sh.set(Pos::new(self.row + k, *c), cl.clone());
                }
            }
        }
        self.row = self.row.saturating_add(self.row_repeat);
    }

    /// A sheet ends: what waited for all its cells is put on it
    fn sheet_end(&mut self, g: &Given<'_>, rep: &mut Report, book: &mut Book) {
        if let Some(sh) = self.sheet.as_mut() {
            for c in self.on_page.drain(..) {
                let (x, y, _, _) = c.rect_mm();
                let (at, ox, oy) = super::super::drawing::cell_at(sh, &book.col_basis, x, y);
                g.drawing.place(c, at, Some((ox, oy)), sh, &mut self.z, rep);
            }
        }
        self.z = 0;
        if let Some(sh) = self.sheet.as_mut() {
            for (name, range) in merge_blocks(std::mem::take(&mut self.val_cells)) {
                match self.rules.get(&name) {
                    Some(rule) => {
                        // Without a base cell the references are left as they are
                        let p = self.rule_base.get(&name).copied().unwrap_or(range.0);
                        sh.validations.push(book::Validation { range: (p, p), ..rule.clone() }.at(range))
                    }
                    None => rep_note(rep, "table:content-validation-name"),
                }
            }
        }
        // The default cell style of a column is the look of the column
        if let Some(sh) = self.sheet.as_mut() {
            for (c, name) in &self.col_style {
                let f = g.cells.format(name);
                if f != g.plain {
                    sh.col_fmt.insert(*c, f);
                }
            }
        }
        if let Some(sh) = self.sheet.take() {
            book.sheets.push(sh);
        }
    }
}

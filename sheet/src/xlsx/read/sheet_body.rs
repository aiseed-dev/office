//! Reads the XML of a worksheet: its cells, rows and columns, and how it is shown and printed.
use super::*;
use quick_xml::events::BytesStart;

/// Elements of a sheet part that keep their start and end form when nothing is between them
/// (cells, rows, texts and formulas carry state from the one to the other)
const SHEET_TEXT_ELEMENTS: &[&[u8]] = &[
    b"c", b"row", b"f", b"v", b"t", b"is", b"rPh", b"sheetData", b"worksheet", b"sheetView",
    b"sheetViews", b"customSheetView", b"oddHeader", b"oddFooter", b"evenHeader", b"evenFooter",
    b"firstHeader", b"firstFooter", b"headerFooter", b"rowBreaks", b"colBreaks",
];

/// The attributes that hold the password of a protected sheet or range
const PASSWORD: [&str; 5] = ["algorithmName", "hashValue", "saltValue", "spinCount", "password"];

pub(in crate::xlsx) fn parse_sheet(xml: &str, shared: &[String], rubies: &[Option<String>],
               runs: &[Vec<book::RichRun>],
               styles: &[book::CellFormat], name: &str, rep: &mut Report) -> Sheet {
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    let mut s = SheetReader {
        shared, rubies, runs, styles, rep,
        sh: Sheet::new(name),
        cell: Default::default(),
        masters: Default::default(),
        in_v: false, in_f: false, in_is: false, in_t: false,
        hf_side: None,
        in_col_breaks: false,
        in_custom_view: false,
        fit_to_page: false,
    };
    let mut buf = Vec::new();
    loop {
        match next_leaf(&mut r, &mut buf, SHEET_TEXT_ELEMENTS) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => s.start(&e, local(e.name().as_ref())),
            Ok(Event::Empty(e)) => s.empty(&e, local(e.name().as_ref())),
            Ok(Event::Text(t)) => s.text(&t.unescape().unwrap_or_default()),
            Ok(Event::End(e)) => s.end(local(e.name().as_ref())),
            _ => {}
        }
        buf.clear();
    }
    s.finish()
}

/// The cell that is open
#[derive(Default)]
struct Open {
    pos: Option<Pos>,
    /// `t`: what the value is
    kind: String,
    value: String,
    formula: String,
    /// The number of its format in `cellXfs`
    style: Option<usize>,
    /// The number of its shared formula, when the cell holds the text of it, and when it only
    /// names it
    master_of: Option<String>,
    shares: Option<String>,
}

struct SheetReader<'a> {
    shared: &'a [String],
    rubies: &'a [Option<String>],
    runs: &'a [Vec<book::RichRun>],
    styles: &'a [book::CellFormat],
    rep: &'a mut Report,
    sh: Sheet,
    cell: Open,
    /// Shared formulas (18.3.1.40): the master (`<f t="shared" ref=".." si="N">text</f>`) keeps the
    /// text, the cells that share it have `<f t="shared" si="N"/>` and get the text moved by
    /// the distance from the master
    masters: std::collections::HashMap<String, (Pos, String)>,
    in_v: bool,
    in_f: bool,
    in_is: bool,
    /// Inside the `<t>` of an inline string: the blanks at its ends belong to the text
    in_t: bool,
    /// The header or footer that is open, by the name of its element
    hf_side: Option<Vec<u8>>,
    /// Inside `<colBreaks>`, not `<rowBreaks>`: their `<brk>` look the same
    in_col_breaks: bool,
    /// Inside `<customSheetView>`. It has a `<pane>` too, of a view that somebody stored: not the
    /// frozen panes of now
    in_custom_view: bool,
    /// The sheet is fitted to pages (`<pageSetUpPr fitToPage="1"/>`). Without it `fitToWidth` and
    /// `fitToHeight` of `pageSetup` do not count. `sheetPr` stands before `pageSetup`
    fit_to_page: bool,
}

fn on(e: &BytesStart, k: &str) -> bool {
    matches!(attr(e, k).as_deref(), Some("1") | Some("true"))
}

fn number<T: std::str::FromStr>(e: &BytesStart, k: &str) -> Option<T> {
    attr(e, k).and_then(|v| v.parse().ok())
}

/// The named attributes that the element has, as they are written
fn as_written(e: &BytesStart, names: &[&str]) -> Vec<(String, String)> {
    names.iter().filter_map(|n| attr(e, n).map(|v| (n.to_string(), v))).collect()
}

/// The cells
impl SheetReader<'_> {
    fn start(&mut self, e: &BytesStart, n: &[u8]) {
        match n {
            b"c" => self.open_cell(e),
            b"v" => self.in_v = true,
            b"f" => self.open_formula(e),
            b"is" => self.in_is = true,
            b"t" => self.in_t = self.in_is,
            b"oddHeader" | b"oddFooter" | b"evenHeader" | b"evenFooter" | b"firstHeader" | b"firstFooter" => {
                self.hf_side = Some(n.to_vec());
            }
            // The switches for other headers on even pages and on the first one
            b"headerFooter" => {
                self.sh.hf_diff_odd_even = on(e, "differentOddEven");
                self.sh.hf_diff_first = on(e, "differentFirst");
                let off = |k: &str| matches!(attr(e, k).as_deref(), Some("0" | "false"));
                self.sh.hf_fixed = off("scaleWithDoc");
                self.sh.hf_own_margins = off("alignWithMargins");
            }
            b"customSheetView" => self.in_custom_view = true,
            _ => self.property(e, n),
        }
    }

    fn empty(&mut self, e: &BytesStart, n: &[u8]) {
        match n {
            b"c" => self.cell_without_value(e),
            b"f" => {
                if attr(e, "t").as_deref() == Some("shared") {
                    self.cell.shares = attr(e, "si");
                }
            }
            b"v" | b"is" | b"t" | b"headerFooter" | b"customSheetView" => {}
            _ => self.property(e, n),
        }
    }

    fn text(&mut self, s: &str) {
        if let Some(side) = &self.hf_side {
            let sh = &mut self.sh;
            let place = match side.as_slice() {
                b"oddHeader" => &mut sh.header,
                b"oddFooter" => &mut sh.footer,
                b"evenHeader" => &mut sh.header_even,
                b"evenFooter" => &mut sh.footer_even,
                b"firstHeader" => &mut sh.header_first,
                _ => &mut sh.footer_first,
            };
            if !s.is_empty() {
                *place = Some(s.to_string());
            }
        } else if self.in_is && !self.in_t {
            // The blanks between the tags of <is> are no text
        } else if self.in_f {
            self.cell.formula.push_str(s);
        } else if self.in_v || self.in_is {
            self.cell.value.push_str(s);
        }
    }

    fn end(&mut self, n: &[u8]) {
        match n {
            b"c" => self.close_cell(),
            b"v" => self.in_v = false,
            b"f" => {
                self.in_f = false;
                if let (Some(si), Some(p)) = (self.cell.master_of.take(), self.cell.pos) {
                    if !self.cell.formula.is_empty() {
                        self.masters.insert(si, (p, self.cell.formula.clone()));
                    }
                }
            }
            b"is" => self.in_is = false,
            b"t" => self.in_t = false,
            b"oddHeader" | b"oddFooter" | b"evenHeader" | b"evenFooter" | b"firstHeader" | b"firstFooter" => self.hf_side = None,
            b"customSheetView" => self.in_custom_view = false,
            _ => {}
        }
    }

    fn open_cell(&mut self, e: &BytesStart) {
        // The four attributes are taken in one pass (the first of each name counts)
        let (mut a_r, mut a_t, mut a_ph, mut a_s) = (None, None, None, None);
        for a in e.attributes().flatten() {
            let slot = match local(a.key.as_ref()) {
                b"r" => &mut a_r,
                b"t" => &mut a_t,
                b"ph" => &mut a_ph,
                b"s" => &mut a_s,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(String::from_utf8_lossy(&a.value).to_string());
            }
        }
        let c = &mut self.cell;
        c.pos = a_r.and_then(|s| Pos::parse(&s));
        saw_cell(&mut self.sh, c.pos);
        c.kind = a_t.unwrap_or_default();
        if let (Some(p), Some("1" | "true")) = (c.pos, a_ph.as_deref()) {
            self.sh.phonetic_show.insert(p);
        }
        // A cell without `s` has format 0 (ECMA-376 18.3.1.4, the default of `s`);
        // it is noted when format 0 has a look (41 of 57 templates of Excel align the text in it)
        c.style = a_s
            .and_then(|s| s.parse::<usize>().ok())
            .or_else(|| self.styles.first().is_some_and(|f| !f.is_plain()).then_some(0));
        c.value.clear();
        c.formula.clear();
        c.master_of = None;
        c.shares = None;
    }

    fn open_formula(&mut self, e: &BytesStart) {
        self.in_f = true;
        let kind = attr(e, "t");
        self.cell.master_of = attr(e, "si").filter(|_| kind.as_deref() == Some("shared"));
        // An array formula of old (Ctrl+Shift+Enter): **the person decides its range**, not the
        // formula, so the range is noted
        if let (Some("array"), Some(p), Some(r)) = (kind.as_deref(), self.cell.pos, attr(e, "ref")) {
            let mut ends = r.split(':').map(Pos::parse);
            if let Some(a) = ends.next().flatten() {
                let b = ends.next().flatten().unwrap_or(a);
                self.sh.cse.insert(p, (b.row.saturating_sub(a.row) + 1, b.col.saturating_sub(a.col) + 1));
            }
        }
    }

    /// `<c r="B2" s="5"/>`: a cell with a format alone is a border or a colour of a form, so
    /// it is kept
    fn cell_without_value(&mut self, e: &BytesStart) {
        self.cell.pos = None;
        let p = attr(e, "r").and_then(|s| Pos::parse(&s));
        saw_cell(&mut self.sh, p);
        let (Some(p), si) = (p, number::<usize>(e, "s").unwrap_or(0)) else { return };
        let fmt = self.styles.get(si).cloned().unwrap_or_default();
        if !fmt.is_plain() {
            self.put(p, Cell { formula: None, value: Value::Empty, fmt }, Some(si));
        } else if self.sh.col_xf.contains_key(&p.col) || self.sh.row_xf.contains_key(&p.row) || self.styles.first().is_some_and(|f| !f.is_plain()) {
            // A cell of its own with no look in a column or row that has one:
            // it stays, as it hides the look of the line
            self.sh.cells.insert(p, Cell::default());
        }
    }

    /// Puts a cell in the sheet. The number of its format in the file is noted, for a save
    fn put(&mut self, p: Pos, cell: Cell, style: Option<usize>) {
        self.rep.cells += 1;
        self.sh.set(p, cell);
        if let Some(si) = style {
            self.sh.style_of.insert(p, si as u32);
        }
    }

    fn close_cell(&mut self) {
        let Some(p) = self.cell.pos.take() else { return };
        if self.cell.formula.is_empty() {
            if let Some((m, text)) = self.cell.shares.take().and_then(|si| self.masters.get(&si)) {
                let by = |to: u32, from: u32| i64::from(to) - i64::from(from);
                self.cell.formula = book::offset_refs(text, by(p.row, m.row), by(p.col, m.col));
            }
        }
        let v = &self.cell.value;
        let value = match self.cell.kind.as_str() {
            "s" => match v.trim().parse::<usize>() {
                Ok(i) => self.shared_string(p, i),
                Err(_) => Value::Empty,
            },
            "b" => Value::Bool(v.trim() == "1"),
            "e" => Value::Error(v.trim().to_string()),
            // Blanks at the ends of an inline string stay (xml:space="preserve")
            "str" | "inlineStr" => Value::Text(xstring(v)),
            _ => match v.trim() {
                "" => Value::Empty,
                t => t.parse::<f64>().map_or_else(|_| Value::Text(t.to_string()), Value::Number),
            },
        };
        let style = self.cell.style;
        let cell = Cell {
            formula: (!self.cell.formula.is_empty()).then(|| self.cell.formula.clone()),
            value,
            fmt: style.and_then(|i| self.styles.get(i).cloned()).unwrap_or_default(),
        };
        // **A cell with borders alone** means something in a form too
        if cell.formula.is_some() || !cell.value.is_empty() || !cell.fmt.is_plain() {
            self.put(p, cell, style);
        }
    }

    /// The text number `i` of the workbook. Its phonetic guide and its formats go to the cell
    fn shared_string(&mut self, p: Pos, i: usize) -> Value {
        let sh = &mut self.sh;
        if let Some(Some(r)) = self.rubies.get(i) {
            let mut parts = r.splitn(3, '\u{0}');
            let mut part = || parts.next().filter(|x| !x.is_empty());
            if let Some(reading) = part() {
                sh.phonetics.insert(p, reading.to_string());
            }
            if let Some(seg) = part() {
                sh.phonetic_seg.insert(p, seg.to_string());
            }
            // The settings of the string (`phoneticPr`): font, type, alignment
            if let Some(pr) = part() {
                let mut a = pr.split('\t');
                sh.phonetic_look.insert(p, book::PhoneticLook {
                    font_id: a.next().and_then(|v| v.parse::<u32>().ok()),
                    kind: a.next().and_then(book::PhoneticType::from_xml).unwrap_or_default(),
                    align: a.next().and_then(book::GuideAlign::from_xml).unwrap_or_default(),
                    font: None,
                });
            }
        }
        if let Some(rs) = self.runs.get(i).filter(|rs| !rs.is_empty()) {
            sh.rich_runs.insert(p, rs.clone());
        }
        self.shared.get(i).cloned().map_or(Value::Empty, Value::Text)
    }
}

/// The rows and columns, the view, the protection and the page setup
impl SheetReader<'_> {
    fn property(&mut self, e: &BytesStart, n: &[u8]) {
        let sh = &mut self.sh;
        match n {
            // (`<row r="71" ht="23.1" customHeight="1"/>`: an empty row with a height)
            b"row" => row_height(e, sh),
            b"col" => col_width(e, sh),
            b"mergeCell" => merge(e, sh),
            b"sheetView" => sheet_view(e, sh),
            b"pane" if !self.in_custom_view => pane(e, sh),
            // The height of the rows and the width of the columns that state none
            b"sheetFormatPr" => {
                sh.default_row_height = number(e, "defaultRowHeight");
                sh.default_col_xlsx = sh.default_col_xlsx.or_else(|| number(e, "defaultColWidth"));
                sh.base_col_xlsx = number(e, "baseColWidth");
            }
            b"sheetCalcPr" => sh.full_calc_on_load = on(e, "fullCalcOnLoad"),
            // The size as the writer states it (`A1:CN46`). `Sheet::size` takes the larger one of
            // this and the real one
            b"dimension" => {
                let end = attr(e, "ref").and_then(|r| r.rsplit(':').next().and_then(Pos::parse));
                sh.dim = end.map(|p| (p.row + 1, p.col + 1)).or(sh.dim);
            }
            // The colour of the sheet tab. A theme colour is resolved when the theme is known
            // (`resolve_theme_colours`)
            b"tabColor" => {
                let theme = || attr(e, "theme").map(|t| format!("theme:{t}:{}", attr(e, "tint").unwrap_or_default()));
                sh.tab_color = attr(e, "rgb").or_else(theme);
            }
            b"rowBreaks" => self.in_col_breaks = false,
            b"colBreaks" => self.in_col_breaks = true,
            b"brk" => {
                let breaks = if self.in_col_breaks { &mut sh.col_breaks } else { &mut sh.row_breaks };
                breaks.extend(number::<u32>(e, "id"));
            }
            b"pageSetUpPr" if !self.in_custom_view => self.fit_to_page = on(e, "fitToPage"),
            b"pageSetup" => {
                sh.landscape = attr(e, "orientation").as_deref() == Some("landscape");
                sh.paper_size = number(e, "paperSize");
                sh.print_scale = number(e, "scale");
                // Excel uses `scale` when the sheet is not fitted to pages, also when the numbers
                // of pages are there. 0 pages means that this side is not fitted
                if self.fit_to_page {
                    let pages = |k: &str| attr(e, k).map_or(Some(1), |v| v.parse::<u32>().ok().filter(|v| *v > 0));
                    sh.fit_to_w = pages("fitToWidth");
                    sh.fit_to_h = pages("fitToHeight");
                }
            }
            b"printOptions" => {
                sh.print_gridlines = on(e, "gridLines");
                sh.print_headings = on(e, "headings");
                sh.h_centered = on(e, "horizontalCentered");
                sh.v_centered = on(e, "verticalCentered");
            }
            b"pageMargins" => {
                let mm = |k: &str| number::<f32>(e, k).map(|inch| inch * 25.4);
                if let (Some(l), Some(r), Some(t), Some(b)) = (mm("left"), mm("right"), mm("top"), mm("bottom")) {
                    sh.margins_mm = Some((l, r, t, b));
                }
                if let (Some(h), Some(f)) = (mm("header"), mm("footer")) {
                    sh.hf_margins_mm = Some((h, f));
                }
            }
            b"protectedRange" => {
                if let Some(sq) = attr(e, "sqref") {
                    let name = attr(e, "name").unwrap_or_default();
                    // The password hash of a range is kept as written
                    let mut key = as_written(e, &PASSWORD);
                    key.extend(as_written(e, &["securityDescriptor"]));
                    if !key.is_empty() {
                        sh.protect_range_keys.insert(name.clone(), key);
                    }
                    sh.protect_ranges.push((name, sq));
                }
            }
            b"sheetProtection" => protection(e, sh),
            _ => {}
        }
    }

    fn finish(self) -> Sheet {
        let mut sh = self.sh;
        // A sheet without `pageMargins` is printed with Excel's normal margins.
        // ECMA-376 Part 1, 18.3.1.62 makes the element optional and gives no
        // value for its absence (only an example of 0.7in, 0.75in and 0.3in),
        // so the margins Excel uses are taken: Excel set an xlsx written without
        // the element 0.7in from the left edge (2026-10-12, Excel 16.0.20430 on
        // Windows 11), where the paper default put it at 20mm
        sh.margins_mm.get_or_insert((0.7 * 25.4, 0.7 * 25.4, 0.75 * 25.4, 0.75 * 25.4));
        sh.hf_margins_mm.get_or_insert((0.3 * 25.4, 0.3 * 25.4));
        // The format of a whole column or row, as the app edits it. The number of the file's `xf`
        // stays in `col_xf` and `row_xf`, so that a line nobody changed is written back as it was
        let look = |x: u32| self.styles.get(x as usize).filter(|f| !f.is_plain()).cloned();
        for (c, x) in &sh.col_xf {
            if let Some(f) = look(*x) {
                sh.col_fmt.insert(*c, f);
            }
        }
        for (r, x) in &sh.row_xf {
            if let Some(f) = look(*x) {
                sh.row_fmt.insert(*r, f);
            }
        }
        // A column without a style of its own has format 0 (18.3.1.13, the default of `style`)
        sh.base_fmt = look(0);
        sh
    }
}

/// The protection of the sheet. xlsx states what is **forbidden** (`formatCells="1"`), the model
/// what is allowed. Without the attribute selecting is allowed and the rest forbidden, as
/// Excel sets it when a sheet is protected
fn protection(e: &BytesStart, sh: &mut Sheet) {
    let is = |k: &str, absent: bool| match attr(e, k).as_deref() {
        Some("0" | "false") => false,
        Some(_) => true,
        None => absent,
    };
    // (some programs write sheet="0" for a sheet that is not protected)
    sh.protected = is("sheet", true);
    // The password hash is kept as written (18.3.1.85)
    let key = as_written(e, &PASSWORD);
    sh.protect_key = (!key.is_empty()).then_some(book::ProtectKey { xlsx: key, ods: None });
    let a = &mut sh.protect_allow;
    a.select_locked = !is("selectLockedCells", false);
    a.select_unlocked = !is("selectUnlockedCells", false);
    for (allowed, k) in [
        (&mut a.objects, "objects"),
        (&mut a.format_cells, "formatCells"),
        (&mut a.format_cols, "formatColumns"),
        (&mut a.format_rows, "formatRows"),
        (&mut a.insert_cols, "insertColumns"),
        (&mut a.insert_rows, "insertRows"),
        (&mut a.insert_links, "insertHyperlinks"),
        (&mut a.delete_cols, "deleteColumns"),
        (&mut a.delete_rows, "deleteRows"),
        (&mut a.sort, "sort"),
        (&mut a.autofilter, "autoFilter"),
        (&mut a.pivot, "pivotTables"),
    ] {
        *allowed = !is(k, true);
    }
}

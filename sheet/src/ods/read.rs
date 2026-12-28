//! Read an ods into the engine's workbook.
//!
//! First step (2026-10-02, DESIGN "決め: ODF を先にする"): sheets, values,
//! formulas, merged cells, column widths, row heights and hidden rows and
//! columns. Cell formatting (fonts, fills, borders, number formats) comes
//! next; until then date and time cells get a plain date or time format so
//! they are not shown as serial numbers. Everything else in the file is
//! counted in the [`Report`] by element name, never dropped in silence.

use std::collections::HashMap;
use std::io::{Read, Seek};

use book::{Book, Cell, CellFormat, Pos, Sheet, Value};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::styles::CellStyles;
use crate::xlsx::Report;

mod body;
mod condfmt;

/// Rows and columns past this are not spread out one by one. LibreOffice
/// writes the empty rest of a sheet as one repeated row or column
/// (`number-rows-repeated="1048000"`)
const SPREAD_LIMIT: u32 = 4096;

/// Empty cells that only carry a style are spread out up to this many
const STYLE_SPREAD_LIMIT: u32 = 1024;

pub fn read<R: Read + Seek>(src: R) -> Result<(Book, Report), String> {
    let mut zip = zip::ZipArchive::new(src).map_err(|e| format!("zipを開けません: {e}"))?;
    crate::zip_guard(&mut zip)?;
    let mut mimetype = String::new();
    if let Ok(mut f) = zip.by_name("mimetype") {
        let _ = f.read_to_string(&mut mimetype);
    }
    // An `.ots` (the template type, ODF 1.3 part 3, 3.1) holds the same content and styles
    if !mimetype.is_empty()
        && !matches!(
            mimetype.trim(),
            "application/vnd.oasis.opendocument.spreadsheet" | "application/vnd.oasis.opendocument.spreadsheet-template"
        )
    {
        return Err(format!("表計算の文書ではありません({})", mimetype.trim()));
    }
    let mut content = String::new();
    zip.by_name("content.xml")
        .map_err(|_| "content.xml がありません".to_string())?
        .read_to_string(&mut content)
        .map_err(|e| format!("content.xml を読めません: {e}"))?;
    let mut styles_xml = String::new();
    if let Ok(mut f) = zip.by_name("styles.xml") {
        let _ = f.read_to_string(&mut styles_xml);
    }
    let mut rep = Report::default();
    // Macros are never run and never written: said when the file is opened
    let macro_parts = {
        let mut manifest = String::new();
        if let Ok(mut f) = zip.by_name("META-INF/manifest.xml") {
            let _ = f.read_to_string(&mut manifest);
        }
        let names: Vec<String> = zip.file_names().map(str::to_string).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        book::macros::odf(&names, &[&manifest, &content, &styles_xml])
    };
    if !macro_parts.is_empty() {
        rep.unsupported.push(("macros".to_string(), macro_parts.len()));
    }
    let styles = Styles::parse(&content);
    let cells = CellStyles::parse(&styles_xml, &content);
    let base = cells
        .default_font()
        .map(|(font, pt)| super::page::HfLook { font: Some(font), size: Some(pt.round() as u32), ..Default::default() })
        .unwrap_or_default();
    let pages = super::page::Pages::parse(&styles_xml, base);
    let graphics = super::drawing::GraphicStyles::parse(&styles_xml, &content);
    // Pictures by their path in the package (`Pictures/1000….png`)
    let names: Vec<String> = zip.file_names().filter(|n| n.starts_with("Pictures/")).map(str::to_string).collect();
    let mut pictures: HashMap<String, Vec<u8>> = HashMap::new();
    for n in names {
        if let Ok(mut f) = zip.by_name(&n) {
            let mut data = Vec::new();
            if f.read_to_end(&mut data).is_ok() {
                pictures.insert(n, data);
            }
        }
    }
    // Embedded objects (charts): their folders and stand-in pictures, with
    // the media types the manifest gives them
    let names: Vec<String> =
        zip.file_names().filter(|n| n.starts_with("Object") || n.starts_with("ObjectReplacements/")).map(str::to_string).collect();
    let mut objects: HashMap<String, Vec<u8>> = HashMap::new();
    for n in names {
        if let Ok(mut f) = zip.by_name(&n) {
            let mut data = Vec::new();
            if f.read_to_end(&mut data).is_ok() {
                objects.insert(n, data);
            }
        }
    }
    let mut manifest = String::new();
    if let Ok(mut f) = zip.by_name("META-INF/manifest.xml") {
        let _ = f.read_to_string(&mut manifest);
    }
    let media = manifest_types(&manifest);
    let drawing = Drawing { pictures: &pictures, graphics: &graphics, objects: &objects, media: &media };
    let mut book = Book::new();
    book.macro_parts = macro_parts;
    book.sheets.clear();
    book.default_font = cells.default_font();
    book.print_as_libreoffice = true;
    parse_body(&content, &styles, &cells, &pages, &drawing, &mut book, &mut rep);
    let mut settings = String::new();
    if let Ok(mut f) = zip.by_name("settings.xml") {
        let _ = f.read_to_string(&mut settings);
    }
    let mut frozen = super::settings::parse(&settings);
    for sh in &mut book.sheets {
        sh.freeze = frozen.remove(&sh.name);
        sh.mark_spills();
    }
    if book.sheets.is_empty() {
        book.sheets.push(Sheet::new("Sheet1"));
    }
    rep.sheets = book.sheets.len();
    rep.cells = book.sheets.iter().map(|s| s.cells.len()).sum();
    Ok((book, rep))
}

/// An attribute by its qualified name (`table:name`). ODF files always use
/// these prefixes for these namespaces, and LibreOffice writes them so
pub(super) fn attr(e: &BytesStart, want: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        (a.key.as_ref() == want.as_bytes())
            .then(|| a.unescape_value().map(|v| v.to_string()).unwrap_or_default())
    })
}

/// The automatic styles of content.xml that this step needs: widths of
/// column styles, heights of row styles, and whether a table style hides
/// the sheet
#[derive(Default)]
struct Styles {
    col_mm: HashMap<String, f32>,
    /// (height in pt, optimal = the height follows the content)
    row_pt: HashMap<String, (f32, bool)>,
    /// Row and column styles that start a new page (`fo:break-before="page"`)
    row_break: std::collections::HashSet<String>,
    col_break: std::collections::HashSet<String>,
    hidden_tables: Vec<String>,
    /// Table styles that lay the sheet out right to left
    rtl_tables: Vec<String>,
    /// table style → the master page that holds its page settings
    table_master: HashMap<String, String>,
}

impl Styles {
    fn parse(xml: &str) -> Styles {
        let mut s = Styles::default();
        let mut r = Reader::from_str(xml);
        let mut cur: Option<(String, String)> = None; // (name, family)
        loop {
            match r.read_event() {
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match e.name().as_ref() {
                    b"style:style" => {
                        let name = attr(&e, "style:name").unwrap_or_default();
                        if let Some(m) = attr(&e, "style:master-page-name") {
                            s.table_master.insert(name.clone(), m);
                        }
                        cur = Some((name, attr(&e, "style:family").unwrap_or_default()));
                    }
                    b"style:table-column-properties" => {
                        if let (Some((name, _)), Some("page")) = (&cur, attr(&e, "fo:break-before").as_deref()) {
                            s.col_break.insert(name.clone());
                        }
                        if let (Some((name, _)), Some(w)) = (&cur, attr(&e, "style:column-width")) {
                            if let Some(mm) = length_mm(&w) {
                                s.col_mm.insert(name.clone(), mm);
                            }
                        }
                    }
                    b"style:table-row-properties" => {
                        if let (Some((name, _)), Some("page")) = (&cur, attr(&e, "fo:break-before").as_deref()) {
                            s.row_break.insert(name.clone());
                        }
                        if let (Some((name, _)), Some(h)) = (&cur, attr(&e, "style:row-height")) {
                            if let Some(mm) = length_mm(&h) {
                                let optimal = attr(&e, "style:use-optimal-row-height").as_deref() == Some("true");
                                s.row_pt.insert(name.clone(), (mm / 25.4 * 72.0, optimal));
                            }
                        }
                    }
                    b"style:table-properties" => {
                        if let Some((name, _)) = &cur {
                            if attr(&e, "table:display").as_deref() == Some("false") {
                                s.hidden_tables.push(name.clone());
                            }
                            if attr(&e, "style:writing-mode").is_some_and(|w| w.starts_with("rl")) {
                                s.rtl_tables.push(name.clone());
                            }
                        }
                    }
                    b"office:body" => break,
                    _ => {}
                },
                Ok(Event::End(e)) if e.name().as_ref() == b"style:style" => cur = None,
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
        s
    }
}

/// An ODF length (`2.258cm`, `0.1665in`, `12pt`, `5mm`) in millimetres
pub(crate) fn length_mm(v: &str) -> Option<f32> {
    let v = v.trim();
    let split = v.find(|c: char| c.is_ascii_alphabetic())?;
    let n: f32 = v[..split].parse().ok()?;
    let mm = match &v[split..] {
        "mm" => n,
        "cm" => n * 10.0,
        "in" => n * 25.4,
        "pt" => n * 25.4 / 72.0,
        "pc" => n * 25.4 / 6.0,
        "px" => n * 25.4 / 96.0,
        _ => return None,
    };
    Some(mm)
}

/// One cell as it is being read: the cell, and how far it spreads
struct Pending {
    cell: Cell,
    repeat: u32,
    span: (u32, u32),
    /// Rows and columns of an array formula (ODF 19.683, 19.684)
    matrix: Option<(u32, u32)>,
    /// The formula spills: its range follows the answer (our own mark, `write::SPILL_MARK`)
    spills: bool,
    has_content: bool,
    /// Formatted differently from a plain cell: kept even when empty
    styled: bool,
    /// Runs with their own look inside the cell (`text:span`), when any
    runs: Option<Vec<book::RichRun>>,
    /// The target of the first link in the cell's text (`text:a`)
    link: Option<String>,
    /// The ScreenTip of the link (`office:title`)
    tip: Option<String>,
}

fn same_look(a: &book::RichRun, b: &book::RichRun) -> bool {
    (&a.font, a.size_pt, a.bold, a.italic, &a.color, a.vert, a.underline, a.strike)
        == (&b.font, b.size_pt, b.bold, b.italic, &b.color, b.vert, b.underline, b.strike)
}

/// Text added to the cell, also kept as runs under the span style it sits in
fn run_push(runs: &mut Vec<(Option<String>, String)>, spans: &[String], s: &str) {
    let style = spans.last().filter(|x| !x.is_empty()).cloned();
    match runs.last_mut() {
        Some((st, t)) if *st == style => t.push_str(s),
        _ => runs.push((style, s.to_string())),
    }
}

/// What drawing objects need while they are read
struct Drawing<'a> {
    pictures: &'a HashMap<String, Vec<u8>>,
    graphics: &'a super::drawing::GraphicStyles,
    objects: &'a HashMap<String, Vec<u8>>,
    /// package path → media type, from the manifest
    media: &'a HashMap<String, String>,
}

/// The manifest's media types by path
fn manifest_types(xml: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut r = Reader::from_str(xml);
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.name().as_ref() == b"manifest:file-entry" => {
                if let (Some(p), Some(t)) = (attr(&e, "manifest:full-path"), attr(&e, "manifest:media-type")) {
                    out.insert(p, t);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

impl Drawing<'_> {
    /// An embedded object (a chart) kept as written, with its files
    fn keep(&self, c: &super::drawing::Capture, raw: &str, xml: &str, at: Option<Pos>) -> book::KeptObject {
        let (folder, stand_in) = c.object_paths();
        let mut files = Vec::new();
        if let Some(folder) = &folder {
            let dir = format!("{folder}/");
            if let Some(t) = self.media.get(&dir) {
                files.push((dir.clone(), Vec::new(), t.clone()));
            }
            let mut inside: Vec<&String> = self.objects.keys().filter(|k| k.starts_with(&dir)).collect();
            inside.sort();
            for k in inside {
                let t = self.media.get(k).cloned().unwrap_or_else(|| "text/xml".into());
                files.push((k.clone(), self.objects[k].clone(), t));
            }
        }
        if let Some(img) = stand_in.filter(|p| self.objects.contains_key(p)) {
            let t = self.media.get(&img).cloned().unwrap_or_default();
            files.push((img.clone(), self.objects[&img].clone(), t));
        }
        let raw = declare_namespaces(raw, xml);
        let styles = style_defs(xml, &raw);
        book::KeptObject { at, xml: raw, files, styles }
    }

    /// Put a finished object on its sheet
    fn place(&self, c: super::drawing::Capture, at: Pos, offset: Option<(f32, f32)>, sh: &mut Sheet, z: &mut u32, rep: &mut Report) {
        use super::drawing::Drawn;
        *z += 1;
        match c.finish(at, offset, self.pictures, self.graphics, *z) {
            Drawn::Comment(t) => {
                sh.comments.insert(at, t);
            }
            Drawn::Image(i) => sh.images.push(i),
            Drawn::Shape(s) => sh.shapes.push(*s),
            Drawn::Other(what) => rep_note(rep, &what),
        }
    }
}

fn parse_body(
    xml: &str,
    styles: &Styles,
    cells: &CellStyles,
    pages: &super::page::Pages,
    drawing: &Drawing,
    book: &mut Book,
    rep: &mut Report,
) {
    let g = body::Given { xml, styles, cells, pages, drawing, plain: cells.format("Default") };
    let mut b = body::BodyReader::new();
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    loop {
        let from = r.buffer_position() as usize;
        let ev = r.read_event();
        let to = r.buffer_position() as usize;
        if b.capturing() {
            b.captured(&g, &ev, to, rep);
            if !matches!(ev, Ok(Event::Eof) | Err(_)) {
                continue;
            }
        }
        match ev {
            Ok(Event::Start(ref e)) => b.start(&g, e, false, from, to, rep),
            Ok(Event::Empty(ref e)) => b.start(&g, e, true, from, to, rep),
            Ok(Event::Text(t)) => b.text(t),
            Ok(Event::End(ref e)) if e.name().as_ref() == b"office:spreadsheet" => break,
            Ok(Event::End(ref e)) => b.end(&g, e, rep, book),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    b.finish(xml, rep, book);
}

/// `S.A1:S.C8` of a database range → (sheet, first cell, last cell)
pub(super) fn filter_range(addr: &str) -> Option<(String, Pos, Pos)> {
    let (sheet, r) = named_range(addr)?;
    let (a, b) = r.split_once(':').unwrap_or((&r, &r));
    Some((sheet, Pos::parse(a)?, Pos::parse(b)?))
}

/// `$出納帳.$A$1:.$F$19` → (sheet, `A1:F19`). Only one cell or one block
/// of cells, as the model's names hold
fn named_range(addr: &str) -> Option<(String, String)> {
    let (sheet, r) = place(addr)?;
    let plain = r.replace('$', "");
    is_cells(&plain).then_some((sheet?, plain))
}

/// One cell or one block of cells
fn is_cells(r: &str) -> bool {
    r.split(':').count() <= 2 && r.split(':').all(|p| Pos::parse(p).is_some())
}

/// The sheet of an address, when it names one, and the rest with the `$` of the file
fn place(addr: &str) -> Option<(Option<String>, String)> {
    let a1 = super::formula::to_a1(&format!("of:=[{addr}]"))?;
    let Some((sheet, r)) = a1.rsplit_once('!') else { return Some((None, a1)) };
    let sheet = match sheet.strip_prefix('\'').and_then(|q| q.strip_suffix('\'')) {
        Some(q) => q.replace("''", "'"),
        None => sheet.to_string(),
    };
    Some((Some(sheet), r.to_string()))
}

/// The base cell of a name: its sheet and its place
fn base_cell(addr: Option<&str>) -> (Option<String>, Pos) {
    addr.and_then(named_range).and_then(|(s, r)| Some((Some(s), Pos::parse(&r)?))).unwrap_or((None, Pos::new(0, 0)))
}

/// What a name stands for: the sheet and the cells, whole columns or rows. A part without `$`
/// counts from the base cell in the file and from A1 in the model, past the edge of the sheet to
/// its other end. An address without a sheet is on the sheet `own` or on that of the base cell
fn name_target(addr: &str, base: Option<&str>, own: Option<&str>) -> Option<(String, String)> {
    let (sheet, r) = place(addr)?;
    let (base_sheet, base) = base_cell(base);
    let part = |p: &str| -> Option<String> {
        let (col_abs, p) = p.strip_prefix('$').map_or((false, p), |x| (true, x));
        let letters = p.chars().take_while(char::is_ascii_alphabetic).count();
        let (col, row) = p.split_at(letters);
        // `$4` is a whole row: its `$` was taken as that of a column
        let (row_abs, row) = row.strip_prefix('$').map_or((letters == 0 && col_abs, row), |x| (true, x));
        let mut out = String::new();
        if !col.is_empty() {
            let c = Pos::parse(&format!("{col}1"))?.col;
            let c = if col_abs { c } else { (c + 16_384 - base.col) % 16_384 };
            let a1 = Pos::new(0, c).a1();
            out = format!("{}{}", if col_abs { "$" } else { "" }, &a1[..a1.len() - 1]);
        }
        if !row.is_empty() {
            let n: u32 = row.parse().ok().filter(|n| (1..=MAX_ROW).contains(n))?;
            let n = if row_abs { n - 1 } else { (n - 1 + MAX_ROW - base.row) % MAX_ROW };
            out.push_str(&format!("{}{}", if row_abs { "$" } else { "" }, n + 1));
        }
        (!out.is_empty()).then_some(out)
    };
    let parts: Option<Vec<String>> = r.split(':').map(part).collect();
    let parts = parts.filter(|p| p.len() <= 2)?;
    Some((sheet.or(own.map(String::from)).or(base_sheet)?, parts.join(":")))
}

/// The last row index of a sheet
const MAX_ROW: u32 = 1_048_576;

/// Finish the message being read into the rule
fn close_msg(msg: &mut Option<(bool, bool, String, String, String, usize)>, rule: &mut Option<(String, book::Validation)>) {
    let (Some((help, _shown, title, kind, text, _)), Some((_, r))) = (msg.take(), rule.as_mut()) else { return };
    // As the xlsx reader: a message is kept only when it says something
    if title.is_empty() && text.is_empty() {
        return;
    }
    if help {
        r.input_msg = Some((title, text));
    } else {
        r.error_msg = Some((kind, title, text));
    }
}

/// Blocks of cells under each rule name, joined where they touch: first
/// along rows, then the same columns down. In the order the names came
fn merge_blocks(cells: Vec<(String, (Pos, Pos))>) -> Vec<(String, (Pos, Pos))> {
    let mut names: Vec<String> = Vec::new();
    for (n, _) in &cells {
        if !names.contains(n) {
            names.push(n.clone());
        }
    }
    let mut out = Vec::new();
    for n in names {
        let mut b: Vec<(Pos, Pos)> = cells.iter().filter(|(m, _)| *m == n).map(|(_, r)| *r).collect();
        b.sort_by_key(|(a, c)| (a.row, c.row, a.col));
        let mut across: Vec<(Pos, Pos)> = Vec::new();
        for r in b {
            match across.last_mut() {
                Some(last) if last.0.row == r.0.row && last.1.row == r.1.row && last.1.col + 1 == r.0.col => last.1.col = r.1.col,
                _ => across.push(r),
            }
        }
        across.sort_by_key(|(a, c)| (a.col, c.col, a.row));
        let mut down: Vec<(Pos, Pos)> = Vec::new();
        for r in across {
            match down.last_mut() {
                Some(last) if last.0.col == r.0.col && last.1.col == r.1.col && last.1.row + 1 == r.0.row => last.1.row = r.1.row,
                _ => down.push(r),
            }
        }
        down.sort_by_key(|(a, _)| (a.row, a.col));
        out.extend(down.into_iter().map(|r| (n.clone(), r)));
    }
    out
}

fn repeat(e: &BytesStart, key: &str) -> u32 {
    attr(e, key).and_then(|v| v.parse::<u32>().ok()).filter(|n| *n > 0).unwrap_or(1)
}

/// The first tag of a kept object with the namespaces it uses and does not
/// declare itself, taken from the root element of `xml`. Without them the
/// node would not be well-formed in a file that does not declare them
fn declare_namespaces(raw: &str, xml: &str) -> String {
    let Some(root_at) = xml.find("<office:document-content") else { return raw.to_string() };
    let root = &xml[root_at..root_at + xml[root_at..].find('>').unwrap_or(0)];
    let Some(tag_end) = raw.find('>') else { return raw.to_string() };
    let first = &raw[..tag_end];
    let mut add = String::new();
    for (i, _) in root.match_indices(" xmlns:") {
        let rest = &root[i + 7..];
        let (Some(eq), Some(q)) = (rest.find("=\""), rest.find("=\"")) else { continue };
        let prefix = &rest[..eq];
        let Some(len) = rest[q + 2..].find('"') else { continue };
        let uri = &rest[q + 2..q + 2 + len];
        let declared = first.contains(&format!(" xmlns:{prefix}="));
        let used = raw.contains(&format!("<{prefix}:")) || raw.contains(&format!(" {prefix}:"));
        if used && !declared {
            add.push_str(&format!(" xmlns:{prefix}=\"{uri}\""));
        }
    }
    if add.is_empty() {
        return raw.to_string();
    }
    let at = if first.ends_with('/') { tag_end - 1 } else { tag_end };
    format!("{}{add}{}", &raw[..at], &raw[at..])
}

/// The automatic styles (`<style:style style:name="…">`) of `xml` that `raw`
/// names by `draw:style-name`, `text:style-name` and the like, as written
fn style_defs(xml: &str, raw: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    for (i, _) in raw.match_indices("style-name=\"") {
        let rest = &raw[i + 12..];
        if let Some(end) = rest.find('"') {
            if !names.contains(&&rest[..end]) {
                names.push(&rest[..end]);
            }
        }
    }
    let mut out = String::new();
    for n in names {
        let key = format!("<style:style style:name=\"{n}\"");
        let Some(s) = xml.find(&key) else { continue };
        let Some(tag_end) = xml[s..].find('>').map(|e| s + e) else { continue };
        let end = if xml[..tag_end].ends_with('/') {
            tag_end + 1
        } else {
            match xml[tag_end..].find("</style:style>") {
                Some(e) => tag_end + e + "</style:style>".len(),
                None => continue,
            }
        };
        out.push_str(&xml[s..end]);
    }
    out
}

fn rep_note(rep: &mut Report, n: &str) {
    match rep.unsupported.iter_mut().find(|(x, _)| x == n) {
        Some(e) => e.1 += 1,
        None => rep.unsupported.push((n.to_string(), 1)),
    }
}

fn start_cell(e: &BytesStart, covered: bool, null_date: Option<(i64, i64, i64)>, rep: &mut Report) -> Pending {
    let repeat = repeat(e, "table:number-columns-repeated");
    let span = (
        attr(e, "table:number-rows-spanned").and_then(|v| v.parse().ok()).unwrap_or(1u32),
        attr(e, "table:number-columns-spanned").and_then(|v| v.parse().ok()).unwrap_or(1u32),
    );
    let mut cell = Cell::default();
    let mut has_content = false;
    if covered {
        return Pending { cell, repeat, span: (1, 1), matrix: None, spills: false, has_content, styled: false, runs: None, link: None, tip: None };
    }
    if let Some(f) = attr(e, "table:formula") {
        match super::formula::to_a1(&f) {
            Some(a1) => {
                cell.formula = Some(a1);
                has_content = true;
            }
            None => rep_note(rep, "table:formula(読めない書き方)"),
        }
    }
    let vt = attr(e, "office:value-type");
    let ext = attr(e, "calcext:value-type");
    let mut fmt = CellFormat::default();
    match vt.as_deref() {
        Some("float") | Some("percentage") | Some("currency") => {
            if let Some(v) = attr(e, "office:value").and_then(|v| v.parse::<f64>().ok()) {
                cell.value = Value::Number(v);
                has_content = true;
            }
        }
        Some("date") => {
            if let Some((serial, has_time)) = attr(e, "office:date-value").and_then(|d| date_serial(&d, null_date)) {
                cell.value = Value::Number(serial);
                // Placeholder until number styles are read
                fmt.number_format = Some(if has_time { "yyyy/m/d h:mm" } else { "yyyy/m/d" }.into());
                has_content = true;
            }
        }
        Some("time") => {
            if let Some(d) = attr(e, "office:time-value").and_then(|t| duration_days(&t)) {
                cell.value = Value::Number(d);
                fmt.number_format = Some("[h]:mm:ss".into());
                has_content = true;
            }
        }
        Some("boolean") => {
            if let Some(b) = attr(e, "office:boolean-value") {
                cell.value = Value::Bool(b == "true");
                has_content = true;
            }
        }
        Some("string") => {
            // The text is usually in the paragraphs, filled in later; a
            // formula's empty string has no paragraph and stays ""
            cell.value = Value::Text(attr(e, "office:string-value").unwrap_or_default());
            has_content = true;
        }
        _ => {}
    }
    if ext.as_deref() == Some("error") {
        // Filled from the cell's text when the paragraphs arrive
        cell.value = Value::Error(String::new());
        has_content = true;
    }
    cell.fmt = fmt;
    let size = |n| attr(e, n).and_then(|v| v.parse::<u32>().ok()).filter(|&n| n > 0);
    let matrix = size("table:number-matrix-rows-spanned").zip(size("table:number-matrix-columns-spanned")).filter(|_| cell.formula.is_some());
    let spills = attr(e, "ow:spill").as_deref() == Some("true");
    Pending { cell, repeat, span, matrix, spills, has_content, styled: false, runs: None, link: None, tip: None }
}

/// The paragraphs of a cell: the value of a string cell, or of an error
fn fill_text(p: &mut Pending, text: &str) {
    match &p.cell.value {
        Value::Error(_) => p.cell.value = Value::Error(text.to_string()),
        Value::Text(t) if t.is_empty() => p.cell.value = Value::Text(text.to_string()),
        Value::Text(_) => {}
        // A string cell keeps its text only in the paragraphs
        Value::Empty if !text.is_empty() => {
            p.cell.value = Value::Text(text.to_string());
            p.has_content = true;
        }
        _ => {}
    }
}

fn finish_cell(p: Pending, row: u32, col: &mut u32, row_cells: &mut Vec<(u32, Cell)>, sheet: Option<&mut Sheet>) {
    let Some(sh) = sheet else {
        *col = col.saturating_add(p.repeat);
        return;
    };
    if p.span.0 > 1 || p.span.1 > 1 {
        sh.merges.push((Pos::new(row, *col), Pos::new(row + p.span.0 - 1, *col + p.span.1 - 1)));
    }
    if let Some(size) = p.matrix {
        let to = if p.spills { &mut sh.spills } else { &mut sh.cse };
        to.insert(Pos::new(row, *col), size);
    }
    // A styled empty cell repeated this far is the style of the rest of the
    // row, not cells someone formatted; it is not spread out
    if p.has_content || (p.styled && p.repeat <= STYLE_SPREAD_LIMIT) {
        for k in 0..p.repeat.min(SPREAD_LIMIT) {
            sh.set(Pos::new(row, *col + k), p.cell.clone());
            row_cells.push((*col + k, p.cell.clone()));
            if let Some(r) = &p.runs {
                sh.rich_runs.insert(Pos::new(row, *col + k), r.clone());
            }
            if let Some(l) = &p.link {
                sh.links.insert(Pos::new(row, *col + k), l.clone());
                if let Some(t) = &p.tip {
                    sh.link_tips.insert(Pos::new(row, *col + k), t.clone());
                }
            }
        }
    }
    *col = col.saturating_add(p.repeat);
}

fn ymd(d: &str) -> Option<(i64, i64, i64)> {
    let date = d.split('T').next()?;
    let mut it = date.split('-');
    let y = it.next()?.parse().ok()?;
    let m = it.next()?.parse().ok()?;
    let dd = it.next()?.parse().ok()?;
    Some((y, m, dd))
}

/// `2026-08-04` or `2026-08-04T13:30:00.5` as a serial number counted from
/// the workbook's null date (1899-12-30 when the file names none). The flag
/// says whether there was a time part
fn date_serial(d: &str, null_date: Option<(i64, i64, i64)>) -> Option<(f64, bool)> {
    let (y, m, dd) = ymd(d)?;
    let (ny, nm, nd) = null_date.unwrap_or((1899, 12, 30));
    let days = book::calc::date_serial(y, m, dd) - book::calc::date_serial(ny, nm, nd);
    let mut serial = days as f64;
    let mut has_time = false;
    if let Some(t) = d.split('T').nth(1) {
        let mut it = t.split(':');
        let h: f64 = it.next()?.parse().ok()?;
        let mi: f64 = it.next().unwrap_or("0").parse().ok()?;
        let s: f64 = it.next().unwrap_or("0").trim_end_matches('Z').parse().ok()?;
        let frac = (h * 3600.0 + mi * 60.0 + s) / 86400.0;
        has_time = frac > 0.0;
        serial += frac;
    }
    Some((serial, has_time))
}

/// An ISO 8601 duration (`PT12H30M00S`, `P1DT2H`) in days
fn duration_days(t: &str) -> Option<f64> {
    let neg = t.starts_with('-');
    let t = t.trim_start_matches('-').strip_prefix('P')?;
    let (date, time) = match t.split_once('T') {
        Some((d, tm)) => (d, tm),
        None => (t, ""),
    };
    let mut secs = 0.0f64;
    let mut num = String::new();
    for c in date.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let n: f64 = num.parse().ok()?;
            num.clear();
            match c {
                'D' => secs += n * 86400.0,
                'W' => secs += n * 7.0 * 86400.0,
                _ => return None,
            }
        }
    }
    for c in time.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let n: f64 = num.parse().ok()?;
            num.clear();
            match c {
                'H' => secs += n * 3600.0,
                'M' => secs += n * 60.0,
                'S' => secs += n,
                _ => return None,
            }
        }
    }
    let d = secs / 86400.0;
    Some(if neg { -d } else { d })
}

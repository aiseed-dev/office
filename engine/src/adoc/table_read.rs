//! Reads the lines between the `|===` marks into a table.
//!
//! The work has three steps. [`Joined`] puts the lines together that belong to one another,
//! [`Cells`] takes the cells out of them one after the other, and [`into_rows`] cuts the
//! cells into rows by the number of columns.
use super::*;

const SPACES: [char; 3] = [' ', '\t', '\r'];
const SPACES_AND_BREAKS: [char; 4] = [' ', '\t', '\r', '\n'];

pub(super) fn parse_table_lines(
    rows_src: &[&str],
    doc: &mut Document,
    fresh_note: &mut usize,
    attr_line: Option<&TableLine>,
) -> Result<Table, String> {
    let Joined { lines, tables } = Joined::read(rows_src, doc, fresh_note);
    let mut cells = Cells { doc, fresh_note, tables, cells: Vec::new() };
    let mut first_row_cols = 0usize;
    // Every cell of the first line is `h|`
    let mut all_h = !lines.is_empty();
    for (i, line) in lines.iter().enumerate() {
        let (cols, only_h) = cells.read_line(line)?;
        if i == 0 {
            first_row_cols = cols;
            all_h = only_h;
        }
    }
    let ncols = attr_line.map(|l| l.align.len()).filter(|n| *n > 0).unwrap_or(first_row_cols).max(1);
    Ok(Table {
        rows: into_rows(cells.cells, ncols, attr_line.map_or(&[], |l| &l.align)),
        // The header row that `write_table` writes with `h|` cells
        header_row: all_h && first_row_cols == ncols,
        ..Default::default()
    })
}

/// A line that begins with a cell, with the lines that go on with its last cell
struct Line {
    /// The lines joined as one text
    text: String,
    /// The same lines as they stand in the file, with their line breaks. The source of the
    /// cells is kept from it
    source: String,
}

/// The lines of the table with every continued line joined to the one before
#[derive(Default)]
struct Joined {
    lines: Vec<Line>,
    /// The tables in the cells, in the order of their marks in `lines`
    tables: Vec<Option<Table>>,
}

impl Joined {
    fn read(rows_src: &[&str], doc: &mut Document, fresh_note: &mut usize) -> Joined {
        let mut out = Joined::default();
        let mut i = 0usize;
        while i < rows_src.len() {
            if let Some(n) = out.nested_table(&rows_src[i..], doc, fresh_note) {
                i += n;
                continue;
            }
            let l = rows_src[i];
            i += 1;
            if l == TABLE_BLANK_ROW {
                out.blank_row();
                continue;
            }
            let head = l.trim_start();
            match out.lines.last_mut() {
                Some(before) if !head.starts_with('|') && !cell_has_attrs(head) => before.go_on(l),
                _ => out.lines.push(Line { text: l.to_string(), source: l.to_string() }),
            }
        }
        out
    }

    /// Reads the table that begins here in an `a|` cell, and returns how many lines it has
    fn nested_table(&mut self, rows: &[&str], doc: &mut Document, fresh_note: &mut usize) -> Option<usize> {
        let bare = rows[0].trim();
        if !is_nested_table_delim(bare) && !(bare.starts_with('[') && TableLine::read(bare).is_some()) {
            return None;
        }
        let before = self.lines.last_mut().filter(|b| last_cell_is_adoc(&b.text))?;
        let (table, n) = parse_nested_table(rows, doc, fresh_note)?;
        if !before.text.ends_with('|') && !before.text.ends_with("\n\n") {
            before.text.push_str("\n\n");
        }
        before.text.push_str(&format!("{TABLE_IN_CELL}{}{TABLE_IN_CELL}", self.tables.len()));
        for x in &rows[..n] {
            before.source.push('\n');
            if *x != TABLE_BLANK_ROW {
                before.source.push_str(x);
            }
        }
        self.tables.push(Some(table));
        Some(n)
    }

    /// An empty line ends a paragraph only in an `a|` cell. Elsewhere it only makes the source
    /// easier to read, and is left out
    fn blank_row(&mut self) {
        if let Some(before) = self.lines.last_mut() {
            if last_cell_is_adoc(&before.text) && !before.text.ends_with("\n\n") {
                before.text.push_str("\n\n");
                before.source.push('\n');
            }
        }
    }
}

impl Line {
    /// Joins a line that goes on with the last cell
    fn go_on(&mut self, l: &str) {
        self.source.push('\n');
        self.source.push_str(l);
        // (full-width spaces are an indent and stay)
        let cont = trim_edges(l);
        let text = &mut self.text;
        // ` +` at the end of a line is a line break of AsciiDoc: a break inside of the
        // paragraph and not the end of it
        if text.ends_with(" +") {
            text.truncate(text.len() - 2);
            text.push('\n');
            // The spaces after `{empty}` are text: only the mark is taken away
            match l.trim_start().strip_prefix(EMPTY_PARA) {
                // An empty line inside of the paragraph: two breaks in a row would read as
                // the end of the paragraph
                Some(" +") => text.push_str(&format!("{EMPTY_PARA} +")),
                Some(left_over) => text.push_str(left_over),
                None => text.push_str(cont),
            }
            return;
        }
        if text.ends_with(TABLE_IN_CELL) {
            text.push_str("\n\n");
        }
        // No space between the words right after the end of a paragraph
        if !text.ends_with("\n\n") {
            text.push_str(seam(text, cont));
        }
        text.push_str(cont);
    }
}

/// How many columns and rows a cell covers, and what follows in the text.
///
/// `M.N+` spans M columns and N rows; `.N+` and `M+` span one way. `.N+M+` is what older files
/// of ours wrote, so it is still read. 0 = not stated
struct Spans<'a> {
    cols: u8,
    rows: u8,
    rest: &'a str,
}

fn read_spans(s: &str) -> Result<Spans<'_>, String> {
    if let Ok((cols, r)) = take_num(s) {
        if let Some((rows, r)) = r.strip_prefix('.').and_then(|r| take_num(r).ok()) {
            if let Some(rest) = r.strip_prefix('+') {
                return Ok(Spans { cols, rows, rest });
            }
        }
    }
    // (`.^|` states the vertical alignment only)
    let (rows, s) = match s.strip_prefix('.').filter(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
        Some(r) => {
            let (n, r) = take_num(r)?;
            (n, r.strip_prefix('+').ok_or("縦結合は .N+ の形")?)
        }
        None => (0, s),
    };
    Ok(match take_num(s) {
        Ok((cols, r)) if r.starts_with('+') => Spans { cols, rows, rest: &r[1..] },
        _ => Spans { cols: 0, rows, rest: s },
    })
}

/// The text of a cell without the `{empty}` marks that keep the spaces at its ends
struct CellText {
    text: String,
    /// The spaces at the beginning are text
    keep_head: bool,
    /// The spaces at the end are text
    keep_tail: bool,
}

impl CellText {
    fn new(text: &str) -> CellText {
        // ` +` at the end of a line is a line break in the paragraph
        let text = text.replace(" +\n", "\n");
        let mut t = text.trim_matches(['\t', '\r']);
        let (mut keep_head, mut keep_tail) = (false, false);
        // (a cell that holds only `{empty}` is an empty paragraph and stays as it is)
        if let Some(n) = t.trim_start().strip_prefix(EMPTY_PARA).filter(|n| !n.is_empty()) {
            t = n;
            keep_head = true;
        }
        if let Some(n) = t.trim_end().strip_suffix(EMPTY_PARA).filter(|n| !n.is_empty() && !n.ends_with('\\')) {
            t = n;
            keep_tail = true;
        }
        CellText { text: t.to_string(), keep_head, keep_tail }
    }

    /// The text of each paragraph. Only an `a|` cell (`adoc`) can have more than one.
    ///
    /// Empty paragraphs stay: forms have cells with empty paragraphs as room to write in
    fn paragraphs(&self, adoc: bool) -> Vec<&str> {
        // (the spaces after `{empty}` belong to the first paragraph)
        let raw = if self.keep_head { self.text.trim_end_matches(SPACES) } else { self.text.trim_matches(SPACES) };
        if adoc && raw.contains("\n\n") {
            // Each paragraph may start with `{empty}` to keep its leading spaces, as the
            // writer puts it there
            return raw
                .split("\n\n")
                .enumerate()
                .map(|(i, q)| match q.trim_start_matches(['\n', '\r']).strip_prefix(EMPTY_PARA) {
                    Some(n) if !n.is_empty() => n.trim_end_matches(SPACES_AND_BREAKS),
                    _ if self.keep_head && i == 0 => q.trim_end_matches(SPACES_AND_BREAKS),
                    _ => trim_edges(q),
                })
                .collect();
        }
        let mut t = self.text.as_str();
        if !self.keep_head {
            t = t.trim_start_matches(SPACES_AND_BREAKS);
        }
        if !self.keep_tail {
            t = t.trim_end_matches(SPACES_AND_BREAKS);
        }
        vec![t]
    }
}

/// Takes the cells out of the joined lines
struct Cells<'a> {
    doc: &'a mut Document,
    fresh_note: &'a mut usize,
    tables: Vec<Option<Table>>,
    cells: Vec<Cellbox>,
}

impl Cells<'_> {
    /// Reads the cells of one line. Returns how many columns they cover, and whether every
    /// one of them is `h|`
    fn read_line(&mut self, line: &Line) -> Result<(usize, bool), String> {
        let mut rest: &str = &line.text;
        let mut source: &str = &line.source;
        let mut cols = 0usize;
        let mut only_h = true;
        while !rest.is_empty() {
            let spans = read_spans(rest)?;
            // The rest of the specifier (`h|` heading, `^|` centred, `a|` AsciiDoc …)
            let after_spec = skip_attrs(spans.rest);
            let adoc = spans.rest[..spans.rest.len() - after_spec.len()].contains('a');
            let body = after_spec
                .strip_prefix('|')
                .ok_or_else(|| format!("表の行はセルごとに | で始める: {}", line.text))?;
            let spec = &rest[..rest.len() - body.len() - 1];
            let (text, after) = body.split_at(next_cell_start(body));
            let cell_source = take_source(&mut source, spec).unwrap_or(text);

            let mut cell = Cellbox {
                col_span: spans.cols,
                v_merge: if spans.rows > 1 { VMerge::Start } else { VMerge::None },
                ..Default::default()
            };
            let text = CellText::new(text);
            cell.paragraphs = self.paragraphs(&text, adoc)?;
            cell.as_text = text.keep_head;
            // There is no field for the number of rows a cell spans. Until `into_rows` has
            // counted them they stand in the indent of the first paragraph
            if spans.rows > 1 {
                if let Some(p) = cell.paragraphs.first_mut() {
                    p.indent = spans.rows - 1;
                }
            }
            // `>|` and `^|`: the text of the cell stands at the right or in the middle
            let said = cell_spec(spec);
            if said.align != Align::Left {
                for p in &mut cell.paragraphs {
                    p.align = said.align;
                }
            }
            only_h &= said.style == Some('h');
            keep_source(&mut cell, spec, cell_source, after.is_empty());
            cols += cell.span();
            self.cells.push(cell);
            rest = after;
        }
        Ok((cols, only_h))
    }

    fn paragraphs(&mut self, text: &CellText, adoc: bool) -> Result<Vec<Paragraph>, String> {
        text.paragraphs(adoc)
            .into_iter()
            .map(|p| {
                if let Some(t) = self.table_of(p) {
                    return Ok(Paragraph { nested: Some(Box::new(t)), line_spacing: 1.0, ..Default::default() });
                }
                Ok(Paragraph { runs: self.runs(p, text.keep_head)?, line_spacing: 1.0, ..Default::default() })
            })
            .collect()
    }

    /// The table whose mark is this paragraph
    fn table_of(&mut self, p: &str) -> Option<Table> {
        let number = p.strip_prefix(TABLE_IN_CELL)?.strip_suffix(TABLE_IN_CELL)?;
        self.tables.get_mut(number.parse::<usize>().ok()?)?.take()
    }

    fn runs(&mut self, p: &str, as_text: bool) -> Result<Vec<Run>, String> {
        if p == EMPTY_PARA {
            return Ok(Vec::new());
        }
        // `\|` is a bar in the text, and not the beginning of a cell
        let text = p.replace("\\|", "|");
        // A formula is taken as it is written: `*` in it is no mark of bold text
        if !as_text && is_formula_cell(p) {
            let text = text.replace(&format!("\n{EMPTY_PARA}"), "\n");
            return Ok(vec![Run { text, size_pt: None, font: None, fmt: CharFormat::default() }]);
        }
        parse_inline(&text, self.doc, self.fresh_note)
    }
}

/// Takes the source of the next cell, up to the head of the cell after it, with its spaces and
/// line breaks. `None` when the source does not go on with the same specifier; the rest of the
/// line has no source then
fn take_source<'a>(source: &mut &'a str, spec: &str) -> Option<&'a str> {
    let s = std::mem::take(source).trim_start_matches([' ', '\t', '\n']);
    let body = s.strip_prefix(spec)?.strip_prefix('|')?;
    let (cell, after) = body.split_at(next_cell_start(body));
    *source = after;
    Some(cell)
}

/// Keeps the source of a cell (the specifier and the text) when the specifier says something or
/// the text has several lines. It stands in `raw_adoc` of the first paragraph as
/// `source\u{0}the text as it was read`: the source is written back only while the text is still
/// the one that was read
fn keep_source(cell: &mut Cellbox, spec: &str, source: &str, ends_line: bool) {
    if spec.is_empty() && !source.contains('\n') {
        return;
    }
    let stamp = cell_stamp(&cell.paragraphs);
    if let Some(p) = cell.paragraphs.first_mut() {
        let end = if ends_line { CELL_ENDS_LINE.to_string() } else { String::new() };
        p.raw_adoc = Some(format!("{spec}|{source}{end}\u{0}{stamp}"));
    }
}

/// A cell with no alignment of its own takes that of its column
fn stand_as_column(cell: &mut Cellbox, align: Align) {
    let own = cell.paragraphs.first().and_then(cell_raw).and_then(|r| r.split_once('|')).is_some_and(|(spec, _)| says_align(spec));
    if align == Align::Left || own {
        return;
    }
    for p in &mut cell.paragraphs {
        p.align = align;
    }
    // The source kept with the cell is for the cell as it stands now
    let stamp = cell_stamp(&cell.paragraphs);
    if let Some(raw) = cell.paragraphs.first_mut().and_then(|p| p.raw_adoc.as_mut()) {
        if let Some((source, _)) = raw.split_once('\u{0}') {
            *raw = format!("{source}\u{0}{stamp}");
        }
    }
}

/// A cell that goes on in the rows below
#[derive(Clone, Copy)]
struct Hanging {
    col: usize,
    /// How many rows below it still covers
    rows: u8,
    cols: usize,
}

/// One row while it is being filled
#[derive(Default)]
struct RowInWork {
    cells: Vec<Cellbox>,
    cols: usize,
    /// The cells that go on in the next row
    hanging: Vec<Hanging>,
}

impl RowInWork {
    fn push(&mut self, mut c: Cellbox, align: &[Align]) {
        let cols = c.span();
        stand_as_column(&mut c, align.get(self.cols).copied().unwrap_or_default());
        // (the number of rows was put into the indent by `Cells::read_line`)
        let rows = c.paragraphs.first().map_or(0, |p| p.indent);
        for p in &mut c.paragraphs {
            p.indent = 0;
        }
        if rows > 0 {
            self.hanging.push(Hanging { col: self.cols, rows, cols });
        }
        self.cols += cols;
        self.cells.push(c);
    }

    /// The part of a cell from above. It covers as many columns as the cell it continues
    fn push_continued(&mut self, h: Hanging) {
        let col_span = if h.cols > 1 { h.cols as u8 } else { 0 };
        self.cells.push(Cellbox { v_merge: VMerge::Continue, col_span, ..Default::default() });
        self.cols += h.cols;
        if h.rows > 1 {
            self.hanging.push(Hanging { rows: h.rows - 1, ..h });
        }
    }
}

/// Cuts the cells into rows of `ncols` columns. Where the line breaks stand in the source makes
/// no difference; the columns covered by cells from above are counted too
fn into_rows(cells: Vec<Cellbox>, ncols: usize, align: &[Align]) -> Vec<Vec<Cellbox>> {
    let mut rows = Vec::new();
    let mut hanging: Vec<Hanging> = Vec::new();
    let mut it = cells.into_iter().peekable();
    while it.peek().is_some() || !hanging.is_empty() {
        let mut row = RowInWork::default();
        hanging.sort_by_key(|h| h.col);
        for h in hanging {
            while row.cols < h.col {
                let Some(c) = it.next() else { break };
                row.push(c, align);
            }
            row.push_continued(h);
        }
        while row.cols < ncols {
            // A cell that is too wide for the rest of the row begins the next one
            let Some(c) = it.next_if(|c| row.cols == 0 || row.cols + c.span() <= ncols) else { break };
            row.push(c, align);
        }
        if row.cells.is_empty() {
            break;
        }
        rows.push(row.cells);
        hanging = row.hanging;
    }
    rows
}

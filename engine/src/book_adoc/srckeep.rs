//! **Source keeping for `.sheet.adoc`**: a workbook that is read from text and written again
//! must not change the lines the user did not change, so that git diffs show only the edit.
//!
//! When the text is read, [`build`] cuts it into units: the head, and for each sheet the lines
//! before it, the lines above its table (title and attributes), its table rows, the closing
//! line, and the role tables (names, validations, …) that follow. Each table row (or the few
//! rows that share lines) is a group that keeps its original text, with a hash of the cells it
//! gave. When the workbook is written, [`compose`] compares what each unit means now with what
//! it meant when it was read. An equal unit is written as its original text. A changed, new
//! or moved row is written by the generator. A unit the keeping cannot explain (the reader
//! counts other cells than the text shows, a changed header, …) is written by the generator
//! whole; so the result is never wrong, only less like the original.
//!
//! Every changed sheet is checked: the mixed text and the generator's text must be read as
//! the same sheet, or the generator's text is used.

use super::*;
use std::hash::{Hash, Hasher};

/// What a workbook read from text keeps. It sits in `Book::text_source`.
#[derive(Debug)]
pub(super) struct SrcKeep {
    /// The whole original text
    text: String,
    /// Everything before the first sheet's own lines (title, attributes, notes)
    head: String,
    head_canon: HeadCanon,
    sheets: Vec<SheetSrc>,
    /// What follows the last sheet and its role tables
    tail: String,
    crlf: bool,
    /// The dates of the text are counted from 1904
    date1904: bool,
}

/// The book settings the head says: the title and the `:name: value` lines
#[derive(Debug, Clone, PartialEq, Default)]
struct HeadCanon {
    title: String,
    attrs: Vec<(String, String)>,
}

/// The original text of one or more table rows
#[derive(Debug)]
struct Group {
    /// Blank and comment lines before the rows
    lead: String,
    text: String,
    /// The rows (indexes in the table the reader made) it holds: `r0..r1`
    r0: usize,
    r1: usize,
}

#[derive(Debug)]
struct SheetSrc {
    /// Lines between the previous sheet and the lines above this table
    lead: String,
    /// The lines directly above the table: title, `[cols]`, comments
    pre: String,
    title_at: Option<usize>,
    name: String,
    /// `Some((path, attrs))` for a sheet kept in a Parquet file (a `table::` line)
    external: Option<(String, String)>,
    header: bool,
    /// How many columns the rows of the text have
    cols: usize,
    /// The `|===` line (or the `table::` line)
    open: String,
    body: String,
    close: String,
    groups: Option<Vec<Group>>,
    /// Blank and comment lines after the last row
    close_lead: String,
    /// The hash of every row's cells as it was read (0 for an empty row)
    canons: Vec<u64>,
    /// The role tables after the table, with the lines between them
    meta: String,
    meta_canon: String,
}

// ---------- scanning the text ----------

/// One table of the text: the line numbers of the lines above it, its opening line and its
/// closing line (the same line for a `table::` macro)
pub(super) struct Tbl {
    pub pre: usize,
    pub open: usize,
    pub close: usize,
    pub role: bool,
    pub external: bool,
}

fn is_table_delim(t: &str) -> bool {
    t.starts_with("|===") && t[1..].chars().all(|c| c == '=')
}

/// The character of a fence line (`----`, `....`, `++++`, `////`) that holds text as it is
fn fence_of(t: &str) -> Option<char> {
    let c = t.chars().next()?;
    (matches!(c, '-' | '.' | '+' | '/') && t.chars().count() >= 4 && t.chars().all(|x| x == c)).then_some(c)
}

fn is_title_line(t: &str) -> bool {
    t.starts_with('.') && t.chars().nth(1).is_some_and(|c| c != ' ' && c != '.')
}

fn is_comment_line(t: &str) -> bool {
    t.starts_with("//") && fence_of(t).is_none()
}

/// A line that can stand directly above a table: a title, an attribute line, a comment
fn is_pre_line(t: &str) -> bool {
    (t.starts_with('[') && t.ends_with(']')) || is_title_line(t) || is_comment_line(t)
}

/// The tables of the text, in order. Empty when the text is not clear (a table not closed).
pub(super) fn scan(lines: &[&str]) -> Vec<Tbl> {
    let mut out = Vec::new();
    let mut fence: Option<char> = None;
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim_end();
        if let Some(f) = fence {
            if fence_of(t) == Some(f) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if let Some(f) = fence_of(t) {
            fence = Some(f);
            i += 1;
            continue;
        }
        let open = is_table_delim(t);
        let external = t.starts_with("table::");
        if open || external {
            let close = if open {
                let mut j = i + 1;
                while j < lines.len() && !is_table_delim(lines[j].trim_end()) {
                    j += 1;
                }
                if j >= lines.len() {
                    return Vec::new();
                }
                j
            } else {
                i
            };
            let mut p = i;
            while p > 0 && is_pre_line(lines[p - 1].trim_end()) {
                p -= 1;
            }
            let role = lines[p..i].iter().any(|l| l.trim_start().starts_with("[."));
            out.push(Tbl { pre: p, open: i, close, role, external });
            i = close + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// What the attribute line of a table says: the column ratios and whether it has a header
struct AttrLine {
    cols: Option<String>,
    header: Option<bool>,
}

fn split_attrs(inner: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = false;
    for c in inner.chars() {
        match c {
            '"' => {
                quote = !quote;
                cur.push(c);
            }
            ',' if !quote => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn unquote(v: &str) -> &str {
    let v = v.trim();
    v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(v)
}

/// Whether the reader of the adoc text takes this as column ratios (`1,3` or `3*`)
fn ratio_ok(v: &str) -> bool {
    let v = v.trim();
    if let Some(n) = v.strip_suffix('*') {
        return n.trim().parse::<usize>().is_ok_and(|n| n >= 1);
    }
    v.split(',').all(|p| p.trim().parse::<f32>().is_ok_and(|x| x > 0.0))
}

fn read_attr_line(t: &str) -> AttrLine {
    let inner = &t.trim()[1..t.trim().len() - 1];
    let mut out = AttrLine { cols: None, header: None };
    let opts = |s: &str, header: &mut Option<bool>| {
        for o in s.split(['%', ',']).map(|x| x.trim()) {
            match o {
                "header" => *header = Some(true),
                "noheader" => *header = Some(false),
                _ => {}
            }
        }
    };
    for part in split_attrs(inner) {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix('%') {
            opts(rest, &mut out.header);
        } else if let Some((k, v)) = p.split_once('=') {
            match k.trim() {
                "cols" => {
                    let v = unquote(v);
                    if ratio_ok(v) {
                        out.cols = Some(v.to_string());
                    }
                }
                "options" | "opts" => opts(unquote(v), &mut out.header),
                _ => {}
            }
        }
    }
    out
}

/// **What the reader of the adoc text needs from the lines above the tables.** The reader takes
/// a sheet's name from the title line only when that line stands right before `[cols=…]`
/// or the table, and it knows `cols` alone. Here the lines above each sheet's table are
/// cleaned for it: comments go, an attribute line becomes `[cols="…"]` or goes. The header
/// the line asks for (`options="header"`) is returned for each sheet table. The original text
/// is kept by [`build`], so nothing is lost. Comment lines inside the tables go too: they are
/// comments for AsciiDoc, and the reader would take them for the end of the cell before.
pub(super) fn normalize(src: &str) -> (String, Vec<Option<bool>>) {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let tbls = scan(&lines);
    let mut edit: std::collections::HashMap<usize, Option<String>> = Default::default();
    let mut headers = Vec::new();
    for t in tbls.iter().filter(|t| !t.role) {
        let mut header = None;
        for i in t.pre..t.open {
            let l = lines[i].trim_end();
            if is_comment_line(l) {
                edit.insert(i, None);
            } else if l.starts_with('[') && !l.starts_with("[[") {
                let a = read_attr_line(l);
                if a.header.is_some() {
                    header = a.header;
                }
                edit.insert(i, a.cols.map(|c| format!("[cols=\"{c}\"]\n")));
            }
        }
        headers.push(header);
    }
    for t in tbls.iter().filter(|t| !t.external) {
        for i in t.open + 1..t.close {
            if is_comment_line(lines[i].trim_end()) {
                edit.insert(i, None);
            }
        }
    }
    if edit.is_empty() {
        return (src.to_string(), headers);
    }
    let mut out = String::with_capacity(src.len());
    for (i, l) in lines.iter().enumerate() {
        match edit.get(&i) {
            None => out.push_str(l),
            Some(None) => {}
            Some(Some(n)) => out.push_str(n),
        }
    }
    (out, headers)
}

// ---------- what a row means ----------

fn cell_text_of(c: &Cellbox) -> String {
    c.paragraphs.iter().flat_map(|p| p.runs.iter().map(|r| r.text.as_str())).collect::<String>()
}

/// A hash of the cells of a row (the spans and the text). 0 for a row of empty cells.
/// A cell that says nothing: no text and no part of a merge
fn blank(c: &Cellbox) -> bool {
    c.span() == 1 && matches!(c.v_merge, VMerge::None) && cell_text_of(c).is_empty()
}

fn hash_row(row: &[Cellbox]) -> u64 {
    // The empty cells at the end say nothing: a look that formats empty cells widens the
    // sheet without changing what its rows mean
    let row = &row[..row.iter().rposition(|c| !blank(c)).map_or(0, |i| i + 1)];
    if row.is_empty() {
        return 0;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for c in row {
        c.span().hash(&mut h);
        (match c.v_merge {
            VMerge::None => 0u8,
            VMerge::Start => 1,
            VMerge::Continue => 2,
        })
        .hash(&mut h);
        cell_text_of(c).hash(&mut h);
        // The text 10 is not the number 10
        if c.as_text {
            1u8.hash(&mut h);
        }
        // The look of the parts of the text (the runs of the cell): parts of one look are one part
        let mut last: Option<(u8, usize)> = None;
        for p in &c.paragraphs {
            for r in &p.runs {
                let f = &r.fmt;
                let look = (f.bold as u8)
                    | (f.italic as u8) << 1
                    | (f.underline as u8) << 2
                    | (f.strike as u8) << 3
                    | (f.superscript as u8) << 4
                    | (f.subscript as u8) << 5;
                match &mut last {
                    Some((l, n)) if *l == look => *n += r.text.chars().count(),
                    _ => {
                        if let Some(x) = last.take() {
                            x.hash(&mut h);
                        }
                        last = Some((look, r.text.chars().count()));
                    }
                }
            }
        }
        // A cell with one look all through (the run look of the cell) hashes as before
        if let Some(x) = last.filter(|(l, _)| *l != 0) {
            x.hash(&mut h);
        }
        0u8.hash(&mut h);
    }
    h.finish().max(1)
}

fn row_canons(t: &Table) -> Vec<u64> {
    t.rows.iter().map(|r| hash_row(r)).collect()
}

fn strip0(v: &[u64]) -> &[u64] {
    let mut n = v.len();
    while n > 0 && v[n - 1] == 0 {
        n -= 1;
    }
    &v[..n]
}

/// The text of the role tables of a sheet as the generator writes them: what they mean
fn meta_canon_of(s: &Sheet) -> String {
    let blocks: Vec<Block> = crate::book_meta::tables_of(s).into_iter().map(Block::Table).collect();
    crate::adoc::write_sheets(&Document { blocks, ..Default::default() })
}

fn head_canon(book: &Book) -> HeadCanon {
    let mut d = Document::default();
    put_book_settings(&mut d, book);
    HeadCanon { title: d.props.title.clone(), attrs: d.attrs.clone() }
}

fn cell_marks(line: &str) -> usize {
    // A comment line is no cell (the reader of the text is given none, see `normalize`)
    if is_comment_line(line.trim_end()) {
        return 0;
    }
    let mut n = 0;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' if it.peek() == Some(&'|') => {
                it.next();
            }
            '|' => n += 1,
            _ => {}
        }
    }
    n
}

fn is_blank_or_comment(l: &str) -> bool {
    let t = l.trim();
    t.is_empty() || is_comment_line(t)
}

/// Cut the lines of a table body into groups of rows. `row_cells` is the number of cells of
/// each row that the text holds (not the ones a row span takes from above). `None` when the
/// text does not show the cells the reader counted.
fn make_groups(body: &[&str], row_cells: &[usize], keep_first_tail: bool) -> Option<(Vec<Group>, String)> {
    let mut tok_lines = Vec::new();
    for (i, l) in body.iter().enumerate() {
        for _ in 0..cell_marks(l) {
            tok_lines.push(i);
        }
    }
    if tok_lines.len() != row_cells.iter().sum::<usize>() {
        return None;
    }
    // (first row, one past the last row, first line, line of the last cell)
    let mut gs: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut t = 0;
    for (r, &n) in row_cells.iter().enumerate() {
        if n == 0 {
            gs.last_mut()?.1 = r + 1;
            continue;
        }
        let (f, l) = (tok_lines[t], tok_lines[t + n - 1]);
        t += n;
        match gs.last_mut() {
            Some(g) if f <= g.3 => {
                g.1 = r + 1;
                g.3 = g.3.max(l);
            }
            _ => gs.push((r, r + 1, f, l)),
        }
    }
    let mut out = Vec::new();
    let mut lead_from = 0;
    let mut lead_to = gs.first().map_or(body.len(), |g| g.2);
    let mut close_lead = String::new();
    for (k, g) in gs.iter().enumerate() {
        let start = g.2;
        let end = gs.get(k + 1).map_or(body.len(), |n| n.2);
        let mut e = end;
        let blank_seen = body[start + 1..end].iter().any(|l| l.trim().is_empty());
        if !(k == 0 && keep_first_tail && blank_seen) {
            while e > start + 1 && is_blank_or_comment(body[e - 1]) {
                e -= 1;
            }
        }
        out.push(Group { lead: body[lead_from..lead_to].concat(), text: body[start..e].concat(), r0: g.0, r1: g.1 });
        lead_from = e;
        lead_to = gs.get(k + 1).map_or(body.len(), |n| n.2);
        if k + 1 == gs.len() {
            close_lead = body[e..].concat();
        }
    }
    if gs.is_empty() {
        close_lead = body.concat();
    }
    Some((out, close_lead))
}

// ---------- reading ----------

/// Cut the text and keep it. `doc` is what the reader made of the text; `book` is the
/// workbook made from it. `None` when the text cannot be explained (the caller then writes
/// by the generator, as for a workbook that was not read from text).
pub(super) fn build(src: &str, doc: &Document, book: &Book) -> Option<SrcKeep> {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let tbls = scan(&lines);
    let dts: Vec<&Table> = doc.blocks.iter().filter_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).collect();
    if tbls.len() != dts.len() {
        return None;
    }
    if tbls.iter().zip(&dts).any(|(a, t)| a.role != t.role.is_some() || a.external != t.external.is_some()) {
        return None;
    }
    let sheet_tbls: Vec<usize> = (0..tbls.len()).filter(|&i| !tbls[i].role).collect();
    if sheet_tbls.is_empty() || sheet_tbls.len() != book.sheets.len() {
        return None;
    }
    let join = |a: usize, b: usize| lines[a..b].concat();
    let first_pre = tbls[sheet_tbls[0]].pre;
    let head = join(0, first_pre);
    let mut sheets = Vec::new();
    let mut prev_end = first_pre;
    for (k, &ti) in sheet_tbls.iter().enumerate() {
        let t = &tbls[ti];
        let dt = dts[ti];
        let mut last = t.close;
        let mut n = ti + 1;
        while n < tbls.len() && tbls[n].role {
            last = tbls[n].close;
            n += 1;
        }
        let meta_end = last + 1;
        let sheet = &book.sheets[k];
        let (_, view) = doc_sheet(sheet);
        let external = sheet.data_file.as_ref().filter(|_| t.external).map(|f| (f.path.clone(), f.attrs.clone()));
        let pre_lines = &lines[t.pre..t.open];
        let title_at = pre_lines.iter().position(|l| is_title_line(l.trim_end()));
        let (body, close, groups, close_lead, canons) = if t.external {
            (String::new(), String::new(), None, String::new(), Vec::new())
        } else {
            let body_lines = &lines[t.open + 1..t.close];
            let row_cells: Vec<usize> = dt
                .rows
                .iter()
                .map(|r| r.iter().filter(|c| !matches!(c.v_merge, VMerge::Continue)).count())
                .collect();
            let g = make_groups(body_lines, &row_cells, dt.header_row);
            let (groups, close_lead) = match g {
                Some((g, c)) => (Some(g), c),
                None => (None, String::new()),
            };
            (body_lines.concat(), lines[t.close].to_string(), groups, close_lead, row_canons(&to_table(&view, Dates::Numbers)))
        };
        if t.external && external.is_none() {
            return None;
        }
        sheets.push(SheetSrc {
            lead: join(prev_end, t.pre),
            pre: join(t.pre, t.open),
            title_at,
            name: sheet.name.clone(),
            external,
            header: !t.external && has_header(&view),
            cols: dt.rows.iter().map(|r| r.iter().map(Cellbox::span).sum()).max().unwrap_or(0),
            open: lines[t.open].to_string(),
            body,
            close,
            groups,
            close_lead,
            canons,
            meta: join(t.close + 1, meta_end),
            meta_canon: meta_canon_of(&view),
        });
        prev_end = meta_end;
    }
    let tail = join(prev_end, lines.len());
    let mut sum = head.clone();
    for s in &sheets {
        sum.push_str(&s.lead);
        sum.push_str(&s.pre);
        sum.push_str(&s.open);
        sum.push_str(&s.body);
        sum.push_str(&s.close);
        sum.push_str(&s.meta);
    }
    sum.push_str(&tail);
    if sum != src {
        return None;
    }
    for s in &mut sheets {
        if let Some(g) = &s.groups {
            let mut b: String = g.iter().map(|g| format!("{}{}", g.lead, g.text)).collect();
            b.push_str(&s.close_lead);
            if b != s.body {
                s.groups = None;
            }
        }
    }
    Some(SrcKeep { text: src.to_string(), head, head_canon: head_canon(book), sheets, tail, crlf: src.contains("\r\n"), date1904: book.date1904 })
}

// ---------- writing ----------

/// The sheet as the generator sees it, and whether it is written as a `table::` line
pub(super) fn doc_sheet(sheet: &Sheet) -> (bool, std::borrow::Cow<'_, Sheet>) {
    let external = sheet.data_file.is_some() && (sheet.data.is_some() || sheet.cells.is_empty());
    let s = if external { std::borrow::Cow::Borrowed(sheet) } else { sheet.expanded() };
    (external, s)
}

struct Now<'a> {
    sheet: &'a Sheet,
    name: String,
    external: Option<(String, String)>,
    header: bool,
    canons: Vec<u64>,
    meta_canon: String,
}

fn now_of(sheet: &Sheet) -> Now<'_> {
    let (external, view) = doc_sheet(sheet);
    let ext = if external { sheet.data_file.as_ref().map(|f| (f.path.clone(), f.attrs.clone())) } else { None };
    Now {
        sheet,
        name: sheet.name.clone(),
        header: ext.is_none() && has_header(&view),
        canons: if ext.is_none() { row_canons(&to_table(&view, Dates::Numbers)) } else { Vec::new() },
        external: ext,
        meta_canon: meta_canon_of(&view),
    }
}

fn same_sheet(o: &SheetSrc, n: &Now) -> bool {
    o.name == n.name
        && o.external == n.external
        && (n.external.is_some() || (o.header == n.header && strip0(&o.canons) == strip0(&n.canons)))
        && o.meta_canon == n.meta_canon
}

/// For each new row, the old row it equals (a longest common subsequence of the hashes)
fn align(old: &[u64], new: &[u64]) -> Vec<Option<usize>> {
    let (n, m) = (old.len(), new.len());
    let mut p = 0;
    while p < n && p < m && old[p] == new[p] {
        p += 1;
    }
    let mut s = 0;
    while s < n - p && s < m - p && old[n - 1 - s] == new[m - 1 - s] {
        s += 1;
    }
    let mut res = vec![None; m];
    for (i, r) in res.iter_mut().enumerate().take(p) {
        *r = Some(i);
    }
    for k in 0..s {
        res[m - 1 - k] = Some(n - 1 - k);
    }
    let (a, b) = (&old[p..n - s], &new[p..m - s]);
    if !a.is_empty() && !b.is_empty() && a.len() * b.len() <= 4_000_000 {
        let w = b.len() + 1;
        let mut dp = vec![0u32; (a.len() + 1) * w];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                dp[i * w + j] = if a[i] == b[j] { dp[(i + 1) * w + j + 1] + 1 } else { dp[(i + 1) * w + j].max(dp[i * w + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() && j < b.len() {
            if a[i] == b[j] {
                res[p + j] = Some(p + i);
                i += 1;
                j += 1;
            } else if dp[(i + 1) * w + j] >= dp[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    res
}

struct Out {
    crlf: bool,
    /// The dates of the workbook are counted from 1904
    date1904: bool,
}

impl Out {
    /// Text the generator made, with the line ends of the file
    fn cv(&self, s: String) -> String {
        if self.crlf { s.replace('\n', "\r\n") } else { s }
    }
    fn dates(&self) -> Dates {
        Dates::Text { date1904: self.date1904 }
    }
    fn eol(&self) -> &'static str {
        if self.crlf { "\r\n" } else { "\n" }
    }
}

/// The generator's text of the table rows between its `|===` lines
fn gen_body(rows: &[Vec<Cellbox>], header: bool) -> String {
    let t = Table { rows: rows.to_vec(), header_row: header, ..Default::default() };
    let txt = crate::adoc::write_sheets(&Document { blocks: vec![Block::Table(t)], ..Default::default() });
    match (txt.find("|===\n"), txt.rfind("|===\n")) {
        (Some(a), Some(b)) if b >= a + 5 => txt[a + 5..b].to_string(),
        _ => String::new(),
    }
}

/// The generator's text of a sheet's own table (title, `[cols]`, rows), ended by one line end
fn gen_block(sheet: &Sheet, dates: Dates) -> String {
    let (external, view) = doc_sheet(sheet);
    let txt = crate::adoc::write_sheets(&Document { blocks: vec![main_block(&view, external, dates)], ..Default::default() });
    format!("{}\n", txt.trim_end_matches('\n'))
}

/// The generator's text of the role tables of a sheet
fn gen_meta(sheet: &Sheet) -> String {
    let (_, view) = doc_sheet(sheet);
    meta_canon_of(&view)
}

/// Whether the reader makes the same sheet of two texts
fn same_reading(a: &str, b: &str, out: &Out) -> bool {
    let plain = |t: &str| {
        let (book, _, _) = read(t, Some(out.date1904)).ok()?;
        Some(crate::adoc::write_sheets(&to_doc(&book, Dates::Numbers)))
    };
    match (plain(a), plain(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

fn new_pre(o: &SheetSrc, name: &str, out: &Out) -> String {
    if o.name == name {
        return o.pre.clone();
    }
    let lines: Vec<&str> = o.pre.split_inclusive('\n').collect();
    let title = (!name.is_empty()).then(|| format!(".{name}{}", out.eol()));
    match o.title_at {
        Some(i) => {
            let mut s = String::new();
            for (k, l) in lines.iter().enumerate() {
                if k == i {
                    if let Some(t) = &title {
                        s.push_str(t);
                    }
                } else {
                    s.push_str(l);
                }
            }
            s
        }
        None => format!("{}{}", title.unwrap_or_default(), o.pre),
    }
}

/// The rows of a sheet as the old text had them where the rows are the same
fn reuse_body(o: &SheetSrc, groups: &[Group], n: &Now, table: &Table, out: &Out) -> String {
    let old_c = strip0(&o.canons);
    let now_c = strip0(&n.canons);
    let to_old = align(old_c, now_c);
    // The groups whose rows all stayed together, by the new row they start at
    let mut at: std::collections::HashMap<usize, usize> = Default::default();
    for (gi, g) in groups.iter().enumerate() {
        if g.r1 > old_c.len() {
            continue;
        }
        let Some(j0) = to_old.iter().position(|x| *x == Some(g.r0)) else { continue };
        if (g.r0..g.r1).enumerate().all(|(d, r)| to_old.get(j0 + d) == Some(&Some(r))) {
            at.insert(j0, gi);
        }
    }
    let mut body = String::new();
    let mut j = 0;
    // Where the old rows that were taken into the text so far end
    let mut old_end = 0;
    while j < now_c.len() {
        if let Some(&gi) = at.get(&j) {
            let g = &groups[gi];
            body.push_str(&g.lead);
            body.push_str(&g.text);
            j += g.r1 - g.r0;
            old_end = g.r1;
        } else {
            let mut k = j + 1;
            while k < now_c.len() && !at.contains_key(&k) {
                k += 1;
            }
            // The lines before the first old row that this change replaces (a comment on the
            // row, a blank line) stay with the new text
            let limit = at.get(&k).map_or(usize::MAX, |&gi| groups[gi].r0);
            if let Some(g) = groups.iter().find(|g| g.r0 >= old_end && g.r0 < limit) {
                body.push_str(&g.lead);
            }
            body.push_str(&out.cv(gen_body(&table.rows[j..k.min(table.rows.len())], n.header && j == 0)));
            j = k;
            old_end = limit.min(groups.last().map_or(0, |g| g.r1));
        }
    }
    // Empty rows at the end of the text stay, as far as no new row took their place
    for g in groups.iter().filter(|g| g.r0 >= old_c.len().max(now_c.len())) {
        body.push_str(&g.lead);
        body.push_str(&g.text);
    }
    body.push_str(&o.close_lead);
    body
}

/// The text of one sheet's own table (without its role tables)
fn block_text(o: &SheetSrc, n: &Now, out: &Out) -> String {
    let fallback = || out.cv(gen_block(n.sheet, out.dates()));
    match (&o.external, &n.external) {
        (Some(a), Some(b)) if a == b => format!("{}{}", new_pre(o, &n.name, out), o.open),
        (None, None) => {
            let pre = new_pre(o, &n.name, out);
            if o.header == n.header && strip0(&o.canons) == strip0(&n.canons) {
                return format!("{pre}{}{}{}", o.open, o.body, o.close);
            }
            let (_, view) = doc_sheet(n.sheet);
            let mut table = to_table(&view, out.dates());
            // The rows written again have the columns of the rows that stay, when only empty
            // cells are left out or added
            if table.rows.iter().all(|r| r.iter().skip(o.cols).all(blank)) && o.cols > 0 {
                for r in &mut table.rows {
                    let mut width = 0;
                    r.retain(|c| {
                        width += c.span();
                        width <= o.cols
                    });
                    for _ in r.iter().map(Cellbox::span).sum::<usize>()..o.cols {
                        r.push(cellbox("", None, 1, VMerge::None));
                    }
                }
            }
            let body = match (&o.groups, o.header == n.header) {
                (Some(g), true) => reuse_body(o, g, n, &table, out),
                _ => out.cv(gen_body(&table.rows, n.header)),
            };
            let mixed = format!("{pre}{}{body}{}", o.open, o.close);
            if same_reading(&mixed, &gen_block(n.sheet, out.dates()), out) { mixed } else { fallback() }
        }
        _ => fallback(),
    }
}

fn attr_line(t: &str) -> Option<(&str, &str)> {
    let rest = t.strip_prefix(':')?;
    let i = rest.find(':')?;
    let k = &rest[..i];
    (!k.is_empty() && !k.contains(char::is_whitespace)).then(|| (k, rest[i + 1..].trim()))
}

fn managed_key(k: &str) -> bool {
    matches!(
        k,
        "書式" | "template" | "テンプレート" | "author" | "subject" | "keywords" | "description"
            | "calc-manual" | "calc-iterate" | "read-only-recommended" | "lock-structure" | "date-1904"
    )
}

fn canon_key(k: &str) -> &str {
    if matches!(k, "template" | "テンプレート") { "書式" } else { k }
}

/// The head with the book settings that changed written again; every other line stays
fn rewrite_head(old_head: &str, old: &HeadCanon, new: &HeadCanon, out: &Out) -> String {
    let find = |c: &HeadCanon, k: &str| c.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    let mut lines: Vec<String> = Vec::new();
    let mut title_done = false;
    let mut title_at: Option<usize> = None;
    let mut last_attr: Option<usize> = None;
    let mut seen: Vec<String> = Vec::new();
    for l in old_head.split_inclusive('\n') {
        let t = l.trim_end();
        if !title_done && t.starts_with("= ") {
            title_done = true;
            if new.title.is_empty() {
                continue;
            }
            if new.title == old.title {
                lines.push(l.to_string());
            } else {
                lines.push(format!("= {}{}", new.title, out.eol()));
            }
            title_at = Some(lines.len() - 1);
            continue;
        }
        if let Some((k, _)) = attr_line(t) {
            if managed_key(k) {
                let ck = canon_key(k);
                seen.push(ck.to_string());
                let Some(nv) = find(new, ck) else { continue };
                if find(old, ck).as_deref() == Some(nv.as_str()) {
                    lines.push(l.to_string());
                } else {
                    lines.push(format!(":{k}: {nv}{}", out.eol()));
                }
                last_attr = Some(lines.len() - 1);
                continue;
            }
            lines.push(l.to_string());
            last_attr = Some(lines.len() - 1);
            continue;
        }
        lines.push(l.to_string());
    }
    if !title_done && !new.title.is_empty() {
        lines.insert(0, format!("= {}{}", new.title, out.eol()));
        title_at = Some(0);
        last_attr = last_attr.map(|a| a + 1);
    }
    let mut at = last_attr.map(|a| a + 1).or(title_at.map(|t| t + 1)).unwrap_or(0);
    let had_none = last_attr.is_none() && title_at.is_none();
    for (k, v) in &new.attrs {
        if !seen.iter().any(|s| s == k) {
            lines.insert(at, format!(":{k}: {v}{}", out.eol()));
            at += 1;
        }
    }
    // A head made new ends with a blank line, also when nothing of the old head follows it
    // here: the sheet's own lines come next, and the reader takes a title line that is
    // directly under an attribute line for part of the head (the sheet would lose its name)
    if had_none && at > 0 && lines.get(at).is_none_or(|l| !l.trim().is_empty()) {
        lines.insert(at, out.eol().to_string());
    }
    lines.concat()
}

fn ends_blank(s: &str) -> bool {
    s.is_empty() || s.ends_with("\n\n") || s.ends_with("\n\r\n")
}

/// The text to write for the workbook: the kept text where it still holds. `None` when the
/// workbook cannot be written from the kept text.
pub(super) fn compose(k: &SrcKeep, book: &Book) -> Option<String> {
    // The dates of the text would be read as other days
    if k.date1904 != book.date1904 {
        return None;
    }
    let out = Out { crlf: k.crlf, date1904: book.date1904 };
    let nows: Vec<Now> = book.sheets.iter().map(now_of).collect();
    let head_now = head_canon(book);
    // Which old sheet each sheet is: by name, then by place for a renamed sheet
    let mut used = vec![false; k.sheets.len()];
    let mut m: Vec<Option<usize>> = vec![None; nows.len()];
    for (i, n) in nows.iter().enumerate() {
        if let Some(u) = k.sheets.iter().enumerate().position(|(u, o)| !used[u] && o.name == n.name) {
            used[u] = true;
            m[i] = Some(u);
        }
    }
    for i in 0..nows.len() {
        if m[i].is_none() && i < k.sheets.len() && !used[i] && !nows.iter().any(|n| n.name == k.sheets[i].name) {
            used[i] = true;
            m[i] = Some(i);
        }
    }
    let same_head = head_now == k.head_canon;
    if same_head
        && nows.len() == k.sheets.len()
        && m.iter().enumerate().all(|(i, u)| *u == Some(i))
        && nows.iter().zip(&k.sheets).all(|(n, o)| same_sheet(o, n))
    {
        return Some(k.text.clone());
    }
    let mut text = if same_head { k.head.clone() } else { rewrite_head(&k.head, &k.head_canon, &head_now, &out) };
    let mut prev_old: Option<usize> = None;
    for (i, n) in nows.iter().enumerate() {
        match m[i] {
            Some(u) => {
                let o = &k.sheets[u];
                let contiguous = match prev_old {
                    Some(p) => u == p + 1,
                    None => i == 0 && u == 0,
                };
                if !contiguous && !ends_blank(&text) && !o.lead.starts_with('\n') && !o.lead.starts_with("\r\n") {
                    text.push_str(out.eol());
                }
                text.push_str(&o.lead);
                text.push_str(&block_text(o, n, &out));
                if o.meta_canon == n.meta_canon {
                    text.push_str(&o.meta);
                } else {
                    let g = gen_meta(n.sheet);
                    if !g.is_empty() {
                        text.push_str(&out.cv(format!("\n{}\n", g.trim_end_matches('\n'))));
                    }
                }
                prev_old = Some(u);
            }
            None => {
                if !ends_blank(&text) {
                    text.push_str(out.eol());
                }
                text.push_str(&out.cv(gen_block(n.sheet, out.dates())));
                let g = gen_meta(n.sheet);
                if !g.is_empty() {
                    text.push_str(&out.cv(format!("\n{}\n", g.trim_end_matches('\n'))));
                }
                prev_old = None;
            }
        }
    }
    text.push_str(&k.tail);
    Some(text)
}

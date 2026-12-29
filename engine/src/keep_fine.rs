//! **Finer units for source keeping** ([`crate::keep`]): inside a table or a list that was
//! changed, the lines that were not changed are written as they were read.
//!
//! A top-level table or list is one source segment. When one cell or one item is edited, the
//! segment is no longer equal to what was read, and writing it by the generator would change
//! every line (the spacing of a Markdown row, the delimiter row, the numbers of a list).
//!
//! When the file is read, the source text of such a segment is cut into *units*: for a table the
//! head lines, each row and the closing line, for a list each item with its continuation
//! lines and nested items. The generator writes the same segment too, and is cut the same
//! way, so that the unit `i` of the source is the unit `i` of the generated text. Each unit gets a
//! key: the model row for a table row, the generated text for the others.
//!
//! When the segment is written after an edit, the generated text of the new blocks is cut into
//! units and the keys are matched with a longest common subsequence. A unit that has a match is
//! written as it was read, any other unit comes from the generator, in the style of the
//! source units around it. The result is read again and must give the same blocks as the
//! generated text alone; otherwise the whole segment is written by the generator.

use crate::doc::{Block, Cellbox, ListKind, Table, VMerge};
use crate::keep::{line_starts, SourceKeep};
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Md,
    Adoc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Table,
    List,
}

/// How a pipe row of a Markdown table is spaced
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipeStyle {
    pub lead: bool,
    pub trail: bool,
    pub pad_l: bool,
    pub pad_r: bool,
}

/// How a unit of the source is written, for the units that are made new next to it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitStyle {
    /// Markdown table row: the spacing of the pipes
    pub pipe: PipeStyle,
    /// AsciiDoc table row: all the cells are on one line
    pub one_line: bool,
    /// AsciiDoc table row: a blank line follows
    pub blank_after: bool,
    /// List item: the indent of its first line, in the source and as the generator writes it
    pub indent: usize,
    pub g_indent: usize,
}

/// The units of the source of one segment, and what they are matched by
#[derive(Debug, Clone, PartialEq)]
pub struct Fine {
    pub kind: Kind,
    /// The text of each unit, line ends included
    pub units: Vec<String>,
    /// What each unit is matched by
    pub keys: Vec<u64>,
    /// The blank lines after the last unit
    pub tail: String,
    /// How each unit of the source is written
    pub styles: Vec<UnitStyle>,
}

/// A text cut into units
pub struct Split {
    pub kind: Kind,
    pub units: Vec<String>,
    /// For a table: the model row each unit is, or none for the lines around the rows
    pub rows: Vec<Option<usize>>,
    pub tail: String,
}

fn hash_str(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn lines_of(text: &str) -> Vec<&str> {
    let ls = line_starts(text);
    (0..ls.len().saturating_sub(1)).map(|i| &text[ls[i]..ls[i + 1]]).collect()
}

fn blank(l: &str) -> bool {
    l.trim().is_empty()
}

/// The size of a table that the units can follow: (rows, columns). A table with merged cells
/// or one that is not rectangular is not cut.
pub fn table_dims(t: &Table) -> Option<(usize, usize)> {
    if t.external.is_some() || t.rows.is_empty() {
        return None;
    }
    let mut cols = 0;
    for (i, r) in t.rows.iter().enumerate() {
        if r.iter().any(|c| c.v_merge != VMerge::None) {
            return None;
        }
        let n: usize = r.iter().map(|c| c.span().max(1)).sum();
        if i == 0 {
            cols = n;
        } else if n != cols {
            return None;
        }
    }
    (cols > 0).then_some((t.rows.len(), cols))
}

/// A hash of what a row says, without the source text that the cells keep
fn row_key(row: &[Cellbox]) -> u64 {
    let mut r = row.to_vec();
    for c in r.iter_mut() {
        for p in c.paragraphs.iter_mut() {
            p.raw_adoc = None;
        }
    }
    hash_str(&format!("{r:?}"))
}

/// The hashes of the blocks for comparing what two texts say: a table does not count the source
/// text that its cells keep
pub fn content_hashes(blocks: &[Block]) -> Vec<u64> {
    blocks
        .iter()
        .map(|b| match b {
            Block::Table(t) => {
                let mut t = t.clone();
                t.adoc_line = None;
                for c in t.rows.iter_mut().flatten() {
                    for p in c.paragraphs.iter_mut() {
                        p.raw_adoc = None;
                    }
                }
                crate::keep::hash_block(&Block::Table(t))
            }
            _ => crate::keep::hash_block(b),
        })
        .collect()
}

fn text_key(unit: &str) -> u64 {
    let t: Vec<&str> = lines_of(unit).into_iter().map(|l| l.trim_end()).collect();
    hash_str(&t.join("\n"))
}

// ---------------------------------------------------------------------------------------------
// Cutting a text
// ---------------------------------------------------------------------------------------------

/// Cuts the text of a segment. `dims` is the size of the table when the segment holds one.
pub fn split(text: &str, d: Dialect, dims: Option<(usize, usize)>) -> Option<Split> {
    let mut lines = lines_of(text);
    let mut tail = String::new();
    while lines.last().is_some_and(|l| blank(l)) {
        tail.insert_str(0, lines.pop().unwrap());
    }
    if lines.is_empty() {
        return None;
    }
    if let Some((rows, cols)) = dims {
        return match d {
            Dialect::Md => split_md_table(&lines, rows, tail),
            Dialect::Adoc => split_adoc_table(&lines, rows, cols, tail),
        };
    }
    split_list(&lines, d, tail)
}

fn is_md_delim(l: &str) -> bool {
    let t = l.trim();
    if !t.contains('-') || !t.contains('|') && !t.starts_with('-') {
        return false;
    }
    t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_md_table(lines: &[&str], rows: usize, tail: String) -> Option<Split> {
    if lines.len() != rows + 1 || lines.len() < 2 || !is_md_delim(lines[1]) || lines.iter().any(|l| blank(l)) {
        return None;
    }
    let units = lines.iter().map(|l| l.to_string()).collect();
    let mut rs = vec![Some(0), None];
    rs.extend((1..rows).map(Some));
    Some(Split { kind: Kind::Table, units, rows: rs, tail })
}

/// The cell separators of a line: (position of the first character, colspan). Returns none for
/// the specs that this does not follow (a row span, a repeat).
fn cell_starts(line: &str) -> Option<Vec<(usize, usize)>> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'|' && (i == 0 || b[i - 1] != b'\\') {
            let mut j = i;
            while j > 0 && (b[j - 1].is_ascii_alphanumeric() || matches!(b[j - 1], b'.' | b'+' | b'*' | b'<' | b'>' | b'^')) {
                j -= 1;
            }
            let attached = j > 0 && !b[j - 1].is_ascii_whitespace();
            let spec = &line[j..i];
            let (begin, span) = if spec.is_empty() || attached {
                (i, 1)
            } else {
                match parse_spec(spec) {
                    Some(Some(span)) => (j, span),
                    Some(None) => return None,
                    None => (i, 1),
                }
            };
            out.push((begin, span));
        }
        i += 1;
    }
    Some(out)
}

/// A cell spec: `Some(Some(colspan))`, `Some(None)` for what is not followed, `None` when it is no spec
fn parse_spec(s: &str) -> Option<Option<usize>> {
    let mut rest = s;
    let mut span = 1usize;
    let num = |r: &str| -> (Option<usize>, usize) {
        let n = r.bytes().take_while(|c| c.is_ascii_digit()).count();
        (r[..n].parse().ok(), n)
    };
    let (a, n) = num(rest);
    let mut follow = true;
    if let Some(a) = a {
        rest = &rest[n..];
        if let Some(r) = rest.strip_prefix('*') {
            let _ = r;
            return Some(None);
        }
        if let Some(r) = rest.strip_prefix('.') {
            let (b, n2) = num(r);
            let b = b?;
            if !r[n2..].starts_with('+') {
                return None;
            }
            if b > 1 {
                follow = false;
            }
            span = a;
            rest = &r[n2 + 1..];
        } else {
            rest = rest.strip_prefix('+')?;
            span = a;
        }
    } else if let Some(r) = rest.strip_prefix('.') {
        let (b, n2) = num(r);
        b?;
        if !r[n2..].starts_with('+') {
            // `.^` and the like are an alignment
            let _ = n2;
        } else {
            return Some(None);
        }
    }
    // The alignment and the style
    let mut r = rest;
    if let Some(x) = r.strip_prefix(['<', '^', '>']) {
        r = x;
    }
    if let Some(x) = r.strip_prefix('.') {
        r = x.strip_prefix(['<', '^', '>'])?;
    }
    if !r.is_empty() && !(r.len() == 1 && "aehlmsvd".contains(r)) {
        return None;
    }
    if !follow {
        return Some(None);
    }
    Some(Some(span))
}

fn split_adoc_table(lines: &[&str], rows: usize, cols: usize, tail: String) -> Option<Split> {
    let a = lines.iter().position(|l| l.trim() == "|===")?;
    let last = lines.len() - 1;
    if last <= a || lines[last].trim() != "|===" {
        return None;
    }
    let body = &lines[a + 1..last];
    // Each row starts at the line where a cell starts with no cell open
    let mut starts: Vec<usize> = Vec::new();
    let mut slots = 0usize;
    for (li, l) in body.iter().enumerate() {
        if blank(l) {
            continue;
        }
        let cells = cell_starts(l)?;
        if cells.is_empty() {
            if starts.is_empty() {
                return None;
            }
            continue;
        }
        for (ci, (pos, span)) in cells.iter().enumerate() {
            if slots == 0 {
                if ci != 0 || !l[..*pos].trim().is_empty() {
                    return None;
                }
                starts.push(li);
            }
            slots += span;
            if slots > cols {
                return None;
            }
            if slots == cols {
                slots = 0;
                if ci + 1 < cells.len() {
                    // The next row would start in the middle of the line
                    return None;
                }
            }
        }
    }
    if slots != 0 || starts.len() != rows {
        return None;
    }
    let mut units = Vec::new();
    let mut rs = Vec::new();
    units.push(lines[..=a].iter().chain(body[..starts[0]].iter()).copied().collect::<String>());
    rs.push(None);
    for (i, s) in starts.iter().enumerate() {
        let e = starts.get(i + 1).copied().unwrap_or(body.len());
        units.push(body[*s..e].concat());
        rs.push(Some(i));
    }
    units.push(lines[last].to_string());
    rs.push(None);
    Some(Split { kind: Kind::Table, units, rows: rs, tail })
}

/// The text of a line is a list marker (`-`, `*`, `+`, `1.` / `*`, `**`, `.`, `1.`)
fn is_marker(line: &str, d: Dialect) -> bool {
    let t = line.trim_start();
    match d {
        Dialect::Md => {
            let mut c = t.chars();
            match c.next() {
                Some('-' | '*' | '+') => matches!(c.next(), Some(' ' | '\t') | None) && !t.trim().is_empty(),
                Some(x) if x.is_ascii_digit() => {
                    let n = t.bytes().take_while(|b| b.is_ascii_digit()).count();
                    n <= 9 && matches!(t.as_bytes().get(n), Some(b'.' | b')')) && matches!(t.as_bytes().get(n + 1), Some(b' ' | b'\t') | None)
                }
                _ => false,
            }
        }
        Dialect::Adoc => {
            let b = t.as_bytes();
            let run = |ch: u8| b.iter().take_while(|c| **c == ch).count();
            let after = |n: usize| matches!(b.get(n), Some(b' ' | b'\t')) && b.len() > n + 1;
            let (s, p) = (run(b'*'), run(b'.'));
            if s > 0 && s <= 5 {
                return after(s);
            }
            if p > 0 && p <= 5 {
                return after(p);
            }
            if b.first() == Some(&b'-') {
                return after(1);
            }
            let n = b.iter().take_while(|c| c.is_ascii_digit()).count();
            n > 0 && b.get(n) == Some(&b'.') && after(n + 1)
        }
    }
}

/// The line opens or closes a fenced or delimited block
fn fence_of(line: &str, d: Dialect) -> Option<String> {
    let t = line.trim();
    match d {
        Dialect::Md => (t.starts_with("```") || t.starts_with("~~~")).then(|| t[..3].to_string()),
        Dialect::Adoc => {
            if t == "--" || t.starts_with("```") {
                return Some(t.to_string());
            }
            let c = t.chars().next()?;
            (t.len() >= 4 && matches!(c, '-' | '.' | '=' | '_' | '*' | '+') && t.chars().all(|x| x == c)).then(|| t.to_string())
        }
    }
}

fn split_list(lines: &[&str], d: Dialect, tail: String) -> Option<Split> {
    let mut starts: Vec<usize> = Vec::new();
    let mut open: Option<String> = None;
    for (i, l) in lines.iter().enumerate() {
        if let Some(f) = fence_of(l, d) {
            match &open {
                Some(o) if *o == f || (d == Dialect::Md && f.starts_with(&o[..1])) => open = None,
                Some(_) => {}
                None => open = Some(f),
            }
            continue;
        }
        if open.is_none() && is_marker(l, d) {
            starts.push(i);
        }
    }
    let first = *starts.first()?;
    if d == Dialect::Md && first != 0 {
        return None;
    }
    // An AsciiDoc paragraph can run into its list without a blank line, and the generator
    // puts one there: the lines before the first item go with the first unit
    if d == Dialect::Md
        && lines[..first].iter().any(|l| {
            let t = l.trim();
            !(t.starts_with('[') && t.ends_with(']')) && !(t.starts_with('.') && !t.starts_with(". "))
        })
    {
        return None;
    }
    let mut units = Vec::new();
    for (k, s) in starts.iter().enumerate() {
        let from = if k == 0 { 0 } else { *s };
        let to = starts.get(k + 1).copied().unwrap_or(lines.len());
        units.push(lines[from..to].concat());
    }
    Some(Split { kind: Kind::List, rows: vec![None; units.len()], units, tail })
}

/// What a list unit is matched by: its text, with the number of the marker left out
fn list_key(unit: &str, d: Dialect) -> u64 {
    let mut out = Vec::new();
    let mut done = false;
    for l in lines_of(unit) {
        let l = l.trim_end();
        if !done && is_marker(l, d) {
            done = true;
            let t = l.trim_start();
            let n = t.bytes().take_while(|b| b.is_ascii_digit()).count();
            if n > 0 {
                out.push(format!("{}#{}", &l[..l.len() - t.len()], &t[n..]));
                continue;
            }
        }
        out.push(l.to_string());
    }
    hash_str(&out.join("\n"))
}

// ---------------------------------------------------------------------------------------------
// Styles
// ---------------------------------------------------------------------------------------------

/// The cells of a pipe row (the text between unescaped pipes), trimmed
fn pipe_cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut prev_bs = false;
    for c in t.chars() {
        if c == '|' && !prev_bs {
            cells.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        prev_bs = c == '\\' && !prev_bs;
    }
    cells.push(cur);
    if t.starts_with('|') {
        cells.remove(0);
    }
    if t.ends_with('|') && !t.ends_with("\\|") && cells.len() > 1 {
        cells.pop();
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

fn pipe_style(line: &str) -> PipeStyle {
    let t = line.trim_end();
    let u = t.trim_start();
    let lead = u.starts_with('|');
    let trail = u.ends_with('|') && !u.ends_with("\\|");
    let inner = &u[usize::from(lead)..u.len() - usize::from(trail && u.len() > 1)];
    PipeStyle { lead, trail, pad_l: inner.starts_with(' '), pad_r: inner.ends_with(' ') }
}

fn render_pipe(cells: &[String], s: PipeStyle) -> String {
    let body: Vec<String> = cells
        .iter()
        .map(|c| {
            if c.is_empty() && (s.pad_l || s.pad_r) {
                " ".to_string()
            } else {
                format!("{}{}{}", if s.pad_l { " " } else { "" }, c, if s.pad_r { " " } else { "" })
            }
        })
        .collect();
    format!("{}{}{}", if s.lead { "|" } else { "" }, body.join("|"), if s.trail { "|" } else { "" })
}

/// The cells of a pipe row with the blanks around them, and what stands before the first pipe
fn raw_cells(line: &str) -> Option<(&str, Vec<&str>)> {
    let t = line.trim_end();
    let lead = t.len() - t.trim_start().len();
    let body = t[lead..].strip_prefix('|')?.strip_suffix('|')?;
    let (mut out, mut from, mut prev_bs) = (Vec::new(), 0, false);
    for (i, c) in body.char_indices() {
        if c == '|' && !prev_bs {
            out.push(&body[from..i]);
            from = i + 1;
        }
        prev_bs = c == '\\' && !prev_bs;
    }
    out.push(&body[from..]);
    Some((&t[..lead], out))
}

/// The width of a text in a monospaced font
fn mono_width(s: &str) -> usize {
    s.chars().map(|c| 1 + crate::md_doc::is_wide(c) as usize).sum()
}

/// The row `new` in the columns of a table whose pipes stand under one another: the cells are
/// filled up with blanks to the width of the column. `i` is the row it stands for
fn in_columns(units: &[String], i: usize, new: &str) -> Option<String> {
    let rows: Vec<_> = units.iter().map(|u| raw_cells(u)).collect::<Option<_>>()?;
    let (lead, old) = &rows[i];
    let (_, cells) = raw_cells(new)?;
    if cells.len() != old.len() || rows.iter().any(|r| r.1.len() != old.len()) {
        return None;
    }
    let mut out = format!("{lead}|");
    for (c, cell) in cells.iter().enumerate() {
        let w = mono_width(old[c]);
        if cell.trim() == old[c].trim() {
            out.push_str(old[c]);
        } else {
            out.push_str(cell);
            if rows.iter().all(|r| mono_width(r.1[c]) == w) {
                out.push_str(&" ".repeat(w.saturating_sub(mono_width(cell))));
            }
        }
        out.push('|');
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Building and merging
// ---------------------------------------------------------------------------------------------

fn keys_of(sp: &Split, d: Dialect, table: Option<&Table>) -> Vec<u64> {
    sp.units
        .iter()
        .enumerate()
        .map(|(i, u)| match (sp.rows[i], table) {
            (Some(r), Some(t)) => row_key(&t.rows[r]),
            _ if sp.kind == Kind::List => list_key(u, d),
            _ => text_key(u),
        })
        .collect()
}

fn indent_of(u: &str) -> usize {
    u.len() - u.trim_start_matches([' ', '\t']).len()
}

fn ends_in_blank(u: &str) -> bool {
    lines_of(u).last().is_some_and(|l| blank(l))
}

impl SourceKeep {
    /// Cuts every table and list segment into units. `blocks` are the blocks the segments
    /// count, and `gen` writes the blocks `from..to` the way the generator does.
    pub fn build_fine(&mut self, blocks: &[Block], d: Dialect, mut gen: impl FnMut(usize, usize) -> String) {
        self.dialect = Some(d);
        for k in 0..self.segs.len() {
            self.segs[k].fine = None;
            let s = &self.segs[k];
            if s.first + s.count > blocks.len() {
                continue;
            }
            let table = match (s.count, blocks.get(s.first)) {
                (1, Some(Block::Table(t))) => Some(t),
                _ => None,
            };
            let dims = match table {
                Some(t) => match table_dims(t) {
                    Some(x) => Some(x),
                    None => continue,
                },
                None => None,
            };
            if table.is_none() && !blocks[s.first..s.first + s.count].iter().all(|b| matches!(b, Block::Para(_))) {
                continue;
            }
            // Reference definitions stand between the items of a list; those before it are not its own
            if !s.defs.is_empty() && (table.is_some() || d != Dialect::Md) {
                continue;
            }
            let Some(src) = split(&s.text, d, dims) else { continue };
            if src.kind == Kind::Table && table.is_none() || src.kind == Kind::List && table.is_some() {
                continue;
            }
            let g0 = gen(s.first, s.first + s.count);
            let Some(gs) = split(&g0, d, dims) else { continue };
            if gs.kind != src.kind || gs.units.len() != src.units.len() || gs.rows != src.rows {
                continue;
            }
            let keys = keys_of(&gs, d, table);
            let ncols = dims.map_or(1, |x| x.1);
            let styles: Vec<UnitStyle> = (0..src.units.len())
                .map(|i| {
                    let u = &src.units[i];
                    let nz = lines_of(u).into_iter().filter(|l| !blank(l)).count();
                    UnitStyle {
                        pipe: pipe_style(u),
                        one_line: nz == 1 && ncols > 1,
                        blank_after: ends_in_blank(u),
                        indent: indent_of(u),
                        g_indent: indent_of(&gs.units[i]),
                    }
                })
                .collect();
            self.segs[k].fine = Some(Fine { kind: src.kind, units: src.units, keys, tail: src.tail, styles });
        }
    }

    /// The text of a unit of the segment `k` without the reference definitions that follow it
    fn own_text<'a>(&self, k: usize, unit: &'a str) -> &'a str {
        let defs = &self.segs[k].defs;
        let mut end = unit.len();
        for l in lines_of(unit).into_iter().rev() {
            let def = !blank(l) && defs.lines().any(|d| d.trim() == l.trim());
            if !def && !blank(l) {
                break;
            }
            end -= l.len();
        }
        let has = !defs.is_empty() && lines_of(&unit[end..]).iter().any(|l| !blank(l));
        if has { unit[..end].trim_end_matches(['\n', '\r']) } else { unit }
    }

    /// The text of the segment `k`, with the units that have not changed as they were read.
    /// `new` are the model blocks of the new text and `g1` the text the generator wrote for them.
    /// `verify(mixed, generated, new)` tells whether the mixed text reads the same as the new
    /// blocks or as the generated text.
    pub fn merge_fine(&self, k: usize, new: &[Block], g1: &str, verify: &mut dyn FnMut(&str, &str, &[Block]) -> bool) -> Option<String> {
        // The items that were changed keep the line breaks of the source; when the result does
        // not read the same, they are written as the generator breaks them
        (0..3).rev().find_map(|mode| self.merge_fine_with(k, new, g1, verify, mode))
    }

    fn merge_fine_with(&self, k: usize, new: &[Block], g1: &str, verify: &mut dyn FnMut(&str, &str, &[Block]) -> bool, mode: u8) -> Option<String> {
        let reflow = mode > 0;
        let d = self.dialect?;
        let fine = self.segs.get(k)?.fine.as_ref()?;
        let table = match (fine.kind, new) {
            (Kind::Table, [Block::Table(t)]) => Some(t),
            (Kind::Table, _) => return None,
            _ => None,
        };
        let dims = match table {
            Some(t) => Some(table_dims(t)?),
            None => None,
        };
        let sp = split(g1, d, dims)?;
        if sp.kind != fine.kind {
            return None;
        }
        let keys = keys_of(&sp, d, table);
        let m = match_keys(&fine.keys, &keys);
        // A segment with nothing left to keep is the generator's text, but for its line breaks
        if m.iter().all(|x| x.is_none()) && !(reflow && fine.kind == Kind::List) {
            return None;
        }
        let eol = if self.crlf { "\r\n" } else { "\n" };
        let mut out = String::new();
        let mut placed = vec![false; fine.units.len()];
        for (j, u) in sp.units.iter().enumerate() {
            match m[j] {
                Some(i) => {
                    out.push_str(&fine.units[i]);
                    if !out.ends_with('\n') && !out.ends_with('\r') {
                        out.push_str(eol);
                    }
                }
                None => {
                    let old = paired(&m, j, fine.units.len());
                    let u = &self.with_references(old.map_or("", |i| &fine.units[i]), u);
                    let mut t = restyle(u, &sp, j, fine, d, old, mode);
                    if mode == 2 && fine.kind == Kind::List {
                        let gone = (0..fine.units.len()).filter(|i| !m.contains(&Some(*i))).map(|i| fine.units[i].as_str());
                        t = old_paragraphs(&t, &gone.collect::<Vec<_>>());
                    }
                    // The definitions under the item stay under it
                    if let Some(i) = old.filter(|&i| !m.contains(&Some(i)) && !std::mem::replace(&mut placed[i], true)) {
                        let own = &fine.units[i][self.own_text(k, &fine.units[i]).len()..];
                        if !own.is_empty() {
                            t.truncate(t.trim_end().len());
                            t.push_str(own);
                        }
                    }
                    let t = if self.crlf { t.replace("\r\n", "\n").replace('\n', "\r\n") } else { t };
                    out.push_str(&t);
                    if !out.ends_with('\n') && !out.ends_with('\r') {
                        out.push_str(eol);
                    }
                }
            }
        }
        // The definitions of an item that was taken out
        let gone: Vec<&str> = lines_of(&self.segs[k].defs).into_iter().filter(|l| !out.contains(l.trim())).collect();
        if !gone.is_empty() {
            out.push_str(eol);
            gone.iter().for_each(|l| out.push_str(l));
        }
        out.push_str(&fine.tail);
        let flat = out.replace("\r\n", "\n");
        let flat_tail = flat.trim_end_matches('\n');
        if !verify(&format!("{flat_tail}\n"), g1, new) {
            return None;
        }
        Some(out)
    }
}

/// The paragraphs of a unit that say what a paragraph of the units `old` said, as they stood there
/// (the text under an item goes to the next item when a new one is put between)
fn old_paragraphs(unit: &str, old: &[&str]) -> String {
    let chunks = |t: &'_ str| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut was = None;
        for l in lines_of(t) {
            match out.last_mut() {
                Some(c) if was == Some(blank(l)) => c.push_str(l),
                _ => out.push(l.to_string()),
            }
            was = Some(blank(l));
        }
        out
    };
    let have: Vec<String> = old.iter().flat_map(|u| chunks(u)).filter(|c| c.lines().count() > 1 && !blank(c)).collect();
    chunks(unit)
        .into_iter()
        .map(|c| match have.iter().find(|h| h.split_whitespace().eq(c.split_whitespace())) {
            Some(h) if indent_of(h) == indent_of(&c) => h.clone(),
            _ => c,
        })
        .collect()
}

/// For each new key, the index of the old key it equals, in the order of both
fn match_keys(old: &[u64], new: &[u64]) -> Vec<Option<usize>> {
    let (n, m) = (old.len(), new.len());
    let mut out = vec![None; m];
    let mut pre = 0;
    while pre < n.min(m) && old[pre] == new[pre] {
        out[pre] = Some(pre);
        pre += 1;
    }
    let mut suf = 0;
    while suf < n.min(m) - pre && old[n - 1 - suf] == new[m - 1 - suf] {
        out[m - 1 - suf] = Some(n - 1 - suf);
        suf += 1;
    }
    let (a, b) = (&old[pre..n - suf], &new[pre..m - suf]);
    if a.is_empty() || b.is_empty() || a.len().saturating_mul(b.len()) > 16_000_000 {
        return out;
    }
    let (la, lb) = (a.len(), b.len());
    let w = lb + 1;
    let mut t = vec![0u32; (la + 1) * w];
    for i in (0..la).rev() {
        for j in (0..lb).rev() {
            t[i * w + j] = if a[i] == b[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < la && j < lb {
        if a[i] == b[j] {
            out[pre + j] = Some(pre + i);
            i += 1;
            j += 1;
        } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// A unit that the generator wrote, in the style of the source around it
fn restyle(unit: &str, sp: &Split, j: usize, fine: &Fine, d: Dialect, old: Option<usize>, mode: u8) -> String {
    if fine.kind == Kind::List {
        // The source unit of the same level that is nearest
        let (g, at) = (indent_of(unit), old.unwrap_or(0) as isize);
        let near = fine.styles.iter().enumerate().filter(|(_, x)| x.g_indent == g).min_by_key(|(i, _)| (*i as isize - at).abs());
        let mut t = near.map_or_else(|| unit.to_string(), |(_, st)| reindent(unit, *st));
        // The bullet of the source (`*`, `+`): another one would start a new list
        if let (Dialect::Md, Some((i, _))) = (d, near) {
            let bullet = fine.units[i].trim_start().chars().next().filter(|c| matches!(c, '*' | '+'));
            let lead = t.len() - t.trim_start().len();
            if let (Some(c), true) = (bullet, t[lead..].starts_with("- ")) {
                t.replace_range(lead..lead + 1, c.encode_utf8(&mut [0; 4]));
            }
        }
        // The blank line after the item is as in the source
        if let (Dialect::Md, 1.., Some(o)) = (d, mode, old.and_then(|i| fine.units.get(i))) {
            match (ends_in_blank(o), ends_in_blank(&t)) {
                (false, true) => t = format!("{}\n", t.trim_end()),
                (true, false) => t.push('\n'),
                _ => {}
            }
        }
        if mode > 0 {
            if let Some(o) = old.and_then(|i| fine.units.get(i)) {
                // The whole segment is checked after all its units are put together
                if let Some(r) = crate::keep_reflow::reflow_unit(o, &t, mode == 2, &mut |_| true) {
                    return r;
                }
            }
        }
        return t;
    }
    let Some(st) = old.and_then(|i| fine.styles.get(i)).copied() else { return unit.to_string() };
    match d {
        Dialect::Md => {
            let line = unit.trim_end_matches(['\n', '\r']);
            let new = render_pipe(&pipe_cells(line), st.pipe);
            format!("{}\n", old.and_then(|i| in_columns(&fine.units, i, &new)).unwrap_or(new))
        }
        Dialect::Adoc => {
            if sp.rows[j].is_none() {
                return unit.to_string();
            }
            let mut text = unit.to_string();
            if !st.one_line {
                // The source writes each cell on a line of its own: so does this row
                let mut o = String::new();
                for line in lines_of(unit) {
                    let cells = if blank(line) { None } else { cell_starts(line).filter(|c| c.len() > 1) };
                    match cells {
                        Some(cells) => {
                            let line = line.trim_end();
                            for (c, (pos, _)) in cells.iter().enumerate() {
                                let end = cells.get(c + 1).map_or(line.len(), |x| x.0);
                                o.push_str(line[*pos..end].trim_end());
                                o.push('\n');
                            }
                        }
                        None => o.push_str(line),
                    }
                }
                text = o;
            }
            if st.blank_after && !ends_in_blank(&text) {
                text.push('\n');
            }
            if !st.blank_after && ends_in_blank(&text) {
                text = text.trim_end().to_string();
                text.push('\n');
            }
            // The marks of the text of the cells (`**bold**`) are those of the source
            if mode > 0 {
                if let Some(o) = old.and_then(|i| fine.units.get(i)) {
                    if let Some(r) = crate::keep_reflow::reflow_marks(o, &text, mode == 2) {
                        return r;
                    }
                }
            }
            text
        }
    }
}

/// A list paragraph (an item, or a paragraph that goes on under an item)
pub fn is_item_block(b: &Block) -> bool {
    matches!(b, Block::Para(p) if p.list != ListKind::None || p.indent > 0)
}

/// The old unit that a new unit that has no match stands in for: the one in the same place
/// between the matched units, or the matched one before it
fn paired(m: &[Option<usize>], j: usize, old_len: usize) -> Option<usize> {
    let prev = (0..j).rev().find_map(|x| m[x].map(|o| (x, o)));
    let next = (j + 1..m.len()).find_map(|x| m[x]);
    let (pj, po) = prev.map_or((0, 0), |(x, o)| (x + 1, o + 1));
    let hi = next.unwrap_or(old_len);
    let at = po + (j - pj);
    if at < hi {
        Some(at)
    } else {
        prev.map(|(_, o)| o).or(next)
    }
}

/// A generated list item moved to the indent that the source uses for the same level
fn reindent(unit: &str, st: UnitStyle) -> String {
    if st.indent == st.g_indent {
        return unit.to_string();
    }
    lines_of(unit)
        .into_iter()
        .map(|l| {
            if blank(l) {
                l.to_string()
            } else if st.indent > st.g_indent {
                format!("{}{l}", " ".repeat(st.indent - st.g_indent))
            } else {
                let cut = (st.g_indent - st.indent).min(l.len() - l.trim_start_matches(' ').len());
                l[cut..].to_string()
            }
        })
        .collect()
}

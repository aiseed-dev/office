//! Tables (xlsx `table`, ECMA-376 18.5.1.2) and filters follow the lines and cells that are
//! deleted, as the tables of Euro-Office do (`AutoFilters.isEmptyAutoFilters`,
//! `isActiveCellsCrossHalfFTable`, `checkDeleteAllRowsFormatTable`, `TablePart.deleteTableColumns`,
//! sdkjs cell/model/autofilters.js and WorkbookElems.js):
//! - a table that lies wholly in the deleted lines or cells is gone, with its filter, and the
//!   structured references to it become `#REF!`;
//! - a table of which only a part of the rows below its heading row, or some columns, are
//!   deleted gets smaller; a column that goes takes its name, filter and calculated column with
//!   it, and the structured references to it become `#REF!`;
//! - deleting the heading row (or a part of it) without the whole table is refused;
//! - deleting all the data rows leaves one empty data row;
//! - a table below (right of) deleted cells that shifts moves with them.

use super::lineedit::{escape_xml, map_tag, rewrite_sheet_formulas, unescape_xml, LineEdit};
use super::types::*;

/// What happens to the lines or cells: how a row, a column or a range is carried along.
#[derive(Clone, Copy)]
pub(crate) enum Edit {
    /// The lines `lo..=hi` are deleted
    Delete { lo: u32, hi: u32, is_row: bool },
    /// One line is inserted at `at`
    Insert { at: u32, is_row: bool },
    /// Cells move by this much (cells deleted with a shift)
    Delta { dr: i64, dc: i64 },
}

impl Edit {
    fn line(&self) -> Option<LineEdit<'static>> {
        match *self {
            Edit::Delete { lo, hi, is_row } => Some(LineEdit { sheet: "", at: lo, delta: -((hi - lo + 1) as i64), is_row }),
            Edit::Insert { at, is_row } => Some(LineEdit { sheet: "", at, delta: 1, is_row }),
            Edit::Delta { .. } => None,
        }
    }

    /// Where a range stands after the edit; None when it is gone
    pub(crate) fn rect(&self, a: Pos, b: Pos) -> Option<(Pos, Pos)> {
        match (self.line(), *self) {
            (Some(l), _) => l.rect(a, b),
            (None, Edit::Delta { dr, dc }) => {
                let m = |p: Pos| Pos::new((p.row as i64 + dr).max(0) as u32, (p.col as i64 + dc).max(0) as u32);
                Some((m(a), m(b)))
            }
            _ => None,
        }
    }

    /// Where a column stands after the edit; None when it is deleted
    pub(crate) fn col(&self, c: u32) -> Option<u32> {
        match *self {
            Edit::Delete { lo, hi, is_row: false } => {
                if c < lo {
                    Some(c)
                } else if c > hi {
                    Some(c - (hi - lo + 1))
                } else {
                    None
                }
            }
            Edit::Insert { at, is_row: false } => Some(if c >= at { c + 1 } else { c }),
            Edit::Delta { dc, .. } => Some((c as i64 + dc).max(0) as u32),
            _ => Some(c),
        }
    }

    fn row(&self, r: u32) -> Option<u32> {
        match *self {
            Edit::Delete { lo, hi, is_row: true } => {
                if r < lo {
                    Some(r)
                } else if r > hi {
                    Some(r - (hi - lo + 1))
                } else {
                    None
                }
            }
            Edit::Insert { at, is_row: true } => Some(if r >= at { r + 1 } else { r }),
            Edit::Delta { dr, .. } => Some((r as i64 + dr).max(0) as u32),
            _ => Some(r),
        }
    }
}

/// The names that structured references use for the columns of a table: the heading cells, or
/// the names the file gave when there is no heading row.
fn column_names(sh: &Sheet, t: &TableDef) -> Vec<String> {
    (t.a.col..=t.b.col)
        .enumerate()
        .map(|(i, c)| {
            if t.header {
                sh.get(Pos::new(t.a.row, c)).map(|x| x.value.display()).unwrap_or_default()
            } else {
                t.col_names.get(i).cloned().unwrap_or_default()
            }
        })
        .collect()
}

/// The names that a structured reference mentions between its brackets: columns, not the
/// `#All`-like specifiers. `[[#This Row],[Cost]]`, `[@Cost]`, `[Cost]`, `[[A]:[B]]`.
fn mentioned_columns(inner: &str) -> Vec<String> {
    let ch: Vec<char> = inner.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut bare = String::new();
    let mut i = 0;
    let flush = |bare: &mut String, out: &mut Vec<String>| {
        let t = bare.trim().trim_start_matches('@').trim().to_string();
        if !t.is_empty() && !t.starts_with('#') {
            out.push(t);
        }
        bare.clear();
    };
    while i < ch.len() {
        match ch[i] {
            '\'' if i + 1 < ch.len() => {
                bare.push(ch[i + 1]);
                i += 2;
            }
            '[' => {
                flush(&mut bare, &mut out);
                let mut name = String::new();
                i += 1;
                while i < ch.len() && ch[i] != ']' {
                    if ch[i] == '\'' && i + 1 < ch.len() {
                        i += 1;
                    }
                    name.push(ch[i]);
                    i += 1;
                }
                i += 1;
                let n = name.trim();
                if !n.is_empty() && !n.starts_with('#') {
                    out.push(n.to_string());
                }
            }
            ',' | ':' => {
                flush(&mut bare, &mut out);
                i += 1;
            }
            c => {
                bare.push(c);
                i += 1;
            }
        }
    }
    flush(&mut bare, &mut out);
    out
}

/// The end (index of the closing `]`) of the bracket that opens at `open`
fn bracket_end(ch: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = open;
    while i < ch.len() {
        match ch[i] {
            '\'' => i += 1,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The formula with every structured reference that `gone` names replaced by `#REF!`. `gone`
/// gets the table name of the reference (the `own` table for `[@Cost]` that has none) and the
/// columns it mentions. Text in quotes is left alone. None: nothing changed.
pub(crate) fn rewrite_struct_refs(formula: &str, own: Option<&str>, gone: &dyn Fn(&str, &[String]) -> bool) -> Option<String> {
    if !formula.contains('[') {
        return None;
    }
    let ch: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    while i < ch.len() {
        if ch[i] == '"' {
            out.push('"');
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                i += 1;
                if ch[i - 1] == '"' {
                    break;
                }
            }
            continue;
        }
        let before = i > 0 && (ident(ch[i - 1]) || ch[i - 1] == ']');
        if !before && (ident(ch[i]) || ch[i] == '[') {
            let mut j = i;
            while j < ch.len() && ident(ch[j]) {
                j += 1;
            }
            if ch.get(j) == Some(&'[') {
                if let Some(e) = bracket_end(&ch, j) {
                    let name: String = ch[i..j].iter().collect();
                    let inner: String = ch[j + 1..e].iter().collect();
                    let tname = if name.is_empty() { own.map(|s| s.to_string()) } else { Some(name) };
                    if tname.is_some_and(|n| gone(&n, &mentioned_columns(&inner))) {
                        out.push_str("#REF!");
                    } else {
                        out.extend(&ch[i..=e]);
                    }
                    i = e + 1;
                    continue;
                }
            }
            if j > i {
                out.extend(&ch[i..j]);
                i = j;
                continue;
            }
        }
        out.push(ch[i]);
        i += 1;
    }
    (out != formula).then_some(out)
}

/// A reference in the text of a part (`ref="A2:B3"`) through the edit; None: a reference is gone
fn map_ref_attrs(xml: &str, e: &Edit) -> Option<String> {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(i) = rest.find("ref=\"") {
        let s = i + 5;
        let end = s + rest[s..].find('"')?;
        out.push_str(&rest[..s]);
        let t = &rest[s..end];
        let (a, b) = match t.split_once(':') {
            Some((a, b)) => (Pos::parse(a)?, Pos::parse(b)?),
            None => (Pos::parse(t)?, Pos::parse(t)?),
        };
        let (p, q) = e.rect(a, b)?;
        out.push_str(&if p == q { p.a1() } else { format!("{}:{}", p.a1(), q.a1()) });
        rest = &rest[end..];
    }
    out.push_str(rest);
    Some(out)
}

/// The column buttons the file hides (`filterColumn colId=".."`) follow the columns
fn map_button_cols(xml: &str, deleted: &[usize], inserted: Option<usize>) -> String {
    let mut out = String::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<filterColumn ") {
        out.push_str(&rest[..i]);
        let r = &rest[i..];
        let end = match r.find("/>") {
            Some(e) => e + 2,
            None => r.find("</filterColumn>").map(|e| e + "</filterColumn>".len()).unwrap_or(r.len()),
        };
        let el = &r[..end];
        let id = el.find("colId=\"").and_then(|p| {
            let s = p + 7;
            el[s..].find('"').and_then(|q| el[s..s + q].parse::<usize>().ok().map(|n| (s, s + q, n)))
        });
        match id {
            Some((s, q, n)) => {
                if deleted.contains(&n) {
                } else {
                    let m = n - deleted.iter().filter(|d| **d < n).count();
                    let m = match inserted {
                        Some(k) if m >= k => m + 1,
                        _ => m,
                    };
                    out.push_str(&el[..s]);
                    out.push_str(&m.to_string());
                    out.push_str(&el[q..]);
                }
            }
            None => out.push_str(el),
        }
        rest = &r[end..];
    }
    out.push_str(rest);
    out
}

/// Puts a filter (of the sheet or of a table) in the place the edit gives it, with the criteria
/// of the columns that stay and the last sort when its columns stay.
fn remap_filter(f: &mut SheetFilter, e: &Edit, a: Pos, b: Pos) {
    f.a = a;
    f.b = b;
    f.cols = std::mem::take(&mut f.cols)
        .into_iter()
        .filter_map(|c| e.col(c.col).map(|col| FilterCol { col, crit: c.crit }))
        .collect();
    f.sort = f.sort.take().and_then(|s| {
        let (sa, sb) = e.rect(s.a, s.b)?;
        let keys: Option<Vec<SortKey>> = s
            .keys
            .iter()
            .map(|k| (if s.by_row { e.row(k.index) } else { e.col(k.index) }).map(|index| SortKey { index, desc: k.desc }))
            .collect();
        Some(SortState { a: sa, b: sb, keys: keys?, case_sensitive: s.case_sensitive, by_row: s.by_row })
    });
}

/// How a table comes out of an edit of lines
enum Fate {
    Gone,
    /// New corners, the columns (relative to the table) that go, the total row goes
    Becomes(Pos, Pos, Vec<usize>, bool),
}

fn lines_fate(t: &TableDef, lo: u32, hi: u32, is_row: bool) -> Fate {
    let (t0, t1) = if is_row { (t.a.row, t.b.row) } else { (t.a.col, t.b.col) };
    if lo <= t0 && hi >= t1 {
        return Fate::Gone;
    }
    // How many of the deleted lines are at or before `x`
    let upto = |x: i64| -> u32 { (hi as i64).min(x).saturating_sub(lo as i64 - 1).max(0) as u32 };
    let n0 = upto(t0 as i64 - 1);
    let n1 = upto(t1 as i64);
    let (mut a, mut b) = (t.a, t.b);
    let mut del = Vec::new();
    if is_row {
        a.row -= n0;
        b.row -= n1;
    } else {
        a.col -= n0;
        b.col -= n1;
        for c in lo.max(t0)..=hi.min(t1) {
            del.push((c - t0) as usize);
        }
    }
    let totals_off = is_row && t.totals && lo <= t1 && hi >= t1;
    Fate::Becomes(a, b, del, totals_off)
}

impl Sheet {
    /// A table (by index) is put at new corners after `e`; its columns `del` (relative) have
    /// gone. Everything the table keeps follows: the filter and its criteria, the sort, the
    /// total row, the names of the columns, and what the file kept.
    fn table_becomes(&mut self, idx: usize, a: Pos, b: Pos, del: &[usize], totals_off: bool, e: &Edit, names: &[String], ins: Option<usize>, set_corners: bool) {
        let t = &mut self.tables[idx];
        if set_corners {
            t.a = a;
            t.b = b;
        }
        if totals_off {
            t.totals = false;
            t.total_keep.clear();
        }
        if !del.is_empty() {
            let drop = |v: &mut Vec<Option<String>>| {
                for i in del.iter().rev() {
                    if *i < v.len() {
                        v.remove(*i);
                    }
                }
            };
            drop(&mut t.total_keep);
            for i in del.iter().rev() {
                if *i < t.col_names.len() {
                    t.col_names.remove(*i);
                }
            }
        }
        let (name, totals) = (t.name.clone(), t.totals);
        let last = if totals && b.row > a.row { b.row - 1 } else { b.row };
        if let Some(f) = self.table_filters.get_mut(&name) {
            remap_filter(f, e, a, Pos::new(last, b.col));
        }
        if let Some(k) = self.table_keep.get_mut(&name) {
            let gone: Vec<&String> = del.iter().filter_map(|i| names.get(*i)).collect();
            k.cols.retain(|c| !gone.iter().any(|g| **g == c.0));
            if !k.filter_buttons.is_empty() {
                k.filter_buttons = map_button_cols(&k.filter_buttons, del, ins);
            }
            if !k.sort_state.is_empty() {
                // The sort of the table is dropped when a column went
                k.sort_state = if del.is_empty() { map_ref_attrs(&k.sort_state, e).unwrap_or_default() } else { String::new() };
            }
        }
    }

    /// The filter of the sheet follows an edit of the lines or cells
    fn sheet_filter_follows(&mut self, e: &Edit) {
        let Some(f) = self.filter.as_mut() else { return };
        let header_gone = matches!(*e, Edit::Delete { lo, hi, is_row: true } if lo <= f.a.row && f.a.row <= hi);
        let whole_gone = match *e {
            Edit::Delete { lo, hi, is_row: false } => lo <= f.a.col && hi >= f.b.col,
            Edit::Delete { lo, hi, is_row: true } => lo <= f.a.row && hi >= f.b.row,
            _ => false,
        };
        if header_gone || whole_gone {
            self.filter = None;
            return;
        }
        match e.rect(f.a, f.b) {
            Some((a, b)) => remap_filter(f, e, a, b),
            None => self.filter = None,
        }
    }

    /// The filters of the sheet and of the tables, and what the tables keep, follow one inserted
    /// line. Call it before `insert_into_tables`, which moves the tables themselves.
    pub(crate) fn filters_follow_insert(&mut self, at: u32, is_row: bool) {
        let e = Edit::Insert { at, is_row };
        self.sheet_filter_follows(&e);
        for i in 0..self.tables.len() {
            let t = self.tables[i].clone();
            let names = column_names(self, &t);
            let Some((a, b)) = e.rect(t.a, t.b) else { continue };
            let ins = (!is_row && at > t.a.col && at <= t.b.col).then(|| (at - t.a.col) as usize);
            self.table_becomes(i, a, b, &[], false, &e, &names, ins, false);
        }
    }
}

impl Book {
    /// Refuses what Euro-Office refuses: deleting a part of a table that holds its heading
    /// row, and deleting a whole table together with a part of another.
    pub fn can_remove_lines(&self, si: usize, lo: u32, hi: u32, is_row: bool) -> Result<(), String> {
        let Some(sh) = self.sheets.get(si) else { return Ok(()) };
        let (mut whole, mut part) = (false, false);
        for t in &sh.tables {
            let (t0, t1) = if is_row { (t.a.row, t.b.row) } else { (t.a.col, t.b.col) };
            if hi < t0 || lo > t1 {
                continue;
            }
            if lo <= t0 && hi >= t1 {
                whole = true;
            } else {
                part = true;
                if is_row && lo <= t0 {
                    return Err("table-part".into());
                }
            }
            if whole && part {
                return Err("table-part".into());
            }
        }
        Ok(())
    }

    /// Rewrites the structured references: those to the tables in `gone` and to the columns in
    /// `cols` (table, names) become `#REF!`, in every formula of the workbook, and for `own`
    /// cells (inside a table, with `[@Cost]` without a table name) too
    fn drop_struct_refs(&mut self, si: usize, gone: &[String], cols: &[(String, Vec<String>)]) {
        if gone.is_empty() && cols.is_empty() {
            return;
        }
        let hit = |t: &str, mentioned: &[String]| -> bool {
            let t = t.to_lowercase();
            gone.iter().any(|g| g.to_lowercase() == t)
                || cols.iter().any(|(n, names)| n.to_lowercase() == t && mentioned.iter().any(|m| names.iter().any(|x| x.to_lowercase() == m.to_lowercase())))
        };
        for s in self.sheets.iter_mut() {
            rewrite_sheet_formulas(s, &|f| rewrite_struct_refs(f, None, &hit));
        }
        if let Some(s) = self.sheets.get_mut(si) {
            let tables = s.tables.clone();
            for c in s.cells.iter_mut().filter_map(|(p, c)| tables.iter().find(|t| t.contains(*p)).map(|t| (t, c))) {
                if let Some(f) = c.1.formula.as_deref().and_then(|f| rewrite_struct_refs(f, Some(&c.0.name), &hit)) {
                    c.1.formula = Some(f);
                }
            }
            // The formulas the columns of a table keep as the file wrote them
            for t in &tables {
                if let Some(k) = s.table_keep.get_mut(&t.name) {
                    for col in k.cols.iter_mut() {
                        for tag in ["calculatedColumnFormula", "totalsRowFormula"] {
                            if let Some(x) = map_tag_named(&col.2, tag, &mut |body| {
                                let f = unescape_xml(body);
                                Some(escape_xml(&rewrite_struct_refs(&f, Some(&t.name), &hit).unwrap_or(f)))
                            }) {
                                col.2 = x;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Deletes the lines `lo..=hi` of the sheet `si` with the references to them and the tables
    /// and filters that lie on them. `Err("table-part")`: refused as Euro-Office refuses it, and
    /// nothing was changed.
    pub fn remove_lines_at(&mut self, si: usize, lo: u32, hi: u32, is_row: bool) -> Result<(), String> {
        let large = self.sheets.get(si).is_none_or(|s| s.data.is_some());
        if !large {
            self.can_remove_lines(si, lo, hi, is_row)?;
        }
        let mut lo = lo;
        if !large && is_row {
            // Deleting all the data rows of a table leaves its first data row, emptied
            let sh = &mut self.sheets[si];
            let hit = sh
                .tables
                .iter()
                .find(|t| t.header && lo == t.a.row + 1 && hi >= lo && (hi >= t.b.row || (t.totals && hi + 1 >= t.b.row)))
                .map(|t| (t.a.col, t.b.col));
            if let Some((c0, c1)) = hit {
                for c in c0..=c1 {
                    if let Some(x) = sh.cells.get_mut(&Pos::new(lo, c)) {
                        x.formula = None;
                        x.value = Value::Empty;
                    }
                }
                lo += 1;
            }
        }
        if lo > hi {
            return Ok(());
        }
        let e = Edit::Delete { lo, hi, is_row };
        let mut gone_names: Vec<String> = Vec::new();
        let mut cols_gone: Vec<(String, Vec<String>)> = Vec::new();
        let mut plan: Vec<(usize, Fate, Vec<String>)> = Vec::new();
        if !large {
            let sh = &self.sheets[si];
            for (i, t) in sh.tables.iter().enumerate() {
                let t1 = if is_row { t.b.row } else { t.b.col };
                if lo > t1 {
                    continue;
                }
                let names = column_names(sh, t);
                match lines_fate(t, lo, hi, is_row) {
                    Fate::Gone => {
                        gone_names.push(t.name.clone());
                        plan.push((i, Fate::Gone, names));
                    }
                    Fate::Becomes(a, b, del, off) => {
                        if !del.is_empty() {
                            cols_gone.push((t.name.clone(), del.iter().filter_map(|k| names.get(*k).cloned()).collect()));
                        }
                        plan.push((i, Fate::Becomes(a, b, del, off), names));
                    }
                }
            }
            self.drop_struct_refs(si, &gone_names, &cols_gone);
        }
        for at in (lo..=hi).rev() {
            if is_row {
                self.remove_row_at(si, at);
            } else {
                self.remove_col_at(si, at);
            }
        }
        if large {
            return Ok(());
        }
        let sh = &mut self.sheets[si];
        sh.sheet_filter_follows(&e);
        let mut dead: Vec<usize> = Vec::new();
        for (i, fate, names) in plan {
            match fate {
                Fate::Gone => dead.push(i),
                Fate::Becomes(a, b, del, off) => sh.table_becomes(i, a, b, &del, off, &e, &names, None, true),
            }
        }
        sh.remove_tables(dead);
        Ok(())
    }

    /// Deletes cells with a shift (`left`: the cells to the right move left, else those below
    /// move up) with the tables and filters that lie in them or move with them. Tables and
    /// filters are refused as `remove_lines_at` does.
    pub fn delete_cells_with_tables(&mut self, si: usize, a: Pos, b: Pos, left: bool) -> Result<usize, String> {
        let (r0, r1, c0, c1) = (a.row.min(b.row), a.row.max(b.row), a.col.min(b.col), a.col.max(b.col));
        let within = |p: Pos, q: Pos| p.row >= r0 && q.row <= r1 && p.col >= c0 && q.col <= c1;
        let meets = |p: Pos, q: Pos| p.row <= r1 && q.row >= r0 && p.col <= c1 && q.col >= c0;
        let mut gone: Vec<usize> = Vec::new();
        let mut moves: Vec<usize> = Vec::new();
        let mut names_gone: Vec<String> = Vec::new();
        let mut filter_gone = false;
        {
            let sh = self.sheets.get(si).ok_or("no such sheet")?;
            let mut part = false;
            for (i, t) in sh.tables.iter().enumerate() {
                if meets(t.a, t.b) {
                    if within(t.a, t.b) {
                        gone.push(i);
                        names_gone.push(t.name.clone());
                    } else {
                        part = true;
                    }
                    continue;
                }
                // A table beyond the cells: it moves when it lies in the band that shifts, and
                // a part of it in the band cannot move
                let beyond = if left { t.a.col > c0 } else { t.a.row > r0 };
                if !beyond {
                    continue;
                }
                let (in_band, touches) = if left {
                    (t.a.row >= r0 && t.b.row <= r1, t.a.row <= r1 && t.b.row >= r0)
                } else {
                    (t.a.col >= c0 && t.b.col <= c1, t.a.col <= c1 && t.b.col >= c0)
                };
                if in_band {
                    moves.push(i);
                } else if touches {
                    part = true;
                }
            }
            if part {
                return Err("table-part".into());
            }
            if let Some(f) = &sh.filter {
                filter_gone = meets(f.a, f.b) && within(f.a, f.b);
            }
        }
        let n = if left { c1 - c0 + 1 } else { r1 - r0 + 1 } as i64;
        let e = if left { Edit::Delta { dr: 0, dc: -n } } else { Edit::Delta { dr: -n, dc: 0 } };
        let removed = self.delete_cells_at(si, a, b, left)?;
        self.drop_struct_refs_tables(si, &names_gone);
        let sh = &mut self.sheets[si];
        if filter_gone {
            sh.filter = None;
        } else if let Some(f) = sh.filter.as_mut() {
            let beyond = if left { f.a.col > c0 } else { f.a.row > r0 };
            let in_band = if left { f.a.row >= r0 && f.b.row <= r1 } else { f.a.col >= c0 && f.b.col <= c1 };
            if beyond && in_band && !meets(f.a, f.b) {
                if let Some((p, q)) = e.rect(f.a, f.b) {
                    remap_filter(f, &e, p, q);
                }
            }
        }
        for i in moves {
            let t = sh.tables[i].clone();
            if let Some((p, q)) = e.rect(t.a, t.b) {
                let names: Vec<String> = (p.col..=q.col).enumerate().map(|(k, c)| if t.header { sh.get(Pos::new(p.row, c)).map(|x| x.value.display()).unwrap_or_default() } else { t.col_names.get(k).cloned().unwrap_or_default() }).collect();
                sh.table_becomes(i, p, q, &[], false, &e, &names, None, true);
            }
        }
        sh.remove_tables(gone);
        Ok(removed)
    }

    /// Structured references to deleted tables become `#REF!`
    fn drop_struct_refs_tables(&mut self, si: usize, gone: &[String]) {
        self.drop_struct_refs(si, gone, &[]);
    }
}

impl Sheet {
    /// Removes tables by index, with the filter and what the file kept for them
    fn remove_tables(&mut self, mut idx: Vec<usize>) {
        idx.sort_unstable();
        for i in idx.into_iter().rev() {
            let t = self.tables.remove(i);
            self.table_filters.remove(&t.name);
            self.table_keep.remove(&t.name);
        }
    }
}

/// `map_tag` for an element that may have attributes (`<calculatedColumnFormula array="1">`)
fn map_tag_named(xml: &str, tag: &str, f: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    map_tag(xml, tag, f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(r: u32, c: u32) -> Pos {
        Pos::new(r, c)
    }

    fn text(s: &str) -> Cell {
        Cell { formula: None, value: Value::Text(s.into()), fmt: Default::default() }
    }

    fn num(n: f64) -> Cell {
        Cell { formula: None, value: Value::Number(n), fmt: Default::default() }
    }

    fn form(f: &str) -> Cell {
        Cell { formula: Some(f.into()), value: Value::Empty, fmt: Default::default() }
    }

    /// Items at A2:C6 (heading Item, Cost, Qty; four data rows), a filter on it, and formulas
    /// beside it
    fn book() -> Book {
        let mut s = Sheet::default();
        s.name = "S1".into();
        for (c, h) in ["Item", "Cost", "Qty"].iter().enumerate() {
            s.set(at(1, c as u32), text(h));
        }
        for r in 2..=5u32 {
            s.set(at(r, 0), text("x"));
            s.set(at(r, 1), num(r as f64));
            s.set(at(r, 2), num(1.0));
        }
        s.tables.push(TableDef { name: "Items".into(), a: at(1, 0), b: at(5, 2), ..Default::default() });
        s.table_filters.insert(
            "Items".into(),
            SheetFilter {
                a: at(1, 0),
                b: at(5, 2),
                cols: vec![FilterCol { col: 1, crit: FilterCrit::Values { shown: vec!["2".into()], blank: false } }, FilterCol { col: 2, crit: FilterCrit::Average { above: true } }],
                sort: None,
            },
        );
        s.set(at(0, 5), form("SUM(Items[Cost])+SUM(Items[Qty])"));
        s.set(at(1, 5), form("Items[[#Totals],[Cost]]"));
        s.set(at(2, 5), form("SUM(Items[[Cost]:[Qty]])"));
        let mut b = Book::default();
        b.sheets.push(s);
        b
    }

    fn fm(b: &Book, r: u32, c: u32) -> String {
        b.sheets[0].get(at(r, c)).and_then(|x| x.formula.clone()).unwrap_or_default()
    }

    #[test]
    fn a_deleted_column_goes_with_its_filter_and_its_references() {
        let mut b = book();
        b.remove_lines_at(0, 1, 1, false).unwrap();
        let t = &b.sheets[0].tables[0];
        assert_eq!((t.a, t.b), (at(1, 0), at(5, 1)));
        let f = &b.sheets[0].table_filters["Items"];
        assert_eq!((f.a, f.b), (at(1, 0), at(5, 1)));
        // the filter of Cost went; the one of Qty (column 2) is column 1 now
        assert_eq!(f.cols.len(), 1);
        assert_eq!(f.cols[0].col, 1);
        assert_eq!(fm(&b, 0, 4), "SUM(#REF!)+SUM(Items[Qty])");
        assert_eq!(fm(&b, 1, 4), "#REF!");
        assert_eq!(fm(&b, 2, 4), "SUM(#REF!)");
    }

    #[test]
    fn deleting_the_columns_before_a_table_moves_it_with_its_filter() {
        let mut b = book();
        b.sheets[0].tables[0].a.col = 1;
        b.sheets[0].tables[0].b.col = 3;
        b.sheets[0].table_filters.get_mut("Items").unwrap().a.col = 1;
        b.sheets[0].table_filters.get_mut("Items").unwrap().b.col = 3;
        b.remove_lines_at(0, 0, 0, false).unwrap();
        let t = &b.sheets[0].tables[0];
        assert_eq!((t.a.col, t.b.col), (0, 2));
        assert_eq!(b.sheets[0].table_filters["Items"].a.col, 0);
    }

    #[test]
    fn a_table_in_the_deleted_columns_is_gone_with_its_part() {
        let mut b = book();
        b.remove_lines_at(0, 0, 2, false).unwrap();
        assert!(b.sheets[0].tables.is_empty());
        assert!(b.sheets[0].table_filters.is_empty());
        assert_eq!(fm(&b, 0, 2), "#REF!+SUM(#REF!)".replace("#REF!+SUM(#REF!)", "SUM(#REF!)+SUM(#REF!)"));
    }

    #[test]
    fn deleted_data_rows_make_the_table_smaller_and_the_total_row_goes() {
        let mut b = book();
        b.remove_lines_at(0, 3, 4, true).unwrap();
        let t = &b.sheets[0].tables[0];
        assert_eq!((t.a, t.b), (at(1, 0), at(3, 2)));
        assert_eq!(b.sheets[0].table_filters["Items"].b, at(3, 2));
        // a table with a total row loses the row when it is deleted
        let mut b = book();
        b.sheets[0].tables[0].totals = true;
        b.remove_lines_at(0, 4, 5, true).unwrap();
        let t = &b.sheets[0].tables[0];
        assert!(!t.totals);
        assert_eq!(t.b, at(3, 2));
    }

    #[test]
    fn the_heading_row_cannot_be_deleted_without_the_table() {
        let mut b = book();
        assert_eq!(b.remove_lines_at(0, 1, 2, true), Err("table-part".into()));
        assert_eq!(b.remove_lines_at(0, 0, 1, true), Err("table-part".into()));
        assert_eq!(b.sheets[0].tables[0].a, at(1, 0), "nothing changed");
        assert!(b.sheets[0].get(at(1, 0)).is_some());
    }

    #[test]
    fn the_whole_table_deleted_by_rows_is_gone() {
        let mut b = book();
        b.remove_lines_at(0, 1, 5, true).unwrap();
        assert!(b.sheets[0].tables.is_empty());
        assert!(b.sheets[0].table_filters.is_empty());
        assert_eq!(fm(&b, 0, 5), "SUM(#REF!)+SUM(#REF!)");
    }

    #[test]
    fn deleting_all_the_data_rows_leaves_one_empty_row() {
        let mut b = book();
        b.remove_lines_at(0, 2, 5, true).unwrap();
        let t = &b.sheets[0].tables[0];
        assert_eq!((t.a, t.b), (at(1, 0), at(2, 2)));
        assert!(b.sheets[0].get(at(2, 1)).map(|c| c.value == Value::Empty).unwrap_or(true));
    }

    #[test]
    fn rows_above_a_table_move_it_up() {
        let mut b = book();
        b.remove_lines_at(0, 0, 0, true).unwrap();
        let t = &b.sheets[0].tables[0];
        assert_eq!((t.a, t.b), (at(0, 0), at(4, 2)));
        assert_eq!(b.sheets[0].table_filters["Items"].a, at(0, 0));
    }

    #[test]
    fn a_this_row_reference_without_a_table_name_follows_its_column() {
        let mut b = book();
        b.sheets[0].set(at(2, 3), form("[@Cost]*2+[@Qty]"));
        b.sheets[0].tables[0].b.col = 3;
        b.sheets[0].set(at(1, 3), text("Twice"));
        b.remove_lines_at(0, 1, 1, false).unwrap();
        assert_eq!(fm(&b, 2, 2), "#REF!*2+[@Qty]");
    }

    #[test]
    fn the_sheet_filter_follows_deleted_lines() {
        let mut b = book();
        b.sheets[0].tables.clear();
        b.sheets[0].table_filters.clear();
        b.sheets[0].filter = Some(SheetFilter { a: at(1, 0), b: at(5, 2), cols: vec![FilterCol { col: 2, crit: FilterCrit::Average { above: true } }], sort: None });
        b.remove_lines_at(0, 3, 3, true).unwrap();
        assert_eq!(b.sheets[0].filter.as_ref().unwrap().b, at(4, 2));
        b.remove_lines_at(0, 1, 1, false).unwrap();
        let f = b.sheets[0].filter.as_ref().unwrap();
        assert_eq!((f.a, f.b), (at(1, 0), at(4, 1)));
        assert_eq!(f.cols[0].col, 1);
        b.remove_lines_at(0, 1, 1, true).unwrap();
        assert!(b.sheets[0].filter.is_none(), "the heading row went");
    }

    #[test]
    fn cells_deleted_with_a_shift_take_a_whole_table_or_move_the_one_below() {
        let mut b = book();
        // Cells over the table: the table is gone
        b.delete_cells_with_tables(0, at(1, 0), at(5, 2), false).unwrap();
        assert!(b.sheets[0].tables.is_empty());
        assert_eq!(fm(&b, 0, 5), "SUM(#REF!)+SUM(#REF!)");
        // A table below the deleted cells moves up with them
        let mut b = book();
        b.delete_cells_with_tables(0, at(0, 0), at(0, 2), false).unwrap();
        let t = &b.sheets[0].tables[0];
        assert_eq!((t.a, t.b), (at(0, 0), at(4, 2)));
        assert_eq!(b.sheets[0].table_filters["Items"].a, at(0, 0));
        // A part of the table is refused
        let mut b = book();
        assert_eq!(b.delete_cells_with_tables(0, at(3, 0), at(3, 1), false), Err("table-part".into()));
        // Cells that cover some of the columns of a table below are refused too
        let mut b = book();
        assert_eq!(b.delete_cells_with_tables(0, at(0, 0), at(0, 1), false), Err("table-part".into()));
    }

    #[test]
    fn what_the_file_kept_for_a_column_goes_with_it() {
        let mut b = book();
        b.sheets[0].table_keep.insert(
            "Items".into(),
            TableKeep {
                cols: vec![("Cost".into(), vec![], "<calculatedColumnFormula>Items[[#This Row],[Item]]</calculatedColumnFormula>".into()), ("Qty".into(), vec![], "<calculatedColumnFormula>Items[[#This Row],[Cost]]*2</calculatedColumnFormula>".into())],
                filter_buttons: "<filterColumn colId=\"1\" hiddenButton=\"1\"/><filterColumn colId=\"2\" hiddenButton=\"1\"/>".into(),
                sort_state: "<sortState ref=\"A3:C6\"><sortCondition ref=\"A3:A6\"/></sortState>".into(),
                ..Default::default()
            },
        );
        b.remove_lines_at(0, 1, 1, false).unwrap();
        let k = &b.sheets[0].table_keep["Items"];
        assert_eq!(k.cols.len(), 1);
        assert_eq!(k.cols[0].0, "Qty");
        assert!(k.cols[0].2.contains("#REF!*2"), "{}", k.cols[0].2);
        assert_eq!(k.filter_buttons, "<filterColumn colId=\"1\" hiddenButton=\"1\"/>");
        assert!(k.sort_state.is_empty(), "the sort of a table that lost a column is dropped");
        // Rows: the sort follows
        let mut b = book();
        b.sheets[0].table_keep.insert("Items".into(), TableKeep { sort_state: "<sortState ref=\"A3:C6\"><sortCondition ref=\"A3:A6\"/></sortState>".into(), ..Default::default() });
        b.remove_lines_at(0, 0, 0, true).unwrap();
        assert!(b.sheets[0].table_keep["Items"].sort_state.contains("ref=\"A2:C5\""));
    }

    #[test]
    fn an_inserted_column_moves_the_filter_and_the_hidden_buttons() {
        let mut b = book();
        b.sheets[0].table_keep.insert("Items".into(), TableKeep { filter_buttons: "<filterColumn colId=\"2\" hiddenButton=\"1\"/>".into(), ..Default::default() });
        b.insert_col_at_with(0, 1, "Column");
        let f = &b.sheets[0].table_filters["Items"];
        assert_eq!((f.a, f.b), (at(1, 0), at(5, 3)));
        assert_eq!(f.cols.iter().map(|c| c.col).collect::<Vec<_>>(), vec![2, 3]);
        assert_eq!(b.sheets[0].table_keep["Items"].filter_buttons, "<filterColumn colId=\"3\" hiddenButton=\"1\"/>");
        assert_eq!((b.sheets[0].tables[0].a, b.sheets[0].tables[0].b), (at(1, 0), at(5, 3)));
    }
}

//! Inserting and deleting whole rows or columns, as far as the references to them reach: the
//! formulas of every sheet, the defined names, the ranges of charts, and the ranges and formulas
//! of conditional formats and data validations. `Sheet::insert_row` and its kin only move the
//! cells of one sheet; the workbook-wide part is here.

use super::refs::{cell_ref_at, put_ref};
use super::types::*;

/// One insertion or deletion of `n` rows (or columns) at line `at` of the sheet `sheet`.
#[derive(Clone, Copy)]
pub struct LineEdit<'a> {
    pub sheet: &'a str,
    pub at: u32,
    /// Lines inserted when positive, deleted when negative
    pub delta: i64,
    pub is_row: bool,
}

impl LineEdit<'_> {
    /// Where the lines `lo..=hi` stand after the edit. None: all of them were deleted.
    /// A range that holds the inserted line grows; one that holds a deleted line shrinks.
    pub fn span(&self, lo: u32, hi: u32) -> Option<(u32, u32)> {
        let at = self.at as i64;
        let (lo, hi) = (lo as i64, hi as i64);
        let (nlo, nhi) = if self.delta >= 0 {
            let n = self.delta;
            (if lo >= at { lo + n } else { lo }, if hi >= at { hi + n } else { hi })
        } else {
            let n = -self.delta;
            let nlo = if lo >= at + n { lo - n } else if lo >= at { at } else { lo };
            let nhi = if hi >= at + n { hi - n } else if hi >= at { at - 1 } else { hi };
            (nlo, nhi)
        };
        (nhi >= nlo && nhi >= 0).then_some((nlo as u32, nhi as u32))
    }

    /// The same for the corners of a rectangle
    pub fn rect(&self, a: Pos, b: Pos) -> Option<(Pos, Pos)> {
        if self.is_row {
            self.span(a.row, b.row).map(|(x, y)| (Pos::new(x, a.col), Pos::new(y, b.col)))
        } else {
            self.span(a.col, b.col).map(|(x, y)| (Pos::new(a.row, x), Pos::new(b.row, y)))
        }
    }
}

fn col_letters(c: u32) -> String {
    let a1 = Pos::new(0, c).a1();
    a1.trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string()
}

/// `$A:$C` (columns) or `$1:$3` (rows) at `i`: first, its `$`, last, its `$`, whether they are
/// columns, and the end
fn axis_ref_at(ch: &[char], i: usize) -> Option<(u32, bool, u32, bool, bool, usize)> {
    let one = |mut j: usize| -> Option<(u32, bool, bool, usize)> {
        let abs = ch.get(j) == Some(&'$');
        if abs {
            j += 1;
        }
        let s = j;
        if ch.get(j).is_some_and(|c| c.is_ascii_alphabetic()) {
            while ch.get(j).is_some_and(|c| c.is_ascii_alphabetic()) {
                j += 1;
            }
            if j - s > 3 {
                return None;
            }
            let word: String = ch[s..j].iter().collect();
            Some((Pos::parse(&format!("{word}1"))?.col, abs, true, j))
        } else {
            while ch.get(j).is_some_and(|c| c.is_ascii_digit()) {
                j += 1;
            }
            let n: u32 = ch[s..j].iter().collect::<String>().parse().ok().filter(|n| *n >= 1)?;
            Some((n - 1, abs, false, j))
        }
    };
    let (a, abs_a, col_a, e1) = one(i)?;
    if ch.get(e1) != Some(&':') {
        return None;
    }
    let (b, abs_b, col_b, e2) = one(e1 + 1)?;
    if col_a != col_b || ch.get(e2).is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == '(' || *c == '!' || *c == '.') {
        return None;
    }
    Some((a, abs_a, b, abs_b, col_a, e2))
}

/// The formula after the edit: references to the lines move, a range that holds a deleted line
/// shrinks, a reference to a deleted line becomes `#REF!`. `own` is the sheet the formula is in;
/// a reference without a sheet name is a reference to it. Text inside quotes is left alone.
/// None: nothing changed.
pub fn shift_line_refs_in(formula: &str, own: &str, edit: &LineEdit) -> Option<String> {
    rewrite_refs_in(formula, own, edit.sheet, &|a, b| edit.rect(a, b), Some(edit))
}

/// The general form: the references to the sheet `target` are rewritten by `rect` (the corners
/// of a cell or a range in, the corners out; None: the reference is gone). `line` also moves the
/// references to whole rows or columns.
fn rewrite_refs_in(
    formula: &str,
    own: &str,
    target: &str,
    rect: &dyn Fn(Pos, Pos) -> Option<(Pos, Pos)>,
    line: Option<&LineEdit>,
) -> Option<String> {
    if crate::calc::is_df_formula(formula) {
        return None;
    }
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let ch: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] == '"' {
            out.push('"');
            i += 1;
            while i < ch.len() {
                out.push(ch[i]);
                if ch[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        let word_before = i > 0 && (ch[i - 1].is_alphanumeric() || ch[i - 1] == '_' || ch[i - 1] == '.');
        if word_before {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        let mut sheet: Option<String> = None;
        let mut ref_at = i;
        if ch[i] == '\'' {
            let mut j = i + 1;
            let mut name = String::new();
            while j < ch.len() {
                if ch[j] == '\'' {
                    if ch.get(j + 1) == Some(&'\'') {
                        name.push('\'');
                        j += 2;
                        continue;
                    }
                    break;
                }
                name.push(ch[j]);
                j += 1;
            }
            if ch.get(j + 1) == Some(&'!') {
                sheet = Some(name);
                ref_at = j + 2;
            } else {
                out.push(ch[i]);
                i += 1;
                continue;
            }
        } else if ch[i].is_alphanumeric() || ch[i] == '_' {
            let mut j = i;
            while j < ch.len() && (ch[j].is_alphanumeric() || ch[j] == '_' || ch[j] == '.') {
                j += 1;
            }
            if j > i && ch.get(j) == Some(&'!') {
                sheet = Some(ch[i..j].iter().collect());
                ref_at = j + 1;
            }
        }
        let prefix: String = ch[i..ref_at].iter().collect();
        let hits = same(sheet.as_deref().unwrap_or(own), target);
        // A table name that reads like a cell (`Tbl1[qty]`) is not a reference
        if let Some((p1, ac1, ar1, e1)) = cell_ref_at(&ch, ref_at).filter(|r| ch.get(r.3) != Some(&'[')) {
            let second = if ch.get(e1) == Some(&':') { cell_ref_at(&ch, e1 + 1) } else { None };
            let end = second.map(|s| s.3).unwrap_or(e1);
            if !hits {
                out.extend(&ch[i..end]);
                i = end;
                continue;
            }
            let p2 = second.map(|s| s.0).unwrap_or(p1);
            match rect(p1, p2) {
                None => {
                    out.push_str(&prefix);
                    out.push_str("#REF!");
                }
                Some((q1, q2)) => {
                    out.push_str(&prefix);
                    put_ref(&mut out, q1, ac1, ar1);
                    if let Some((_, ac2, ar2, _)) = second {
                        out.push(':');
                        put_ref(&mut out, q2, ac2, ar2);
                    }
                }
            }
            i = end;
            continue;
        }
        if let Some((a, abs_a, b, abs_b, is_col, end)) = axis_ref_at(&ch, ref_at) {
            // A whole column does not move when rows are inserted, nor a whole row for columns
            let Some(edit) = line.filter(|e| hits && is_col != e.is_row) else {
                out.extend(&ch[i..end]);
                i = end;
                continue;
            };
            if false {
                out.extend(&ch[i..end]);
            } else {
                out.push_str(&prefix);
                match edit.span(a, b) {
                    None => out.push_str("#REF!"),
                    Some((x, y)) => {
                        let name = |v: u32| if is_col { col_letters(v) } else { (v + 1).to_string() };
                        out.push_str(&format!("{}{}:{}{}", if abs_a { "$" } else { "" }, name(x), if abs_b { "$" } else { "" }, name(y)));
                    }
                }
            }
            i = end;
            continue;
        }
        if sheet.is_some() {
            // A sheet name in front of something else (a defined name): copy it
            out.push_str(&prefix);
            i = ref_at;
        } else {
            out.push(ch[i]);
            i += 1;
        }
    }
    (out != formula).then_some(out)
}


/// Every formula text a sheet holds through `go`: the cells, the defined names, the ranges of
/// charts, and the formulas of conditional formats and data validations. Returns how many cell
/// formulas changed.
pub(crate) fn rewrite_sheet_formulas(s: &mut Sheet, go: &dyn Fn(&str) -> Option<String>) -> usize {
    let mut n = 0;
    for c in s.cells.values_mut() {
        if let Some(nf) = c.formula.as_deref().and_then(go) {
            c.formula = Some(nf);
            n += 1;
        }
    }
    for d in s.names.iter_mut() {
        if let Some(nr) = go(&d.range) {
            d.range = nr;
        }
    }
    for sh in s.shapes.iter_mut().chain(s.shapes_new.iter_mut()) {
        if let Some(ch) = sh.chart.as_mut() {
            for ser in ch.series.iter_mut() {
                for d in [&mut ser.title, &mut ser.cat, &mut ser.val, &mut ser.x, &mut ser.size].into_iter().flatten() {
                    if let Some(nr) = go(&d.f) {
                        d.f = nr;
                    }
                }
            }
        }
    }
    for r in s.cond.iter_mut() {
        match &mut r.kind {
            CondKind::Formula(f) => {
                if let Some(nf) = go(f) {
                    *f = nf;
                }
            }
            CondKind::Graded(_, vos) => {
                for v in vos.iter_mut().filter(|v| v.kind == CondVoKind::Formula) {
                    if let Some(nf) = go(&v.val) {
                        v.val = nf;
                    }
                }
            }
            _ => {}
        }
    }
    for v in s.validations.iter_mut() {
        if let Some(nf) = go(&v.formula) {
            v.formula = nf;
        }
        if let Some(nf) = go(&v.formula2) {
            v.formula2 = nf;
        }
    }
    n
}

impl Book {
    /// The part of an insertion or a deletion of a whole row (or column) that reaches beyond
    /// the sheet's own cells: every formula of every sheet that names the sheet, the defined
    /// names, the ranges of charts, and the ranges and formulas of conditional formats and data
    /// validations (the rules that lie in the deleted lines go). Call it with the edit, then
    /// let the sheet move its cells with `Sheet::insert_row_keep_refs` and its kin.
    pub fn retarget_line_edit(&mut self, si: usize, at: u32, delta: i64, is_row: bool) {
        let Some(name) = self.sheets.get(si).map(|s| s.name.clone()) else { return };
        let edit = LineEdit { sheet: &name, at, delta, is_row };
        self.rewrite_all_refs(si, &|f, own| shift_line_refs_in(f, own, &edit), &|a, b| edit.rect(a, b), &|a, b| edit.rect(a, b));
    }

    /// Every formula text of the workbook through `go` (the text and the sheet it is in), the
    /// ranges of the rules of sheet `si` through `ranges`
    fn rewrite_all_refs(
        &mut self,
        si: usize,
        go: &dyn Fn(&str, &str) -> Option<String>,
        ranges: &dyn Fn(Pos, Pos) -> Option<(Pos, Pos)>,
        pivot_area: &dyn Fn(Pos, Pos) -> Option<(Pos, Pos)>,
    ) {
        let owns: Vec<String> = self.sheets.iter().map(|s| s.name.clone()).collect();
        for (k, s) in self.sheets.iter_mut().enumerate() {
            let own = owns[k].as_str();
            let go = |f: &str| go(f, own);
            rewrite_sheet_formulas(s, &go);
            if k == si {
                s.cond.retain_mut(|r| match ranges(r.range.0, r.range.1) {
                    Some(q) => {
                        r.range = q;
                        true
                    }
                    None => false,
                });
                s.validations.retain_mut(|v| match ranges(v.range.0, v.range.1) {
                    Some(q) => {
                        v.range = q;
                        true
                    }
                    None => false,
                });
                let extra = std::mem::take(&mut s.dv_extra);
                s.dv_extra = extra.into_iter().filter_map(|((a, b), v)| ranges(a, b).map(|q| (q, v))).collect();
            }
        }
        for raw in &mut self.names_raw {
            crate::sheetlist::rewrite_raw_name(raw, |f| go(f, ""));
        }
        // The pivot tables lie on the sheet they read: the table they read (`src`), the cells
        // they were placed in (`dest`, `size`) and the chart that follows them move with the
        // lines. A pivot table whose placed cells are all deleted is gone with them
        let name = self.sheets.get(si).map(|s| s.name.clone()).unwrap_or_default();
        self.pivots.retain_mut(|d| {
            if d.sheet != name {
                return true;
            }
            if let Some(q) = pivot_area(d.src.0, d.src.1) {
                d.src = q;
            }
            if d.size.0 > 0 && d.size.1 > 0 {
                let end = Pos::new(d.dest.row + d.size.0 - 1, d.dest.col + d.size.1 - 1);
                match pivot_area(d.dest, end) {
                    Some((a, b)) => {
                        d.dest = a;
                        d.size = (b.row - a.row + 1, b.col - a.col + 1);
                    }
                    None => return false,
                }
            } else if let Some((a, _)) = pivot_area(d.dest, d.dest) {
                d.dest = a;
            }
            if let Some(c) = d.chart_at {
                d.chart_at = pivot_area(c, c).map(|(a, _)| a);
            }
            true
        });
    }

    /// Inserts a row before `at` in the sheet `si`, with every reference that follows
    pub fn insert_row_at(&mut self, si: usize, at: u32) {
        self.retarget_line_edit(si, at, 1, true);
        if let Some(s) = self.sheets.get_mut(si) {
            s.insert_row_keep_refs(at);
        }
    }

    pub fn remove_row_at(&mut self, si: usize, at: u32) {
        self.retarget_line_edit(si, at, -1, true);
        if let Some(s) = self.sheets.get_mut(si) {
            s.remove_row_keep_refs(at);
        }
    }

    pub fn insert_col_at(&mut self, si: usize, at: u32) {
        self.retarget_line_edit(si, at, 1, false);
        if let Some(s) = self.sheets.get_mut(si) {
            s.insert_col_keep_refs(at);
        }
    }

    pub fn remove_col_at(&mut self, si: usize, at: u32) {
        self.retarget_line_edit(si, at, -1, false);
        if let Some(s) = self.sheets.get_mut(si) {
            s.remove_col_keep_refs(at);
        }
    }

    /// Inserts cells (shifting the cells of the band right or down), with every reference that
    /// follows them, in all the sheets
    pub fn insert_cells_at(&mut self, si: usize, a: Pos, b: Pos, right: bool) -> Result<usize, String> {
        let n = self.sheets.get_mut(si).ok_or("no such sheet")?.insert_cells_keep_refs(a, b, right)?;
        let in_band = move |p: Pos| {
            if right {
                (a.row..=b.row).contains(&p.row) && p.col >= a.col
            } else {
                (a.col..=b.col).contains(&p.col) && p.row >= a.row
            }
        };
        let d = if right { b.col - a.col + 1 } else { b.row - a.row + 1 };
        let map = move |p: Pos| {
            Some(if !in_band(p) { p } else if right { Pos::new(p.row, p.col + d) } else { Pos::new(p.row + d, p.col) })
        };
        self.rewrite_cell_refs(si, &map);
        Ok(n)
    }

    /// Deletes cells (the cells of the band close up), with every reference that follows them
    pub fn delete_cells_at(&mut self, si: usize, a: Pos, b: Pos, left: bool) -> Result<usize, String> {
        let n = self.sheets.get_mut(si).ok_or("no such sheet")?.delete_cells_keep_refs(a, b, left)?;
        let d = if left { b.col - a.col + 1 } else { b.row - a.row + 1 };
        let map = move |p: Pos| {
            let in_range = (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col);
            let beyond = if left {
                (a.row..=b.row).contains(&p.row) && p.col > b.col
            } else {
                (a.col..=b.col).contains(&p.col) && p.row > b.row
            };
            if in_range {
                None
            } else if beyond {
                Some(if left { Pos::new(p.row, p.col - d) } else { Pos::new(p.row - d, p.col) })
            } else {
                Some(p)
            }
        };
        self.rewrite_cell_refs(si, &map);
        Ok(n)
    }

    fn rewrite_cell_refs(&mut self, si: usize, map: &dyn Fn(Pos) -> Option<Pos>) {
        let Some(name) = self.sheets.get(si).map(|s| s.name.clone()) else { return };
        let rect = |a: Pos, b: Pos| Some((map(a)?, map(b)?));
        self.rewrite_all_refs(si, &|f, own| rewrite_refs_in(f, own, &name, &rect, None), &|a, b| Some((a, b)), &rect);
    }
}

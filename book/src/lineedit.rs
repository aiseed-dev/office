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

/// One insertion or deletion of cells: the cells of `band` (the selection) go in or out, and the
/// cells after them in the row (`horizontal`) or in the column move along. The ranges of the
/// workbook follow as `Range.isIntersectForShift` and `Range.forShift` of Euro-Office (sdkjs
/// cell/utils/utils.js) have them: a range that lies in the columns of the band (the rows, for
/// a shift to the right) and reaches it grows or moves, one that holds only a part of what moves
/// is left as it is, and one that lies in the cells taken out is gone.
#[derive(Clone, Copy)]
pub struct CellShift {
    pub band: (Pos, Pos),
    /// The cells move right (insert) or left (delete) instead of down or up
    pub horizontal: bool,
    pub insert: bool,
}

/// (first row, first column, last row, last column)
type Rc = (i64, i64, i64, i64);

const MAX_ROW: i64 = 1_048_575;
const MAX_COL: i64 = 16_383;

fn rc(a: Pos, b: Pos) -> Rc {
    (a.row.min(b.row) as i64, a.col.min(b.col) as i64, a.row.max(b.row) as i64, a.col.max(b.col) as i64)
}

fn pos_pair(r: Rc) -> (Pos, Pos) {
    (Pos::new(r.0 as u32, r.1 as u32), Pos::new(r.2 as u32, r.3 as u32))
}

impl CellShift {
    /// The band and the signed width (or height) of the move
    fn parts(&self) -> (Rc, i64) {
        let b = rc(self.band.0, self.band.1);
        let d = if self.horizontal { b.3 - b.1 + 1 } else { b.2 - b.0 + 1 };
        (b, if self.insert { d } else { -d })
    }

    /// `band.isIntersectForShift(r, offset)`
    fn reaches(&self, r: Rc) -> bool {
        let (b, off) = self.parts();
        let del = off < 0;
        if self.horizontal {
            if b.0 <= r.0 && r.2 <= b.2 && b.1 <= r.3 {
                return true;
            } else if del && b.1 <= r.1 && r.3 <= b.3 {
                let top_in = b.0 <= r.0 && r.0 <= b.2;
                let bottom_in = b.0 <= r.2 && r.2 <= b.2;
                return top_in || bottom_in;
            }
        } else if b.1 <= r.1 && r.3 <= b.3 && b.0 <= r.2 {
            return true;
        } else if del && b.0 <= r.0 && r.2 <= b.2 {
            let left_in = b.1 <= r.1 && r.1 <= b.3;
            let right_in = b.1 <= r.3 && r.3 <= b.3;
            return left_in || right_in;
        }
        false
    }

    /// `r.forShift(band, offset)`: the range moved, None when it is gone
    fn for_shift(&self, mut r: Rc) -> Option<Rc> {
        let (b, off) = self.parts();
        let del = off < 0;
        let mut keep = true;
        if self.horizontal {
            if del {
                if r.1 < b.1 {
                    r.3 += if r.3 <= b.3 { -(r.3 - b.1 + 1) } else { off };
                } else if r.1 <= b.3 {
                    if r.3 <= b.3 {
                        let top_in = b.0 <= r.0 && r.0 <= b.2;
                        let bottom_in = b.0 <= r.2 && r.2 <= b.2;
                        if top_in && bottom_in {
                            keep = false;
                        } else if top_in {
                            r.0 += b.2 - r.0 + 1;
                        } else if bottom_in {
                            r.2 += b.0 - r.2 - 1;
                        }
                    } else {
                        r.1 += b.1 - r.1;
                        r.3 += off;
                    }
                } else {
                    r.1 += off;
                    r.3 += off;
                }
            } else if r.1 < b.1 {
                r.3 += off;
            } else if r.1 + off <= MAX_COL {
                r.1 += off;
                r.3 += off;
            } else {
                keep = false;
            }
        } else if del {
            if r.0 < b.0 {
                r.2 += if r.2 <= b.2 { -(r.2 - b.0 + 1) } else { off };
            } else if r.0 <= b.2 {
                if r.2 <= b.2 {
                    let left_in = b.1 <= r.1 && r.1 <= b.3;
                    let right_in = b.1 <= r.3 && r.3 <= b.3;
                    if left_in && right_in {
                        keep = false;
                    } else if left_in {
                        r.1 += b.3 - r.1 + 1;
                    } else if right_in {
                        r.3 += b.1 - r.3 - 1;
                    }
                } else {
                    r.0 += b.0 - r.0;
                    r.2 += off;
                }
            } else {
                r.0 += off;
                r.2 += off;
            }
        } else if r.0 < b.0 {
            r.2 += off;
        } else if r.0 + off <= MAX_ROW {
            r.0 += off;
            r.2 += off;
        } else {
            keep = false;
        }
        r.2 = r.2.min(MAX_ROW);
        r.3 = r.3.min(MAX_COL);
        (keep && r.2 >= r.0 && r.3 >= r.1 && r.0 >= 0 && r.1 >= 0).then_some(r)
    }

    /// Where a reference in a formula, a defined name or a print area stands after the shift:
    /// moved by `forShift` when the band reaches it, else as it was. None: it is gone.
    pub fn rect(&self, a: Pos, b: Pos) -> Option<(Pos, Pos)> {
        let r = rc(a, b);
        if !self.reaches(r) {
            return Some((a, b));
        }
        self.for_shift(r).map(pos_pair)
    }

    /// Where a range of a conditional format or a data validation stands after the shift, in as
    /// many ranges as it falls into (Euro-Office `CConditionalFormattingRule.setOffset` and
    /// `CDataValidation.shift`): a range that lies in the cells taken out is gone, one that the
    /// band reaches goes as `rect` says, and one that holds only a part of the cells that move
    /// is cut in two: the part that moves goes with them, the rest stays.
    pub fn split(&self, a: Pos, b: Pos) -> Vec<(Pos, Pos)> {
        let (band, off) = self.parts();
        let r = rc(a, b);
        if off < 0 && band.0 <= r.0 && r.2 <= band.2 && band.1 <= r.1 && r.3 <= band.3 {
            return Vec::new();
        }
        if self.reaches(r) {
            return self.for_shift(r).map(|x| vec![pos_pair(x)]).unwrap_or_default();
        }
        // The part of the range in the cells that move along
        let tail: Rc = if self.horizontal { (band.0, band.1, band.2, MAX_COL) } else { (band.0, band.1, MAX_ROW, band.3) };
        let (i0, i1, i2, i3) = (r.0.max(tail.0), r.1.max(tail.1), r.2.min(tail.2), r.3.min(tail.3));
        if i0 > i2 || i1 > i3 {
            return vec![(a, b)];
        }
        let mut out: Vec<Rc> = Vec::new();
        // What of the range is not in that part: above, left, right, below
        if r.0 < i0 {
            out.push((r.0, r.1, i0 - 1, r.3));
        }
        if r.1 < i1 {
            out.push((i0, r.1, i2, i1 - 1));
        }
        if r.3 > i3 {
            out.push((i0, i3 + 1, i2, r.3));
        }
        if r.2 > i2 {
            out.push((i2 + 1, r.1, r.2, r.3));
        }
        // The part that moves; the cells taken out are not in it any more
        let mut mv = (i0, i1, i2, i3);
        if off < 0 {
            if self.horizontal {
                mv.1 = mv.1.max(band.3 + 1);
            } else {
                mv.0 = mv.0.max(band.2 + 1);
            }
        }
        if mv.0 <= mv.2 && mv.1 <= mv.3 {
            if self.horizontal {
                mv.1 += off;
                mv.3 += off;
            } else {
                mv.0 += off;
                mv.2 += off;
            }
            mv.2 = mv.2.min(MAX_ROW);
            mv.3 = mv.3.min(MAX_COL);
            if mv.0 <= mv.2 && mv.1 <= mv.3 {
                out.insert(0, mv);
            }
        }
        out.into_iter().map(pos_pair).collect()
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
    // The charts read from a file name their ranges in the text of the chart part
    for c in s.read_charts.iter_mut() {
        if let Some(x) = map_chart_refs(&c.xml, &mut |f| go(f)) {
            c.xml = x;
            c.shown = 0;
        }
    }
    for r in s.cond.iter_mut() {
        match &mut r.kind {
            CondKind::Formula(f) | CondKind::Cell(_, f) => {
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
    // The cells the sparklines of an Excel file show (`xm:f`)
    for x in s.ext_raw.iter_mut().filter(|x| x.contains("sparklineGroup")) {
        let mut g = |t: &str| Some(escape_xml(&go(&unescape_xml(t)).unwrap_or_else(|| unescape_xml(t))));
        if let Some(n) = map_tag(x, "xm:f", &mut g) {
            *x = n;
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
        self.rewrite_all_refs(si, &|f, own| shift_line_refs_in(f, own, &edit), &|a, b| edit.rect(a, b).into_iter().collect(), &|a, b| edit.rect(a, b));
        // The rows and columns the pages repeat (Print_Titles) follow the lines
        if let Some(s) = self.sheets.get_mut(si) {
            if is_row {
                s.print_title_rows = s.print_title_rows.and_then(|(a, b)| edit.span(a, b));
            } else {
                s.print_title_cols = s.print_title_cols.and_then(|(a, b)| edit.span(a, b));
            }
        }
    }

    /// Every formula text of the workbook through `go` (the text and the sheet it is in), the
    /// ranges of the rules of sheet `si` through `ranges`
    fn rewrite_all_refs(
        &mut self,
        si: usize,
        go: &dyn Fn(&str, &str) -> Option<String>,
        ranges: &dyn Fn(Pos, Pos) -> Vec<(Pos, Pos)>,
        pivot_area: &dyn Fn(Pos, Pos) -> Option<(Pos, Pos)>,
    ) {
        let owns: Vec<String> = self.sheets.iter().map(|s| s.name.clone()).collect();
        for (k, s) in self.sheets.iter_mut().enumerate() {
            let own = owns[k].as_str();
            let go = |f: &str| go(f, own);
            rewrite_sheet_formulas(s, &go);
            if k == si {
                // A rule whose range falls into several keeps its place for the first piece; the
                // others follow it as copies of the rule
                let mut cond = Vec::with_capacity(s.cond.len());
                for r in std::mem::take(&mut s.cond) {
                    for q in ranges(r.range.0, r.range.1) {
                        let mut r = r.clone();
                        r.range = q;
                        cond.push(r);
                    }
                }
                s.cond = cond;
                let mut vals = Vec::with_capacity(s.validations.len());
                for v in std::mem::take(&mut s.validations) {
                    for q in ranges(v.range.0, v.range.1) {
                        let mut v = v.clone();
                        v.range = q;
                        vals.push(v);
                    }
                }
                s.validations = vals;
                let extra = std::mem::take(&mut s.dv_extra);
                s.dv_extra = extra
                    .into_iter()
                    .flat_map(|((a, b), v)| ranges(a, b).into_iter().map(move |q| (q, v.clone())))
                    .collect();
                // The print areas are names of the sheet, so they move as a reference does
                s.print_areas = std::mem::take(&mut s.print_areas)
                    .into_iter()
                    .filter_map(|(a, b)| pivot_area(a, b))
                    .collect();
                // The rules the model does not hold are kept as the file wrote them, and move
                // as the others do (the range of the rule, and the formulas in it)
                s.ext_raw = std::mem::take(&mut s.ext_raw).into_iter().filter_map(|x| move_sparklines(x, ranges)).collect();
                let (fr, ff) = (&ranges, &go);
                s.cond_raw = std::mem::take(&mut s.cond_raw).into_iter().filter_map(|x| rewrite_raw_rule(&x, fr, ff)).collect();
                s.cond_x14_raw = std::mem::take(&mut s.cond_x14_raw)
                    .into_iter()
                    .filter_map(|(id, x)| rewrite_raw_rule(&x, fr, ff).map(|x| (id, x)))
                    .collect();
            }
        }
        for raw in &mut self.names_raw {
            crate::sheetlist::rewrite_raw_name(raw, |f| go(f, ""));
        }
        // A pivot table follows the lines in two places: the cells it was placed in (`dest`,
        // `size`, with the chart that follows them) and the table it reads (`src`), which can
        // be on another sheet. A pivot table whose placed cells are all deleted is gone
        let name = self.sheets.get(si).map(|s| s.name.clone()).unwrap_or_default();
        self.pivots.retain_mut(|d| {
            if d.source_sheet() == name {
                if let Some(q) = pivot_area(d.src.0, d.src.1) {
                    d.src = q;
                }
            }
            if d.sheet != name {
                return true;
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
        self.carried_pivots.retain_mut(|c| {
            if c.src_sheet.as_deref() == Some(name.as_str()) {
                if let Some(q) = c.src.and_then(|(a, b)| pivot_area(a, b)) {
                    c.src = Some(q);
                }
            }
            if c.sheet != name {
                return true;
            }
            match c.at {
                Some((a, b)) => {
                    c.at = pivot_area(a, b);
                    c.at.is_some()
                }
                None => true,
            }
        });
    }

    /// Inserts a row before `at` in the sheet `si`, with every reference that follows
    pub fn insert_row_at(&mut self, si: usize, at: u32) {
        self.retarget_line_edit(si, at, 1, true);
        let basis = self.col_basis;
        if let Some(s) = self.sheets.get_mut(si) {
            let f = s.follow_begin(true, at, true, &basis);
            s.insert_row_keep_refs(at);
            s.inherit_line_format(at, true);
            s.filters_follow_insert(at, true);
            s.insert_into_tables(at, true, "");
            s.follow_end(f, &basis);
        }
    }

    pub fn remove_row_at(&mut self, si: usize, at: u32) {
        self.retarget_line_edit(si, at, -1, true);
        let basis = self.col_basis;
        if let Some(s) = self.sheets.get_mut(si) {
            let f = s.follow_begin(true, at, false, &basis);
            s.remove_row_keep_refs(at);
            s.follow_end(f, &basis);
        }
    }

    pub fn insert_col_at(&mut self, si: usize, at: u32) {
        self.insert_col_at_with(si, at, "Column");
    }

    /// Like [`Book::insert_col_at`]; `word` is the word for "Column" in the language of the
    /// program, for the name of a column that comes in inside a table
    pub fn insert_col_at_with(&mut self, si: usize, at: u32, word: &str) {
        self.retarget_line_edit(si, at, 1, false);
        let basis = self.col_basis;
        if let Some(s) = self.sheets.get_mut(si) {
            let f = s.follow_begin(false, at, true, &basis);
            s.insert_col_keep_refs(at);
            s.inherit_line_format(at, false);
            s.filters_follow_insert(at, false);
            s.insert_into_tables(at, false, word);
            s.follow_end(f, &basis);
        }
    }

    pub fn remove_col_at(&mut self, si: usize, at: u32) {
        self.retarget_line_edit(si, at, -1, false);
        let basis = self.col_basis;
        if let Some(s) = self.sheets.get_mut(si) {
            let f = s.follow_begin(false, at, false, &basis);
            s.remove_col_keep_refs(at);
            s.follow_end(f, &basis);
        }
    }

    /// Inserts cells (shifting the cells of the band right or down), with every reference that
    /// follows them, in all the sheets
    pub fn insert_cells_at(&mut self, si: usize, a: Pos, b: Pos, right: bool) -> Result<usize, String> {
        let shift = CellShift { band: (a, b), horizontal: right, insert: true };
        let n = self.sheets.get_mut(si).ok_or("no such sheet")?.insert_cells_keep_refs(a, b, right)?;
        self.rewrite_cell_refs(si, &shift);
        Ok(n)
    }

    /// Deletes cells (the cells of the band close up), with every reference that follows them
    pub fn delete_cells_at(&mut self, si: usize, a: Pos, b: Pos, left: bool) -> Result<usize, String> {
        let shift = CellShift { band: (a, b), horizontal: left, insert: false };
        let n = self.sheets.get_mut(si).ok_or("no such sheet")?.delete_cells_keep_refs(a, b, left)?;
        self.rewrite_cell_refs(si, &shift);
        Ok(n)
    }

    fn rewrite_cell_refs(&mut self, si: usize, shift: &CellShift) {
        let Some(name) = self.sheets.get(si).map(|s| s.name.clone()) else { return };
        let rect = |a: Pos, b: Pos| shift.rect(a, b);
        self.rewrite_all_refs(si, &|f, own| rewrite_refs_in(f, own, &name, &rect, None), &|a, b| shift.split(a, b), &rect);
    }
}

/// The text of an element between `<open` ... `>` and `</close>` pairs, found one after the other
pub(crate) fn map_tag(xml: &str, tag: &str, f: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let body = i + open.len();
        let Some(j) = rest[body..].find(&close) else { break };
        out.push_str(&rest[..body]);
        out.push_str(&f(&rest[body..body + j])?);
        rest = &rest[body + j..];
    }
    out.push_str(rest);
    Some(out)
}

/// The ranges of a chart part through `go`: the text of every `f` element (ECMA-376 21.2.2.65)
/// and of the `sqref` elements of the Office extensions, with any prefix. None when none changes
pub fn map_chart_refs(xml: &str, go: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(xml.len());
    let (mut done, mut at, mut changed) = (0, 0, false);
    while let Some(i) = xml[at..].find('<') {
        let a = at + i + 1;
        let Some(end) = xml[a..].find('>').map(|k| a + k) else { break };
        at = end + 1;
        let name = xml[a..end].split([' ', '/']).next().unwrap_or("");
        if !matches!(name.rsplit(':').next(), Some("f" | "sqref")) || xml[a..end].ends_with('/') {
            continue;
        }
        let Some(close) = xml[at..].find('<').map(|k| at + k) else { break };
        if let Some(n) = go(&unescape_xml(&xml[at..close])) {
            out.push_str(&xml[done..at]);
            out.push_str(&escape_xml(&n));
            done = close;
            changed = true;
        }
        at = close;
    }
    out.push_str(&xml[done..]);
    changed.then_some(out)
}

pub(crate) fn unescape_xml(t: &str) -> String {
    t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

pub(crate) fn escape_xml(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A list of ranges ("A1:B2 D4") through `ranges`; None when a range is not of cells (the text
/// stays) is handled by the caller, an empty answer when every range is gone
fn map_sqref(t: &str, ranges: &dyn Fn(Pos, Pos) -> Vec<(Pos, Pos)>) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    for part in t.split_whitespace() {
        let (a, b) = match part.split_once(':') {
            Some((a, b)) => (Pos::parse(a), Pos::parse(b)),
            None => (Pos::parse(part), Pos::parse(part)),
        };
        let (Some(a), Some(b)) = (a, b) else {
            // Whole rows or columns and the like stay as they are
            out.push(part.to_string());
            continue;
        };
        for (p, q) in ranges(a, b) {
            out.push(if p == q { p.a1() } else { format!("{}:{}", p.a1(), q.a1()) });
        }
    }
    Some(out.join(" "))
}

/// An extension of the sheet with the places of its sparklines (`xm:sqref`) after the edit. The
/// ones whose cell is deleted go, with their group when it has no other, and `None` says that
/// nothing is left of the extension
fn move_sparklines(xml: String, ranges: &dyn Fn(Pos, Pos) -> Vec<(Pos, Pos)>) -> Option<String> {
    if !xml.contains("sparklineGroup") {
        return Some(xml);
    }
    let mut x = map_tag(&xml, "xm:sqref", &mut |t| map_sqref(t, ranges))?;
    for (tag, empty) in [("x14:sparkline", "<xm:sqref></xm:sqref>"), ("x14:sparklineGroup", "<x14:sparklines></x14:sparklines>")] {
        while let Some(i) = x.find(empty) {
            let close = format!("</{tag}>");
            let from = [format!("<{tag}>"), format!("<{tag} ")].iter().filter_map(|o| x[..i].rfind(o.as_str())).max()?;
            let to = i + x[i..].find(&close)? + close.len();
            x.replace_range(from..to, "");
        }
    }
    x.contains("<x14:sparkline>").then_some(x)
}

/// A rule kept as the file wrote it (a `conditionalFormatting` or `x14:conditionalFormatting`
/// element): its `sqref` and the formulas in it follow the edit. None: no range is left
fn rewrite_raw_rule(
    xml: &str,
    ranges: &dyn Fn(Pos, Pos) -> Vec<(Pos, Pos)>,
    go: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut x = xml.to_string();
    // sqref="..." of conditionalFormatting
    if let Some(i) = x.find("sqref=\"") {
        let start = i + 7;
        let end = start + x[start..].find('"')?;
        let new = map_sqref(&x[start..end], ranges)?;
        if new.is_empty() {
            return None;
        }
        x.replace_range(start..end, &new);
    }
    let mut keep = true;
    let mut f = |t: &str| {
        let new = map_sqref(t, ranges)?;
        if new.is_empty() {
            keep = false;
        }
        Some(new)
    };
    x = map_tag(&x, "xm:sqref", &mut f)?;
    if !keep {
        return None;
    }
    let mut g = |t: &str| Some(escape_xml(&go(&unescape_xml(t)).unwrap_or_else(|| unescape_xml(t))));
    x = map_tag(&x, "formula", &mut g)?;
    x = map_tag(&x, "xm:f", &mut g)?;
    Some(x)
}

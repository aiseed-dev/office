//! AutoSum (and Average, Count, Max, Min of the same button) the way Euro-Office does it
//! (`WorksheetView.autoCompleteFormula`, `WorkbookView.insertInCellEditor`).
//!
//! - While a formula is being typed the button only ends the entry; it does not insert anything.
//! - One cell: the numbers above it, else the numbers to its left, are the range. The formula is
//!   put into the cell for editing (Enter confirms it); with nothing to add up it is `=SUM()`
//!   with the caret inside the brackets.
//! - Several cells: the formulas are written into the empty cells at the end of the selection (the
//!   row below, or the column to the right, when the selection has no room).

use crate::*;
use std::collections::BTreeSet;

/// Whether a number format shows dates or times (such a cell is not added up by AutoSum)
fn is_date_format(code: &str) -> bool {
    let mut plain = String::new();
    let mut skip_to: Option<char> = None;
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        if let Some(end) = skip_to {
            if c == end {
                skip_to = None;
            }
            continue;
        }
        match c {
            '"' => skip_to = Some('"'),
            '[' => skip_to = Some(']'),
            '\\' | '_' | '*' => {
                chars.next();
            }
            _ => plain.push(c.to_ascii_lowercase()),
        }
    }
    !plain.contains("general") && plain.chars().any(|c| matches!(c, 'y' | 'd' | 'h' | 's' | 'm'))
}

fn range_name(r1: u32, c1: u32, r2: u32, c2: u32) -> String {
    if (r1, c1) == (r2, c2) {
        Pos::new(r1, c1).a1()
    } else {
        format!("{}:{}", Pos::new(r1, c1).a1(), Pos::new(r2, c2).a1())
    }
}

impl Calc {
    /// A number that AutoSum adds up: a number that is not shown as a date
    fn sum_number(&self, r: u32, c: u32) -> bool {
        self.sheet().get(Pos::new(r, c)).is_some_and(|x| {
            matches!(x.value, Value::Number(_)) && !x.fmt.number_format.as_deref().is_some_and(is_date_format)
        })
    }

    fn sum_filled(&self, r: u32, c: u32) -> bool {
        self.sheet().get(Pos::new(r, c)).is_some_and(|x| !x.value.display().is_empty() || x.formula.is_some())
    }

    /// `=NAME(range)`; the total of a filtered list is a SUBTOTAL, so that hidden rows do not count
    fn sum_formula(&self, name: &str, range: &str) -> String {
        if name == "SUM" && self.filter_active() {
            format!("=SUBTOTAL(9,{range})")
        } else {
            format!("={name}({range})")
        }
    }

    pub(crate) fn auto_sum(&mut self, name: &str) {
        // A formula is being typed: the button ends the entry and does nothing else. Text being
        // typed locks the button.
        if self.editing() {
            if self.input.text().starts_with('=') {
                self.commit();
            }
            return;
        }
        if self.anchor.is_some() {
            let (a, b) = self.sel_rect();
            if a != b {
                if self.auto_sum_selection(name, a, b) {
                    return;
                }
            }
        }
        self.auto_sum_cell(name);
    }

    /// One cell: finds the range above or to the left and opens the cell for editing with the formula
    fn auto_sum_cell(&mut self, name: &str) {
        let (row, col) = (self.cursor.row, self.cursor.col);
        // The first number above (empty and text cells are passed over)
        let mut top: Option<(u32, bool)> = None;
        for r in (0..row).rev() {
            if self.sum_number(r, col) {
                let is_formula = self.sheet().get(Pos::new(r, col)).is_some_and(|x| x.formula.is_some());
                let seq = is_formula
                    && r > 0
                    && self.sheet().get(Pos::new(r - 1, col)).is_some_and(|x| x.formula.is_some());
                top = Some((r, is_formula && !seq));
                break;
            }
        }
        // The column goes first; the row to the left is looked at when it is not next to the cell
        let mut left: Option<u32> = None;
        if top.map_or(true, |(r, lone_formula)| r + 1 != row || lone_formula) {
            for c in (0..col).rev() {
                if self.sum_number(row, c) {
                    left = Some(c);
                    break;
                }
                if top.is_some() {
                    break;
                }
            }
        }
        let numeric = |this: &Self, r: u32, c: u32| this.sheet().get(Pos::new(r, c)).is_some_and(|x| matches!(x.value, Value::Number(_)));
        let mut range: Option<String> = None;
        if let Some(lc) = left {
            let mut c = lc;
            while c > 0 && numeric(self, row, c - 1) {
                c -= 1;
            }
            range = Some(range_name(row, c, row, col - 1));
        }
        if let Some((tr, _)) = top {
            let mut r = tr;
            while r > 0 && numeric(self, r - 1, col) {
                r -= 1;
            }
            range = Some(range_name(r, col, row - 1, col));
        }
        let text = self.sum_formula(name, range.as_deref().unwrap_or(""));
        self.input = Editor::new(&text);
        // The caret stands inside the brackets
        let at = if text.ends_with(')') { text.len() - 1 } else { text.len() };
        self.input.move_to(at, false);
        self.edit_armed = true;
        self.status = ui::t!("formula_inserted_enter_confirm").into();
    }

    /// Several cells selected. False when there are no numbers in them (the cell logic is used then).
    fn auto_sum_selection(&mut self, name: &str, a: Pos, b: Pos) -> bool {
        let mut nr: BTreeSet<u32> = BTreeSet::new();
        let mut nc: BTreeSet<u32> = BTreeSet::new();
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                if self.sum_number(r, c) {
                    nr.insert(r);
                    nc.insert(c);
                }
            }
        }
        if nr.is_empty() {
            return false;
        }
        let real = |this: &Self, r1: u32, c1: u32, r2: u32, c2: u32| {
            let mut rows: BTreeSet<u32> = BTreeSet::new();
            let mut cols: BTreeSet<u32> = BTreeSet::new();
            for r in r1..=r2 {
                for c in c1..=c2 {
                    if this.sum_filled(r, c) {
                        rows.insert(r);
                        cols.insert(c);
                    }
                }
            }
            (rows, cols)
        };
        let in_last_col = nc.last() == Some(&b.col);
        let in_last_row = nr.last() == Some(&b.row);
        let (rr, rc) = real(self, a.row, a.col, b.row, b.col);
        let first_text = matches!(self.sheet().get(a).map(|x| &x.value), Some(Value::Text(t)) if !t.is_empty());
        let (mut r1, mut c1, mut r2, mut c2) = (a.row, a.col, b.row, b.col);
        let start_row = if c2 > c1 { *nr.first().unwrap() } else { r1 };
        let start_col = if nr.len() == 1 { c1 } else { *nc.first().unwrap() };
        let mut update = start_row != r1 || start_col != c1 || (in_last_row && in_last_col);
        let (sr, sc);
        if first_text {
            if in_last_col && in_last_row && nr.len() == 1 && nc.len() == 1 {
                // The one number is the last cell: this is the same as that cell alone
                self.anchor = None;
                self.cursor = b;
                self.sync_input();
                return false;
            }
            sr = *nr.first().unwrap();
            sc = *nc.first().unwrap();
            update = true;
        } else if rr.len() == 1 && rc.len() == 1 && in_last_col && in_last_row {
            sr = a.row;
            sc = a.col;
            update = true;
        } else {
            sr = start_row;
            sc = start_col;
            if rr.last() == Some(&b.row) && rc.last() == Some(&b.col) {
                update = true;
            }
        }
        if update {
            r1 = sr;
            c1 = sc;
            let (rr2, rc2) = real(self, r1, c1, r2, c2);
            if rc2.last() == Some(&c2) || rr2.last() == Some(&r2) {
                if nr.len() == 1 && c2 > c1 && rc2.last() == Some(&c2) {
                    c2 += 1;
                }
                if rr2.last() == Some(&r2) && r2 > r1 {
                    r2 += 1;
                }
            }
        }
        // (cell, formula) to write
        let mut put: Vec<(Pos, String)> = Vec::new();
        let by_col = |this: &Self, c: u32| (Pos::new(r2, c), this.sum_formula(name, &range_name(r1, c, r2 - 1, c)));
        let by_row = |this: &Self, r: u32| (Pos::new(r, c2), this.sum_formula(name, &range_name(r, c1, r, c2 - 1)));
        match (in_last_row, in_last_col) {
            (false, false) => {
                put.extend(nc.iter().map(|c| by_col(self, *c)));
                put.extend(nr.iter().map(|r| by_row(self, *r)));
                put.push(by_row(self, r2));
            }
            (true, false) => put.extend(nr.iter().map(|r| by_row(self, *r))),
            (false, true) => put.extend(nc.iter().map(|c| by_col(self, *c))),
            (true, true) => {
                if nr.len() == 1 && c2 > c1 {
                    put.push(by_row(self, r2));
                } else {
                    put.extend(nc.iter().map(|c| by_col(self, *c)));
                }
            }
        }
        let merged = |this: &Self, p: Pos| this.merge_of(p).is_some();
        put.retain(|(p, _)| !merged(self, *p));
        if put.is_empty() {
            return true;
        }
        self.commit();
        self.checkpoint();
        for (p, text) in &put {
            self.book.sheets[self.active].set(*p, Cell::input(text));
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        if (r1, c1) == (r2, c2) {
            self.anchor = None;
        } else {
            self.anchor = Some(Pos::new(r1, c1));
        }
        self.cursor = Pos::new(r2, c2);
        self.sync_input();
        let (d0, d1) = (put[0].0, put[put.len() - 1].0);
        self.status = ui::tf!(
            "formula_placed",
            name,
            Self::range_label(Pos::new(r1, c1), Pos::new(r2, c2)),
            Self::range_label(d0.min(d1), d0.max(d1))
        )
        .into();
        true
    }
}

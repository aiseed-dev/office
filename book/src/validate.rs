//! The data validation rules read against the whole workbook: a list or a limit can be a range
//! on another sheet, a defined name, a cell, a date, or a formula, as they are in a file.

use super::types::*;

impl Sheet {
    /// Takes the rules off the cells `a..=b`. A rule that covers more keeps the cells outside
    /// (it is cut into the parts that remain, each with the same settings). Returns whether any
    /// rule touched the cells.
    pub fn clear_validations_in(&mut self, a: Pos, b: Pos) -> bool {
        let (a, b) = (Pos::new(a.row.min(b.row), a.col.min(b.col)), Pos::new(a.row.max(b.row), a.col.max(b.col)));
        let mut hit = false;
        let old = std::mem::take(&mut self.validations);
        for v in old {
            let (ra, rb) = v.range;
            let overlaps = ra.row <= b.row && rb.row >= a.row && ra.col <= b.col && rb.col >= a.col;
            if !overlaps {
                self.validations.push(v);
                continue;
            }
            hit = true;
            // The part above, the part below, then left and right of the cleared band
            let (r0, r1) = (a.row.max(ra.row), b.row.min(rb.row));
            let parts = [
                (a.row > ra.row).then(|| (ra, Pos::new(a.row - 1, rb.col))),
                (b.row < rb.row).then(|| (Pos::new(b.row + 1, ra.col), rb)),
                (a.col > ra.col).then(|| (Pos::new(r0, ra.col), Pos::new(r1, a.col - 1))),
                (b.col < rb.col).then(|| (Pos::new(r0, b.col + 1), Pos::new(r1, rb.col))),
            ];
            let extra = self.dv_extra.get(&v.range).cloned();
            for p in parts.into_iter().flatten() {
                let n = v.at(p);
                if let Some(e) = &extra {
                    self.dv_extra.insert(p, e.clone());
                }
                self.validations.push(n);
            }
            self.dv_extra.remove(&v.range);
        }
        hit
    }
}

impl Validation {
    /// The same rule for the cells `range`. The relative references of its formulas are written
    /// for the top-left cell of the rule, so they move with that cell.
    pub fn at(&self, range: (Pos, Pos)) -> Validation {
        let mut v = self.clone();
        let (dr, dc) = (range.0.row as i64 - self.range.0.row as i64, range.0.col as i64 - self.range.0.col as i64);
        if (dr, dc) != (0, 0) {
            v.formula = crate::refs::offset_refs(&v.formula, dr, dc);
            v.formula2 = crate::refs::offset_refs(&v.formula2, dr, dc);
        }
        v.range = range;
        v
    }

    /// The rule as one of its cells sees it: [`Validation::options_in`] and
    /// [`Validation::passes_in`] read the formulas for the top-left cell.
    pub fn for_cell(&self, p: Pos) -> Validation {
        self.at((p, p))
    }

    /// The cells a list takes its choices from: `[Sheet!]A1:B5`, with a name or `$` allowed.
    /// None when the text is not a plain reference.
    fn list_cells(&self, book: &Book, si: usize) -> Option<(usize, Pos, Pos)> {
        book.sheets.get(si)?;
        let f = self.formula.trim();
        let f = f.strip_prefix('=').unwrap_or(f).trim();
        // A name that stands for one reference, also one that moves with the cell
        let f = match crate::calc::Names::of_book(book).reference(f, si, self.range.0) {
            Some((n, a, z)) => {
                let target = match n {
                    Some(n) => book.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(&n))?,
                    None => si,
                };
                return Some((target, a, z));
            }
            None => f.to_string(),
        };
        let (name, cells) = match f.rsplit_once('!') {
            Some((n, c)) => {
                let n = n.trim();
                let n = match n.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
                    Some(q) => q.replace("''", "'"),
                    None => n.to_string(),
                };
                (Some(n), c.to_string())
            }
            None => (None, f),
        };
        let target = match name {
            Some(n) => book.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(&n))?,
            None => si,
        };
        let clean: String = cells.chars().filter(|c| *c != '$').collect();
        let (a, b) = match clean.split_once(':') {
            Some((x, y)) => (Pos::parse(x)?, Pos::parse(y)?),
            None => {
                let p = Pos::parse(&clean)?;
                (p, p)
            }
        };
        Some((target, a, b))
    }

    /// The choices of a list rule on sheet `si`: the text written in the rule, or the values of
    /// the cells it names, on any sheet. Empty when they cannot be found (a rule that cannot be
    /// read does not stop the typing).
    pub fn options_in(&self, book: &Book, si: usize) -> Vec<String> {
        let f = self.formula.trim();
        if f.starts_with('"') {
            return self.options(&book.sheets[si.min(book.sheets.len().saturating_sub(1))]);
        }
        let mut out = Vec::new();
        let Some((t, a, b)) = self.list_cells(book, si) else {
            // A formula that answers a range (`=INDIRECT(A2)`, `=OFFSET(…)`)
            for v in crate::calc::eval_rows_in_book(book, si, self.range.0, f).into_iter().flatten().flatten() {
                let v = if matches!(v, Value::Error(_)) { continue } else { v.display() };
                if !v.is_empty() && !out.contains(&v) {
                    out.push(v);
                }
            }
            return out;
        };
        let sheet = &book.sheets[t];
        for r in a.row.min(b.row)..=a.row.max(b.row) {
            for c in a.col.min(b.col)..=a.col.max(b.col) {
                let v = sheet.value(Pos::new(r, c)).display();
                if !v.is_empty() && !out.contains(&v) {
                    out.push(v);
                }
            }
        }
        out
    }

    /// A limit of the rule as a number: a number, or a cell, a name or a formula that gives one
    fn limit(&self, book: &Book, si: usize, f: &str) -> Option<f64> {
        let f = f.trim();
        if let Ok(n) = f.parse::<f64>() {
            return Some(n);
        }
        match crate::calc::eval_in_book(book, si, self.range.0, f) {
            Value::Number(n) => Some(n),
            _ => None,
        }
    }

    /// Whether what was typed into a cell of sheet `si` satisfies the rule. A rule that cannot be
    /// judged (a custom formula, a limit that is not a number) lets everything through.
    pub fn passes_in(&self, book: &Book, si: usize, text: &str) -> bool {
        match self.kind.as_str() {
            "list" => {
                let opts = self.options_in(book, si);
                if opts.is_empty() {
                    return true;
                }
                // A list typed in the rule tells capitals apart; one from cells does not
                if self.formula.trim().starts_with('"') {
                    opts.iter().any(|o| o == text)
                } else {
                    opts.iter().any(|o| o.to_lowercase() == text.to_lowercase())
                }
            }
            "whole" | "decimal" | "date" | "time" | "textLength" => {
                let x = match self.kind.as_str() {
                    "textLength" => text.chars().count() as f64,
                    "date" | "time" => match super::calc::typed::interpret(text, book.date1904) {
                        Some(t) => t.value,
                        None => return false,
                    },
                    // As typing reads it: full-width digits, 1,200 and 50% are numbers
                    _ => match super::calc::typed::interpret(text, book.date1904) {
                        Some(t) => t.value,
                        None => return false,
                    },
                };
                if self.kind == "whole" && x.fract() != 0.0 {
                    return false;
                }
                let Some(f1) = self.limit(book, si, &self.formula) else { return true };
                let two = matches!(self.op.as_str(), "between" | "" | "notBetween");
                let f2 = if two {
                    match self.limit(book, si, &self.formula2) {
                        Some(f) => f,
                        None => return true,
                    }
                } else {
                    0.0
                };
                compare_limit(&self.op, x, f1, f2).unwrap_or(true)
            }
            // The formula is true for the cell as it would be once the value is in it
            "custom" => {
                let at = self.range.0;
                let typed = super::calc::typed::interpret(text, book.date1904)
                    .map(|t| Value::Number(t.value))
                    .unwrap_or_else(|| Value::Text(text.to_string()));
                match crate::calc::eval_in_book_with(book, si, at, &self.formula, Some((at, typed))) {
                    Value::Bool(b) => b,
                    Value::Number(n) => n != 0.0,
                    _ => true,
                }
            }
            _ => true,
        }
    }
}

/// The comparison of a rule (`operator` of ECMA-376 18.18.? ST_DataValidationOperator). None for
/// an operator that is not known.
pub(crate) fn compare_limit(op: &str, x: f64, f1: f64, f2: f64) -> Option<bool> {
    Some(match op {
        "between" | "" => (f1..=f2).contains(&x),
        "notBetween" => !(f1..=f2).contains(&x),
        "equal" => x == f1,
        "notEqual" => x != f1,
        "greaterThan" => x > f1,
        "lessThan" => x < f1,
        "greaterThanOrEqual" => x >= f1,
        "lessThanOrEqual" => x <= f1,
        _ => return None,
    })
}

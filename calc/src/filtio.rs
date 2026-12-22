//! The AutoFilter in the model. The screen works on [`AutoFilter`] (the values a column hides
//! and the kinds of [`Cond`]); the sheet keeps the same filter as `book::SheetFilter` (the
//! values a column shows, as the xlsx and ods files do), so that a save writes the criteria and
//! a file's criteria come back to the screen. [`Calc::store_filter`] writes the screen's filter
//! to the model after every change; [`Calc::load_filter`] reads it back when a sheet is shown.

use crate::filt::{Cond, Op};
use crate::*;
use book::{FilterCol, FilterCrit, FilterOp, SheetFilter};

fn op_to_model(o: Op) -> FilterOp {
    match o {
        Op::Eq => FilterOp::Eq,
        Op::Ne => FilterOp::Ne,
        Op::Gt => FilterOp::Gt,
        Op::Ge => FilterOp::Ge,
        Op::Lt => FilterOp::Lt,
        Op::Le => FilterOp::Le,
        Op::Begins => FilterOp::Begins,
        Op::NotBegins => FilterOp::NotBegins,
        Op::Ends => FilterOp::Ends,
        Op::NotEnds => FilterOp::NotEnds,
        Op::Contains => FilterOp::Contains,
        Op::NotContains => FilterOp::NotContains,
    }
}

fn op_from_model(o: FilterOp) -> Op {
    match o {
        FilterOp::Eq => Op::Eq,
        FilterOp::Ne => Op::Ne,
        FilterOp::Gt => Op::Gt,
        FilterOp::Ge => Op::Ge,
        FilterOp::Lt => Op::Lt,
        FilterOp::Le => Op::Le,
        FilterOp::Begins => Op::Begins,
        FilterOp::NotBegins => Op::NotBegins,
        FilterOp::Ends => Op::Ends,
        FilterOp::NotEnds => Op::NotEnds,
        FilterOp::Contains => Op::Contains,
        FilterOp::NotContains => Op::NotContains,
    }
}

fn cond_to_model(c: &Cond) -> FilterCrit {
    match c {
        Cond::Custom { a, b, and } => FilterCrit::Custom {
            a: (op_to_model(a.0), a.1.clone()),
            b: b.as_ref().map(|b| (op_to_model(b.0), b.1.clone())),
            and: *and,
        },
        Cond::Top10 { top, count, percent, .. } => FilterCrit::Top10 { top: *top, count: *count, percent: *percent },
        Cond::Average { above, .. } => FilterCrit::Average { above: *above },
        Cond::Color { font, rgb } => FilterCrit::Color { font: *font, rgb: rgb.clone() },
    }
}

fn cond_from_model(c: &FilterCrit) -> Option<Cond> {
    Some(match c {
        FilterCrit::Custom { a, b, and } => Cond::Custom {
            a: (op_from_model(a.0), a.1.clone()),
            b: b.as_ref().map(|b| (op_from_model(b.0), b.1.clone())),
            and: *and,
        },
        FilterCrit::Top10 { top, count, percent } => Cond::Top10 { top: *top, count: *count, percent: *percent, edge: None },
        FilterCrit::Average { above } => Cond::Average { above: *above, mean: None },
        FilterCrit::Color { font, rgb } => Cond::Color { font: *font, rgb: rgb.clone() },
        FilterCrit::Values { .. } => return None,
    })
}

/// Two texts of a value that count as the same (the file's text may be formatted differently
/// from the cell's raw display, so numbers are compared as numbers).
fn same_value(a: &str, b: &str) -> bool {
    a == b
        || match (a.trim().replace(',', "").parse::<f64>(), b.trim().replace(',', "").parse::<f64>()) {
            (Ok(x), Ok(y)) => x == y,
            _ => false,
        }
}

impl Calc {
    /// The table whose filter buttons the screen's filter is, if it is one.
    fn filter_table(&self, a: Pos) -> Option<String> {
        self.book.sheets[self.active].tables.iter().find(|t| t.filter && t.a == a).map(|t| t.name.clone())
    }

    /// Writes the screen's filter to the sheet (`Sheet::filter`, or `table_filters` for a
    /// table's), keeping the last sort that is stored there.
    pub(crate) fn store_filter(&mut self) {
        let active = self.active;
        if active >= self.book.sheets.len() {
            return;
        }
        let Some(f) = self.auto_filter.clone() else {
            self.book.sheets[active].filter = None;
            let sh = &mut self.book.sheets[active];
            let live: Vec<String> = sh.tables.iter().filter(|t| t.filter).map(|t| t.name.clone()).collect();
            sh.table_filters.retain(|n, _| live.contains(n));
            return;
        };
        let (a, b) = f.range;
        let mut cols: Vec<FilterCol> = Vec::new();
        let mut keys: Vec<u32> = f.hide.keys().chain(f.conds.keys()).copied().collect();
        keys.sort_unstable();
        keys.dedup();
        for col in keys {
            if let Some(hide) = f.hide.get(&col) {
                let mut shown: Vec<String> = Vec::new();
                let mut blank = false;
                // A large table has no cells: its values are listed once for each kind
                let texts: Vec<String> = if self.book.sheets[active].data.is_some() {
                    Self::large_distinct_texts(&self.book.sheets[active], col, self.book.date1904)
                } else {
                    (a.row + 1..=b.row)
                        .map(|r| filter_text(self.book.sheets[active].get(Pos::new(r, col)), self.book.date1904))
                        .collect()
                };
                for v in texts {
                    if hide.contains(&v) {
                        continue;
                    }
                    if v.is_empty() {
                        blank = true;
                    } else if !shown.contains(&v) {
                        shown.push(v);
                    }
                }
                cols.push(FilterCol { col, crit: FilterCrit::Values { shown, blank } });
            } else if let Some(c) = f.conds.get(&col) {
                cols.push(FilterCol { col, crit: cond_to_model(c) });
            }
        }
        let table = self.filter_table(a);
        let sh = &mut self.book.sheets[active];
        let old_sort = match &table {
            Some(n) => sh.table_filters.get(n).and_then(|o| o.sort.clone()),
            None => sh.filter.as_ref().and_then(|o| o.sort.clone()),
        };
        let m = SheetFilter { a, b, cols, sort: old_sort };
        match table {
            Some(n) => {
                sh.table_filters.insert(n, m);
            }
            None => sh.filter = Some(m),
        }
    }

    /// Records the sort that was just made in the filter of the sheet (nothing without a filter).
    pub(crate) fn note_sort(&mut self, keys: Vec<book::SortKey>, case_sensitive: bool, by_row: bool) {
        let Some(f) = self.auto_filter.as_ref() else { return };
        let (a, b) = f.range;
        let st = book::SortState { a, b, keys, case_sensitive, by_row };
        let table = self.filter_table(a);
        self.store_filter();
        let sh = &mut self.book.sheets[self.active];
        match table {
            Some(n) => {
                if let Some(m) = sh.table_filters.get_mut(&n) {
                    m.sort = Some(st);
                }
            }
            None => {
                if let Some(m) = sh.filter.as_mut() {
                    m.sort = Some(st);
                }
            }
        }
    }

    /// Takes the filter of the active sheet from the model: the sheet's own AutoFilter, else the
    /// first table with filter buttons. The numbers of Top 10 and the average are worked out and
    /// the rows it hides are set (the window's own state is replaced).
    pub(crate) fn load_filter(&mut self) {
        self.load_filter_with(false);
    }

    /// `keep_rows`: the rows the sheet hides for its filter stay as they are (opening a file,
    /// showing a sheet); the criteria are not evaluated until a filter command or Reapply.
    pub(crate) fn load_filter_with(&mut self, keep_rows: bool) {
        self.filter_file_rows = keep_rows;
        self.auto_filter = None;
        let sh = &self.book.sheets[self.active];
        let found: Option<SheetFilter> = sh.filter.clone().or_else(|| {
            sh.tables.iter().find(|t| t.filter).map(|t| {
                sh.table_filters.get(&t.name).cloned().unwrap_or(SheetFilter {
                    a: t.a,
                    b: Pos::new(if t.totals && t.b.row > t.a.row { t.b.row - 1 } else { t.b.row }, t.b.col),
                    cols: vec![],
                    sort: None,
                })
            })
        });
        let Some(m) = found else { return };
        let mut af = AutoFilter { range: (m.a, m.b), hide: Default::default(), conds: Default::default() };
        for c in &m.cols {
            match &c.crit {
                FilterCrit::Values { shown, blank } => {
                    let mut hide: std::collections::BTreeSet<String> = Default::default();
                    let texts: Vec<String> = if sh.data.is_some() {
                        Self::large_distinct_texts(sh, c.col, self.book.date1904)
                    } else {
                        (m.a.row + 1..=m.b.row).map(|r| filter_text(sh.get(Pos::new(r, c.col)), self.book.date1904)).collect()
                    };
                    for v in texts {
                        let keep = if v.is_empty() { *blank } else { shown.iter().any(|s| same_value(s, &v)) };
                        if !keep {
                            hide.insert(v);
                        }
                    }
                    if !hide.is_empty() {
                        af.hide.insert(c.col, hide);
                    }
                }
                other => {
                    if let Some(k) = cond_from_model(other) {
                        af.conds.insert(c.col, k);
                    }
                }
            }
        }
        self.auto_filter = Some(af);
        let cols: Vec<u32> = self.auto_filter.as_ref().map(|f| f.conds.keys().copied().collect()).unwrap_or_default();
        for c in cols {
            let nums = self.filter_numbers(c);
            if let Some(k) = self.auto_filter.as_mut().and_then(|f| f.conds.get_mut(&c)) {
                k.prepare(&nums);
            }
        }
        if self.is_large() {
            // The filter covers the whole table as it is now
            self.large_refresh_filter();
        } else {
            self.sync_filter_rows();
        }
    }
}

/// The text of a cell as the filter lists it and compares it: the value as shown (a date as a
/// date, a number with its format), as Euro-Office lists the values of a column.
pub(crate) fn filter_text(cell: Option<&book::Cell>, date1904: bool) -> String {
    match cell {
        Some(c) => book::format_value(&c.value, c.fmt.number_format.as_deref(), date1904),
        None => String::new(),
    }
}

//! Sort and filter on a large table. The sheet has no cells, so the filter does not read a
//! cell for each row. It applies the filter rules once for each distinct value of a column
//! (the cell is built from the value and the column's format, as `Sheet::cell_view` does),
//! and polars turns the values that stay into the rows that stay. The order of a sort is
//! worked out by polars as well (`DataTable::sort_rows`).

use std::collections::{BTreeMap, BTreeSet};

use crate::filtio::filter_text;
use crate::*;

/// The most kinds of value the filter window lists
const MAX_KINDS: usize = 1000;

impl Calc {
    /// The cell that stands for `v` in column `col` of a large table, as `Sheet::cell_view`
    /// makes it for a data row: the value with the column's format, and nothing for an empty
    /// value without a format.
    pub(crate) fn large_cell(sh: &book::Sheet, col: usize, v: &Value) -> Option<Cell> {
        let fmt = sh.data.as_ref()?.format(col).cloned().unwrap_or_default();
        if v.is_empty() && fmt.is_plain() {
            return None;
        }
        Some(Cell { formula: None, value: v.clone(), fmt })
    }

    /// For each data row of the shown large table, whether the filter keeps it. The filters of
    /// column `except` are left out (the value list of that column is counted without them).
    /// `None` when no column restricts anything.
    pub(crate) fn large_filter_mask(&self, except: Option<u32>) -> Result<Option<Vec<bool>>, String> {
        let (Some(f), Some(d)) = (&self.auto_filter, &self.sheet().data) else { return Ok(None) };
        let sh = self.sheet();
        let cols: BTreeSet<u32> = f
            .hide
            .keys()
            .chain(f.conds.keys())
            .copied()
            .filter(|c| Some(*c) != except && (*c as usize) < d.cols())
            .collect();
        let mut mask: Option<Vec<bool>> = None;
        for col in cols {
            let c = col as usize;
            let mut keep: Vec<Value> = Vec::new();
            let mut all = true;
            for (v, _) in d.distinct_counts(c, None)? {
                let cell = Self::large_cell(sh, c, &v);
                let text = filter_text(cell.as_ref(), self.book.date1904);
                let ok = f.hide.get(&col).is_none_or(|h| !h.contains(&text))
                    && f.conds.get(&col).is_none_or(|k| k.keeps(cell.as_ref()));
                if ok {
                    keep.push(v);
                } else {
                    all = false;
                }
            }
            if all {
                continue;
            }
            let m = d.rows_in(c, &keep)?;
            mask = Some(match mask {
                None => m,
                Some(mut a) => {
                    for (x, y) in a.iter_mut().zip(m) {
                        *x &= y;
                    }
                    a
                }
            });
        }
        Ok(mask)
    }

    /// The rows (sheet row numbers) that the filter hides on the shown large table, and the
    /// rows it keeps with the header row first. The answer is empty / just the header when
    /// nothing is hidden. On a refusal the reason is in the status line and nothing is hidden.
    pub(crate) fn large_filter_rows(&mut self) -> (BTreeSet<u32>, Vec<u32>) {
        let mask = match self.large_filter_mask(None) {
            Ok(m) => m,
            Err(why) => {
                self.status = why.into();
                None
            }
        };
        let Some(mask) = mask else { return (BTreeSet::new(), Vec::new()) };
        let hidden: BTreeSet<u32> = mask.iter().enumerate().filter(|(_, k)| !**k).map(|(i, _)| i as u32 + 1).collect();
        let kept: Vec<u32> = std::iter::once(0).chain(mask.iter().enumerate().filter(|(_, k)| **k).map(|(i, _)| i as u32 + 1)).collect();
        (hidden, kept)
    }

    /// The value list of the filter window for a column of the shown large table: each kind of
    /// shown text with its number of rows, counted with polars over the rows that the other
    /// columns' filters (and hidden rows) leave. The list is kept until the table or the filter
    /// changes, since the window asks for it at every redraw.
    pub(crate) fn large_filter_values(&self, col: u32) -> (Vec<(String, usize)>, bool) {
        if let Some((c, v)) = &*self.filter_vals_cache.borrow() {
            if *c == col {
                return v.clone();
            }
        }
        let v = self.large_filter_values_now(col);
        *self.filter_vals_cache.borrow_mut() = Some((col, v.clone()));
        v
    }

    fn large_filter_values_now(&self, col: u32) -> (Vec<(String, usize)>, bool) {
        let sh = self.sheet();
        let Some(d) = &sh.data else { return (Vec::new(), false) };
        let c = col as usize;
        if c >= d.cols() {
            return (Vec::new(), false);
        }
        let mut mask = self.large_filter_mask(Some(col)).ok().flatten();
        if !sh.row_hidden.is_empty() {
            let m = mask.get_or_insert_with(|| vec![true; d.rows()]);
            for r in &sh.row_hidden {
                if *r >= 1 && (*r as usize) <= m.len() {
                    m[*r as usize - 1] = false;
                }
            }
        }
        let Ok(distinct) = d.distinct_counts(c, mask.as_deref()) else { return (Vec::new(), false) };
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        // The number behind a text that is shown (a date is listed by its date, not as text)
        let mut values: BTreeMap<String, f64> = BTreeMap::new();
        for (v, n) in distinct {
            let cell = Self::large_cell(sh, c, &v);
            let text = filter_text(cell.as_ref(), self.book.date1904);
            if let Value::Number(x) = v {
                values.insert(text.clone(), x);
            }
            *counts.entry(text).or_default() += n;
        }
        crate::objects::list_kinds(counts, &values, MAX_KINDS)
    }

    /// The numbers of a column of the shown large table (for Top 10 and the average)
    pub(crate) fn large_numbers(&self, col: u32) -> Vec<f64> {
        self.sheet()
            .data
            .as_ref()
            .and_then(|d| d.number_slice(col as usize))
            .map(|s| s.iter().copied().filter(|x| !x.is_nan()).collect())
            .unwrap_or_default()
    }

    /// The text the filter shows for each distinct value of a column of a large table (the
    /// same text twice when two values show alike)
    pub(crate) fn large_distinct_texts(sh: &book::Sheet, col: u32, date1904: bool) -> Vec<String> {
        let Some(d) = &sh.data else { return Vec::new() };
        let c = col as usize;
        let Ok(distinct) = d.distinct_counts(c, None) else { return Vec::new() };
        distinct.into_iter().map(|(v, _)| filter_text(Self::large_cell(sh, c, &v).as_ref(), date1904)).collect()
    }

    /// After the table of the shown sheet changed (an edit, rows or columns put in or taken out,
    /// an undo, a sort): the filter covers the whole table again, and the rows it hides are
    /// worked out again.
    pub(crate) fn large_refresh_filter(&mut self) {
        *self.filter_vals_cache.borrow_mut() = None;
        if !self.is_large() || self.auto_filter.is_none() {
            return;
        }
        let (rows, cols) = self.sheet().extent();
        if let Some(f) = &mut self.auto_filter {
            f.range = (Pos::new(0, 0), Pos::new(rows.saturating_sub(1), cols.saturating_sub(1)));
            f.hide.retain(|c, _| *c < cols);
            f.conds.retain(|c, _| *c < cols);
        }
        self.sync_filter_hidden();
    }

    /// Sorts the whole shown large table by the keys (column, up), the first key strongest. The
    /// header row stays and all columns move together. One undo step. Returns whether the
    /// table was sorted (the reason is in the status line when it was not). A filter that is on
    /// is applied again to the new order.
    pub(crate) fn large_sort(&mut self, keys: &[(u32, bool)], case_sensitive: bool) -> bool {
        self.commit();
        let (rows, cols) = self.sheet().extent();
        if keys.iter().any(|(c, _)| *c >= cols) {
            self.status = ui::t!("large_table_outside").into();
            return false;
        }
        if rows < 2 {
            self.status = ui::t!("no_table_sort_needs").into();
            return false;
        }
        let ks: Vec<(usize, bool)> = keys.iter().map(|(c, a)| (*c as usize, *a)).collect();
        // The undo step keeps the table as it was (it is shared until the sort writes)
        let before = self.book.sheets[self.active].clone();
        match self.book.sheets[self.active].edit_data(|d| d.sort_rows(&ks, case_sensitive)) {
            Err(why) => {
                self.status = why.into();
                false
            }
            Ok(changed) => {
                if changed {
                    self.push_undo_sheet(self.active, before);
                    self.dirty = true;
                }
                self.large_recalc();
                self.sync_input();
                true
            }
        }
    }
}

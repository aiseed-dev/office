//! The outline (grouping) area of Euro-Office: a strip at the left of the row headings and one
//! above the column headings, one lane per level, with the bracket lines, the dots, the +/-
//! buttons at the summary row (below the group, or above it with `summaryBelow="0"`; right of
//! the group or left with `summaryRight="0"`) and the level buttons 1, 2, ... in the corner
//! (WorksheetView.js `_drawGroupData`, `_drawGroupDataButtons`, `_drawGroupDataMenuButton`,
//! `getGroupCommonWidth`, `hideGroupLevel`, `_tryChangeGroup`). A level has the rows (columns)
//! whose `outlineLevel` is at least that level; neighbours are one group (ECMA-376 18.3.1.73,
//! 18.3.1.13). A group is collapsed when its summary row (column) has `collapsed` set
//! (18.3.1.73 row@collapsed); the rows of the group have `hidden` then.

use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString};
use std::collections::BTreeMap;

/// The groups of one direction by level: `[0]` is level 1. Each group is `(first, last)`.
pub(crate) fn group_runs(map: &BTreeMap<u32, u8>) -> Vec<Vec<(u32, u32)>> {
    let max = map.values().copied().max().unwrap_or(0).min(7);
    let mut out: Vec<Vec<(u32, u32)>> = Vec::new();
    for l in 1..=max {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for (i, v) in map {
            if *v < l {
                continue;
            }
            match runs.last_mut() {
                Some(last) if last.1 + 1 == *i => last.1 = *i,
                _ => runs.push((*i, *i)),
            }
        }
        out.push(runs);
    }
    out
}

fn rect(x: f32, y: f32, w: f32, h: f32, color: gpui::Rgba) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).bg(color)
}

impl Calc {
    /// `sheetPr/outlinePr@summaryBelow` (18.3.1.61): true unless "0" or "false"
    pub(crate) fn summary_below(&self) -> bool {
        self.outline_flag("summaryBelow")
    }
    pub(crate) fn summary_right(&self) -> bool {
        self.outline_flag("summaryRight")
    }
    fn outline_flag(&self, key: &str) -> bool {
        self.sheet().outline_pr.iter().find(|(k, _)| k == key).is_none_or(|(_, v)| v != "0" && v != "false")
    }

    /// The deepest level of the rows (columns), at most 7
    pub(crate) fn outline_max(&self, rows: bool) -> u8 {
        let sh = self.sheet();
        let m = if rows { &sh.row_outline } else { &sh.col_outline };
        m.values().copied().max().unwrap_or(0).min(7)
    }

    /// The size of a button of the outline area: 16 px, less when the zoom is below 100 % or the
    /// headings are small (`_getGroupButtonSize`)
    pub(crate) fn outline_bs(&self) -> f32 {
        let z = self.zoom.min(1.0);
        (16.0 * z).floor().min(self.head_w_full() - 1.0).min(self.head_row_h() - 1.0).max(4.0)
    }

    /// The width of the area at the left of the row headings (`getGroupCommonWidth`): 0 on a
    /// sheet whose rows are not grouped
    pub(crate) fn og_w(&self) -> f32 {
        let l = self.outline_max(true);
        if !self.show_headers || l == 0 {
            return 0.0;
        }
        let bs = self.outline_bs();
        4.0 + bs + bs * l as f32
    }

    /// The height of the area above the column headings
    pub(crate) fn og_h(&self) -> f32 {
        let l = self.outline_max(false);
        if !self.show_headers || l == 0 {
            return 0.0;
        }
        let bs = self.outline_bs();
        4.0 + bs + bs * l as f32
    }

    /// The row (column) that carries the button of the group `(s, e)`
    fn group_summary(&self, rows: bool, s: u32, e: u32) -> Option<u32> {
        let after = if rows { self.summary_below() } else { self.summary_right() };
        if after { Some(e + 1) } else { s.checked_sub(1) }
    }

    fn group_collapsed(&self, rows: bool, at: Option<u32>) -> bool {
        let sh = self.sheet();
        at.is_some_and(|a| if rows { sh.row_collapsed.contains(&a) } else { sh.col_collapsed.contains(&a) })
    }

    fn set_group_hidden(&mut self, rows: bool, s: u32, e: u32, hide: bool) {
        let sh = self.sheet_mut();
        for i in s..=e {
            let set = if rows { &mut sh.row_hidden } else { &mut sh.col_hidden };
            if hide {
                set.insert(i);
            } else {
                set.remove(&i);
            }
        }
    }

    fn set_collapsed(&mut self, rows: bool, at: Option<u32>, on: bool) {
        let Some(a) = at else { return };
        let sh = self.sheet_mut();
        let set = if rows { &mut sh.row_collapsed } else { &mut sh.col_collapsed };
        if on {
            set.insert(a);
        } else {
            set.remove(&a);
        }
    }

    fn groups_of(&self, rows: bool) -> Vec<Vec<(u32, u32)>> {
        let sh = self.sheet();
        group_runs(if rows { &sh.row_outline } else { &sh.col_outline })
    }

    /// Closes or opens one group; one Undo step (`_tryChangeGroup`). Opening shows the rows
    /// except those of inner groups that are collapsed.
    pub(crate) fn group_toggle(&mut self, rows: bool, level: usize, s: u32, e: u32) {
        self.commit();
        self.checkpoint();
        let summary = self.group_summary(rows, s, e);
        let closed = self.group_collapsed(rows, summary);
        self.group_toggle_nostep(rows, level, s, e);
        self.dirty = true;
        self.status = if closed { ui::t!("expanded") } else { ui::t!("collapsed") }.into();
    }

    /// The level buttons: button `level` (1-based) shows the rows down to that level and hides
    /// the deeper ones; the last button shows all (`hideGroupLevel`). One Undo step.
    pub(crate) fn group_show_level(&mut self, rows: bool, level: usize) {
        self.commit();
        self.checkpoint();
        let groups = self.groups_of(rows);
        for (li, runs) in groups.iter().enumerate() {
            let l = li + 1;
            if l > level {
                break;
            }
            let hide = l >= level;
            for &(s, e) in runs {
                self.set_group_hidden(rows, s, e, hide);
                let summary = self.group_summary(rows, s, e);
                self.set_collapsed(rows, summary, hide);
            }
        }
        self.dirty = true;
    }

    /// Show details / Hide details of the Data tab (`changeGroupDetails`): the groups whose
    /// summary row (column) is in the selection; when there is none, the deepest group the
    /// selection touches. Returns the number of groups changed.
    pub(crate) fn group_details(&mut self, rows: bool, lo: u32, hi: u32, hide: bool) -> usize {
        let groups = self.groups_of(rows);
        let mut todo: Vec<(usize, u32, u32)> = Vec::new();
        for (li, runs) in groups.iter().enumerate() {
            for &(s, e) in runs {
                let summary = self.group_summary(rows, s, e);
                let closed = self.group_collapsed(rows, summary);
                if closed == hide {
                    continue;
                }
                if summary.is_some_and(|x| x >= lo && x <= hi) {
                    todo.push((li + 1, s, e));
                }
            }
        }
        if todo.is_empty() {
            let mut best: Option<(usize, u32, u32)> = None;
            for (li, runs) in groups.iter().enumerate() {
                for &(s, e) in runs {
                    let summary = self.group_summary(rows, s, e);
                    if self.group_collapsed(rows, summary) == hide {
                        continue;
                    }
                    if s <= hi && e >= lo && best.is_none_or(|b| li + 1 > b.0) {
                        best = Some((li + 1, s, e));
                    }
                }
            }
            todo.extend(best);
        }
        if todo.is_empty() {
            return 0;
        }
        self.commit();
        self.checkpoint();
        // One step: the toggles below must not add their own
        let n = todo.len();
        for (level, s, e) in todo {
            self.group_toggle_nostep(rows, level, s, e);
        }
        self.dirty = true;
        n
    }

    fn group_toggle_nostep(&mut self, rows: bool, level: usize, s: u32, e: u32) {
        let summary = self.group_summary(rows, s, e);
        if self.group_collapsed(rows, summary) {
            self.set_group_hidden(rows, s, e, false);
            self.set_collapsed(rows, summary, false);
            let groups = self.groups_of(rows);
            for runs in groups.iter().skip(level) {
                for &(is, ie) in runs {
                    if is >= s && ie <= e {
                        let inner = self.group_summary(rows, is, ie);
                        if self.group_collapsed(rows, inner) {
                            self.set_group_hidden(rows, is, ie, true);
                        }
                    }
                }
            }
        } else {
            self.set_group_hidden(rows, s, e, true);
            self.set_collapsed(rows, summary, true);
        }
    }

    /// The plus or minus box of a group (`_drawGroupDataButtons`)
    #[allow(clippy::too_many_arguments)]
    fn outline_button(
        &self, id: String, x: f32, y: f32, bs: f32, closed: bool, line: gpui::Rgba, bg: gpui::Rgba,
        rows: bool, level: usize, s: u32, e: u32, cx: &mut Context<Self>,
    ) -> AnyElement {
        let w = bs - 1.0;
        let bar = (8.0f32).min(w - 2.0).max(2.0);
        let pad = ((w - bar - 1.0) / 2.0).floor().max(0.0);
        let mut b = div().id(SharedString::from(id)).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(w))
            .bg(bg).border_1().border_color(line).cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.group_toggle(rows, level, s, e);
                cx.notify();
            }))
            .child(rect(pad - 1.0, w / 2.0 - 1.5, bar, 2.0, line));
        if closed {
            b = b.child(rect(pad + bar / 2.0 - 1.0, w / 2.0 - 1.5 - bar / 2.0 + 1.0, 2.0, bar, line));
        }
        b.into_any_element()
    }

    /// The level button `i` (0-based; the text is `i + 1`)
    #[allow(clippy::too_many_arguments)]
    fn outline_level_button(
        &self, id: String, x: f32, y: f32, bs: f32, i: usize, rows: bool, border: gpui::Rgba, fg: gpui::Rgba,
        us: f32, cx: &mut Context<Self>,
    ) -> AnyElement {
        let w = bs - 1.0;
        div().id(SharedString::from(id)).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(w))
            .border_1().border_color(border).flex().items_center().justify_center()
            .text_size(px(us * 10.0 * self.zoom.min(1.0))).text_color(fg).cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.group_show_level(rows, i + 1);
                cx.notify();
            }))
            .child(SharedString::from((i + 1).to_string()))
            .into_any_element()
    }

    /// The part of the outline strip at the left of row `r` (height `rh`)
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn outline_row_cell(
        &self, r: u32, rh: f32, groups: &[Vec<(u32, u32)>], bg: gpui::Rgba, border: gpui::Rgba,
        line: gpui::Rgba, cx: &mut Context<Self>,
    ) -> AnyElement {
        let bs = self.outline_bs();
        let z = self.zoom.min(1.0);
        let below = self.summary_below();
        let mut cell = div().relative().flex_none().w(px(self.og_w())).h(px(rh)).bg(bg)
            .border_r_1().border_color(border);
        let mut button_of_level: Vec<usize> = Vec::new();
        for (li, runs) in groups.iter().enumerate() {
            let l = li + 1;
            let x = 1.0 + bs / 2.0 + (l as f32 - 1.0) * bs;
            for &(s, e) in runs {
                let summary = self.group_summary(true, s, e);
                let closed = self.group_collapsed(true, summary);
                if !closed {
                    if below {
                        if r >= s && r <= e {
                            let top = if r == s { 3.0 } else { 0.0 };
                            cell = cell.child(rect(x - 1.0, top, 2.0, (rh - top).max(0.0), line));
                            if r == s {
                                cell = cell.child(rect(x - 1.0, 2.0, 6.0, 2.0, line));
                            }
                        } else if r == e + 1 {
                            cell = cell.child(rect(x - 1.0, 0.0, 2.0, ((rh - bs) / 2.0).max(0.0), line));
                        }
                    } else {
                        if r + 1 == s {
                            let top = (rh + bs) / 2.0;
                            cell = cell.child(rect(x - 1.0, top, 2.0, (rh - top).max(0.0), line));
                        }
                        if r >= s && r <= e {
                            cell = cell.child(rect(x - 1.0, 0.0, 2.0, rh, line));
                            if r == e {
                                cell = cell.child(rect(x - 1.0, rh - 3.0, 6.0, 2.0, line));
                            }
                        }
                    }
                }
                if summary == Some(r) {
                    button_of_level.push(l);
                    let bx = x - (6.0 * z).floor();
                    let by = (rh - bs) / 2.0;
                    cell = cell.child(self.outline_button(
                        format!("og-r{r}-{l}"), bx, by, bs, closed, line, bg, true, l, s, e, cx,
                    ));
                }
            }
        }
        // The dot at the right of the lanes of a grouped row, unless a button of the next level is there
        let lvl = self.sheet().row_outline.get(&r).copied().unwrap_or(0).min(7) as usize;
        if lvl > 0 && !button_of_level.contains(&(lvl + 1)) {
            cell = cell.child(rect(7.0 + lvl as f32 * bs, rh / 2.0 - 1.0, 2.0, 2.0, line));
        }
        cell.into_any_element()
    }

    /// The part of the outline strip above column `c` (width `cw`)
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn outline_col_cell(
        &self, c: u32, cw: f32, groups: &[Vec<(u32, u32)>], bg: gpui::Rgba, border: gpui::Rgba,
        line: gpui::Rgba, cx: &mut Context<Self>,
    ) -> AnyElement {
        let bs = self.outline_bs();
        let z = self.zoom.min(1.0);
        let right = self.summary_right();
        let mut cell = div().relative().flex_none().w(px(cw)).h(px(self.og_h())).bg(bg)
            .border_b_1().border_color(border);
        let mut button_of_level: Vec<usize> = Vec::new();
        for (li, runs) in groups.iter().enumerate() {
            let l = li + 1;
            let y = 1.0 + bs / 2.0 + (l as f32 - 1.0) * bs;
            for &(s, e) in runs {
                let summary = self.group_summary(false, s, e);
                let closed = self.group_collapsed(false, summary);
                if !closed {
                    if right {
                        if c >= s && c <= e {
                            let left = if c == s { 3.0 } else { 0.0 };
                            cell = cell.child(rect(left, y - 1.0, (cw - left).max(0.0), 2.0, line));
                            if c == s {
                                cell = cell.child(rect(2.0, y - 1.0, 2.0, 6.0, line));
                            }
                        } else if c == e + 1 {
                            cell = cell.child(rect(0.0, y - 1.0, ((cw - bs) / 2.0).max(0.0), 2.0, line));
                        }
                    } else {
                        if c + 1 == s {
                            let left = (cw + bs) / 2.0;
                            cell = cell.child(rect(left, y - 1.0, (cw - left).max(0.0), 2.0, line));
                        }
                        if c >= s && c <= e {
                            cell = cell.child(rect(0.0, y - 1.0, cw, 2.0, line));
                            if c == e {
                                cell = cell.child(rect(cw - 3.0, y - 1.0, 2.0, 6.0, line));
                            }
                        }
                    }
                }
                if summary == Some(c) {
                    button_of_level.push(l);
                    let bx = (cw - bs) / 2.0;
                    let by = y - (6.0 * z).floor();
                    cell = cell.child(self.outline_button(
                        format!("og-c{c}-{l}"), bx, by, bs, closed, line, bg, false, l, s, e, cx,
                    ));
                }
            }
        }
        let lvl = self.sheet().col_outline.get(&c).copied().unwrap_or(0).min(7) as usize;
        if lvl > 0 && !button_of_level.contains(&(lvl + 1)) {
            cell = cell.child(rect(cw / 2.0 - 1.0, 7.0 + lvl as f32 * bs, 2.0, 2.0, line));
        }
        cell.into_any_element()
    }

    /// The box in the row heading row, left of the column letters: the level buttons of the rows
    pub(crate) fn outline_row_menu(
        &self, bg: gpui::Rgba, border: gpui::Rgba, fg: gpui::Rgba, us: f32, cx: &mut Context<Self>,
    ) -> AnyElement {
        let bs = self.outline_bs();
        let n = self.outline_max(true) as usize;
        let h = self.head_row_h();
        let mut d = div().relative().flex_none().w(px(self.og_w())).h(px(h)).bg(bg)
            .border_r_1().border_b_1().border_color(border);
        for i in 0..=n {
            d = d.child(self.outline_level_button(
                format!("og-rl{i}"), 2.0 + i as f32 * bs, (h - (bs - 1.0)) / 2.0, bs, i, true, border, fg, us, cx,
            ));
        }
        d.into_any_element()
    }

    /// The top strip: the corner, the level buttons of the columns above the row headings, and
    /// the column groups above the columns
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn outline_top(
        &self, cols: &[u32], bg: gpui::Rgba, border: gpui::Rgba, line: gpui::Rgba, fg: gpui::Rgba, us: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bs = self.outline_bs();
        let n = self.outline_max(false) as usize;
        let hw = self.head_w_full();
        let mut strip = div().flex().flex_row().flex_none().h(px(self.og_h()));
        strip = strip.child(div().flex_none().w(px(self.og_w())).h(px(self.og_h())).bg(bg)
            .border_r_1().border_b_1().border_color(border));
        let mut menu = div().relative().flex_none().w(px(hw)).h(px(self.og_h())).bg(bg)
            .border_r_1().border_b_1().border_color(border);
        for i in 0..=n {
            menu = menu.child(self.outline_level_button(
                format!("og-cl{i}"), (hw - (bs - 1.0)) / 2.0, 2.0 + i as f32 * bs, bs, i, false, border, fg, us, cx,
            ));
        }
        strip = strip.child(menu);
        let groups = self.groups_of(false);
        for &c in cols {
            strip = strip.child(self.outline_col_cell(c, self.col_px(c), &groups, bg, border, line, cx));
        }
        strip.into_any_element()
    }

    pub(crate) fn row_groups(&self) -> Vec<Vec<(u32, u32)>> {
        self.groups_of(true)
    }
}

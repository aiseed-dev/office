//! The kinds of AutoFilter that Euro-Office has besides the list of values: the number and text
//! filters (Equals, Greater than, Begins with, ... and the custom filter with two conditions),
//! Top 10, above and below average, and the filter by cell colour or font colour. A kind is a
//! [`Cond`] kept for the column in [`AutoFilter::conds`]; the rows it does not keep are hidden
//! as the hidden values are. The two dialogs (DigitalFilterDialog and Top10FilterDialog of
//! AutoFilterDialog.js) are forms of form.rs.

use crate::form::{header, with_caret, Form, FormData};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

/// What a custom filter condition compares the cell with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    Begins,
    NotBegins,
    Ends,
    NotEnds,
    Contains,
    NotContains,
}

pub(crate) const NUM_OPS: [Op; 6] = [Op::Eq, Op::Ne, Op::Gt, Op::Ge, Op::Lt, Op::Le];
pub(crate) const TEXT_OPS: [Op; 12] = [
    Op::Eq, Op::Ne, Op::Gt, Op::Ge, Op::Lt, Op::Le,
    Op::Begins, Op::NotBegins, Op::Ends, Op::NotEnds, Op::Contains, Op::NotContains,
];

impl Op {
    /// The words of the conditions list of the custom filter window
    pub(crate) fn label(self) -> &'static str {
        match self {
            Op::Eq => ui::t!("fc_equals"),
            Op::Ne => ui::t!("fc_not_equals"),
            Op::Gt => ui::t!("fc_greater"),
            Op::Ge => ui::t!("fc_greater_equals"),
            Op::Lt => ui::t!("fc_less"),
            Op::Le => ui::t!("fc_less_equals"),
            Op::Begins => ui::t!("fc_begins"),
            Op::NotBegins => ui::t!("fc_not_begins"),
            Op::Ends => ui::t!("fc_ends"),
            Op::NotEnds => ui::t!("fc_not_ends"),
            Op::Contains => ui::t!("fc_contains"),
            Op::NotContains => ui::t!("fc_not_contains"),
        }
    }
}

/// A filter kept for a column.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cond {
    /// One or two conditions joined by and / or
    Custom { a: (Op, String), b: Option<(Op, String)>, and: bool },
    /// The `count` highest or lowest values (or percent of the rows); `edge` is the value the
    /// count ends at, worked out when the filter is applied or reapplied
    Top10 { top: bool, count: u32, percent: bool, edge: Option<f64> },
    /// Above or below the average, which is `mean`
    Average { above: bool, mean: Option<f64> },
    /// Cells of one fill colour (`font` false) or font colour; `None` is no colour
    Color { font: bool, rgb: Option<String> },
}

/// Matches `text` against a pattern with `?` (one character) and `*` (any characters), ignoring case.
fn wild(text: &str, pat: &str) -> bool {
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let p: Vec<char> = pat.to_lowercase().chars().collect();
    fn go(t: &[char], p: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') => (0..=t.len()).any(|i| go(&t[i..], &p[1..])),
            Some('?') => !t.is_empty() && go(&t[1..], &p[1..]),
            Some(c) => t.first() == Some(c) && go(&t[1..], &p[1..]),
        }
    }
    go(&t, &p)
}

fn test(op: Op, want: &str, cell: Option<&Cell>) -> bool {
    let v = cell.map(|c| c.value.clone()).unwrap_or(Value::Empty);
    let text = v.display();
    let num = match &v {
        Value::Number(n) => Some(*n),
        _ => None,
    };
    let want_num = want.replace(',', "").trim().parse::<f64>().ok();
    let cmp = || -> Option<std::cmp::Ordering> {
        match (num, want_num) {
            (Some(a), Some(b)) => a.partial_cmp(&b),
            (None, None) => Some(text.to_lowercase().cmp(&want.to_lowercase())),
            _ => None,
        }
    };
    let lower = text.to_lowercase();
    let w = want.to_lowercase();
    match op {
        Op::Eq | Op::Ne => {
            let eq = match (num, want_num) {
                (Some(a), Some(b)) => a == b,
                _ => wild(&text, want),
            };
            eq == (op == Op::Eq)
        }
        Op::Gt => cmp().is_some_and(|o| o.is_gt()),
        Op::Ge => cmp().is_some_and(|o| o.is_ge()),
        Op::Lt => cmp().is_some_and(|o| o.is_lt()),
        Op::Le => cmp().is_some_and(|o| o.is_le()),
        Op::Begins => lower.starts_with(&w),
        Op::NotBegins => !lower.starts_with(&w),
        Op::Ends => lower.ends_with(&w),
        Op::NotEnds => !lower.ends_with(&w),
        Op::Contains => lower.contains(&w),
        Op::NotContains => !lower.contains(&w),
    }
}

fn number_of(cell: Option<&Cell>) -> Option<f64> {
    match cell.map(|c| &c.value) {
        Some(Value::Number(n)) => Some(*n),
        _ => None,
    }
}

impl Cond {
    /// Whether the row of `cell` stays.
    pub(crate) fn keeps(&self, cell: Option<&Cell>) -> bool {
        match self {
            Cond::Custom { a, b, and } => {
                let x = test(a.0, &a.1, cell);
                match b {
                    None => x,
                    Some(b) => {
                        let y = test(b.0, &b.1, cell);
                        if *and { x && y } else { x || y }
                    }
                }
            }
            Cond::Top10 { top, edge, .. } => match (number_of(cell), edge) {
                (Some(v), Some(e)) => if *top { v >= *e } else { v <= *e },
                _ => false,
            },
            Cond::Average { above, mean } => match (number_of(cell), mean) {
                (Some(v), Some(m)) => if *above { v > *m } else { v < *m },
                _ => false,
            },
            Cond::Color { font, rgb } => {
                let got = cell.and_then(|c| if *font { c.fmt.color.clone() } else { c.fmt.fill.clone() });
                match (got, rgb) {
                    (None, None) => true,
                    (Some(g), Some(w)) => g.eq_ignore_ascii_case(w),
                    _ => false,
                }
            }
        }
    }

    /// Works out the numbers a kind depends on from the values of the column.
    pub(crate) fn prepare(&mut self, values: &[f64]) {
        let mut sorted = values.to_vec();
        sorted.sort_by(|a, b| a.total_cmp(b));
        match self {
            Cond::Top10 { top, count, percent, edge } => {
                let n = sorted.len();
                let k = if *percent { (n as f64 * *count as f64 / 100.0).floor() as usize } else { *count as usize };
                let k = k.clamp(1, n.max(1));
                *edge = if n == 0 {
                    None
                } else if *top {
                    Some(sorted[n - k])
                } else {
                    Some(sorted[k - 1])
                };
            }
            Cond::Average { mean, .. } => {
                *mean = (!sorted.is_empty()).then(|| sorted.iter().sum::<f64>() / sorted.len() as f64);
            }
            _ => {}
        }
    }
}

impl Calc {
    /// The numbers of a column of the filtered range, for Top 10 and the average.
    pub(crate) fn filter_numbers(&self, col: u32) -> Vec<f64> {
        let Some(f) = &self.auto_filter else { return vec![] };
        if self.is_large() {
            return self.large_numbers(col);
        }
        ((f.range.0.row + 1)..=f.range.1.row)
            .filter_map(|r| number_of(self.sheet().get(Pos::new(r, col))))
            .collect()
    }

    /// Puts a kind on a column (the values hidden by checks of that column are dropped).
    pub(crate) fn filter_set_cond(&mut self, col: u32, mut cond: Cond) {
        if self.is_large() && matches!(cond, Cond::Color { .. }) {
            return self.large_refuse();
        }
        let nums = self.filter_numbers(col);
        cond.prepare(&nums);
        let Some(f) = &mut self.auto_filter else { return };
        f.hide.remove(&col);
        f.conds.insert(col, cond);
        self.filter_panel = None;
        self.filter_backup = None;
        self.filter_sub = 0;
        self.filter_note();
    }

    /// The range of the filter (and the columns of its conditions) follows a row or a column that
    /// comes in or goes out. A deleted heading row or a deleted last column takes the filter away.
    pub(crate) fn shift_auto_filter(&mut self, rows: bool, at: u32, insert: bool) {
        let Some(f) = self.auto_filter.as_mut() else { return };
        let (mut lo, mut hi) = if rows { (f.range.0.row, f.range.1.row) } else { (f.range.0.col, f.range.1.col) };
        if insert {
            if at <= lo {
                lo += 1;
                hi += 1;
            } else if at <= hi {
                hi += 1;
            }
        } else if at < lo {
            lo -= 1;
            hi -= 1;
        } else if at <= hi {
            if at == lo && rows || (!rows && lo == hi) {
                self.auto_filter = None;
                return;
            }
            hi -= 1;
        }
        if rows {
            f.range.0.row = lo;
            f.range.1.row = hi;
        } else {
            f.range.0.col = lo;
            f.range.1.col = hi;
            let mv = |c: u32| -> Option<u32> {
                if insert { Some(if c >= at { c + 1 } else { c }) } else if c == at { None } else { Some(if c > at { c - 1 } else { c }) }
            };
            f.hide = std::mem::take(&mut f.hide).into_iter().filter_map(|(c, v)| mv(c).map(|c| (c, v))).collect();
            f.conds = std::mem::take(&mut f.conds).into_iter().filter_map(|(c, v)| mv(c).map(|c| (c, v))).collect();
        }
    }

    /// Reapply: works the numbers out again and says how many rows show.
    pub(crate) fn filter_reapply(&mut self) {
        let cols: Vec<u32> = self.auto_filter.as_ref().map(|f| f.conds.keys().copied().collect()).unwrap_or_default();
        for c in cols {
            let nums = self.filter_numbers(c);
            if let Some(f) = &mut self.auto_filter {
                if let Some(k) = f.conds.get_mut(&c) {
                    k.prepare(&nums);
                }
            }
        }
        self.filter_sub = 0;
        self.filter_note();
    }

    /// The fill colours and the font colours that the cells of a column have (without the
    /// heading). `None` stands for cells without the colour.
    pub(crate) fn filter_colors(&self, col: u32) -> (Vec<Option<String>>, Vec<Option<String>>) {
        let Some(f) = &self.auto_filter else { return (vec![], vec![]) };
        // A large table has no cell colours: the colour items are not offered
        if self.is_large() {
            return (vec![], vec![]);
        }
        let (mut fills, mut fonts): (Vec<Option<String>>, Vec<Option<String>>) = (vec![], vec![]);
        for r in (f.range.0.row + 1)..=f.range.1.row {
            let c = self.sheet().get(Pos::new(r, col));
            let fill = c.and_then(|c| c.fmt.fill.clone()).map(|s| s.to_uppercase());
            let font = c.and_then(|c| c.fmt.color.clone()).map(|s| s.to_uppercase());
            if !fills.contains(&fill) {
                fills.push(fill);
            }
            if !fonts.contains(&font) {
                fonts.push(font);
            }
        }
        // A column with one colour only (no colour at all) has nothing to filter by
        if fills.len() < 2 { fills.clear() }
        if fonts.len() < 2 { fonts.clear() }
        (fills, fonts)
    }

    /// Sort by colour from the filter window: the rows with the colour go to the top.
    pub(crate) fn filter_sort_color(&mut self, col: u32, use_fill: bool, rgb: Option<String>) {
        let Some(target) = rgb else {
            self.filter_sub = 0;
            return;
        };
        if self.is_large() {
            return self.large_refuse();
        }
        self.commit();
        let (a, b, header) = self.sort_target();
        if self.sort_blocked_by_merge(a, b) {
            return;
        }
        self.checkpoint();
        self.book.sheets[self.active].sort_color_region(a, b, col, use_fill, &target, header);
        self.dirty = true;
        recalc_book(&mut self.book, self.active);
        self.sync_input();
        self.filter_panel = None;
        self.filter_backup = None;
        self.filter_sub = 0;
        self.status = if use_fill { ui::t!("rows_same_cell_colour").into() } else { ui::t!("rows_same_font_colour").into() };
    }

    /// Opens the custom filter window; `ops` are the conditions it starts with.
    pub(crate) fn open_custom_filter(&mut self, col: u32, first: Op, second: Option<Op>, and: bool) {
        let numeric = {
            let nums = self.filter_numbers(col);
            let rows = self.auto_filter.as_ref().map(|f| f.range.1.row - f.range.0.row).unwrap_or(0) as usize;
            nums.len() * 2 > rows
        };
        let ops: &[Op] = if numeric { &NUM_OPS } else { &TEXT_OPS };
        let pos = |o: Op| ops.iter().position(|x| *x == o).unwrap_or(0);
        let (mut a, mut b) = (pos(first), second.map(|o| pos(o) + 1).unwrap_or(0));
        let mut value = (String::new(), String::new());
        // A condition set before comes back
        if let Some(Cond::Custom { a: ca, b: cb, and: cand }) = self.auto_filter.as_ref().and_then(|f| f.conds.get(&col)) {
            a = pos(ca.0);
            value.0 = ca.1.clone();
            if let Some(cb) = cb {
                b = pos(cb.0) + 1;
                value.1 = cb.1.clone();
            }
            self.filter_sub = 0;
            return self.open_custom_filter_with(col, numeric, a, b, *cand, value);
        }
        self.open_custom_filter_with(col, numeric, a, b, and, value);
        a = 0;
        let _ = (&mut a, &mut b);
    }

    fn open_custom_filter_with(&mut self, col: u32, numeric: bool, a: usize, b: usize, and: bool, value: (String, String)) {
        self.filter_sub = 0;
        let values: Vec<String> = self.filter_values(col).0.into_iter().map(|(v, _)| v).filter(|v| !v.is_empty()).collect();
        self.form = Some(Form {
            eds: vec![Editor::new(&value.0), Editor::new(&value.1), Editor::new("")],
            focus: 1,
            data: FormData::Custom(CustomFilterDlg { col, numeric, ops: [a, b], and, menu: 0, values }),
        });
        self.filter_panel = None;
    }

    pub(crate) fn open_top10(&mut self, col: u32) {
        let (mut top, mut count, mut percent) = (true, 10u32, false);
        if let Some(Cond::Top10 { top: t, count: c, percent: p, .. }) = self.auto_filter.as_ref().and_then(|f| f.conds.get(&col)) {
            (top, count, percent) = (*t, *c, *p);
        }
        self.filter_sub = 0;
        self.form = Some(Form {
            eds: vec![Editor::new(&count.to_string()), Editor::new("")],
            focus: 1,
            data: FormData::Top10(Top10Dlg { col, top, percent, menu: 0 }),
        });
        self.filter_panel = None;
    }
}

// ---- the custom filter window ----

const SLOT_C1: usize = 0;
const SLOT_V1: usize = 1;
const SLOT_AND: usize = 2;
const SLOT_C2: usize = 3;
const SLOT_V2: usize = 4;

pub(crate) struct CustomFilterDlg {
    pub(crate) col: u32,
    pub(crate) numeric: bool,
    /// The conditions: the first an index of the list, the second 0 for no filter, else index + 1
    pub(crate) ops: [usize; 2],
    pub(crate) and: bool,
    /// Which list is open: 0 none, 1 first condition, 2 second, 3 and 4 the values of the first and second box
    pub(crate) menu: u8,
    /// The values of the column, which the two value boxes offer in their lists (menus 3 and 4)
    pub(crate) values: Vec<String>,
}

impl CustomFilterDlg {
    fn list(&self) -> &'static [Op] {
        if self.numeric { &NUM_OPS } else { &TEXT_OPS }
    }

    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        match slot {
            SLOT_V1 => 0,
            SLOT_V2 => 1,
            _ => 2,
        }
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        if back { (now + 4) % 5 } else { (now + 1) % 5 }
    }

    pub(crate) fn step(&mut self, slot: usize, down: bool) {
        let n = self.list().len();
        match slot {
            SLOT_C1 => self.ops[0] = if down { (self.ops[0] + 1).min(n - 1) } else { self.ops[0].saturating_sub(1) },
            SLOT_C2 => self.ops[1] = if down { (self.ops[1] + 1).min(n) } else { self.ops[1].saturating_sub(1) },
            SLOT_AND => self.and = !down,
            _ => {}
        }
    }

    fn cond(&self, eds: &[Editor]) -> Cond {
        let l = self.list();
        let a = (l[self.ops[0]], eds[0].text().trim().to_string());
        let b = (self.ops[1] > 0).then(|| (l[self.ops[1] - 1], eds[1].text().trim().to_string()));
        Cond::Custom { a, b, and: self.and }
    }
}

fn focus_field(this: &mut Calc, slot: usize) {
    if let Some(Form { data: FormData::Custom(d), focus, .. }) = this.form.as_mut() {
        *focus = slot;
        d.menu = 0;
    }
}

impl Calc {
    pub(crate) fn custom_filter_ok(&mut self, d: CustomFilterDlg, eds: Vec<Editor>) {
        let c = d.cond(&eds);
        self.filter_set_cond(d.col, c);
    }

    pub(crate) fn custom_filter_view(&self, d: &CustomFilterDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let ops = d.list();
        let name = |i: usize| -> SharedString { ops[i].label().into() };
        let c1: SharedString = name(d.ops[0]);
        let c2: SharedString = if d.ops[1] == 0 { ui::t!("fc_no_filter").into() } else { name(d.ops[1] - 1) };
        // A value box is a combo box that can be typed in: the arrow lists the column's values
        let part = |slot: usize, ed: usize, which: u8, cx: &mut Context<Self>| {
            div().id(SharedString::from(format!("cf-v{slot}"))).flex_1().min_w(px(0.0)).relative()
                .child(ui::controls::field(with_caret(&f.eds[ed], focus == slot), focus == slot, true, &ch, us))
                .child(div().id(SharedString::from(format!("cf-va{slot}"))).absolute().top(px(1.0)).right(px(1.0)).w(px(us * 16.0)).h(px(us * 20.0))
                    .flex().items_center().justify_center().cursor_pointer()
                    .child(ui::glyph::glyph(ui::glyph::Glyph::ChevronDown, us * 10.0, ch.icon))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(Form { data: FormData::Custom(d), focus, .. }) = this.form.as_mut() {
                            *focus = slot;
                            d.menu = if d.menu == which { 0 } else { which };
                        }
                        cx.notify();
                    })))
        };
        let combo = |id: &'static str, text: SharedString, slot: usize, which: u8, cx: &mut Context<Self>| {
            div().w(px(us * 225.0)).flex_none().child(ui::controls::combo(id, text, focus == slot, true, &ch, us, cx,
                move |this, _| {
                    if let Some(Form { data: FormData::Custom(d), focus, .. }) = this.form.as_mut() {
                        *focus = slot;
                        d.menu = if d.menu == which { 0 } else { which };
                    }
                }))
        };
        let radio = |id: &'static str, text: &'static str, on: bool, and: bool, cx: &mut Context<Self>| {
            div().id(id).flex().flex_row().items_center().gap(px(us * 6.0)).cursor_pointer()
                .text_size(px(us * 11.0)).text_color(ch.text)
                .child(ui::controls::radio(on, true, &ch, us))
                .child(text)
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::Custom(d), focus, .. }) = this.form.as_mut() {
                        d.and = and;
                        d.menu = 0;
                        *focus = SLOT_AND;
                    }
                    cx.notify();
                }))
        };
        let row1 = div().flex().flex_row().gap(px(us * 17.0))
            .child(combo("cf-c1", c1, SLOT_C1, 1, cx))
            .child(part(SLOT_V1, 0, 3, cx).on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                focus_field(this, SLOT_V1);
                cx.notify();
            })));
        let row2 = div().flex().flex_row().gap(px(us * 17.0))
            .child(combo("cf-c2", c2, SLOT_C2, 2, cx))
            .child(part(SLOT_V2, 1, 4, cx).on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                focus_field(this, SLOT_V2);
                cx.notify();
            })));
        // Euro-Office's spacing: 17 px under the label, 11 px above the AND / OR row, 15 px below it
        let body = div().p(px(us * 16.0)).min_h(px(us * 143.0)).flex().flex_col().gap(px(us * 8.0))
            .child(header(&ch, us, ui::t!("fc_show_rows")))
            .child(row1.mt(px(us * 9.0)))
            .child(div().flex().flex_row().gap(px(us * 24.0)).h(px(us * 18.0)).mt(px(us * 3.0))
                .child(radio("cf-and", ui::t!("fc_and"), d.and, true, cx))
                .child(radio("cf-or", ui::t!("fc_or"), !d.and, false, cx)))
            .child(row2.mt(px(us * 7.0)));
        // The lists open under the two combo boxes (36 header, 16 padding, 16 label, 22 + 8, 18 + 8)
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = (d.menu != 0).then(|| {
            let kind = d.menu;
            let at_row = |k: u8| if k == 1 || k == 3 { crate::dlg::HEAD + 16.0 + 16.0 + 22.0 + 9.0 } else { crate::dlg::HEAD + 16.0 + 16.0 + 22.0 + 8.0 + 18.0 + 8.0 + 22.0 + 19.0 };
            if kind >= 3 {
                let ed = (kind - 3) as usize;
                let items: Vec<(String, String)> = d.values.iter().enumerate().map(|(i, v)| (i.to_string(), v.clone())).collect();
                let values = d.values.clone();
                let numeric = d.numeric;
                return ui::picklist::panel(&look,
                    Some(&ui::picklist::Place { x: us * (17.0 + 225.0 + 17.0), at: us * at_row(kind), up: false, max_h: 140.0 * us,
                        width: ui::picklist::Width::Fixed(us * 227.0), grid: None }),
                    None, None, &items, usize::MAX, |_| ui::picklist::Deco::default(), cx,
                    move |this: &mut Calc, key, _| {
                        let Ok(i) = key.parse::<usize>() else { return };
                        if let (Some(Form { data: FormData::Custom(d), eds, .. }), Some(v)) = (this.form.as_mut(), values.get(i)) {
                            // A number is put without the thousands separators the list shows
                            let plain = v.replace(',', "");
                            let v = if numeric && plain.parse::<f64>().is_ok() { &plain } else { v };
                            eds[ed] = Editor::new(v);
                            let n = v.len();
                            eds[ed].move_to(n, false);
                            d.menu = 0;
                        }
                    }).into_any_element();
            }
            let mut items: Vec<(String, String)> = Vec::new();
            if kind == 2 {
                items.push(("0".into(), ui::t!("fc_no_filter").to_string()));
            }
            for (i, o) in ops.iter().enumerate() {
                items.push(((i + (kind == 2) as usize).to_string(), o.label().to_string()));
            }
            let sel = if kind == 1 { d.ops[0] } else { d.ops[1] };
            let at = if kind == 1 { crate::dlg::HEAD + 16.0 + 16.0 + 22.0 + 9.0 } else { crate::dlg::HEAD + 16.0 + 16.0 + 22.0 + 8.0 + 18.0 + 8.0 + 22.0 + 19.0 };
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * 17.0, at: us * at, up: false, max_h: 140.0 * us,
                    width: ui::picklist::Width::Fixed(us * 225.0), grid: None }),
                None, None, &items, sel, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    let Ok(i) = key.parse::<usize>() else { return };
                    if let Some(Form { data: FormData::Custom(d), .. }) = this.form.as_mut() {
                        d.ops[(kind - 1) as usize] = i;
                        d.menu = 0;
                    }
                }).into_any_element()
        });
        crate::form::dialog(&ch, us, 501.0, ui::t!("fc_title"), cx, body, overlay)
    }
}

// ---- the Top 10 window ----

const T_TYPE: usize = 0;
const T_COUNT: usize = 1;
const T_ITEM: usize = 2;

pub(crate) struct Top10Dlg {
    pub(crate) col: u32,
    pub(crate) top: bool,
    pub(crate) percent: bool,
    /// Which list is open: 0 none, 1 top or bottom, 2 items or percent
    pub(crate) menu: u8,
}

impl Top10Dlg {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        if slot == T_COUNT { 0 } else { 1 }
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        if back { (now + 2) % 3 } else { (now + 1) % 3 }
    }

    pub(crate) fn edited(&mut self, eds: &mut [Editor], i: usize) {
        if i == 0 {
            let t = eds[0].text().to_string();
            let d: String = t.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
            if d != t {
                eds[0] = Editor::new(&d);
            }
        }
    }

    pub(crate) fn step(&mut self, slot: usize, down: bool, eds: &mut [Editor]) {
        match slot {
            T_TYPE => self.top = !down,
            T_ITEM => self.percent = down,
            _ => {
                let n = eds[0].text().parse::<i64>().unwrap_or(0);
                let n = if down { (n - 1).max(1) } else { (n + 1).min(500) };
                eds[0] = Editor::new(&n.to_string());
            }
        }
    }
}

impl Calc {
    pub(crate) fn top10_ok(&mut self, d: Top10Dlg, eds: Vec<Editor>) {
        let count = eds[0].text().parse::<u32>().unwrap_or(10).clamp(1, 500);
        self.filter_set_cond(d.col, Cond::Top10 { top: d.top, count, percent: d.percent, edge: None });
    }

    pub(crate) fn top10_view(&self, d: &Top10Dlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let type_t: SharedString = if d.top { ui::t!("fc_top") } else { ui::t!("fc_bottom") }.into();
        let item_t: SharedString = if d.percent { ui::t!("fc_percent") } else { ui::t!("fc_items") }.into();
        let combo = |id: &'static str, text: SharedString, slot: usize, which: u8, w: f32, cx: &mut Context<Self>| {
            div().w(px(us * w)).flex_none().child(ui::controls::combo(id, text, focus == slot, true, &ch, us, cx,
                move |this, _| {
                    if let Some(Form { data: FormData::Top10(d), focus, .. }) = this.form.as_mut() {
                        *focus = slot;
                        d.menu = if d.menu == which { 0 } else { which };
                    }
                }))
        };
        let count = div().id("t10-count").w(px(us * 64.0)).flex_none()
            .child(ui::controls::spinner("t10-sp", with_caret(&f.eds[0], focus == T_COUNT), focus == T_COUNT, &ch, us, cx,
                |this, up, _| {
                    if let Some(Form { data: FormData::Top10(d), eds, focus, .. }) = this.form.as_mut() {
                        *focus = T_COUNT;
                        d.step(T_COUNT, !up, eds);
                    }
                }))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if let Some(Form { data: FormData::Top10(d), focus, .. }) = this.form.as_mut() {
                    *focus = T_COUNT;
                    d.menu = 0;
                }
                cx.notify();
            }));
        let body = div().p(px(us * 16.0)).min_h(px(us * 110.0)).flex().flex_col().gap(px(us * 8.0))
            .child(header(&ch, us, ui::t!("fc_show")))
            .child(div().flex().flex_row().gap(px(us * 10.0))
                .child(combo("t10-type", type_t, T_TYPE, 1, 80.0, cx))
                .child(count)
                .child(combo("t10-item", item_t, T_ITEM, 2, 100.0, cx)));
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = (d.menu != 0).then(|| {
            let kind = d.menu;
            let (items, sel, x, w): (Vec<(String, String)>, usize, f32, f32) = if kind == 1 {
                (vec![("1".into(), ui::t!("fc_top").to_string()), ("0".into(), ui::t!("fc_bottom").to_string())],
                    if d.top { 0 } else { 1 }, 17.0, 80.0)
            } else {
                (vec![("0".into(), ui::t!("fc_items").to_string()), ("1".into(), ui::t!("fc_percent").to_string())],
                    d.percent as usize, 17.0 + 80.0 + 10.0 + 64.0 + 10.0, 100.0)
            };
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * x, at: us * (crate::dlg::HEAD + 16.0 + 16.0 + 22.0), up: false, max_h: 140.0 * us,
                    width: ui::picklist::Width::Fixed(us * w), grid: None }),
                None, None, &items, sel, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    let Ok(i) = key.parse::<usize>() else { return };
                    if let Some(Form { data: FormData::Top10(d), .. }) = this.form.as_mut() {
                        if kind == 1 { d.top = i == 1 } else { d.percent = i == 1 }
                        d.menu = 0;
                    }
                }).into_any_element()
        });
        crate::form::dialog(&ch, us, 330.0, ui::t!("fc_top10_title"), cx, body, overlay)
    }
}

impl Calc {
    /// What a row of the number and text filter menu does.
    pub(crate) fn filter_kind_pick(&mut self, col: u32, id: &str) {
        let op = match id {
            "eq" => Some(Op::Eq),
            "ne" => Some(Op::Ne),
            "gt" => Some(Op::Gt),
            "ge" => Some(Op::Ge),
            "lt" => Some(Op::Lt),
            "le" => Some(Op::Le),
            "begins" => Some(Op::Begins),
            "nbegins" => Some(Op::NotBegins),
            "ends" => Some(Op::Ends),
            "nends" => Some(Op::NotEnds),
            "contains" => Some(Op::Contains),
            "ncontains" => Some(Op::NotContains),
            _ => None,
        };
        match (id, op) {
            (_, Some(op)) => self.open_custom_filter(col, op, None, true),
            ("between", _) => self.open_custom_filter(col, Op::Ge, Some(Op::Le), true),
            ("top10", _) => self.open_top10(col),
            ("above", _) => self.filter_set_cond(col, Cond::Average { above: true, mean: None }),
            ("below", _) => self.filter_set_cond(col, Cond::Average { above: false, mean: None }),
            _ => self.open_custom_filter(col, Op::Eq, None, true),
        }
    }

    /// The submenu beside the filter window's menu: the kinds (1) or the colours (2 to 5).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn filter_submenu(
        &self,
        sub: u8,
        col: u32,
        numeric: bool,
        at: (f32, f32),
        fills: &[Option<String>],
        fonts: &[Option<String>],
        ch: &Chrome,
        us: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use ui::menu::Item;
        if sub == 1 {
            let mut items: Vec<Item> = vec![Item::new("eq", ui::t!("fk_equals")), Item::new("ne", ui::t!("fk_not_equals")), Item::separator()];
            if numeric {
                items.extend([
                    Item::new("gt", ui::t!("fk_greater")),
                    Item::new("ge", ui::t!("fk_greater_equals")),
                    Item::new("lt", ui::t!("fk_less")),
                    Item::new("le", ui::t!("fk_less_equals")),
                    Item::new("between", ui::t!("fk_between")),
                    Item::separator(),
                    Item::new("top10", ui::t!("fk_top10")),
                    Item::new("above", ui::t!("fk_above_avg")),
                    Item::new("below", ui::t!("fk_below_avg")),
                ]);
            } else {
                items.extend([
                    Item::new("begins", ui::t!("fk_begins")),
                    Item::new("nbegins", ui::t!("fk_not_begins")),
                    Item::new("ends", ui::t!("fk_ends")),
                    Item::new("nends", ui::t!("fk_not_ends")),
                    Item::separator(),
                    Item::new("contains", ui::t!("fk_contains")),
                    Item::new("ncontains", ui::t!("fk_not_contains")),
                ]);
            }
            items.push(Item::separator());
            items.push(Item::new("custom", ui::t!("fk_custom")));
            return div().absolute().left(px(at.0)).top(px(at.1))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(ui::menu::menu("flt-sub", &items, None, ch, us, cx,
                    move |this, id, _, cx| {
                        this.filter_kind_pick(col, id);
                        cx.notify();
                    },
                    |_, _, _| {}))
                .into_any_element();
        }
        let list: Vec<Option<String>> = if sub == 2 || sub == 4 { fills.to_vec() } else { fonts.to_vec() };
        let items: Vec<(String, String)> = list.iter().enumerate()
            .map(|(i, c)| (i.to_string(), c.as_ref().map(|h| format!("#{h}")).unwrap_or_else(|| ui::t!("none").to_string())))
            .collect();
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let swatches = list.clone();
        ui::picklist::panel(&look,
            Some(&ui::picklist::Place { x: at.0, at: at.1, up: false, max_h: 240.0 * us,
                width: ui::picklist::Width::Range(us * 110.0, us * 200.0), grid: None }),
            None, None, &items, usize::MAX, move |k| {
                let i: usize = k.parse().unwrap_or(0);
                ui::picklist::Deco { swatch: Some(swatches.get(i).cloned().flatten()), font: None }
            }, cx,
            move |this: &mut Calc, key, _| {
                let Ok(i) = key.parse::<usize>() else { return };
                let rgb = list.get(i).cloned().flatten();
                match sub {
                    2 | 3 => this.filter_set_cond(col, Cond::Color { font: sub == 3, rgb }),
                    _ => this.filter_sort_color(col, sub == 4, rgb),
                }
            }).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(n: f64) -> Cell {
        Cell::input(&n.to_string())
    }

    #[test]
    fn wild_cards_match_without_case() {
        assert!(wild("Apple", "a*e"));
        assert!(wild("Apple", "?pple"));
        assert!(!wild("Apple", "?ple"));
        assert!(wild("", ""));
    }

    #[test]
    fn custom_conditions_join_with_and_or() {
        let c = |a: f64| Cond::Custom {
            a: (Op::Ge, "100".into()),
            b: Some((Op::Lt, a.to_string())),
            and: true,
        };
        let k = c(300.0);
        assert!(k.keeps(Some(&num(100.0))));
        assert!(k.keeps(Some(&num(299.0))));
        assert!(!k.keeps(Some(&num(300.0))));
        assert!(!k.keeps(Some(&num(99.0))));
        let or = Cond::Custom { a: (Op::Lt, "10".into()), b: Some((Op::Gt, "90".into())), and: false };
        assert!(or.keeps(Some(&num(5.0))) && or.keeps(Some(&num(95.0))) && !or.keeps(Some(&num(50.0))));
    }

    #[test]
    fn text_conditions() {
        let t = Cell::input("Tokyo Station");
        for (op, w, want) in [
            (Op::Contains, "station", true),
            (Op::Begins, "tok", true),
            (Op::Ends, "tion", true),
            (Op::NotContains, "osaka", true),
            (Op::Eq, "tokyo*", true),
            (Op::Ne, "Tokyo Station", false),
        ] {
            assert_eq!(test(op, w, Some(&t)), want, "{op:?} {w}");
        }
    }

    #[test]
    fn top10_and_average_work_from_the_numbers() {
        let vals = [75.0, 95.0, 120.0, 180.0, 230.0, 340.0, 410.0, 500.0];
        let mut top = Cond::Top10 { top: true, count: 3, percent: false, edge: None };
        top.prepare(&vals);
        assert!(top.keeps(Some(&num(340.0))) && !top.keeps(Some(&num(230.0))));
        let mut low = Cond::Top10 { top: false, count: 25, percent: true, edge: None };
        low.prepare(&vals);
        assert!(low.keeps(Some(&num(95.0))) && !low.keeps(Some(&num(120.0))));
        let mut above = Cond::Average { above: true, mean: None };
        above.prepare(&vals);
        assert!(above.keeps(Some(&num(340.0))) && !above.keeps(Some(&num(180.0))));
    }

    #[test]
    fn colour_conditions() {
        let mut c = Cell::input("1");
        c.fmt.fill = Some("ffff00".into());
        let yes = Cond::Color { font: false, rgb: Some("FFFF00".into()) };
        let none = Cond::Color { font: false, rgb: None };
        assert!(yes.keeps(Some(&c)) && !none.keeps(Some(&c)));
        assert!(none.keeps(Some(&Cell::input("2"))));
        let font = Cond::Color { font: true, rgb: Some("FF0000".into()) };
        assert!(!font.keeps(Some(&c)));
    }
}

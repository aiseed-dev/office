//! Data > Subtotal: the window (Excel's and LibreOffice's parts: At each change in, Use function,
//! Add subtotal to, Replace current subtotals, Page break between groups, Summary below data,
//! Remove All) and the rows it writes. Euro-Office has no such window.
//!
//! A change of the value in the `by` column starts a group. Each group gets a row of
//! `SUBTOTAL(code, range)` below its details (above them when the summary is not below), the
//! details get outline level 1 (the subtotal rows do not, so they stay when the details are
//! collapsed) and a grand total row ends the table (or starts it, with the summary above).

use crate::form::{header, Form, FormData};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

/// What the window asks for
pub(crate) struct Opts {
    /// The column whose changes start a group
    pub(crate) by: u32,
    /// The columns that get a subtotal
    pub(crate) vals: Vec<u32>,
    /// The function number of SUBTOTAL (1 to 11)
    pub(crate) code: u32,
    /// Take the subtotals that are there away first
    pub(crate) replace: bool,
    /// A page break before each group but the first
    pub(crate) page_break: bool,
    /// The subtotal rows go below the details
    pub(crate) below: bool,
}

/// The functions of the list, in the order of Excel: (SUBTOTAL number, its name)
pub(crate) const FUNCS: [(u32, fn() -> &'static str); 11] = [
    (9, || ui::t!("st_f_sum")),
    (3, || ui::t!("st_f_count")),
    (1, || ui::t!("st_f_average")),
    (4, || ui::t!("st_f_max")),
    (5, || ui::t!("st_f_min")),
    (6, || ui::t!("st_f_product")),
    (2, || ui::t!("st_f_countnums")),
    (7, || ui::t!("st_f_stddev")),
    (8, || ui::t!("st_f_stddevp")),
    (10, || ui::t!("st_f_var")),
    (11, || ui::t!("st_f_varp")),
];

/// Whether the formula is a SUBTOTAL of function 1 to 11
fn is_subtotal(f: &str) -> bool {
    let t = f.trim_start_matches('=').trim_start().to_ascii_uppercase();
    let Some(rest) = t.strip_prefix("SUBTOTAL(") else { return false };
    let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    n.parse::<u32>().is_ok_and(|n| (1..=11).contains(&n))
}

/// Takes the rows that hold a SUBTOTAL out of `a..b`, the groups and the page breaks of the rows
/// that stay, and returns the last row of the range after that and the number of rows taken.
/// The formulas of the other sheets, the names, the charts and the pictures follow the rows
pub(crate) fn remove(book: &mut Book, si: usize, a: Pos, b: Pos) -> (u32, usize) {
    let s = &book.sheets[si];
    let rows: Vec<u32> = (a.row + 1..=b.row)
        .filter(|r| (a.col..=b.col).any(|c| s.get(Pos::new(*r, c)).and_then(|x| x.formula.as_deref()).is_some_and(is_subtotal)))
        .collect();
    for r in rows.iter().rev() {
        book.remove_row_at(si, *r);
    }
    let s = &mut book.sheets[si];
    let last = b.row - rows.len() as u32;
    for r in a.row + 1..=last {
        s.row_outline.remove(&r);
        s.row_hidden.remove(&r);
    }
    s.row_breaks.retain(|r| *r <= a.row || *r > last + 1);
    (last, rows.len())
}

/// Writes the subtotals into the table `a..b` (the header row is `a.row`). Returns the number of
/// groups and the last row of the table after that (the grand total row is the last one when
/// the summary is below)
pub(crate) fn apply(book: &mut Book, si: usize, a: Pos, b: Pos, o: &Opts) -> (usize, u32) {
    let mut b = b;
    if o.replace {
        b.row = remove(book, si, a, b).0;
    }
    let s = &book.sheets[si];
    // A group is a run of the same value in the column
    let mut runs: Vec<(u32, u32, String)> = Vec::new();
    for r in a.row + 1..=b.row {
        let v = s.get(Pos::new(r, o.by)).map(|c| c.value.display()).unwrap_or_default();
        match runs.last_mut() {
            Some((_, end, label)) if *label == v => *end = r,
            _ => runs.push((r, r, v)),
        }
    }
    if runs.is_empty() {
        return (0, b.row);
    }
    let n = runs.len() as u32;
    // Rows go in from the bottom, so the places above do not move
    if o.below {
        book.insert_row_at(si, b.row + 1);
        for (_, end, _) in runs.iter().rev() {
            book.insert_row_at(si, end + 1);
        }
    } else {
        for (start, _, _) in runs.iter().rev() {
            book.insert_row_at(si, *start);
        }
        book.insert_row_at(si, a.row + 1);
    }
    let s = &mut book.sheets[si];
    let style = |s: &mut book::Sheet, p: Pos, text: &str| {
        let fmt0 = s.get(p).map(|c| c.fmt.clone()).unwrap_or_default();
        let mut cell = Cell::input(text);
        cell.fmt = fmt0;
        cell.fmt.bold = true;
        cell.fmt.borders.top = book::Edge::THIN;
        s.set(p, cell);
    };
    let last = b.row + n + 1;
    // The places of the rows once all are in
    let place = |k: u32, start: u32, end: u32| -> (u32, u32, u32) {
        if o.below {
            (start + k, end + k, end + 1 + k)
        } else {
            (start + k + 2, end + k + 2, start + k + 1)
        }
    };
    let mut breaks = Vec::new();
    for (k, (start, end, label)) in runs.iter().enumerate() {
        let k = k as u32;
        let (det0, det1, srow) = place(k, *start, *end);
        style(s, Pos::new(srow, o.by), &ui::tf!("subtotal", label));
        for c in &o.vals {
            style(
                s,
                Pos::new(srow, *c),
                &format!("=SUBTOTAL({},{}:{})", o.code, Pos::new(det0, *c).a1(), Pos::new(det1, *c).a1()),
            );
        }
        for r in det0..=det1 {
            s.row_outline.insert(r, 1);
        }
        if k > 0 {
            breaks.push(if o.below { det0 } else { srow });
        }
    }
    // The grand total is one SUBTOTAL over the details and the subtotal rows between them; the
    // subtotals in it are left out by SUBTOTAL, so nothing is counted twice
    let trow = if o.below { last } else { a.row + 1 };
    style(s, Pos::new(trow, o.by), ui::t!("grand_totals"));
    for c in &o.vals {
        let (from, to) = if o.below { (a.row + 1, last - 1) } else { (a.row + 2, last) };
        let text = format!("=SUBTOTAL({},{}:{})", o.code, Pos::new(from, *c).a1(), Pos::new(to, *c).a1());
        style(s, Pos::new(trow, *c), &text);
    }
    if o.page_break {
        for r in breaks {
            if !s.row_breaks.contains(&r) {
                s.row_breaks.push(r);
            }
        }
        s.row_breaks.sort_unstable();
    }
    // Summary above: the sheet says so (`summaryBelow`), as Excel writes it
    set_summary_below(s, o.below);
    (runs.len(), last)
}

/// `sheetPr/outlinePr@summaryBelow`: the button of a group is below its rows unless it is "0"
fn set_summary_below(s: &mut book::Sheet, below: bool) {
    s.outline_pr.retain(|(k, _)| k != "summaryBelow");
    if !below {
        s.outline_pr.push(("summaryBelow".into(), "0".into()));
    }
}

/// The state of the window
pub(crate) struct SubtotalDlg {
    pub(crate) a: Pos,
    pub(crate) b: Pos,
    pub(crate) headers: Vec<String>,
    /// The index in `headers` of the column the groups change on
    pub(crate) by: usize,
    /// The index in `FUNCS`
    pub(crate) func: usize,
    pub(crate) checked: Vec<bool>,
    pub(crate) top: usize,
    pub(crate) replace: bool,
    pub(crate) page_break: bool,
    pub(crate) below: bool,
    /// The open drop-down: 0 none, 1 the column, 2 the function
    pub(crate) menu: u8,
    /// The table has subtotals now (Remove All is on)
    pub(crate) has_subtotals: bool,
}

const ROWS: usize = 5;

impl Calc {
    pub(crate) fn open_subtotal(&mut self, a: Pos, b: Pos) {
        let headers: Vec<String> = (a.col..=b.col)
            .map(|c| {
                let v = self.sheet().get(Pos::new(a.row, c)).map(|x| x.value.display()).unwrap_or_default();
                if v.is_empty() { col_name(c) } else { v }
            })
            .collect();
        // The last column that holds numbers is checked
        let numeric: Vec<bool> = (a.col..=b.col)
            .map(|c| {
                (a.row + 1..=b.row).any(|r| matches!(self.sheet().get(Pos::new(r, c)).map(|x| &x.value), Some(Value::Number(_))))
            })
            .collect();
        let mut checked = vec![false; headers.len()];
        if let Some(i) = numeric.iter().rposition(|x| *x) {
            checked[i] = true;
        }
        let has_subtotals = (a.row + 1..=b.row)
            .any(|r| (a.col..=b.col).any(|c| self.sheet().get(Pos::new(r, c)).and_then(|x| x.formula.as_deref()).is_some_and(is_subtotal)));
        let n = headers.len();
        self.form = Some(Form {
            eds: vec![Editor::new("")],
            focus: 0,
            data: FormData::Subtotal(SubtotalDlg {
                a, b, headers, by: 0, func: 0, checked, top: 0, replace: true, page_break: false, below: true, menu: 0, has_subtotals,
            }),
        });
        let _ = n;
    }

    pub(crate) fn subtotal_ok(&mut self, d: SubtotalDlg) {
        let vals: Vec<u32> = (0..d.headers.len()).filter(|i| d.checked[*i]).map(|i| d.a.col + i as u32).collect();
        if vals.is_empty() {
            self.status = ui::t!("no_numeric_column_found").into();
            return;
        }
        let o = Opts { by: d.a.col + d.by as u32, vals, code: FUNCS[d.func].0, replace: d.replace, page_break: d.page_break, below: d.below };
        self.checkpoint_book();
        // The filter lives in the model while the rows move, as for the row commands
        self.store_filter();
        let (n, _) = apply(&mut self.book, self.active, d.a, d.b, &o);
        self.load_filter_with(false);
        self.sync_filter_hidden();
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("subtotals_grand_total_added", n).into();
    }

    pub(crate) fn subtotal_remove_all(&mut self) {
        let Some(Form { data: FormData::Subtotal(d), .. }) = self.form.take() else { return };
        self.checkpoint_book();
        self.store_filter();
        let (_, n) = remove(&mut self.book, self.active, d.a, d.b);
        self.load_filter_with(false);
        self.sync_filter_hidden();
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("subtotals_removed", n).into();
    }

    pub(crate) fn subtotal_view(&self, d: &SubtotalDlg, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let combo = |id: &'static str, text: String, which: u8, cx: &mut Context<Self>| {
            div().w_full().child(ui::controls::combo(id, SharedString::from(text), false, true, &ch, us, cx, move |this, _| {
                if let Some(Form { data: FormData::Subtotal(d), .. }) = this.form.as_mut() {
                    d.menu = if d.menu == which { 0 } else { which };
                }
            }))
        };
        let boxes = div().flex().flex_col().gap(px(us * 2.0)).children(
            d.headers.iter().enumerate().skip(d.top).take(ROWS).map(|(i, h)| {
                ui::ribbonw::check_box(
                    SharedString::from(format!("st-col-{i}")),
                    h.as_str(),
                    d.checked[i],
                    false,
                    &ch,
                    us,
                    cx,
                    move |this, on, _| {
                        if let Some(Form { data: FormData::Subtotal(d), .. }) = this.form.as_mut() {
                            d.checked[i] = on;
                        }
                    },
                )
            }),
        );
        let list = div().id("st-cols").w_full().h(px(us * (ROWS as f32 * 22.0 + 6.0))).p(px(us * 3.0)).bg(ch.toolbar).border_1()
            .border_color(ch.control_border).rounded(px(4.0)).overflow_hidden().child(boxes)
            .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                let (_, dy) = ui::scrollbar::wheel(ev, 1.0);
                if let Some(Form { data: FormData::Subtotal(d), .. }) = this.form.as_mut() {
                    let max = d.headers.len().saturating_sub(ROWS);
                    if dy > 0.0 {
                        d.top = (d.top + 1).min(max);
                    } else if dy < 0.0 {
                        d.top = d.top.saturating_sub(1);
                    }
                    cx.notify();
                }
            }));
        let on = |id: &'static str, text: &'static str, v: bool, f: fn(&mut SubtotalDlg, bool), cx: &mut Context<Self>| {
            ui::ribbonw::check_box(id, text, v, false, &ch, us, cx, move |this, on, _| {
                if let Some(Form { data: FormData::Subtotal(d), .. }) = this.form.as_mut() {
                    f(d, on);
                }
            })
        };
        let remove = crate::dlg::plain(&ch, us, "st-remove", ui::t!("st_remove_all"));
        let remove = if d.has_subtotals {
            remove.on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.subtotal_remove_all();
                cx.notify();
            }))
        } else {
            remove.opacity(ch.disabled_opacity).cursor_default()
        };
        let body = div().p(px(us * 16.0)).flex().flex_col().gap(px(us * 6.0))
            .child(header(&ch, us, ui::t!("st_group_by")))
            .child(combo("st-by", d.headers[d.by].clone(), 1, cx))
            .child(header(&ch, us, ui::t!("st_function")))
            .child(combo("st-func", (FUNCS[d.func].1)().to_string(), 2, cx))
            .child(header(&ch, us, ui::t!("st_add_to")))
            .child(list)
            .child(on("st-replace", ui::t!("st_replace"), d.replace, |d, v| d.replace = v, cx))
            .child(on("st-break", ui::t!("st_page_break"), d.page_break, |d, v| d.page_break = v, cx))
            .child(on("st-below", ui::t!("st_below"), d.below, |d, v| d.below = v, cx))
            .child(div().flex().flex_row().child(remove));
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = (d.menu != 0).then(|| {
            let kind = d.menu;
            let (items, sel, at): (Vec<(String, String)>, usize, f32) = if kind == 1 {
                (d.headers.iter().enumerate().map(|(i, h)| (i.to_string(), h.clone())).collect(), d.by, crate::dlg::HEAD + 16.0 + 16.0 + 22.0)
            } else {
                (FUNCS.iter().enumerate().map(|(i, (_, k))| (i.to_string(), k().to_string())).collect(), d.func, crate::dlg::HEAD + 16.0 + 16.0 + 22.0 + 6.0 + 16.0 + 22.0)
            };
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * 16.0, at: us * at, up: false, max_h: 150.0 * us,
                    width: ui::picklist::Width::Fixed(us * 318.0), grid: None }),
                None, None, &items, sel, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    let Ok(i) = key.parse::<usize>() else { return };
                    if let Some(Form { data: FormData::Subtotal(d), .. }) = this.form.as_mut() {
                        if kind == 1 { d.by = i } else { d.func = i }
                        d.menu = 0;
                    }
                }).into_any_element()
        });
        crate::form::dialog(&ch, us, 350.0, ui::t!("st_title"), cx, body, overlay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> book::Sheet {
        let mut s = book::Sheet { name: "表".into(), ..Default::default() };
        for (r, row) in [
            ["部署", "月", "金額"],
            ["営業", "1月", "100"],
            ["営業", "1月", "50"],
            ["営業", "2月", "70"],
            ["総務", "1月", "30"],
        ]
        .iter()
        .enumerate()
        {
            for (c, v) in row.iter().enumerate() {
                s.set(Pos::new(r as u32, c as u32), Cell::input(v));
            }
        }
        s
    }

    /// [`apply`] on a sheet of a workbook that has only it
    fn apply1(s: &mut book::Sheet, a: Pos, b: Pos, o: &Opts) -> (usize, u32) {
        let mut bk = Book { sheets: vec![std::mem::take(s)], ..Default::default() };
        let r = apply(&mut bk, 0, a, b, o);
        *s = bk.sheets.remove(0);
        r
    }

    fn remove1(s: &mut book::Sheet, a: Pos, b: Pos) -> (u32, usize) {
        let mut bk = Book { sheets: vec![std::mem::take(s)], ..Default::default() };
        let r = remove(&mut bk, 0, a, b);
        *s = bk.sheets.remove(0);
        r
    }

    /// The formulas of another sheet and the pictures follow the rows of the subtotals, both ways
    #[test]
    fn other_sheets_and_pictures_follow_the_rows() {
        let mut one = table();
        one.shapes_new.push(book::SheetShape { kind: "rect".into(), at: Pos::new(7, 3), width_px: 40.0, height_px: 20.0, ..Default::default() });
        let mut two = book::Sheet { name: "Two".into(), ..Default::default() };
        two.set(Pos::new(0, 0), Cell::input("=表!C5"));
        let mut bk = Book { sheets: vec![one, two], ..Default::default() };
        let f = |b: &Book| b.sheets[1].get(Pos::new(0, 0)).and_then(|c| c.formula.clone()).unwrap();
        apply(&mut bk, 0, Pos::new(0, 0), Pos::new(4, 2), &opts(9, true, false, true));
        assert_eq!(f(&bk), "表!C6");
        assert_eq!(bk.sheets[0].shapes_new[0].at.row, 10);
        remove(&mut bk, 0, Pos::new(0, 0), Pos::new(7, 2));
        assert_eq!(f(&bk), "表!C5");
        assert_eq!(bk.sheets[0].shapes_new[0].at.row, 7);
    }

    fn opts(code: u32, replace: bool, page_break: bool, below: bool) -> Opts {
        Opts { by: 0, vals: vec![2], code, replace, page_break, below }
    }

    fn text(s: &book::Sheet, r: u32, c: u32) -> String {
        s.get(Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default()
    }

    #[test]
    fn the_summary_above_puts_each_subtotal_over_its_details() {
        let mut s = table();
        let (n, last) = apply1(&mut s, Pos::new(0, 0), Pos::new(4, 2), &opts(9, true, true, false));
        book::calc::recalc(&mut s);
        assert_eq!((n, last), (2, 7));
        // 0 header, 1 total, 2 営業 小計, 3-5 details, 6 総務 小計, 7 detail
        assert_eq!(text(&s, 1, 0), "総計");
        assert_eq!(text(&s, 1, 2), "250");
        assert_eq!(text(&s, 2, 0), "営業 小計");
        assert_eq!(text(&s, 2, 2), "220");
        assert_eq!(text(&s, 6, 2), "30");
        assert_eq!(text(&s, 7, 0), "総務");
        for r in [3, 4, 5, 7] {
            assert_eq!(s.row_outline.get(&r), Some(&1), "row {r}");
        }
        assert_eq!(s.row_breaks, vec![6]);
        assert!(s.outline_pr.contains(&("summaryBelow".to_string(), "0".to_string())));
    }

    #[test]
    fn the_function_and_the_page_breaks_below() {
        let mut s = table();
        apply1(&mut s, Pos::new(0, 0), Pos::new(4, 2), &opts(1, true, true, true));
        book::calc::recalc(&mut s);
        // 1-3 営業, 4 小計, 5 総務, 6 小計, 7 総計
        assert_eq!(s.get(Pos::new(4, 2)).and_then(|c| c.formula.clone()).as_deref(), Some("SUBTOTAL(1,C2:C4)"));
        assert_eq!(s.row_breaks, vec![5]);
        assert!(!s.outline_pr.iter().any(|(k, _)| k == "summaryBelow"));
    }

    #[test]
    fn replace_takes_the_old_subtotals_away_first() {
        let mut s = table();
        apply1(&mut s, Pos::new(0, 0), Pos::new(4, 2), &opts(9, true, false, true));
        // The selection now reaches row 7
        let (n, last) = apply1(&mut s, Pos::new(0, 0), Pos::new(7, 2), &opts(1, true, false, true));
        book::calc::recalc(&mut s);
        assert_eq!((n, last), (2, 7));
        assert_eq!(text(&s, 4, 2), "73.3333333333333");
        assert_eq!(text(&s, 7, 0), "総計");
        // Without replace the old ones stay and make groups of their own
        let mut t = table();
        apply1(&mut t, Pos::new(0, 0), Pos::new(4, 2), &opts(9, true, false, true));
        let (_, last) = apply1(&mut t, Pos::new(0, 0), Pos::new(7, 2), &opts(9, false, false, true));
        assert!(last > 7);
    }

    #[test]
    fn remove_all_takes_rows_groups_and_breaks() {
        let mut s = table();
        apply1(&mut s, Pos::new(0, 0), Pos::new(4, 2), &opts(9, true, true, true));
        let (last, n) = remove1(&mut s, Pos::new(0, 0), Pos::new(7, 2));
        assert_eq!((last, n), (4, 3));
        assert!(s.row_outline.is_empty());
        assert!(s.row_breaks.is_empty());
        assert_eq!(text(&s, 4, 0), "総務");
        assert_eq!(text(&s, 5, 0), "");
    }
}

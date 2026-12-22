//! Euro-Office's Link settings window (HyperlinkSettingsDialog.js: an external link or a range
//! of the book, with the text to show) and its Remove duplicates window
//! (RemoveDuplicatesDialog.js: "My data has headers" and the columns to compare).

use crate::form::{header, keep_in_view, with_caret, Form, FormData};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

// ---- the link window ----

const L_TYPE: usize = 0;
const L_URL: usize = 1;
const L_SHEET: usize = 2;
const L_RANGE: usize = 3;
const L_TEXT: usize = 4;
const L_TIP: usize = 5;

pub(crate) struct LinkDlg {
    pub(crate) cell: Pos,
    /// The cells selected when the window was opened (corners): the link goes to all of them
    pub(crate) rect: (Pos, Pos),
    /// True for a range of the book, false for an address
    pub(crate) internal: bool,
    pub(crate) sheet: usize,
    pub(crate) menu: u8,
    pub(crate) warn: Option<String>,
}

impl LinkDlg {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        match slot {
            L_URL => 0,
            L_RANGE => 1,
            L_TEXT => 2,
            _ => 3, // L_TIP
        }
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        let s: &[usize] = if self.internal { &[L_TYPE, L_SHEET, L_RANGE, L_TEXT, L_TIP] } else { &[L_TYPE, L_URL, L_TEXT, L_TIP] };
        let i = s.iter().position(|x| *x == now).unwrap_or(0);
        s[if back { (i + s.len() - 1) % s.len() } else { (i + 1) % s.len() }]
    }

    pub(crate) fn step(&mut self, slot: usize, down: bool, sheets: usize) {
        match slot {
            L_TYPE => self.internal = down,
            L_SHEET => self.sheet = if down { (self.sheet + 1).min(sheets.saturating_sub(1)) } else { self.sheet.saturating_sub(1) },
            _ => {}
        }
    }
}

/// The link of the sheet for a range: #'Sheet 1'!A1:B2
fn internal_target(sheet: &str, range: &str) -> String {
    if sheet.contains([' ', '\'', '-']) {
        format!("#'{}'!{}", sheet.replace('\'', "''"), range)
    } else {
        format!("#{sheet}!{range}")
    }
}

/// Every cell of the rectangle with the corners `r`
fn rect_cells(r: (Pos, Pos)) -> Vec<Pos> {
    let (a, b) = r;
    let mut v = Vec::new();
    for row in a.row.min(b.row)..=a.row.max(b.row) {
        for col in a.col.min(b.col)..=a.col.max(b.col) {
            v.push(Pos::new(row, col));
        }
    }
    v
}

impl Calc {
    pub(crate) fn open_link_dlg(&mut self) {
        self.commit();
        let cell = self.cursor;
        let rect = if self.anchor.is_some() { self.sel_rect() } else { (cell, cell) };
        let cur = self.sheet().links.get(&cell).cloned().unwrap_or_default();
        let (internal, sheet, range) = match cur.strip_prefix('#') {
            Some(loc) => {
                let (n, r) = loc.split_once('!').map(|(n, r)| (n.trim_matches('\'').replace("''", "'"), r.to_string())).unwrap_or((self.sheet().name.clone(), loc.to_string()));
                (true, self.book.sheets.iter().position(|s| s.name == n).unwrap_or(self.active), r)
            }
            None => (false, self.active, cell.a1()),
        };
        let text = self.sheet().get(cell).map(|c| c.value.display()).unwrap_or_default();
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new(if internal { "" } else { &cur }), Editor::new(&range), Editor::new(&text), Editor::new(&self.sheet().link_tips.get(&cell).cloned().unwrap_or_default())],
            focus: if internal { L_RANGE } else { L_URL },
            data: FormData::Link(LinkDlg { cell, rect, internal, sheet, menu: 0, warn: None }),
        });
    }

    pub(crate) fn link_ok(&mut self, mut d: LinkDlg, eds: Vec<Editor>) {
        let url = eds[0].text().trim().to_string();
        let target = if d.internal {
            let r = eds[1].text().replace('$', "");
            let mut it = r.trim().split(':');
            let ok = it.next().and_then(|a| book::Pos::parse(a.trim())).is_some()
                && it.next().map(|b| book::Pos::parse(b.trim()).is_some()).unwrap_or(true)
                && it.next().is_none();
            if !ok {
                d.warn = Some(ui::t!("lk_invalid_range").to_string());
                self.form = Some(Form { eds, focus: L_RANGE, data: FormData::Link(d) });
                return;
            }
            internal_target(&self.book.sheets[d.sheet].name, r.trim())
        } else {
            if url.is_empty() {
                // Nothing to link to: an empty address takes the link away, from every cell
                self.checkpoint();
                let mut n = 0;
                for p in rect_cells(d.rect) {
                    self.book.sheets[self.active].link_tips.remove(&p);
                    if self.book.sheets[self.active].links.remove(&p).is_some() {
                        n += 1;
                    }
                }
                if n > 0 {
                    self.dirty = true;
                    self.status = ui::tf!("unlinked", d.cell.a1()).into();
                }
                return;
            }
            url
        };
        self.checkpoint();
        let tip = eds[3].text().trim().to_string();
        let text = eds[2].text().to_string();
        let cells = rect_cells(d.rect);
        let single = cells.len() == 1;
        for p in cells {
            self.book.sheets[self.active].links.insert(p, target.clone());
            // A new link gets the look of Euro-Office's Hyperlink style (blue, underlined) unless
            // the cell already has a colour of its own
            {
                let mut cell = self.sheet().get(p).cloned().unwrap_or_default();
                if cell.fmt.color.is_none() && cell.fmt.color_theme.is_none() && !cell.fmt.underline {
                    cell.fmt.color = Some("0563C1".into());
                    cell.fmt.underline = true;
                    self.book.sheets[self.active].set(p, cell);
                }
            }
            if tip.is_empty() {
                self.book.sheets[self.active].link_tips.remove(&p);
            } else {
                self.book.sheets[self.active].link_tips.insert(p, tip.clone());
            }
            // The text to show is of the one cell; with several cells selected each keeps its own
            let cur = self.sheet().get(p).map(|c| c.value.display()).unwrap_or_default();
            if single && !text.is_empty() && text != cur {
                let mut cell = self.sheet().get(p).cloned().unwrap_or_default();
                let v = book::Cell::input(&text);
                cell.formula = v.formula;
                cell.value = v.value;
                self.book.sheets[self.active].set(p, cell);
                recalc_book(&mut self.book, self.active);
            }
        }
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("added_link_ctrl_click", d.cell.a1()).into();
    }

    pub(crate) fn link_view(&self, d: &LinkDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        // Euro-Office's two tabs: External link | Internal data range (a button group)
        let tab = |id: &'static str, text: &'static str, on: bool, internal: bool, cx: &mut Context<Self>| {
            div().id(id).h(px(us * 24.0)).px(px(us * 8.0)).flex().items_center().cursor_pointer()
                .text_size(px(us * 11.0)).text_color(ch.text)
                .bg(if on { ch.pressed } else { ch.toolbar })
                .child(text)
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::Link(d), focus, .. }) = this.form.as_mut() {
                        d.internal = internal;
                        d.menu = 0;
                        *focus = if internal { L_RANGE } else { L_URL };
                    }
                    cx.notify();
                }))
        };
        // An empty box shows its hint, as Euro-Office's boxes do
        let field = |id: &'static str, slot: usize, ed: usize, hint: Option<&'static str>, cx: &mut Context<Self>| {
            let shown = match hint {
                Some(h) if f.eds[ed].text().is_empty() => SharedString::from(h),
                _ => SharedString::from(with_caret(&f.eds[ed], focus == slot)),
            };
            div().id(id).w_full()
                .child(ui::controls::field(shown, focus == slot, true, &ch, us))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::Link(d), focus, .. }) = this.form.as_mut() {
                        *focus = slot;
                        d.menu = 0;
                    }
                    cx.notify();
                }))
        };
        let mut body = div().p(px(us * 16.0)).min_h(px(us * 330.0)).flex().flex_col().gap(px(us * 8.0))
            .child(div().flex().flex_row().child(
                div().flex().flex_row().rounded(px(4.0)).border_1().border_color(ch.control_border).overflow_hidden()
                    .child(tab("lk-ext", ui::t!("lk_external"), !d.internal, false, cx))
                    .child(div().w(px(1.0)).bg(ch.control_border))
                    .child(tab("lk-int", ui::t!("lk_internal"), d.internal, true, cx))));
        let mut sheet_y = 0.0;
        if d.internal {
            let name: SharedString = self.book.sheets.get(d.sheet).map(|s| s.name.clone()).unwrap_or_default().into();
            sheet_y = crate::dlg::HEAD + 16.0 + 24.0 + 8.0 + 16.0 + 8.0 + 22.0;
            body = body.child(plain(&ch, us, ui::t!("lk_sheet")))
                .child(ui::controls::combo("lk-sheet", name, focus == L_SHEET, true, &ch, us, cx, |this, _| {
                    if let Some(Form { data: FormData::Link(d), focus, .. }) = this.form.as_mut() {
                        *focus = L_SHEET;
                        d.menu = if d.menu == 1 { 0 } else { 1 };
                    }
                }))
                .child(plain(&ch, us, ui::t!("lk_range")))
                .child(field("lk-range", L_RANGE, 1, None, cx));
        } else {
            body = body.child(plain(&ch, us, ui::t!("lk_link_to")))
                .child(field("lk-url", L_URL, 0, Some(ui::t!("lk_url_hint")), cx));
        }
        body = body.child(plain(&ch, us, ui::t!("lk_display"))).child(field("lk-text", L_TEXT, 2, Some(ui::t!("lk_display_hint")), cx))
            .child(plain(&ch, us, ui::t!("rp_screen_tip"))).child(field("lk-tip", L_TIP, 3, None, cx));
        if let Some(w) = &d.warn {
            body = body.child(div().text_size(px(us * 11.0)).text_color(ch.primary).child(SharedString::from(w.clone())));
        }
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = (d.menu == 1).then(|| {
            let items: Vec<(String, String)> = self.book.sheets.iter().enumerate().map(|(i, s)| (i.to_string(), s.name.clone())).collect();
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * 17.0, at: us * sheet_y, up: false, max_h: 160.0 * us,
                    width: ui::picklist::Width::Fixed(us * 316.0), grid: None }),
                None, None, &items, d.sheet, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    if let Some(Form { data: FormData::Link(d), .. }) = this.form.as_mut() {
                        d.sheet = key.parse().unwrap_or(0);
                        d.menu = 0;
                    }
                }).into_any_element()
        });
        crate::form::dialog_ok(&ch, us, 350.0, ui::t!("lk_title"), cx, body, overlay, d.internal || !f.eds[0].text().trim().is_empty())
    }
}

/// A label of Euro-Office's Hyperlink window: the normal weight (`.input-label`), unlike the
/// bold headings of the other dialogs.
pub(crate) fn plain(ch: &Chrome, us: f32, t: &'static str) -> gpui::Div {
    div().h(px(us * 16.0)).flex().items_center().text_size(px(us * 11.0)).text_color(ch.text).child(t)
}

// ---- remove duplicates ----

pub(crate) struct DedupDlg {
    /// (column, name, compared)
    pub(crate) cols: Vec<(u32, String, bool)>,
    pub(crate) header: bool,
    /// The range with its heading row, as `dedup_target` found it
    pub(crate) range: (book::Pos, book::Pos),
    pub(crate) sel: usize,
    pub(crate) top: usize,
}

const DD_ROWS: usize = 6;

impl DedupDlg {
    pub(crate) fn step(&mut self, down: bool) {
        self.sel = if down { (self.sel + 1).min(self.cols.len().saturating_sub(1)) } else { self.sel.saturating_sub(1) };
        keep_in_view(&mut self.top, self.sel, DD_ROWS);
    }

    fn all(&self) -> bool {
        self.cols.iter().all(|c| c.2)
    }
}

impl Calc {
    /// The cells Remove Duplicates works on, with their heading row, and whether the first row is
    /// a heading (Euro-Office, `getRemoveDuplicates`): the table or the filter range around the
    /// cursor (headings known, a total row left out); otherwise one cell takes the connected
    /// data around it, a block of several rows and columns is taken as selected, and a single
    /// row or column is taken as selected too. The heading is guessed from the first two rows.
    /// None: nothing to work on.
    pub(crate) fn dedup_target(&self) -> Option<(book::Pos, book::Pos, bool)> {
        let sh = self.sheet();
        let at = self.active_cell();
        let (sa, sb) = self.sel_rect();
        if let Some(t) = sh.tables.iter().find(|t| t.contains(at)) {
            let last = if t.totals { t.b.row.saturating_sub(1) } else { t.b.row };
            return Some((t.a, book::Pos::new(last.max(t.a.row), t.b.col), t.header));
        }
        if let Some(f) = &sh.filter {
            let inside = (f.a.row..=f.b.row).contains(&at.row) && (f.a.col..=f.b.col).contains(&at.col);
            if inside && ((sa, sb) == (f.a, f.b) || sa == sb) {
                return Some((f.a, f.b, true));
            }
        }
        let (a, b) = if sa == sb { sh.current_region(sa, sb) } else { (sa, sb) };
        // Only the cells that hold something count
        let (rows, cols) = sh.extent();
        if rows == 0 || a.row >= rows {
            return None;
        }
        let b = book::Pos::new(b.row.min(rows - 1), b.col.min(cols.saturating_sub(1)));
        let header = sh.guess_header(a, b);
        // A single row is only a heading or nothing to compare
        if a.row == b.row {
            return None;
        }
        Some((a, b, header))
    }

    /// The names the dialog lists for the columns of `a..=b`: the headings, or "Column A"
    fn dedup_names(&self, a: book::Pos, b: book::Pos, header: bool) -> Vec<(u32, String, bool)> {
        (a.col..=b.col)
            .map(|col| {
                let head = if header {
                    self.shown_cell(book::Pos::new(a.row, col)).map(|x| x.value.display()).unwrap_or_default()
                } else {
                    String::new()
                };
                let name = if head.is_empty() { ui::tf!("column", crate::util::col_name(col)).to_string() } else { head };
                (col, name, true)
            })
            .collect()
    }

    pub(crate) fn open_dedup_dlg(&mut self) {
        self.commit();
        let Some((a, b, header)) = self.dedup_target() else {
            self.status = ui::t!("no_table").into();
            return;
        };
        let list = self.dedup_names(a, b, header);
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new("")],
            focus: 0,
            data: FormData::Dedup(DedupDlg { cols: list, header, range: (a, b), sel: 0, top: 0 }),
        });
    }

    pub(crate) fn dedup_ok(&mut self, d: DedupDlg, eds: Vec<Editor>) {
        let cols: Vec<u32> = d.cols.iter().filter(|c| c.2).map(|c| c.0).collect();
        if cols.is_empty() {
            self.status = ui::t!("pick_least_one_column").into();
            self.form = Some(Form { eds, focus: 0, data: FormData::Dedup(d) });
            return;
        }
        self.checkpoint();
        let all = cols.len() == d.cols.len();
        let n = self.book.sheets[self.active].remove_duplicates_in_range(d.range.0, d.range.1, d.header, if all { &[] } else { &cols });
        self.dirty = true;
        recalc_book(&mut self.book, self.active);
        self.sync_input();
        // Euro-Office tells the two counts in an information window
        let first = d.range.0.row + d.header as u32;
        let rows = (d.range.1.row + 1).saturating_sub(first) as usize;
        self.info(ui::tf!("dd_result", n, rows.saturating_sub(n)));
    }

    pub(crate) fn dedup_view(&self, d: &DedupDlg, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let items: Vec<String> = d.cols.iter().map(|c| format!("{} {}", if c.2 { "☑" } else { "☐" }, c.1)).collect();
        let body = div().p(px(us * 16.0)).min_h(px(us * 280.0)).flex().flex_col().gap(px(us * 8.0))
            .child(div().text_size(px(us * 11.0)).text_color(ch.text).child(ui::t!("dd_description")))
            .child(ui::ribbonw::check_box("dd-head", ui::t!("dd_headers"), d.header, false, &ch, us, cx, |this, on, _| {
                let range = match this.form.as_ref() {
                    Some(Form { data: FormData::Dedup(d), .. }) => d.range,
                    _ => return,
                };
                // The list shows the headings only while the first row is a heading
                let names = this.dedup_names(range.0, range.1, on);
                if let Some(Form { data: FormData::Dedup(d), .. }) = this.form.as_mut() {
                    d.header = on;
                    for (c, n) in d.cols.iter_mut().zip(names) {
                        c.1 = n.1;
                    }
                }
            }))
            .child(header(&ch, us, ui::t!("dd_columns")))
            .child(dd_list(d, &ch, us, cx));
        crate::form::dialog(&ch, us, 320.0, ui::t!("dd_title"), cx, body, None)
    }
}

/// The list of columns as Euro-Office draws it: one box, the first row "Select all" and then a
/// check box for each column
fn dd_list(d: &DedupDlg, ch: &Chrome, us: f32, cx: &mut Context<Calc>) -> gpui::Stateful<gpui::Div> {
    let ch = *ch;
    let mut rows = div().flex().flex_col().gap(px(us * 2.0)).child(ui::ribbonw::check_box(
        "dd-all",
        ui::t!("dd_select_all"),
        d.all(),
        false,
        &ch,
        us,
        cx,
        |this, on, _| {
            if let Some(Form { data: FormData::Dedup(d), .. }) = this.form.as_mut() {
                for c in d.cols.iter_mut() {
                    c.2 = on;
                }
            }
        },
    ));
    for (i, c) in d.cols.iter().enumerate().skip(d.top).take(DD_ROWS - 1) {
        rows = rows.child(ui::ribbonw::check_box(
            SharedString::from(format!("dd-col-{i}")),
            c.1.as_str(),
            c.2,
            false,
            &ch,
            us,
            cx,
            move |this, on, _| {
                if let Some(Form { data: FormData::Dedup(d), .. }) = this.form.as_mut() {
                    d.sel = i;
                    if let Some(c) = d.cols.get_mut(i) {
                        c.2 = on;
                    }
                }
            },
        ));
    }
    div().id("dd-list").w_full().h(px(us * (DD_ROWS as f32 * 24.0 + 6.0))).p(px(us * 3.0)).bg(ch.toolbar).border_1()
        .border_color(ch.input_focus).rounded(px(4.0)).overflow_hidden().child(rows)
        .on_scroll_wheel(cx.listener(|this, ev: &gpui::ScrollWheelEvent, _, cx| {
            let (_, dy) = ui::scrollbar::wheel(ev, 1.0);
            if let Some(Form { data: FormData::Dedup(d), .. }) = this.form.as_mut() {
                let max = d.cols.len().saturating_sub(DD_ROWS - 1);
                if dy > 0.0 {
                    d.top = (d.top + 1).min(max);
                } else if dy < 0.0 {
                    d.top = d.top.saturating_sub(1);
                }
                cx.notify();
            }
        }))
}

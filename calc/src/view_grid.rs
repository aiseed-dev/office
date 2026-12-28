//! The formula bar and the grid of cells, as the window of the sheet draws them
use crate::view::*;
use crate::*;

mod cell;
mod headings;

use cell::Cells;
use headings::Headings;

/// A value with the gaps and the filling of its number format: the blanks are as wide as the signs
/// they stand for, and the filling takes the room that is left
pub(crate) fn spaced_text(s: &book::Spaced, italic: bool, face: Option<&str>) -> gpui::Div {
    let gap = |t: &str| div().flex_none().invisible().child(SharedString::from(t.to_string()));
    let text = |t: &str| div().flex_none().child(crate::slant::text(t.to_string(), italic, face));
    let mut d = div().flex().child(gap(&s.before));
    if let Some((l, sign)) = &s.left {
        let fill = if *sign == ' ' { String::new() } else { sign.to_string().repeat(400) };
        d = d.w_full().child(text(l)).child(div().flex_1().w_0().overflow_hidden().whitespace_nowrap().child(SharedString::from(fill)));
    }
    d.child(text(&s.text)).child(gap(&s.after))
}

impl Calc {
    /// The room that the indentation of a cell takes on the screen
    pub(crate) fn indent_px(&self, f: &book::CellFormat) -> gpui::Pixels {
        let (name, pt) = self.book.default_font.as_ref().map_or(("", 0.0), |(n, p)| (n.as_str(), *p));
        px(f32::from(f.indent) * book::row_fit::indent_pt(name, pt) * 96.0 / 72.0 * self.zoom + 2.0 * self.zoom)
    }

    /// The formula bar with the name box
    pub(crate) fn view_formula_bar(&self, chrome: ui::theme::Chrome, us: f32, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // クリックで**編集モード**(発注者 2026-08-06)— 置き換えでなく、
        // 押した位置に文字カーソルを立てて続きを直せる。編集中はキャレットを見せる
        let in_edit = self.editing() || self.edit_armed;
        // **式を隠すセル**(保護中)は、数式バーに式を出さない。
        // 値は見える — 単価表の掛け率を伏せる、といった使い方
        let formula_hidden = self.sheet().protected
            && self
                .sheet()
                .get(self.cursor)
                .is_some_and(|c| c.fmt.formula_hidden && c.formula.is_some());
        let bar_text = if formula_hidden {
            // **空欄にしない。** 空だと「式が無い」と読めてしまう
            ui::t!("formula_hidden").to_string()
        } else {
            let mut t = self.input.text().to_string();
            // Not being edited: dates, times and percentages read as Excel shows them
            if !in_edit {
                if let Some(shown) = self.bar_value_text() {
                    t = shown;
                }
            }
            if in_edit {
                let cur = self.input.cursor().min(t.len());
                t.insert(cur, '|');
            }
            if t.is_empty() { " ".to_string() } else { t }
        };
        // The name box (Euro-Office's, at the left): clicking the text lets you type a
        // cell, a range or a name; the arrow at its right opens the list of names.
        // Euro-Office's look: white fields with a thin border on the pane colour.
        let name_box = if let Some(ed) = self.name_edit.as_ref().filter(|_| !self.zoom_typing) {
            let mut t = ed.text().to_string();
            let cur = ed.cursor().min(t.len());
            t.insert(cur, '|');
            div().w(px(us * 100.0)).h(px(us * ui::theme::size::CONTROL_H)).px_1()
                .flex().items_center().bg(chrome.toolbar)
                .border_1().border_color(chrome.primary).rounded(px(2.0))
                .text_size(px(us * 12.0)).text_color(chrome.text)
                .whitespace_nowrap().overflow_hidden()
                .child(SharedString::from(t))
        } else {
            // While a cell is edited the name box and fx are dimmed and dead (Euro-Office)
            div().w(px(us * 100.0)).h(px(us * ui::theme::size::CONTROL_H))
                .flex().flex_row().items_center().bg(chrome.toolbar)
                .border_1().border_color(chrome.control_border).rounded(px(2.0))
                .text_size(px(us * 12.0)).text_color(chrome.text)
                .when(in_edit, |d| d.opacity(chrome.disabled_opacity))
                .child(div().id("name-text").flex_1().h_full().px_1().flex().items_center()
                    .cursor_text()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        if this.editing() || this.edit_armed {
                            return;
                        }
                        this.zoom_typing = false;
                        this.name_edit = Some(Editor::new(""));
                        this.status = ui::t!(
                            "name_box_go_cell")
                        .into();
                        cx.notify();
                    }))
                    .child(SharedString::from(if self.book.r1c1 {
                        format!("R{}C{}", self.active_cell().row + 1, self.active_cell().col + 1)
                    } else {
                        self.active_cell().a1()
                    })))
                .child(div().id("name-list").w(px(us * 18.0)).h_full()
                    .flex().items_center().justify_center()
                    .text_size(px(us * 10.0)).text_color(chrome.icon)
                    .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                        |this, e: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if this.editing() || this.edit_armed {
                                return;
                            }
                            this.open_name_list(f32::from(e.position.x));
                            cx.notify();
                        }))
                    .child("⌄"))
        };
        let formula_bar = div()
            .flex().flex_row().items_start().gap_2()
            .px_0().pr_2().py_1().bg(chrome.pane)
            .child(name_box)
            // fx = insert function (Euro-Office's place, right after the name box). Its
            // width is fixed so that the click position in the formula (156px below) does
            // not move
            .child(div().id("fx").w(px(us * 28.0)).h(px(us * ui::theme::size::CONTROL_H)).rounded_sm()
                   .flex().items_center().justify_center()
                   .text_size(px(us * 13.0)).italic().text_color(chrome.icon)
                   .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                   .when(in_edit, |d| d.opacity(chrome.disabled_opacity))
                   .tooltip(move |_, cx| cx.new(|_| Tip(ui::t!("fx_tip").into(), us)).into())
                   .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                       cx.stop_propagation();
                       if this.editing() || this.edit_armed {
                           return;
                       }
                       this.thin_fn.reset();
                       this.fn_dlg = Some(FnDlg {
                           search: Editor::new(""),
                           group: FN_RECENT,
                           sel: 0,
                           open: false,
                       });
                       cx.notify();
                   }))
                   .child("ƒx"))
            .child(div().flex_1().flex().flex_row().items_start()
                   .min_h(px(us * ui::theme::size::CONTROL_H))
                   .when(self.fbar_expand, |d| d.h(px(us * 72.0)))
                   .bg(chrome.toolbar)
                   .border_1().border_color(chrome.control_border)
                   .rounded(px(2.0))
                   .child(div().flex_1().px_2().py(px(us * 2.0))
                   .text_size(px(us * 12.0)).text_color(chrome.text)
                   .font_family(self.font_name.clone())
                   .cursor_text()
                   .relative()
                   .child({
                       // Records where the text area stands (the click and the candidate
                       // window of the input method need it)
                       let rec = self.bar_box.clone();
                       gpui::canvas(move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                           rec.set((
                               f32::from(b.origin.x), f32::from(b.origin.y),
                               f32::from(b.size.width), f32::from(b.size.height),
                           ));
                       }, |_, _: (), _, _| {}).absolute().top(px(0.0)).left(px(0.0)).size_full()
                   })
                   .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                       |this, e: &gpui::MouseDownEvent, window, cx| {
                           cx.stop_propagation();
                           // The caret goes where the click is: the formula bar uses the same
                           // lines as the editor box, so the place is read from them
                           this.bar_press(window, f32::from(e.position.x), f32::from(e.position.y),
                               e.modifiers.shift, e.click_count);
                           this.status =
                               ui::t!("editing_formula_bar_enter").into();
                           cx.notify();
                       }))
                   .child(if in_edit && !formula_hidden {
                       self.bar_editor(window, chrome.text)
                   } else {
                       div().child(SharedString::from(bar_text)).into_any_element()
                   }))
                   // Euro-Office's arrow at the right end: it grows the bar to several
                   // lines and back
                   .child(div().id("fbar-expand").w(px(us * 18.0)).h(px(us * ui::theme::size::CONTROL_H))
                       .flex().items_center().justify_center()
                       .text_size(px(us * 10.0)).text_color(chrome.icon)
                       .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                       .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                           cx.stop_propagation();
                           this.fbar_expand = !this.fbar_expand;
                           cx.notify();
                       }))
                       .child(if self.fbar_expand { "⌃" } else { "⌄" })));
        formula_bar
    }

    /// The texts that go on over the empty cells beside them, and the cells they belong to
    fn view_spill(&self, vis_cols: &[u32], window: &Window) -> (std::collections::HashSet<Pos>, Vec<gpui::Div>) {
        let mut spill_from: std::collections::HashSet<Pos> = Default::default();
        let mut spill_texts: Vec<gpui::Div> = Vec::new();
        // The cursor cell keeps its overflow until editing starts; then the editor shows
        // the text itself
        let editing_now = self.edit_armed || self.editing();
        if !self.show_formulas {
            let mut y = self.head_h();
            for r in self.visible_rows() {
                let rh = self.row_px(r);
                let mut x = self.head_w();
                for (ci, &c) in vis_cols.iter().enumerate() {
                    let w = self.col_px(c);
                    let p = Pos::new(r, c);
                    let x0 = x;
                    x += w;
                    if p == self.cursor && editing_now {
                        continue;
                    }
                    let Some(cl) = self.shown_cell(p) else { continue };
                    if !matches!(cl.value, Value::Text(_)) {
                        continue;
                    }
                    let t = &book::format_value(&cl.value, cl.fmt.number_format.as_deref(), self.book.date1904);
                    if t.is_empty() {
                        continue;
                    }
                    let f = &cl.fmt;
                    if f.wrap || f.shrink || f.rtl_text
                        || f.rotation.is_some_and(|r| r != 0)
                    {
                        continue;
                    }
                    if self.sheet().covered_by_merge(p)
                        || self.sheet().merges.iter().any(|(a, _)| *a == p)
                    {
                        continue;
                    }
                    // 伸びる向き: 右揃えは左へ、左揃えは右へ、**中央は両側へ**
                    // (発注者 2026-08-14。本家も中央揃えの長い字は左右の空きに
                    // またがって出る)。両端揃え・均等割付は流さない —
                    // 字の間を割る組み方なので、はみ出しと相性が悪い
                    let (to_left, both) = match f.align {
                        HAlign::Right => (true, false),
                        HAlign::Left | HAlign::General => (false, false),
                        HAlign::Center | HAlign::CenterContinuous => (false, true),
                        _ => continue,
                    };
                    let t1 = t.replace('\n', " ");
                    let measured = t1.clone();
                    let size = cell_font_px(f.size_c, self.zoom);
                    // Real font metrics; 6 px for the padding of the overlay
                    let need = self.text_width(window, f, &measured) + 6.0;
                    if need <= w {
                        continue; // 収まっている
                    }
                    // 伸びる方向の空きセルぶんだけ許す。中央は左右を交互に
                    // (どちらかが塞がっていれば、空いている側だけ伸びる)
                    let free = |nc: u32| -> bool {
                        let np = Pos::new(r, nc);
                        !(self
                            .sheet()
                            .get(np)
                            .is_some_and(|q| !q.value.is_empty() || q.formula.is_some())
                            || self.sheet().covered_by_merge(np)
                            || (np == self.cursor && editing_now))
                    };
                    let (mut avail, mut left_ext) = (w, 0.0f32);
                    let (mut lk, mut rk) = (ci, ci); // 伸ばした端(添字)
                    // **足りない側から埋める。** 中央は「中心から左右へ
                    // 同じだけ要る」ので、いま少ない側を伸ばすのが正しい
                    // (交互に伸ばすと、片側が空の時に伸ばし過ぎる)。
                    // 片寄せは今までどおりその向きだけ
                    loop {
                        if need <= avail {
                            break;
                        }
                        let right_ext = avail - w - left_ext;
                        let try_left = if both { left_ext <= right_ext } else { to_left };
                        let nk = if try_left {
                            lk.checked_sub(1)
                        } else {
                            (rk + 1 < vis_cols.len()).then_some(rk + 1)
                        };
                        let grew = match nk {
                            Some(nk) if free(vis_cols[nk]) => {
                                let nw = self.col_px(vis_cols[nk]);
                                avail += nw;
                                if try_left {
                                    left_ext += nw;
                                    lk = nk;
                                } else {
                                    rk = nk;
                                }
                                true
                            }
                            _ => false,
                        };
                        if !grew {
                            if !both {
                                break;
                            }
                            // この向きは行き止まり — 反対側だけで続ける
                            let other = if try_left {
                                (rk + 1 < vis_cols.len() && free(vis_cols[rk + 1]))
                                    .then(|| self.col_px(vis_cols[rk + 1]))
                            } else {
                                lk.checked_sub(1)
                                    .filter(|k| free(vis_cols[*k]))
                                    .map(|k| self.col_px(vis_cols[k]))
                            };
                            match other {
                                Some(nw) => {
                                    avail += nw;
                                    if try_left {
                                        rk += 1;
                                    } else {
                                        left_ext += nw;
                                        lk -= 1;
                                    }
                                }
                                None => break, // 両方行き止まり
                            }
                        }
                    }
                    if avail <= w {
                        continue; // 隣が塞がっている — 今までどおり切る
                    }
                    spill_from.insert(p);
                    // 置き場の計算は spill_band(純関数 — 試験が数で見る)。
                    // **左端を left_ext ぶん一律に引くのは誤り**だった —
                    // 描く下地は文字の幅しかないので中心が左へずれる(2026-08-14)
                    let right_ext = avail - w - left_ext;
                    let (lx, wd) = spill_band(x0, w, need, left_ext, right_ext, both, to_left);
                    let lx = lx.max(self.head_w());
                    let mut d = div().absolute()
                        .left(px(lx)).top(px(y))
                        .w(px(wd)).h(px(rh))
                        .px(px(2.0 * self.zoom)).flex()
                        .text_size(px(size))
                        .line_height(px(self.row_line_px(f, rh)))
                        .font_family(self.font_name.clone())
                        .whitespace_nowrap().overflow_hidden();
                    match f.valign {
                        book::VAlign::Top => d = d.items_start(),
                        book::VAlign::Middle => d = d.items_center(),
                        book::VAlign::Bottom => d = d.items_end().pb(px(self.zoom)),
                        // 縦の均等割付は**今のところ上揃えで描く**(sheet 側の
                        // 覚え書きの通り)。持つ値は distributed のまま
                        book::VAlign::Distribute => d = d.items_start(),
                    }
                    d = if both {
                        d.justify_center()
                    } else if to_left {
                        d.justify_end()
                    } else {
                        d.justify_start()
                    };
                    if f.bold {
                        d = d.font_weight(gpui::FontWeight::BOLD);
                    }
                    if f.italic {
                        d = d.italic();
                    }
                    if f.underline {
                        d = d.underline();
                    }
                    if f.strike {
                        d = d.line_through();
                    }
                    d = if let Some(cv) = &f.color {
                        d.text_color(hex(cv))
                    } else {
                        d.text_color(AUTO_CELL_TEXT)
                    };
                    if let Some(name) = self.eff_font(&f) {
                        d = self.in_face(d, &name);
                    }
                    spill_texts.push(d.child(self.one_line_body(p, t1, f.italic, self.eff_font(f).as_deref())));
                }
                y += rh;
            }
        }
        (spill_from, spill_texts)
    }

    /// The headings and the cells. The second answer goes over the pictures and shapes: the window
    /// of a filter
    /// The grid: the headings and every cell in view, and over them the text that runs over the
    /// neighbours and the boxes of the editor. Also the lists of the filters, which go over the
    /// whole pane
    pub(crate) fn view_grid(&self, chrome: ui::theme::Chrome, us: f32, dark: bool, window: &mut Window, cx: &mut Context<Self>) -> (gpui::Div, Vec<gpui::AnyElement>) {
        // The rows and columns are those `cell_at` looks at, so a press finds the cell it is on.
        // Nothing grows or shrinks with the window: the window only shows more or fewer of them
        let columns = self.visible_cols();
        let (spilling, spill_texts) = self.view_spill(&columns, window);
        let headings = Headings::new(self, &chrome, us, dark);
        let hits = self.sp.hits.iter().filter(|h| self.sp.open && h.sheet == self.active);
        let cells = Cells {
            calc: self,
            chrome: &chrome,
            us,
            dark,
            columns,
            rows: self.visible_rows(),
            found: hits.map(|h| (h.pos.row, h.pos.col)).collect(),
            cond: self.book.cond_ready(self.active, &|_| true),
            sparklines: self.book.sparklines(self.active),
            spilling,
            selection: self.sel_rect(),
            object_selected: self.object_selected(),
        };
        let mut grid = div().flex().flex_col().children(headings.above(&cells.columns, cx));
        for &r in &cells.rows {
            let h = self.row_px(r);
            let mut row = div().flex().flex_row().flex_none().children(headings.before(r, h, cx));
            for &c in &cells.columns {
                row = row.child(cells.cell(Pos::new(r, c), h, window, cx));
            }
            grid = grid.child(row);
        }
        let over = spill_texts
            .into_iter()
            .map(|d| d.into_any_element())
            .chain(self.phonetic_overlays())
            .chain(self.ref_color_overlays())
            .chain(self.ref_pick_overlay())
            // The editor box of the cell being edited: it grows to the right, then wraps and grows
            // down
            .chain(self.cell_editor_overlay(window))
            .collect::<Vec<_>>();
        let grid = if over.is_empty() { grid } else { grid.relative().children(over) };
        self.view_filters(grid, chrome, us, cx)
    }

    fn view_filters(&self, mut grid: gpui::Div, chrome: ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> (gpui::Div, Vec<gpui::AnyElement>) {
        // The window and its submenu are drawn after the pictures and shapes, so that they
        // are not covered (they go in at `.children(filter_overlay)` below)
        let mut filter_overlay: Vec<gpui::AnyElement> = Vec::new();
        // The buttons of the other filters of the sheet; pressing one makes its filter the one
        // that is worked on
        for (k, f) in self.more_filters.iter().enumerate() {
            grid = grid.relative();
            let (a, b) = f.range;
            let hrh = self.row_px(a.row);
            for c in a.col..=b.col {
                let Some((x, y)) = self.cell_origin_px(Pos::new(a.row, c)) else { continue };
                let w = self.col_px(c);
                if w < 24.0 {
                    continue;
                }
                let on = f.hide.contains_key(&c);
                grid = grid.child(
                    div().id(SharedString::from(format!("flt{k}x{c}")))
                        .absolute()
                        .left(px(x + w - 16.0))
                        .top(px(y + (hrh - 15.0).max(0.0) / 2.0))
                        .w(px(15.0)).h(px(15.0))
                        .flex().items_center().justify_center()
                        .text_size(px(us * 6.0))
                        .cursor_pointer()
                        .bg(if on { chrome.primary } else { gpui::rgb(0xFFFFFF).into() })
                        .border_1()
                        .border_color(if on { chrome.primary } else { gpui::rgb(0xC4C4C4).into() })
                        .text_color(if on { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0x666666).into() })
                        .child("▼")
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.focus_filter_idx(k);
                                this.toggle_filter_panel(c);
                                cx.notify();
                            })),
                );
            }
        }
        if let Some(f) = &self.auto_filter {
            grid = grid.relative();
            let (a, b) = f.range;
            let hrh = self.row_px(a.row);
            for c in a.col..=b.col {
                let Some((x, y)) = self.cell_origin_px(Pos::new(a.row, c)) else { continue };
                let w = self.col_px(c);
                if w < 24.0 {
                    continue; // 細すぎる列には▼を出さない(文字に被る)
                }
                let active = f.hide.contains_key(&c);
                // The open button keeps its look (Euro-Office); only an applied filter colours it
                let on = active;
                grid = grid.child(
                    div().id(SharedString::from(format!("flt{c}")))
                        .absolute()
                        .left(px(x + w - 16.0))
                        .top(px(y + (hrh - 15.0).max(0.0) / 2.0))
                        .w(px(15.0)).h(px(15.0))
                        // Euro-Office: a square white button, a thin light-grey border and a
                        // small grey triangle
                        .flex().items_center().justify_center()
                        .text_size(px(us * 6.0))
                        .cursor_pointer()
                        // The buttons sit on white cells, so they keep the light colours
                        .bg(if on { chrome.primary } else { gpui::rgb(0xFFFFFF).into() })
                        .border_1()
                        .border_color(if on { chrome.primary } else { gpui::rgb(0xC4C4C4).into() })
                        .text_color(if on { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0x666666).into() })
                        .child("▼")
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_filter_panel(c);
                                cx.notify();
                            })),
                );
            }
            // ▼のパネル(値のチェックボックス)。開いている列の見出しの下に出す
            if let Some((col, ed)) = &self.filter_panel {
                let col = *col;
                let (vals, cut) = self.filter_values(col);
                let hide = f.hide.get(&col);
                let search = ed.text().to_string();
                let anchor = self
                    .cell_origin_px(Pos::new(a.row, col))
                    // Euro-Office puts the window's left edge at the right edge of the
                    // header cell, under the header
                    .map(|(x, y)| (x + self.col_px(col), y + hrh))
                    .unwrap_or((self.head_w() + 16.0, self.head_h() + 16.0));
                // Euro-Office's filter window: at the left the search field, the list of
                // values with their counts and OK and Cancel; at the right its menu
                // (sort, filter by kind, clear, reapply)
                let width = us * 450.0;
                let px_x = anchor.0.min((self.view_w_px - width - 8.0).max(8.0));
                let numeric = vals.iter().all(|(v, _)| v.is_empty() || v.replace(',', "").parse::<f64>().is_ok());
                let mut panel = div().id("filter-panel")
                    .absolute().left(px(px_x)).top(px(anchor.1))
                    .w(px(width)).flex().flex_row()
                    .bg(chrome.toolbar)
                    .border_1().border_color(chrome.border).rounded(px(8.0)).shadow_lg()
                    .text_size(px(us * 12.0)).text_color(chrome.text)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
                // The check box of every Euro-Office window: a white box and a dark check mark
                let checkbox = |on: bool| ui::controls::check_box(on, true, &chrome, us);
                let mut left = div().flex_1().p(px(us * 15.0)).flex().flex_col().gap(px(us * 12.0));
                // The search field (what is typed goes here while the window is open)
                left = left.child(crate::dlg::field(&chrome, us, true)
                    .child(if search.is_empty() {
                        div().text_color(chrome.text3)
                            .child(SharedString::from(format!("|{}", ui::t!("af_search"))))
                    } else {
                        div().child(SharedString::from(format!("{search}|")))
                    }));
                // The list: Select all, then the values; checks as in Euro-Office
                let all_on = hide.is_none();
                // Select all and the values scroll together under a thin bar, as in Euro-Office
                let row_h = us * 22.5;
                let mut values = div().id("flt-list").size_full().overflow_y_scroll()
                    .track_scroll(&self.thin_filter.handle);
                values = values.child(
                    div().id("flt-all").pl(px(us * 6.0)).pr(px(us * 14.0)).h(px(row_h)).flex_none().cursor_pointer()
                        .hover(move |s| s.bg(chrome.hover))
                        .flex().flex_row().items_center().gap(px(us * 8.0))
                        .child(checkbox(all_on))
                        .child(ui::t!("af_select_all"))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                let all = this.filter_values(col).0
                                    .into_iter().map(|(v, _)| v).collect();
                                this.filter_toggle_all(col, all);
                                cx.notify();
                            })),
                );
                let mut shown_any = false;
                for (i, (v, n)) in vals.iter().enumerate() {
                    let label = if v.is_empty() { ui::t!("blank").to_string() } else { v.clone() };
                    if !search.is_empty() && !label.contains(&search) {
                        continue;
                    }
                    shown_any = true;
                    let on = hide.map(|h| !h.contains(v)).unwrap_or(true);
                    let vv = v.clone();
                    values = values.child(
                        div().id(SharedString::from(format!("fv{i}")))
                            .pl(px(us * 6.0)).pr(px(us * 14.0)).h(px(row_h)).flex_none().cursor_pointer()
                            .hover(move |s| s.bg(chrome.hover))
                            .flex().flex_row().items_center().gap(px(us * 8.0))
                            .child(checkbox(on))
                            .child(div().flex_1().whitespace_nowrap().overflow_hidden()
                                .child(SharedString::from(label)))
                            .child(div().text_size(px(us * 11.0)).text_color(chrome.text3)
                                .child(SharedString::from(n.to_string())))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.filter_toggle_value(col, &vv);
                                    cx.notify();
                                })),
                    );
                }
                if !shown_any {
                    values = values.child(div().px_1p5().py_0p5()
                        .text_color(chrome.text3)
                        .child(ui::t!("no_matches")));
                }
                let list = div().relative().h(px(us * 173.0))
                    .border_1().border_color(chrome.control_border).rounded(px(2.0))
                    .child(values)
                    .child(self.thin_filter.element("flt-bar", &chrome, us));
                left = left.child(list);
                if cut {
                    left = left.child(div().text_size(px(us * 11.0))
                        .text_color(chrome.text2)
                        .child(ui::t!("too_many_values_showing")));
                }
                let ok_btn = crate::dlg::primary(&chrome, us, "flt-ok", ui::t!("ok"))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.filter_ok();
                        cx.notify();
                    }));
                let cancel_btn = crate::dlg::plain(&chrome, us, "flt-cancel", ui::t!("cancel"))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.filter_cancel();
                        cx.notify();
                    }));
                left = left.child(div().flex().flex_row().justify_center().gap(px(us * 8.0)).mt(px(us * 3.0))
                    .child(ok_btn).child(cancel_btn));
                panel = panel.child(left);
                // The menu at the right
                let item = move |id: &'static str, icon: Option<&'static str>, label: SharedString, ready: bool, sub: bool| {
                    let fg = if ready { chrome.text } else { chrome.text3 };
                    div().id(id).h(px(us * 26.0)).px(px(us * 8.0)).flex().flex_row().items_center()
                        .gap(px(us * 6.0)).rounded(px(3.0))
                        .when(ready, |d| d.cursor_pointer().hover(move |s| s.bg(chrome.hover)))
                        .child(div().w(px(us * 20.0)).h(px(us * 20.0)).flex().items_center().justify_center()
                            .children(icon.map(|n| gpui::svg().path(SharedString::from(format!("icons/{n}.svg")))
                                .size(px(us * 16.0)).text_color(fg))))
                                .child(div().flex_1().min_w(px(0.0)).overflow_hidden().text_color(fg).whitespace_nowrap().child(label))
                        .children(sub.then(|| div().text_size(px(us * 9.0)).text_color(fg).child("▸")))
                };
                let filtered = f.hide.contains_key(&col) || f.conds.contains_key(&col);
                let (fills, fonts) = self.filter_colors(col);
                let sub = self.filter_sub;
                let sep = || div().h(px(1.0)).mx(px(4.0)).my(px(4.0)).bg(chrome.divider);
                // A row that opens a submenu: a press opens it, a second press closes it
                let opener = |id: &'static str, label: SharedString, k: u8, cx: &mut Context<Self>| {
                    item(id, None, label, true, true)
                        .when(sub == k, |d| d.bg(chrome.hover))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.filter_sub = if this.filter_sub == k { 0 } else { k };
                            cx.notify();
                        }))
                };
                // Where the submenu goes: beside the row (4 px padding, 26 px rows, 9 px lines)
                let mut at_y = 4.0 + 26.0 * 2.0;
                let mut sub_y = [0.0f32; 6];
                let mut right = div().w(px(us * 200.0)).flex_none().p(px(us * 4.0)).flex().flex_col()
                    .border_l_1().border_color(chrome.divider);
                right = right
                    .child(item("flt-asc", Some("sortasc"), ui::t!("af_sort_low").into(), true, false)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.sort_col(col, true);
                                cx.notify();
                            })))
                    .child(item("flt-desc", Some("sortdesc"), ui::t!("af_sort_high").into(), true, false)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.sort_col(col, false);
                                cx.notify();
                            })));
                if !fills.is_empty() {
                    sub_y[4] = at_y;
                    at_y += 26.0;
                    right = right.child(opener("flt-sortfill", ui::t!("af_sort_cell_color").into(), 4, cx));
                }
                if !fonts.is_empty() {
                    sub_y[5] = at_y;
                    at_y += 26.0;
                    right = right.child(opener("flt-sortfont", ui::t!("af_sort_font_color").into(), 5, cx));
                }
                at_y += 9.0;
                right = right.child(sep());
                if !fills.is_empty() {
                    sub_y[2] = at_y;
                    at_y += 26.0;
                    right = right.child(opener("flt-fillf", ui::t!("af_filter_cell_color").into(), 2, cx));
                }
                if !fonts.is_empty() {
                    sub_y[3] = at_y;
                    at_y += 26.0;
                    right = right.child(opener("flt-fontf", ui::t!("af_filter_font_color").into(), 3, cx));
                }
                sub_y[1] = at_y;
                right = right
                    .child(opener("flt-kind",
                        if numeric { ui::t!("af_num_filter").into() } else { ui::t!("af_text_filter").into() },
                        1, cx))
                    .child(item("flt-reset", Some("clear-filter"), ui::t!("af_clear").into(), filtered, false)
                        .when(filtered, |d| d.on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.filter_clear_col(col);
                                this.filter_sub = 0;
                                cx.notify();
                            }))))
                    .child(sep())
                    .child(item("flt-reapply", None, ui::t!("reapply").into(), self.filter_active(), false)
                        .when(self.filter_active(), |d| d.on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            |this, _, _, cx| {
                                cx.stop_propagation();
                                this.filter_reapply_now();
                                cx.notify();
                            }))));
                panel = panel.child(right);
                filter_overlay.push(panel.into_any_element());
                if sub != 0 && sub_y[sub as usize] > 0.0 {
                    let (pxl, pyt) = (px_x + width - us * 8.0, anchor.1 + us * sub_y[sub as usize]);
                    filter_overlay.push(self.filter_submenu(sub, col, numeric, (pxl, pyt), &fills, &fonts, &chrome, us, cx).into_any_element());
                }
            }
        }
        (grid, filter_overlay)
    }
}

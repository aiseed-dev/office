//! The formula bar and the grid of cells, as the window of the sheet draws them
use crate::view::*;
use crate::*;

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
                        .line_height(px(self.cell_line_px(f).min(rh - self.zoom)))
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
    pub(crate) fn view_grid(&self, chrome: ui::theme::Chrome, us: f32, dk: bool, window: &mut Window, cx: &mut Context<Self>) -> (gpui::Div, Vec<gpui::AnyElement>) {
        let th_head = chrome.cell_title_bg;
        // ---- 折り返しの無い文字の、隣の空セルへのはみ出し(Excel の流儀) ----
        // 折り返し・縮小・回転・右横書きでない文字のセルで、伸びる方向の
        // 隣が空(値も式も無い)なら、そのセルの上にも描く(発注者 2026-08-06)。
        // 描くのは格子の後の重ね描き(spill_texts)で、セル側は文字を出さない
        let vis_cols: Vec<u32> = self.visible_cols();
        // 条件付き書式の下ごしらえ(重複・上位N・平均は範囲の統計が要る —
        // セルごとに範囲を歩かない)
        // The cells the open search panel found are filled yellow, as Euro-Office does
        let found: std::collections::HashSet<(u32, u32)> = if self.sp.open {
            self.sp.hits.iter().filter(|h| h.sheet == self.active).map(|h| (h.pos.row, h.pos.col)).collect()
        } else {
            Default::default()
        };
        let cond_prep = self.book.cond_ready(self.active, &|_| true);
        let (spill_from, spill_texts) = self.view_spill(&vis_cols, window);
        let sparklines = self.book.sparklines(self.active);
        // ---- 格子 ----
        let mut grid = div().flex().flex_col();
        // 列見出し
        // 見出しもセルも flex_none — **窓の大きさで伸縮させない**
        // (窓に合わせるのは見える範囲。セルの大きさは設定どおり固定)
        let (sel_a, sel_b) = self.sel_rect();
        // With a shape, picture or chart selected the cells show no selection (Euro-Office)
        let obj_sel = self.object_selected();
        let has_sel = self.anchor.is_some() && !obj_sel;
        // 左上の角 = 全部のセルを選ぶ(押せるセル。当たり判定は
        // state.rs の mouse_down_at。ここは見た目と誘いだけ)。
        // 全部選んでいる間は見出しと同じ緑にして「いま全選択」を見せる
        // The headers that light up: the selection, grown to take in the merged cells it
        // touches (a merged A1:D1 lights A to D, as in Euro-Office)
        let (hl_a, hl_b) = {
            let (mut a, mut b) = (sel_a, sel_b);
            for (ma, mb) in self.sheet().merges.iter().copied() {
                if ma.row <= sel_b.row && mb.row >= sel_a.row && ma.col <= sel_b.col && mb.col >= sel_a.col {
                    a = Pos::new(a.row.min(ma.row), a.col.min(ma.col));
                    b = Pos::new(b.row.max(mb.row), b.col.max(mb.col));
                }
            }
            (a, b)
        };
        // Euro-Office's 2 px green line on the side of a lit header that faces the grid
        let head_accent: gpui::Rgba = rgb(0x48795C).into();
        let all_on = has_sel
            && sel_a == Pos::new(0, 0)
            && (sel_b.row, sel_b.col) == (crate::util::LAST_ROW, crate::util::LAST_COL);
        // The outline area (grouping) at the left of the row headings and above the headings
        let og_w = self.og_w();
        let og_line: gpui::Rgba = if dk { rgb(0xFFFFFF).into() } else { rgb(0x000000).into() };
        let og_rows = if og_w > 0.0 { self.row_groups() } else { Vec::new() };
        let mut head = div().flex().flex_row().flex_none()
            .children((og_w > 0.0).then(|| self.outline_row_menu(th_head, chrome.cell_title_border, og_line, us, cx)))
            .child(div().flex_none().w(px(self.head_w_full())).h(px(self.head_row_h()))
                   .bg(if all_on { if dk { rgb(0x585858) } else { rgb(0xCFCFCF) } } else { th_head })
                   .border_r_1().border_b_1().border_color(chrome.cell_title_border)
                   .cursor_pointer()
                   // 隅に小さな三角(本家と同じ印 — 押せると分かる)
                   .flex().items_end().justify_end().pb_0p5().pr_0p5()
                   .text_size(px(us * 10.0 * self.zoom))
                   .text_color(if dk { chrome.cell_title_fg } else { rgb(0x999999).into() })
                   .child("◢"));
        for c in self.visible_cols() {
            // 選択に入っている列の見出しは色を変える(いまどこを選んでいるかの道標)
            let on = (hl_a.col..=hl_b.col).contains(&c) || c == self.cursor.col;
            head = head.child(div().flex_none().w(px(self.col_px(c))).h(px(self.head_row_h()))
                .bg(if on { if dk { rgb(0x585858) } else { rgb(0xCFCFCF) } } else { th_head })
                .border_r_1().border_b_1()
                .border_color(chrome.cell_title_border)
                .flex().items_center().justify_center()
                .text_size(px(us * 11.5 * self.zoom))
                .text_color(if on && !dk { chrome.text } else if dk { chrome.cell_title_fg } else { chrome.cell_title_fg })
                .child(SharedString::from(if self.book.r1c1 {
                    (c + 1).to_string()
                } else {
                    col_name(c)
                }))
                // 右端の細い所は幅を変える取っ手(カーソル形状の誘いだけ。
                // 当たり判定は InputSink の窓レベルで size_grip_at がやる)
                .relative().children((std::env::var_os("JO_NO_STRIPS").is_none()).then(|| {
                    div().absolute()
                        .top(px(0.0)).right(px(-GRIP)).w(px(GRIP * 2.0)).h_full()
                        .cursor_col_resize()
                }))
                .children(on.then(|| div().absolute().left(px(0.0)).bottom(px(0.0)).w_full().h(px(2.0)).bg(head_accent))));
        }
        // With the headings hidden (View > Headings, or the Flet control's
        // `show_headers=False`) the corner box, the column letters and the row
        // numbers are not drawn, and the grid starts at the pane's top-left
        if self.show_headers {
            if self.og_h() > 0.0 {
                grid = grid.child(self.outline_top(&self.visible_cols(), th_head, chrome.cell_title_border, og_line, og_line, us, cx));
            }
            grid = grid.child(head);
        }

        // 当たり判定(cell_at)と同じ並びを使う — ずれるとクリックが別のセルに入る
        let visible: Vec<u32> = self.visible_rows();
        for r in visible.iter().copied() {
            let rh = self.row_px(r);
            let row_on = (hl_a.row..=hl_b.row).contains(&r) || r == self.cursor.row;
            // 絞り込みで残った行の番号は青(Excel の作法 — 絞り込み中と一目で分かる)
            let filtered_blue = self.filters().any(|f| {
                (!f.hide.is_empty() || !f.conds.is_empty()) && r > f.range.0.row && r <= f.range.1.row
            });
            let mut row = div().flex().flex_row().flex_none()
                .children((og_w > 0.0).then(|| self.outline_row_cell(r, rh, &og_rows, th_head, chrome.cell_title_border, og_line, cx)))
                .children(self.show_headers.then(|| div().flex_none().w(px(self.head_w_full())).h(px(rh))
                    .bg(if row_on { if dk { rgb(0x585858) } else { rgb(0xCFCFCF) } } else { th_head })
                    .border_r_1().border_b_1()
                    .border_color(chrome.cell_title_border)
                    .flex().items_center().justify_center()
                    .text_size(px(us * 11.5 * self.zoom))
                    .text_color(if row_on && !dk { chrome.text } else if filtered_blue { chrome.primary } else if dk { chrome.cell_title_fg } else { chrome.cell_title_fg })
                    .child(SharedString::from((r + 1).to_string()))
                    .relative()
                    .children(row_on.then(|| div().absolute().right(px(0.0)).top(px(0.0)).h_full().w(px(2.0)).bg(head_accent)))
                    // 下端の細い所は高さを変える取っ手(列見出しの右端と同じ仕掛け)
                    .children((std::env::var_os("JO_NO_STRIPS").is_none()).then(|| {
                        div().absolute()
                            .left(px(0.0)).bottom(px(-GRIP)).w_full().h(px(GRIP * 2.0))
                            .cursor_row_resize()
                    }))));
            for c in self.visible_cols() {
                let p = Pos::new(r, c);
                let cell_hold = self.shown_cell(p);
                let cell = cell_hold.as_deref();
                // 結合に呑まれた位置は空で描く(値は左上のセルにだけある)
                let v = if self.sheet().covered_by_merge(p) { Value::Empty }
                        else { cell.map(|x| x.value.clone()).unwrap_or(Value::Empty) };
                let ck = typeset::look::resolve_cond(&cond_prep, p, &v);
                // The number format of a conditional format, or that of the cell
                let code = ck.number_format.as_deref().or_else(|| cell.and_then(|x| x.fmt.number_format.as_deref()));
                let shown = if self.show_formulas {
                    // 数式の表示。式が無いセルは値のまま
                    cell.and_then(|x| x.formula.clone())
                        .map(|f| if self.book.r1c1 {
                            format!("={}", book::formula_to_r1c1(&f, p))
                        } else {
                            format!("={f}")
                        })
                        .unwrap_or_else(|| book::format_value(&v, code, self.book.date1904))
                } else {
                    book::format_value(&v, code, self.book.date1904)
                };
                // Bool のセルはチェックボックスとして見せる(☑/☐。
                // 空白キーで切替。Excel では TRUE/FALSE の値で見える)
                let shown = match v {
                    Value::Bool(b) if !self.show_formulas => {
                        if b { "☑".to_string() } else { "☐".to_string() }
                    }
                    _ => shown,
                };
                let shown = if !self.show_zeros && matches!(v, Value::Number(n) if n == 0.0) {
                    String::new()
                } else {
                    shown
                };
                // A moment with a zone is a date and time: right-aligned like a
                // number, and never read as markdown (Los_Angeles has a `_`)
                let is_num = matches!(v, Value::Number(_) | Value::Zoned { .. });
                let is_err = matches!(v, Value::Error(_));
                let sel = p == self.cursor && !obj_sel;
                let (ra, rb) = self.sel_rect();
                let in_range = self.anchor.is_some() && !obj_sel
                    && (ra.row..=rb.row).contains(&r) && (ra.col..=rb.col).contains(&c);
                // 結合の中では、結合の外周にあたる辺だけ格子線を引く —
                // 中の線は**引かない**(重ね描きに頼らず、線の源で消す。
                // 発注者報告 2026-08-08「元のセルの枠線が残っている」)
                let in_merge = self
                    .sheet()
                    .merges
                    .iter()
                    .copied()
                    .find(|(ma, mb)| {
                        (ma.row..=mb.row).contains(&r) && (ma.col..=mb.col).contains(&c)
                    });
                let (grid_r, grid_b) = match in_merge {
                    Some((_, mb)) => (c == mb.col, r == mb.row),
                    None => (true, true),
                };
                let mut d = div()
                    .id(SharedString::from(p.a1()))
                    .flex_none()
                    .w(px(self.col_px(c))).h(px(rh))
                    .when(grid_r, |d| d.border_r_1())
                    .when(grid_b, |d| d.border_b_1())
                    // The grid lines are drawn as children below, not as the border colour:
                    // GPUI clips the children of an element to its padding box when the
                    // border has a colour, and the cell borders must reach the grid line
                    .border_color(gpui::transparent_black())
                    .bg(rgb(0xFFFFFF))
                    .flex().items_center()
                    // 2 px each side as on paper (paper::grid::MASU_PAD_MM) and in Excel
                    .px(px(2.0 * self.zoom))
                    .text_size(px(cell_font_px(cell.and_then(|x| x.fmt.size_c), self.zoom)))
                    .font_family(self.font_name.clone())
                    .overflow_hidden().whitespace_nowrap()
                    // セルの上は Excel と同じ十字(手のひらだと「押す物」に見える)
                    .cursor(gpui::CursorStyle::Crosshair);
                // マウスの結線はセルではなく InputSink(窓レベル)にある。
                // セルの id は当たり判定ではなく描画の区別のためだけに残す
                // 罫線・塗り・文字書式。**帳票の見た目はここで決まる**
                let mut f = cell.map(|x| x.fmt.clone()).unwrap_or_default();
                // A table's built-in style lies under the cell's own format,
                // as on paper (`book::table_style`)
                book::table_style::dress(self.sheet(), &self.book.theme, &|n| self.book.cell_style(n), p, &mut f);
                ck.dress(&mut f);
                ck.dress_shared(&cond_prep, p, |q| self.shown_value(q), &mut f.borders);
                let mut base = f.fill.as_deref().map(hex).unwrap_or(gpui::Rgba {
                    r: 1.0, g: 1.0, b: 1.0, a: 1.0,
                });
                if found.contains(&(r, c)) {
                    base = rgb(0xFFEE80).into();
                }
                let of_number = book::format_color(&v, f.number_format.as_deref());
                let cond_color: Option<gpui::Rgba> = of_number.or(ck.color.as_deref()).map(hex);
                let cond_bar: Option<(f32, gpui::Rgba)> =
                    ck.bar.as_ref().map(|(t, c)| (*t as f32, hex(c)));
                let cond_icon: Option<(&'static str, gpui::Rgba)> =
                    ck.icon.map(|(glyph, c)| (glyph, hex(c)));
                // 条件付き書式が当たったときの飾り。**None は「触らない」** —
                // セル自身の書式をそのまま活かす(Some(false) だけが外す)
                let (cb, ci, cu, cs) = (ck.bold, ck.italic, ck.underline, ck.strike);
                // 柄とグラデーション(台帳 第2便の [中])。**選べる物は描く** —
                // 単色で描いていると、掛けた柄が画面に出ない
                let (bgv, pat) = cell_background(&f, base);
                d = d.bg(bgv);
                // A filled cell covers the grid lines on its edges (Excel hides them): the
                // lines at its right and bottom edge take its fill, and a line at the edge
                // of a filled neighbour takes the neighbour's fill
                let own_filled = f.fill.is_some();
                let (bl_r, fill_r) = if grid_r && vis_cols.contains(&(c + 1)) {
                    self.edge_look(Pos::new(r, c + 1), &cond_prep)
                } else {
                    Default::default()
                };
                let (bl_b, fill_b) = if grid_b && visible.contains(&(r + 1)) {
                    self.edge_look(Pos::new(r + 1, c), &cond_prep)
                } else {
                    Default::default()
                };
                // A filled cell covers the grid line itself: its fill shows in the border area
                if self.gridlines && !own_filled {
                    d = d.relative();
                    for (fill, horiz, on) in [(&fill_r, false, grid_r), (&fill_b, true, grid_b)] {
                        if !on {
                            continue;
                        }
                        let col = fill.as_deref().map(hex).unwrap_or_else(|| rgb(sheet_gridline(dk)).into());
                        let b = div().absolute().bg(col);
                        d = d.child(if horiz {
                            b.left(px(0.0)).right(px(-1.0)).bottom(px(-1.0)).h(px(1.0))
                        } else {
                            b.top(px(0.0)).bottom(px(-1.0)).right(px(-1.0)).w(px(1.0))
                        });
                    }
                }
                // A gradient that follows the cell is a picture under the text: the linear
                // background above stands for it where the picture cannot be made
                if let Some(g) = f.fill_grad.as_ref().filter(|g| g.path.is_some() && g.stops.len() >= 2) {
                    let (cw, ch) = (self.col_px(c), rh);
                    let key = {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        format!("{g:?}").hash(&mut h);
                        (cw.round() as i32, ch.round() as i32).hash(&mut h);
                        h.finish() as usize
                    };
                    let src = self
                        .img_cache
                        .borrow_mut()
                        .entry(key)
                        .or_insert_with(|| {
                            let png = cell_gradient_png(cw, ch, g).unwrap_or_default();
                            std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png))
                        })
                        .clone();
                    d = d.relative().child(gpui::img(src).absolute().left(px(0.0)).top(px(0.0)).w(px(cw)).h(px(ch)));
                }
                if let Some(p) = pat {
                    // 柄は下地の上に敷く(データバーと同じ重ね方)
                    d = d.relative().child(div().absolute().inset_0().bg(p));
                }
                // A data bar, under the text (the children after it draw on
                // top). It is drawn as the paper draws it: in from the cell's
                // left edge, top and bottom by `typeset::look::BAR_INSET_PT`,
                // and from its colour on the left to white on the right
                let (bar_lens, bar_solid) = (ck.bar_lens, ck.bar_solid);
                if let Some((t, bc)) = cond_bar {
                    let inset = typeset::look::BAR_INSET_PT as f32 * 96.0 / 72.0 * self.zoom;
                    let bw = (self.col_px(c) * typeset::look::bar_share_in(t as f64, bar_lens) as f32 - inset).max(0.0);
                    let white = gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
                    d = d.relative().child(
                        div().absolute().left(px(inset)).top(px(inset)).bottom(px(inset))
                            .w(px(bw))
                            // GPUI's 90 degrees runs from left to right
                            .bg(gpui::linear_gradient(
                                90.0,
                                gpui::linear_color_stop(bc, 0.0),
                                gpui::linear_color_stop(if bar_solid { bc } else { white }, 1.0),
                            )),
                    );
                }
                // The sparkline of an Excel file, under the text. In a merged area it is drawn with
                // the area (`view_merge_overlays`)
                if let Some(s) = sparklines.iter().find(|s| s.at == p) {
                    if !self.sheet().merges.iter().any(|(a, _)| *a == p) {
                        d = d.relative().child(self.sparkline(s, self.col_px(c), rh));
                    }
                }
                // 範囲は下地に緑を**混ぜて**見せる(塗りは透けて残る)。
                // 色を抜くのは**起点のセル**(最初に選んだ方)— ドラッグで
                // 動くのは反対側の角なので、抜けが動き回らない(Excel の作法)
                let origin = self.active_cell();
                if in_range && p != origin {
                    d = d.bg(tint(base, 0.20));
                }
                // トレースの光り(参照元=青緑、参照先=橙)。塗りは透けたまま
                if let Some((_, prec)) = self.trace.iter().find(|(tp, _)| *tp == p) {
                    d = d.bg(if *prec {
                        gpui::Rgba { r: base.r * 0.55 + 0.10, g: base.g * 0.55 + 0.38, b: base.b * 0.55 + 0.38, a: 1.0 }
                    } else {
                        gpui::Rgba { r: base.r * 0.55 + 0.43, g: base.g * 0.55 + 0.30, b: base.b * 0.55 + 0.08, a: 1.0 }
                    });
                }
                if cb.unwrap_or(f.bold) {
                    d = d.font_weight(gpui::FontWeight::BOLD);
                }
                let italic = ci.unwrap_or(f.italic);
                if italic {
                    d = d.italic();
                }
                if cu.unwrap_or(f.underline) {
                    d = d.underline();
                }
                if cs.unwrap_or(f.strike) {
                    d = d.line_through();
                }
                // 下付きは小さく下げて見せる(xlsx へは vertAlign で入る)
                // The size and the rise are those of the selected letters while editing
                // (`RunPosition::size_and_rise`), also in print and in PDF
                if f.subscript || f.superscript {
                    let pos = if f.superscript { book::RunPosition::Superscript } else { book::RunPosition::Subscript };
                    let (k, rise) = pos.size_and_rise();
                    let full = cell_font_px(f.size_c, self.zoom);
                    d = d.text_size(px(full * k));
                    d = if rise > 0.0 { d.pb(px(rise * full)) } else { d.pt(px(-rise * full)) };
                }
                // 縦積み(255)は1字ずつ縦に並べる — 日本の帳票の縦の見出し。
                // 90/180 度は GPUI に字の回転が無いので、いまは縦積みで見せる
                if f.rotation.is_some_and(|r| r != 0 && r != 255) {
                    d = d.flex().flex_col().items_center();
                }
                if let Some(c) = &f.color {
                    d = d.text_color(hex(c));
                }
                // セルの書体。無い書体は系統を保って代替(明朝→明朝)
                if let Some(name) = self.eff_font(&f) {
                    d = self.in_face(d, &name);
                }
                // 引いてある辺だけ濃くする(引いていない辺は表の薄い線のまま)。
                // border_color は div の**全辺に1色**なので使わない —
                // 使うと、外枠の上辺だけのセルで右・下の灰色の格子線まで
                // 黒くなり、外枠が格子に化ける(発注者報告)。
                // 辺ごとに細い線を重ねて描く
                // A border shared by two cells is one line on the cell edge, the pixel of
                // the grid line: each cell draws its bottom and right edges there, taking
                // the heavier of its own edge and the neighbour's facing edge, and draws
                // its top and left edges only where no cell lies above or to the left
                let mut eb = f.borders;
                if in_merge.is_none() {
                    eb.bottom = heavier_edge(eb.bottom, bl_b.top);
                    eb.right = heavier_edge(eb.right, bl_r.left);
                    if r > 0 && visible.contains(&(r - 1)) {
                        eb.top = book::Edge::OFF;
                    }
                    if c > 0 && vis_cols.contains(&(c - 1)) {
                        eb.left = book::Edge::OFF;
                    }
                }
                // How far the bottom and right bars move out to cover the grid line
                let (shift_r, shift_b) = (if grid_r { -1.0 } else { 0.0 }, if grid_b { -1.0 } else { 0.0 });
                // The top left corner of a box that begins at the cell below and to the right lies on
                // the grid lines of this cell
                if grid_r && grid_b && !eb.right.on && !eb.bottom.on && vis_cols.contains(&(c + 1)) && visible.contains(&(r + 1)) {
                    let (diag, _) = self.edge_look(Pos::new(r + 1, c + 1), &cond_prep);
                    let (across, down) = (heavier_edge(bl_r.bottom, diag.top), heavier_edge(bl_b.right, diag.left));
                    if across.on && down.on {
                        d = d.relative().child(div().absolute().right(px(-1.0)).bottom(px(-1.0)).w(px(1.0)).h(px(1.0))
                            .bg(across.color.map(rgb).unwrap_or(rgb(0x1B1B1B))));
                    }
                }
                if eb.any() && in_merge.is_none() {
                    d = d.relative();
                    // A line runs over the grid line at its end, so that the lines of neighbours touch
                    let edge_bars = |e: book::Edge, horiz: bool, start: bool, off: f32| {
                        let place = |b: gpui::Div| {
                            let b = match horiz {
                                true => b.w_auto().left(px(0.0)).right(px(shift_r)),
                                false => b.h_auto().top(px(0.0)).bottom(px(shift_b)),
                            };
                            match (horiz, start) {
                                (true, true) => b.top(px(off)),
                                (true, false) => b.bottom(px(off)),
                                (false, true) => b.left(px(off)),
                                (false, false) => b.right(px(off)),
                            }
                        };
                        e.on.then(|| place(crate::view::edge_line(e, horiz)))
                    };
                    for bar in edge_bars(eb.top, true, true, 0.0)
                        .into_iter()
                        .chain(edge_bars(eb.bottom, true, false, shift_b))
                        .chain(edge_bars(eb.left, false, true, 0.0))
                        .chain(edge_bars(eb.right, false, false, shift_r))
                    {
                        d = d.child(bar);
                    }
                }
                // 太い枠は**選択の範囲の外周**に出す(Excel の作法)。
                // カーソルのセルに出すと、ドラッグ中は枠がマウスに付いて回る。
                // border_t_2 + border_color は使わない — border_color は div の
                // **全辺**に効くので、縁のセルの薄い格子線(右・下)まで緑に
                // 塗り替わり、選択の中に線が走って見える(発注者報告 2026-08-08)。
                // 辺ごとの線を重ねて描く(罫線 edge_bars と同じ作法)
                if self.anchor.is_some() {
                    if in_range {
                        let g = chrome.accent;
                        let mut bars: Vec<gpui::AnyElement> = Vec::new();
                        if r == ra.row {
                            bars.push(div().absolute().left(px(0.0)).top(px(0.0))
                                .w_full().h(px(2.0)).bg(g).into_any_element());
                        }
                        if r == rb.row {
                            bars.push(div().absolute().left(px(0.0)).bottom(px(0.0))
                                .w_full().h(px(2.0)).bg(g).into_any_element());
                        }
                        if c == ra.col {
                            bars.push(div().absolute().top(px(0.0)).left(px(0.0))
                                .h_full().w(px(2.0)).bg(g).into_any_element());
                        }
                        if c == rb.col {
                            bars.push(div().absolute().top(px(0.0)).right(px(0.0))
                                .h_full().w(px(2.0)).bg(g).into_any_element());
                        }
                        if !bars.is_empty() {
                            d = d.relative().children(bars);
                        }
                    }
                } else if sel {
                    // The frame is an overlay: a real border would move the text (about
                    // 3 px up) away from the baseline of the neighbouring cells
                    let (rx, by) = (if grid_r { -1.0 } else { 0.0 }, if grid_b { -1.0 } else { 0.0 });
                    d = d.relative().child(
                        div().absolute().left(px(0.0)).top(px(0.0)).right(px(rx)).bottom(px(by))
                            .border_2().border_color(chrome.accent),
                    );
                }
                // A line of the cell is as high as on paper. With the taller line of the window the text
                // stood 3 to 4 px too high in a low row, and Japanese touched the upper edge
                d = d.line_height(px(self.cell_line_px(&f).min(rh - self.zoom)));
                // The vertical alignment (the default is the bottom, as in xlsx)
                match f.valign {
                    book::VAlign::Top => d = d.items_start(),
                    book::VAlign::Middle => d = d.items_center(),
                    // (superscript keeps its rise)
                    book::VAlign::Bottom if f.superscript => d = d.items_end(),
                    book::VAlign::Bottom => d = d.items_end().pb(px(self.zoom)),
                    book::VAlign::Distribute => d = d.items_start(),
                }
                if f.wrap {
                    d = d.whitespace_normal().overflow_hidden();
                }
                // 縮小して全体を表示(折り返しと併せない)— 幅に収まるまで
                // 文字を小さくする。見積りは全角=1em・半角=0.5em
                if f.shrink && !f.wrap {
                    let size = cell_font_px(f.size_c, self.zoom);
                    let need = self.text_width(window, &f, &shown) + 14.0;
                    let cw = self.col_px(c);
                    if need > cw && !shown.is_empty() {
                        d = d.text_size(px((size * cw / need).max(6.0)));
                    }
                }
                // 揃えの指定があればそちらが勝つ(既定は数=右・文字=左)
                match f.align {
                    HAlign::Left => d = d.justify_start(),
                    HAlign::Center => d = d.justify_center(),
                    HAlign::Right => d = d.justify_end(),
                    HAlign::Justify => d = d.justify_between(),
                    // 選択範囲内で中央: 跨る幅をまだ数えていないので、
                    // 自分のセルの中で中央に置く(model.rs に断り書き)
                    HAlign::CenterContinuous => d = d.justify_center(),
                    // 均等割付: 字を1つずつ子にして端から端へ散らす。
                    // 子を分けるのは下の描き分けの方(ここは寄せ方だけ)
                    HAlign::Distribute => d = d.justify_between(),
                    HAlign::General => {}
                }
                if is_num && f.align == HAlign::General {
                    d = d.justify_end();
                }
                // The indentation, as on paper: at the right of right-aligned text, on both sides of
                // distributed text (Euro-Office's `_getCellTextMetrics` too)
                // It never takes more than the column has: a padding wider than the box widens the box
                let mut step = px(0.0);
                if f.indent > 0 && !(is_num && f.align == HAlign::General) {
                    step = self.indent_px(&f).min(px((self.col_px(c) - 1.0 - 4.0 * self.zoom).max(0.0)));
                    d = match f.align {
                        HAlign::Right => d.pr(step),
                        HAlign::Distribute => d.px(step),
                        HAlign::Left | HAlign::General => d.pl(step),
                        _ => d,
                    };
                }
                // Order of the text colour: error > condition > the colour of the cell > the default. A cell
                // with a hyperlink is not coloured by the link: it keeps the font the file gives it, as in
                // Euro-Office
                // (以前は最後に既定色で上書きしていて、セルの文字色が死んでいた)
                if is_err {
                    d = d.text_color(rgb(0xB3261E));
                } else if let Some(c) = cond_color {
                    d = d.text_color(c);
                } else if f.color.is_none() {
                    d = d.text_color(AUTO_CELL_TEXT);
                }
                // A cell with a comment has a triangle in its top right corner: orange, grey when
                // the comment is solved (CCellCommentator.drawCommentCells); not shown when the
                // comments are hidden
                if self.show_comments && self.sheet().comments.contains_key(&p) {
                    let solved = self.sheet().comments.get(&p).is_some_and(|t| t.done);
                    d = d.relative().child(div().absolute()
                        .top(px(1.0)).right(px(1.0))
                        .w(px(6.0)).h(px(6.0)).child(comment_mark(solved)));
                }
                // **入力規則に合っていないセルは赤い枠で囲む**(2026-08-21 の
                // D群)。本家は楕円だが、格子の上では四角の方が「このセル」が
                // はっきりする。印は押したときだけ付き、もう一度押すと消える
                if self.dv_marks.iter().any(|(s, q)| *s == self.active && *q == p) {
                    d = d.relative().child(
                        div()
                            .absolute()
                            .inset_0()
                            .border_2()
                            .border_color(rgb(0xC7433F))
                            .rounded_sm(),
                    );
                }
                // 入力規則のあるセルを選ぶと右下に ▾。押すと候補の一覧が
                // 開く(本家と同じ。右クリック → ドロップダウンからでも可)
                if sel && self.sheet().validation_at(p).is_some_and(|v| !v.hide_arrow && v.kind == "list") {
                    d = d.relative().child(div().id("dv-arrow").absolute()
                        .bottom(px(-1.0)).right(px(1.0))
                        .text_size(px(us * 8.5)).text_color(chrome.accent)
                        .cursor_pointer()
                        .child("▾")
                        .on_mouse_down(gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_pick_list();
                                cx.notify();
                            })));
                }
                // The cell whose text is being typed; the cursor alone does not change how a
                // cell looks (partial formats and `###` stay, as in Excel and Euro-Office)
                let typing = sel && (self.editing() || self.edit_armed);
                // **A number that does not fit its column is shown as `#`**, as
                // Excel and the print do (`paper::grid`); it never runs out of
                // the cell, where the box would cut off its left end (the `¥`
                // of `¥640,200`)
                let shown = match &v {
                    Value::Number(n) if !typing && !self.show_formulas && !(f.wrap && shown.contains('\n')) && !f.shrink
                        && f.rotation.map_or(true, |r| r == 0)
                        && !shown.is_empty() && !spill_from.contains(&p) =>
                    {
                        self.fit_number(window, &f, *n, shown, self.col_px(c))
                    }
                    _ => shown,
                };
                // 選択中のセルは、確定前の入力をその場に見せる
                // Only while the cell is being edited; otherwise the formatted value
                // stays (the formula bar shows the raw input, as in Euro-Office)
                let shown = cell_text_for_selected(typing,
                    self.input.text(), shown);
                // はみ出しで描くセルは、ここでは文字を出さない(二重描き防止)。
                // 折り返しの無いセルは改行を畳んで1行にする(発注者 2026-08-06)
                // The width a wrapped text has
                let wrap_w = self.col_px(c) - 4.0 * self.zoom - if f.align == HAlign::Center { 0.0 } else { f32::from(step) };
                let shown = if spill_from.contains(&p)
                    // A bar or an icon set that shows no value; the cell being edited shows its text
                    || (ck.hide_value && !typing)
                {
                    String::new()
                } else if !f.wrap && shown.contains('\n') {
                    shown.replace('\n', " ")
                } else {
                    shown
                };
                if f.rotation == Some(255) {
                    let kids = self.tate_block(&f, &shown, self.col_px(c) - 4.0 * self.zoom, rh);
                    row = row.child(d.relative().children(kids));
                } else if let Some(deg) = book::turned::angle(f.rotation) {
                    let cw = self.col_px(c);
                    let kids = match (!shown.is_empty()).then(|| self.rot_image(window, &f, &shown, cw, rh, deg, f.align == HAlign::General && is_num)).flatten() {
                        Some(img) => vec![img],
                        None => self.rot_block(window, &f, &shown, rh, deg),
                    };
                    row = row.child(d.relative().children(kids));
                } else if f.rtl_text {
                    // 右横書き: 1字ずつ右から並べる(昔の看板の書き方)。
                    // ラテン文字の bidi は扱わない — 日本語の右横書きのため
                    let rev: String = shown.chars().rev().collect();
                    row = row.child(d.justify_end().child(SharedString::from(rev)));
                } else if let Some((glyph, gc)) = cond_icon {
                    // The icon stands at the left edge of the cell, as on paper
                    // (`paper::grid`); left and centred text keeps clear of it
                    let isz = cell_font_px(f.size_c, self.zoom) * 0.95;
                    let icon_room = self.col_px(c) - isz - self.zoom * 4.0;
                    let right_al = f.align == HAlign::Right || (f.align == HAlign::General && is_num);
                    let icon = cond_icon_element(glyph, gc, isz)
                        .absolute().left(px(self.zoom * 2.0 + icon_room.max(0.0) * typeset::look::icon_place(&ck, f.align))).top(px((rh - isz) / 2.0));
                    let mut d = d.relative().child(icon);
                    if !right_al && f.align != HAlign::Center {
                        d = d.pl(px(isz + 6.0 + 2.0));
                    }
                    row = row.child(d.child(crate::slant::text(shown, italic, self.eff_font(&f).as_deref())));
                } else if matches!(f.align, HAlign::Distribute | HAlign::Justify) && !shown.is_empty() {
                    // Justified and distributed text: each line spread over the cell's width
                    let blk = self.spread_block(window, &f, italic, &shown, self.col_px(c) - 4.0 * self.zoom);
                    row = row.child(d.justify_start().child(blk));
                } else if let Some(rs) = (!typing && !is_num && !is_err)
                    .then(|| self.sheet().rich_runs.get(&p))
                    .flatten()
                    .filter(|rs| rs.iter().map(|r| r.text.as_str()).collect::<String>() == shown && (f.wrap || !shown.contains('\n')))
                {
                    // Rich text: each run in its own look on top of the cell's
                    row = if f.wrap {
                        let blk = self.wrap_block(window, &f, italic, &shown, rs, wrap_w, is_num);
                        row.child(d.justify_start().child(blk))
                    } else {
                        row.child(d.child(self.rich_body(rs, italic, self.eff_font(&f).as_deref())))
                    };
                } else if f.wrap && !shown.is_empty() && !f.rtl_text {
                    // Wrapped text: broken and stepped as on paper
                    let blk = self.wrap_block(window, &f, italic, &shown, &[], wrap_w, is_num);
                    row = row.child(d.justify_start().child(blk));
                } else {
                    let spaced = book::format_spaced(&v, code, self.book.date1904).filter(|s| !self.show_formulas && s.joined() == shown);
                    row = row.child(match spaced {
                        Some(s) => d.child(spaced_text(&s, italic, self.eff_font(&f).as_deref())),
                        None => d.child(crate::slant::text(shown, italic, self.eff_font(&f).as_deref())),
                    });
                }
            }
            grid = grid.child(row);
        }
        // はみ出しの文字は格子の後に重ねる = 隣のセルの白地に負けない
        if !spill_texts.is_empty() {
            grid = grid.relative();
            for sp in spill_texts {
                grid = grid.child(sp);
            }
        }
        // The editor box of the cell being edited: grows to the right, then wraps and grows down
        for ov in self.phonetic_overlays() {
            grid = grid.relative().child(ov);
        }
        for ov in self.ref_color_overlays() {
            grid = grid.relative().child(ov);
        }
        if let Some(ov) = self.ref_pick_overlay() {
            grid = grid.relative().child(ov);
        }
        if let Some(ov) = self.cell_editor_overlay(window) {
            grid = grid.relative().child(ov);
        }

        self.view_filters(grid, chrome, us, cx)
    }

    /// The buttons of the filters go into the grid; the window of the open filter is the second answer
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

//! The menus, lists and slicers that the window of the sheet draws
use crate::*;
use crate::view::menu_icon;

impl Calc {
    /// The right-click menu
    pub(crate) fn view_menu(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.menu_at.map(|(mx, my)| {
            let entries = self.ctx_menu_entries();
            // 画面の右・下で切れないように少し戻す
            // 文字の大きさに追従(子メニューの位置合わせにも使う)
            let item_h: f32 = us * 26.0;
            let sep_h: f32 = us * 9.0;
            let h_est: f32 = entries.iter()
                .map(|e| if e.0.is_empty() && e.1.is_empty() { sep_h } else { item_h })
                .sum::<f32>() + 10.0;
            let grid_w = self.head_w()
                + self.visible_cols()
                    .iter()
                    .map(|c| self.col_px(*c))
                    .sum::<f32>();
            let grid_h = if self.view_h_px > 0.0 {
                // down to the status bar
                self.view_h_px - self.pane_box.get().1 - us * ui::theme::size::STATUS_H - 8.0
            } else {
                self.head_h() + ROWS as f32 * EST_ROW_H
            };
            let mx = mx.min((grid_w - 250.0).max(0.0));
            let my = my.min((grid_h - h_est).max(0.0));

            // The menu is the shared one (ui::menu): Euro-Office's item look, icons and
            // submenu arrows.
            let mut items: Vec<ui::menu::Item> = Vec::new();
            for (id, label, hint, ready, is_sub) in entries.iter() {
                if id.is_empty() && label.is_empty() {
                    items.push(ui::menu::Item::separator());
                    continue;
                }
                let mut it = ui::menu::Item::new(*id, *label);
                if let Some(ic) = menu_icon(id, self.menu_head.is_some()) {
                    it = it.icon(ic);
                }
                if !hint.is_empty() {
                    it = it.shortcut(*hint);
                }
                if !*ready {
                    it = it.disabled();
                }
                if *is_sub {
                    let subs = self.menu_sub_entries(id).into_iter().map(|(sid, sl, sr)| {
                        let mut x = ui::menu::Item::new(sid, sl);
                        if !sr {
                            x = x.disabled();
                        }
                        x
                    }).collect();
                    it = it.submenu(subs);
                }
                items.push(it);
            }
            let open_sub = self.menu_sub;
            let mx = mx.min((self.view_w_px - ui::menu::width(&items, us) - 8.0).max(0.0));
            let menu_el = ui::menu::menu("ctxmenu", &items, open_sub, &chrome, us, cx,
                |this: &mut Calc, id, window, cx| {
                    this.menu_action(id, window, cx);
                    cx.notify();
                },
                |this: &mut Calc, sub, cx| {
                    const SUBS: [&str; 18] = ["ins", "del", "clr", "sort", "filter", "numfmt", "cond", "tsel",
                        "pastesp", "subtotal", "rowh-sub", "colw-sub", "sh-order", "sh-align",
                        "sh-bool", "sh-rotate", "fm-hide", "fm-show"];
                    let next = sub.and_then(|s| SUBS.iter().find(|k| **k == s.as_ref()).copied());
                    if this.menu_sub != next {
                        this.menu_sub = next;
                        this.menu_direct = false;
                        cx.notify();
                    }
                });
            let _ = (my, h_est, sep_h, item_h);
            div().absolute().left(px(0.0)).top(px(0.0)).size_full()
                .child(div().absolute().left(px(mx)).top(px(my)).child(menu_el))
        })
        .map(|e| e.into_any_element())
    }

    /// The Borders menu
    pub(crate) fn view_border_palette(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.border_pal.map(|(vx, vy)| {
            let items = self.border_menu_items();
            // The menu is placed at the root, in the window's coordinates
            let (pane_x, pane_y, room_w, room_h) = self.root_pane();
            let want_h = ui::menu::height(&items, us);
            let wx = (vx + pane_x).min((room_w - ui::menu::width(&items, us) - 8.0).max(0.0)).max(0.0);
            let (up, at, _) =
                pop_place(self.pop_top.get() + pane_y, vy + pane_y, want_h, room_h);
            let el = ui::menu::menu_in("bordermenu", &items, self.border_sub, &chrome, us, cx,
                |this: &mut Calc, id, _, cx| {
                    this.border_pal_pick(id, cx);
                    cx.notify();
                },
                |this: &mut Calc, sub, cx| {
                    let next = sub.and_then(|s| ["bp-style", "bp-color"].into_iter().find(|k| *k == s.as_ref()));
                    if this.border_sub != next {
                        this.border_sub = next;
                        cx.notify();
                    }
                }, wx, room_w);
            let at_y = if up { div().absolute().left(px(wx)).bottom(px(at)) } else { div().absolute().left(px(wx)).top(px(at)) };
            at_y.child(el).into_any_element()
        })
        .map(|e| e.into_any_element())
    }

    /// The list to choose from: a drop-down, a menu of the ribbon or a palette
    pub(crate) fn view_pick_panel(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.pick.as_ref().map(|(_, (vx, vy))| {
            let (vx, vy) = (*vx, *vy);
            if matches!(self.pick_kind, "font-color" | "fill-color" | "tab-color" | "border-color-pick" | "shape-fill-color" | "shape-line-color") {
                return self.palette_panel(vx, vy, &chrome, us, cx);
            }
            // Euro-Office's gallery of chart types (the Chart button and the recommended list)
            if self.pick_kind == "shape-all" {
                return self.shape_gallery_panel(vx, vy, &chrome, us, cx);
            }
            if self.pick_kind == "table-style" {
                return self.table_gallery_panel(vx, vy, &chrome, us, cx);
            }
            if self.pick_kind == "chart-kind-pick" {
                return self.chart_gallery_panel(vx, vy, &chrome, us, cx);
            }
            // 絞り込みつきなら、いま出すのは**絞り込み後**の並び(打つほど減る)
            // The font and size lists have no filter box (Euro-Office: the field is the edit
            // box); typing still narrows the list
            let boxed = !matches!(self.pick_kind, "font" | "size");
            let filtering = self.pick_filter.is_some() && boxed;
            let vals = self.pick_visible();
            // 書体の一覧は各項を**その書体で描く**(font の kind のときだけ)。
            // 「最近使った書体」の見出しは書体ではないので素の字で出す
            let draw_in_font = self.pick_kind == "font";
            // 色の一覧(文字の色・塗り)は名前の左に色見本の四角を添える。
            // **鍵で引く。** 見出し(訳)で引くと、日本語以外で色見本が消える
            let kind = self.pick_kind;
            let deco = move |key: &str| {
                let swatch = match kind {
                    "font-color" => font_colors()
                        .iter()
                        .find(|(k, _, _)| *k == key)
                        .map(|(_, _, h)| h.map(|s| s.to_string())),
                    "fill-color" => fill_colors()
                        .iter()
                        .find(|(k, _, _)| *k == key)
                        .map(|(_, _, h)| h.map(|s| s.to_string())),
                    _ => None,
                };
                // 頭の案内(「最近使った書体」など)は書体名ではないので素の字のまま
                let font = (draw_in_font && !key.starts_with("→ ") && !key.starts_with("— "))
                    .then(|| key.to_string());
                ui::picklist::Deco { swatch, font }
            };
            // 幅: セルから開いた一覧(入力規則など)は**その列に合わせる**。
            // リボンから開いたものは列と関係がないので**中身に合わせ**、
            // 押したボタンの幅を下限・POP_W を上限にする(書体名は長いので
            // 狭いと読めず、大きさの一覧は広いと間が抜ける)
            let btn_w = self.pop_btn_w.get();
            let note_w = if self.pick_note.is_some() { 300.0 } else { 120.0 };
            // The list is placed at the view's root (2026-08-15). Inside the grid's pane it was
            // cut by `overflow_hidden`, so a list opened from the ribbon came out at the pane's
            // top edge. At the root, the pane's origin is added to get the root's coordinates.
            let (pane_x, pane_y, room_w, room_h) = self.root_pane();
            let wx = (vx + pane_x).max(0.0);
            // 上下どちらへ開くか。中身の高さは項の数から見積もる —
            // ぴったりでなくてよい(決めるのは向きだけで、あふれは中で送る)
            let want_h = vals.iter().map(|(_, l)| us * (26.0 + 14.0 * l.matches('\n').count() as f32)).sum::<f32>()
                + if filtering { us * 40.0 } else { 0.0 }
                + if self.pick_note.is_some() { us * 28.0 } else { 0.0 }
                + 12.0;
            let (up, at, max_h) =
                pop_place(self.pop_top.get() + pane_y, vy + pane_y, want_h, room_h);
            let max_h = if matches!(self.pick_kind, "font" | "size") { max_h.min(us * 400.0) } else { max_h };
            // The width is also limited to the room left at the right, so that the list stays
            // right below its button and does not run past the right edge
            let room_w = (room_w - wx - 8.0).max(POP_MIN_W);
            // Euro-Office's font list is 325 px wide at least (Toolbar.js menuStyle) and the
            // size list 55 px; a list scrolls past 400 px (`.scrollable-menu`)
            let width = if self.pick_kind == "font" {
                ui::picklist::Width::Fixed((us * 325.0).min(room_w))
            } else if self.pick_kind == "size" {
                ui::picklist::Width::Fixed(us * 55.0)
            } else if btn_w > 0.0 {
                ui::picklist::Width::Range(
                    btn_w.max(note_w).min(room_w),
                    POP_W.max(note_w).min(room_w),
                )
            } else {
                ui::picklist::Width::Fixed(self.col_px(self.cursor.col).max(note_w).min(room_w))
            };
            // 打った字を見せ、カーソルの位置に「|」を差す(fn_dlg と同じ描き方)
            let filter = self.pick_filter.as_ref().filter(|_| boxed).map(|ed| {
                let mut t = ed.text().to_string();
                let cur = ed.cursor().min(t.len());
                t.insert(cur, '|');
                (t, ed.text().is_empty())
            });
            // Euro-Office's function list while typing a formula: an fx icon and the name at
            // 13 px, a thin scroll bar, and at the side a card with the description of the
            // selected function
            if self.pick_kind == "fn-complete" {
                let on_row = if self.pick_kbd { self.pick_sel } else { 0 };
                let row_h = us * 26.0;
                let list_w = us * 158.0;
                self.thin_ac.keep_in_view(on_row, vals.len() as u64);
                let mut scroll = div().id("ac-scroll").size_full().overflow_y_scroll()
                    .track_scroll(&self.thin_ac.handle).py(px(us * 4.0));
                for (i, (key, _)) in vals.iter().enumerate() {
                    let (hover, k) = (chrome.hover, key.clone());
                    scroll = scroll.child(div()
                        .id(SharedString::from(format!("ac{i}")))
                        .h(px(row_h)).flex_none().w_full()
                        .pl(px(us * 8.0)).pr(px(us * 12.0))
                        .flex().flex_row().items_center().gap(px(us * 5.0))
                        .text_size(px(us * 13.0)).text_color(chrome.text)
                        .cursor_pointer()
                        .hover(move |st| st.bg(hover))
                        .when(i == on_row, |st| st.bg(hover))
                        .child(gpui::svg().path("icons/ctx-function.svg").size(px(us * 20.0))
                            .flex_none().text_color(chrome.text2))
                        .child(div().flex_1().whitespace_nowrap().overflow_hidden()
                            .child(SharedString::from(key.clone())))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this: &mut Calc, _, _, cx| {
                            cx.stop_propagation();
                            this.close_pick();
                            this.apply_pick(&k, cx);
                            cx.notify();
                        })));
                }
                let h = (vals.len() as f32 * row_h + us * 8.0 + 2.0).min(max_h.max(us * 120.0)).min(us * 10.0 * 26.0 + us * 8.0);
                let mut panel = div().id("pick-list").absolute().left(px(wx))
                    .w(px(list_w)).h(px(h))
                    .rounded(px(us * ui::menu::size::RADIUS))
                    .bg(chrome.toolbar)
                    .border_1().border_color(chrome.border)
                    .shadow_lg()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .occlude()
                    .child(scroll)
                    .child(self.thin_ac.element("ac-bar", &chrome, us));
                panel = if up { panel.bottom(px(at)) } else { panel.top(px(at)) };
                let desc = vals.get(on_row)
                    .and_then(|(k, _)| funcs::FUNCS.iter().find(|f| f.name == k.as_str()))
                    .map(|f| f.desc())
                    .unwrap_or("");
                let mut card = div().id("ac-desc").absolute().left(px(wx + list_w + us * 4.0))
                    .max_w(px(us * 300.0))
                    .px(px(us * 12.0)).py(px(us * 8.0))
                    .rounded(px(us * 6.0)).bg(chrome.toolbar)
                    .border_1().border_color(chrome.border).shadow_lg()
                    .text_size(px(us * 12.0)).text_color(chrome.text)
                    .child(SharedString::from(desc.to_string()));
                card = if up { card.bottom(px(at + us * 4.0)) } else { card.top(px(at + us * 4.0)) };
                if desc.is_empty() {
                    return panel.into_any_element();
                }
                return div().absolute().top_0().left_0().size_full().child(panel).child(card).into_any_element();
            }
            // Euro-Office's number format list: the name on the left and, grey on the right,
            // the active cell's value drawn with that format (the list of ui::picklist has
            // one text per row)
            if self.pick_kind == "numfmt-pick" {
                let codes = Calc::eo_numfmts();
                let mut panel = div()
                    .id("pick-list")
                    .absolute().left(px(wx))
                    .w(px(us * 212.0))
                    .max_h(px(max_h.max(160.0)))
                    .overflow_y_scroll()
                    .py(px(us * ui::menu::size::PAD_Y))
                    .rounded(px(us * ui::menu::size::RADIUS))
                    .bg(chrome.toolbar)
                    .border_1().border_color(chrome.border)
                    .shadow_lg()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .occlude();
                panel = if up { panel.bottom(px(at)) } else { panel.top(px(at)) };
                let on_row = if self.pick_kbd { self.pick_sel } else { usize::MAX };
                for (i, (key, label)) in vals.iter().enumerate() {
                    let sample = codes
                        .iter()
                        .find(|(k, _, _)| k == key)
                        .map(|(_, _, code)| self.numfmt_sample(code.as_deref()))
                        .unwrap_or_default();
                    let more = key.starts_with("other");
                    let (hover, k) = (chrome.hover, key.clone());
                    let mut row = div()
                        .id(SharedString::from(format!("nl{i}")))
                        .h(px(us * ui::menu::size::ITEM_H)).flex_none()
                        .px(px(us * 19.0))
                        .flex().flex_row().items_center().justify_between().gap(px(us * 8.0))
                        .text_size(px(us * ui::menu::size::TEXT))
                        .text_color(chrome.text)
                        .cursor_pointer()
                        .hover(move |st| st.bg(hover))
                        .when(i == on_row, |st| st.bg(hover))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(label.clone()))
                        .child(div().text_color(chrome.text3).overflow_hidden()
                            .child(SharedString::from(sample)))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this: &mut Calc, _, _, cx| {
                            cx.stop_propagation();
                            this.close_pick();
                            this.apply_pick(&k, cx);
                            cx.notify();
                        }));
                    if more {
                        row = row.border_t_1().border_color(chrome.border).mt(px(us * ui::menu::size::DIVIDER_GAP));
                    }
                    panel = panel.child(row);
                }
                return panel.into_any_element();
            }
            // **描くのは ui::picklist**(2026-08-20。DESIGN の手順1)。
            // 文章の画面の4つも同じ物へ乗せ替えます
            let checked: Vec<&str> = self.pick_checked.iter().map(|s| s.as_str()).collect();
            ui::picklist::panel_marks(
                &ui::picklist::Look {
                    bg: chrome.toolbar,
                    border: chrome.border,
                    fg: chrome.text,
                    dim: chrome.text2,
                    ghost: chrome.text3,
                    hover: chrome.hover,
                    accent: chrome.accent,
                    scale: us,
                },
                Some(&ui::picklist::Place { x: wx, at, up, max_h, width, grid: None }),
                self.pick_note.clone(),
                filter,
                &vals,
                // No row is selected in a list the mouse opened (only the hover shows)
                if self.pick_kbd || self.pick_filter.is_some() { self.pick_sel } else { usize::MAX },
                deco,
                // Tab color opens the list of colours
                if self.pick_kind == "sheet-menu" { &["tab_colour"] } else { &[] },
                // Euro-Office's icons of the text orientation list
                move |key: &str| {
                    if kind != "orient-pick" {
                        return None;
                    }
                    match key {
                        "no_rotation" => Some("text-orient-hor"),
                        "rotate_up_45" => Some("text-orient-ccw"),
                        "rotate_down_45" => Some("text-orient-cw"),
                        "vertical_stack_one_character" => Some("text-orient-vertical"),
                        "rotate_up_90" => Some("text-orient-rup"),
                        "rotate_down_90" => Some("text-orient-rdown"),
                        _ => None,
                    }
                },
                // The Layout tab's lists: check mark on the current value, a line above Custom
                &checked,
                match kind {
                    "lay-margins" | "lay-size" => &["custom"],
                    "orient-pick" => &["cell_align_format"],
                    "currency" => &["currency_more"],
                    _ => &[],
                },
                cx,
                |this: &mut Calc, key, cx| {
                    this.close_pick();
                    this.apply_pick(key, cx);
                },
            )
            .into_any_element()
        })
        .map(|e| e.into_any_element())
    }

    /// The menu a ribbon button opens
    pub(crate) fn view_rib_menu(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.menu_rib.map(|_| {
            let (mx, my) = self.menu_rib_at;
            let items = self.entries_to_items(&self.rib_menu_entries());
            let mx = mx.min((self.root_pane().2 - ui::menu::width(&items, us) - 8.0).max(0.0));
            let el = ui::menu::menu_in("ribmenu", &items, self.menu_sub, &chrome, us, cx,
                |this: &mut Calc, id, window, cx| {
                    this.menu_action(id, window, cx);
                    cx.notify();
                },
                |this: &mut Calc, sub, cx| {
                    const SUBS: [&str; 15] = ["rowh-sub", "colw-sub", "fm-hide", "fm-show", "fm-tabcolor", "cf-val", "cf-tb",
                        "cf-avg", "cf-txt", "cf-date", "cf-blank", "cf-dup", "cfq-bar", "cfq-scale", "cfq-icons"];
                    let next = sub.and_then(|s| SUBS.iter().find(|k| **k == s.as_ref()).copied());
                    if this.menu_sub != next {
                        this.menu_sub = next;
                        cx.notify();
                    }
                }, mx, self.view_w_px);
            div().absolute().left(px(mx)).top(px(my)).child(el)
        })
        .map(|e| e.into_any_element())
    }

    /// The slicers on the sheet
    pub(crate) fn view_slicer_panels(&self, us: f32, chrome: ui::theme::Chrome, slicer_sel: usize, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        self.slicers.iter().enumerate().map(|(si, sl)| {
            let (col, multi, sel) = (sl.col, sl.multi, &sl.sel);
            let (desc, hide_empty) = (sl.desc, sl.hide_empty);
            let cur = si == slicer_sel;
            // 見出し(1行目)と、その下の一意な値。空欄は「(空白)」で最後に
            let head = self
                .shown_cell(Pos::new(0, col))
                .map(|c| c.value.display())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| ui::tf!("col", col_name(col)));
            let (rows, _) = self.sheet().extent();
            // 各行の値と、**このスライサー以外の絞りで今その行が見えているか**。
            // 自分の選びを混ぜない — 混ぜると選んだ途端に他の値が消えて戻せない。
            // **「他の絞り」には他の板も入る**(板が増えたので。2026-08-13)
            let hidden = &self.sheet().row_hidden;
            let src: Vec<(String, bool)> = (1..rows)
                .map(|r| {
                    // **粒(月・四半期・年)を通した呼び名。** 並べる札と
                    // 絞る判定が同じ物を見るように、1本にまとめてあります
                    let v = self.slicer_value(sl, r);
                    let v = if v == ui::t!("blank") { String::new() } else { v };
                    let others = self
                        .slicers
                        .iter()
                        .enumerate()
                        .all(|(j, o)| j == si || self.slicer_keeps_one(o, r));
                    (v, !hidden.contains(&r) && self.filter_keeps(r) && others)
                })
                .collect();
            let (items, cut) = slicer_items(&src, desc, hide_empty);
            // 置き場所は数で持つ(`at` が無ければ右から順に並べる) —
            // `.right()` で置くと、掴んだ瞬間に「いまどこか」が分からない
            let (ox, oy) = self.slicer_origin(si);
            let (w, h) = (sl.w, sl.h);
            let (_, sel_bg, edge) = {
                let st = slicer_styles();
                let s = st.get(sl.style).copied().unwrap_or(st[0]);
                (s.2, s.3, s.4)
            };
            let head_bg = slicer_styles().get(sl.style).map(|s| s.2).unwrap_or(0xFFFFFF);
            let mut p = div().id(SharedString::from(format!("slicer{si}")))
                .absolute().left(px(ox)).top(px(oy)).w(px(w)).max_h(px(h))
                .overflow_y_scroll()
                .p_2().rounded_md().bg(rgb(head_bg))
                .border_color(rgb(edge))
                .shadow_lg()
                .flex().flex_col().gap_1()
                // どこを押しても**その板がいまの板になる**(Alt+S / Esc の相手)
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.slicer_sel = si;
                    cx.notify();
                }))
                .child(div().flex().flex_row().items_center()
                    // 見出しをつかんで動かす(Excel と同じ)
                    .child(div().id(SharedString::from(format!("sl-head{si}")))
                        .text_size(px(us * 12.5)).font_weight(gpui::FontWeight::BOLD)
                        .whitespace_nowrap().overflow_hidden().cursor_pointer()
                        .child(SharedString::from(head))
                        .on_mouse_down(gpui::MouseButton::Left,
                            cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.slicer_sel = si;
                                let (px0, py0, _, _) = this.pane_box.get();
                                this.slicer_grab(si,
                                    f32::from(e.position.x) - px0,
                                    f32::from(e.position.y) - py0);
                                this.status = ui::t!("drag_move_use_back").into();
                                cx.notify();
                            })))
                    .child(div().flex_1())
                    // ⚙ = 設定の板(大きさ・列数・スタイル・位置)
                    .child(div().id(SharedString::from(format!("sl-cfg{si}")))
                        .px_1p5().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.5))
                        .bg(if cur && self.slicer_cfg { chrome.hover } else { chrome.toolbar })
                        .hover(|s| s.bg(chrome.hover))
                        .child("⚙")
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            // 別の板の ⚙ を押したら、そちらの設定に移る
                            this.slicer_cfg = !(this.slicer_cfg && this.slicer_sel == si);
                            this.slicer_sel = si;
                            cx.notify();
                        })))
                    // ↑↓ = 並び順。**数だけの値は数として並ぶ**(10 が 2 の後)
                    .child(div().id(SharedString::from(format!("sl-sort{si}")))
                        .px_1p5().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.5))
                        .hover(|s| s.bg(chrome.hover))
                        .child(if desc { "↓" } else { "↑" })
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.slicer_sel = si;
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.desc = !sl.desc;
                                let desc = sl.desc;
                                this.status = if desc {
                                    ui::t!("descending_largest_last_first").into()
                                } else {
                                    ui::t!("ascending_smallest_first_first").into()
                                };
                            }
                            cx.notify();
                        })))
                    // ⊘ = 他の絞りで一行も残っていない値を並べない
                    .child(div().id(SharedString::from(format!("sl-hide-empty{si}")))
                        .px_1p5().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.5))
                        .bg(if hide_empty { chrome.hover } else { chrome.toolbar })
                        .hover(|s| s.bg(chrome.hover))
                        .child("⊘")
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.slicer_sel = si;
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.hide_empty = !sl.hide_empty;
                                let on = sl.hide_empty;
                                this.status = if on {
                                    ui::t!("not_listing_values_no").into()
                                } else {
                                    ui::t!("listing_values_no_rows").into()
                                };
                            }
                            cx.notify();
                        })))
                    // ≡ = 複数選択の入切(本家のスライサーと同じ並び)
                    .child(div().id(SharedString::from(format!("sl-multi{si}")))
                        .px_1p5().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.5))
                        .bg(if multi { chrome.hover } else { chrome.toolbar })
                        .hover(|s| s.bg(chrome.hover))
                        .child("≡")
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.slicer_sel = si;
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.multi = !sl.multi;
                                let on = sl.multi;
                                this.status = if on {
                                    ui::t!("multi_select_pressed_values").into()
                                } else {
                                    ui::t!("single_select_filter_one").into()
                                };
                            }
                            cx.notify();
                        })))
                    // ✕ = 選びを解除(全部見せる)。**板は閉じない** —
                    // 閉じるのは Esc かリボンの一覧の ☑
                    .child(div().id(SharedString::from(format!("sl-clear{si}")))
                        .px_1p5().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.5)).hover(|s| s.bg(chrome.hover))
                        .child("✕")
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.slicer_sel = si;
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.sel.clear();
                            }
                            this.status = ui::t!("slicer_filter_cleared").into();
                            cx.notify();
                        }))));
            p = if cur { p.border_2() } else { p.border_1() };
            if items.is_empty() {
                p = p.child(div().px_2().py_1().text_size(px(us * 12.0))
                    .text_color(chrome.text2)
                    .child(ui::t!("no_rows_left_right")));
            }
            // ボタンは cols 列に並べる(値の多い列を短く収める)。
            // 幅は板の幅から余白と隙間を引いて割る
            let ncol = sl.cols.clamp(1, 4);
            let btn_w = ((w - 16.0 - (ncol - 1) as f32 * 4.0) / ncol as f32).max(24.0);
            let mut grid = div().flex().flex_row().flex_wrap().gap_1();
            for (i, v) in items.into_iter().enumerate() {
                let on = sel.contains(&v);
                grid = grid.child(div()
                    .id(SharedString::from(format!("sl{si}-{i}")))
                    .w(px(btn_w))
                    .px_2().py_1().rounded_sm().border_1()
                    .border_color(chrome.control_border)
                    .bg(if on { rgb(sel_bg) } else { chrome.toolbar })
                    .text_size(px(us * 12.0)).cursor_pointer()
                    .whitespace_nowrap().overflow_hidden()
                    .hover(|s| s.bg(chrome.hover))
                    .child(SharedString::from(v.clone()))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.slicer_sel = si;
                        if let Some(Slicer { sel, multi, .. }) = this.slicers.get_mut(si) {
                            if *multi {
                                if !sel.remove(&v) {
                                    sel.insert(v.clone());
                                }
                            } else if sel.len() == 1 && sel.contains(&v) {
                                sel.clear(); // 同じボタンをもう一度 = 解除
                            } else {
                                sel.clear();
                                sel.insert(v.clone());
                            }
                            this.status = if sel.is_empty() {
                                ui::t!("no_filter_everything_visible").into()
                            } else {
                                ui::tf!("filter_display_only_data", sel.iter().cloned().collect::<Vec<_>>().join(" / "))
                                .into()
                            };
                        }
                        // つないだピボットにも同じ絞りを掛ける(レポートの接続)
                        this.slicer_push_to_pivots(si, cx);
                        cx.notify();
                    })));
            }
            p = p.child(grid);
            if cut > 0 {
                p = p.child(div().px_2().py_1().text_size(px(us * 11.0))
                    .text_color(chrome.text2)
                    .child(ui::tf!("more_not_listed_64", cut)));
            }
            p.into_any_element()
        }).collect()
    }

    /// The list of watched cells above the status bar
    pub(crate) fn view_watch_bar(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        (!self.watch.is_empty()).then(|| {
            let mut w = div().flex().flex_row().flex_wrap().gap_3()
                .px_3().py_1().bg(chrome.toolbar)
                .border_t_1().border_color(chrome.divider)
                .text_size(px(us * 11.0)).text_color(chrome.text);
            w = w.child(div().font_weight(gpui::FontWeight::BOLD)
                .text_color(chrome.accent).child(ui::t!("watch")));
            for (i, (si, p)) in self.watch.iter().take(24).enumerate() {
                let Some(sh) = self.book.sheets.get(*si) else { continue };
                let v = sh.get(*p).map(|c| c.value.display()).unwrap_or_default();
                let (gsi, gp) = (*si, *p);
                w = w.child(div().flex().flex_row().gap_1().items_center()
                    // **押すとそのセルへ飛ぶ。** 見張りは「遠くの値を見る」
                    // ための物なので、見て気になったら行けないと片手落ち
                    .child(div()
                        .id(SharedString::from(format!("watch-go-{i}")))
                        .cursor_pointer()
                        .text_color(chrome.primary)
                        .hover(|st| st.text_color(chrome.primary_hover))
                        .child(SharedString::from(format!("{}!{}", sh.name, gp.a1())))
                        .on_click(cx.listener(move |this: &mut Calc, _, _, cx| {
                            this.watch_goto(gsi, gp);
                            cx.notify()
                        })))
                    .child(div().font_weight(gpui::FontWeight::BOLD)
                        .child(SharedString::from(v)))
                    // ×で1つだけ外す(全部消すのはリボンの「見張り」)
                    .child(div()
                        .id(SharedString::from(format!("watch-x-{i}")))
                        .cursor_pointer().px_0p5()
                        .text_color(chrome.text3)
                        .hover(|st| st.text_color(rgb(0xC00000)))
                        .child("×")
                        .on_click(cx.listener(move |this: &mut Calc, _, _, cx| {
                            this.watch_remove(gsi, gp);
                            cx.notify()
                        }))));
            }
            w
        })
        .map(|e| e.into_any_element())
    }
}

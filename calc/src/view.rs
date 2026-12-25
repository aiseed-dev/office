//! main.rs からの純移動(2026-08-06 の分割)。挙動は変えない。

use crate::*;

/// Euro-Office's caption of a ribbon button, where it differs from the tooltip text the
/// ribbon table holds (the table has the tooltip's wording).
/// Text colour of cell content whose font colour is automatic: black on the white sheet,
/// whatever the UI theme is (the sheet stays white in the dark theme, as in Euro-Office).
pub(crate) const AUTO_CELL_TEXT: gpui::Rgba = gpui::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };

fn eo_caption(id: &str) -> Option<&'static str> {
    Some(match id {
        "pivot-insert" => ui::t!("cap_pivot_insert"),
        "instable" => ui::t!("cap_instable"),
        // Not in Euro-Office (2026-12-17): the caption is the button's own name
        "large-table" => ui::t!("large_table"),
        // Not in Euro-Office (2026-12-19): Excel's Show or Hide Phonetic Guide
        "phonetic-show" => ui::t!("phonetic_show"),
        "phonetic-edit" => ui::t!("phonetic_edit"),
        "insimage" => ui::t!("cap_insimage"),
        "insshape" => ui::t!("cap_insshape"),
        "inscheckbox" => ui::t!("cap_inscheckbox"),
        "insrecommend" => ui::t!("cap_insrecommend"),
        "inschart" => ui::t!("cap_inschart"),
        "inssparkline" => ui::t!("cap_inssparkline"),
        "co-addcomment" => ui::t!("cap_co_addcomment"),
        "inshyperlink" => ui::t!("cap_inshyperlink"),
        "insslicer" => ui::t!("cap_insslicer"),
        "instext" => ui::t!("cap_instext"),
        "edit-header" => ui::t!("cap_edit_header"),
        "insequation" => ui::t!("cap_insequation"),
        "inssymbol" => ui::t!("cap_inssymbol"),
        "pagemargins" => ui::t!("cap_pagemargins"),
        "pageorient" => ui::t!("cap_pageorient"),
        "pagesize" => ui::t!("cap_pagesize"),
        "printarea" => ui::t!("cap_printarea"),
        "pagebreak" => ui::t!("cap_pagebreak"),
        "scale" => ui::t!("cap_scale"),
        "printtitles" => ui::t!("cap_printtitles"),
        "rtl-sheet" => ui::t!("cap_rtl_sheet"),
        "img-movefrwd" => ui::t!("cap_img_movefrwd"),
        "img-movebkwd" => ui::t!("cap_img_movebkwd"),
        "img-align" => ui::t!("cap_img_align"),
        "img-group" => ui::t!("cap_img_group"),
        "shapes-merge" => ui::t!("cap_shapes_merge"),
        "colorschemas" => ui::t!("cap_colorschemas"),
        "insert-function" => ui::t!("cap_insert_function"),
        "sum" => ui::t!("cap_sum"),
        "fn-recent" => ui::t!("cap_fn_recent"),
        "fn-financial" => ui::t!("cap_fn_financial"),
        "fn-logical" => ui::t!("cap_fn_logical"),
        "fn-text" => ui::t!("cap_fn_text"),
        "fn-datetime" => ui::t!("cap_fn_datetime"),
        "fn-lookup" => ui::t!("cap_fn_lookup"),
        "fn-math" => ui::t!("cap_fn_math"),
        "fn-more" => ui::t!("cap_fn_more"),
        "defname" => ui::t!("cap_defname"),
        "calc-mode" => ui::t!("cap_calc_mode"),
        "watch" => ui::t!("cap_watch"),
        "trace-prec" => ui::t!("cap_trace_prec"),
        "trace-dep" => ui::t!("cap_trace_dep"),
        "remove-arrows" => ui::t!("cap_remove_arrows"),
        "show-formulas" => ui::t!("cap_show_formulas"),
        "data-from-text" => ui::t!("cap_data_from_text"),
        "data-external-links" => ui::t!("cap_data_external_links"),
        "custom-sort" => ui::t!("cap_custom_sort"),
        "text-column" => ui::t!("cap_text_column"),
        "rem-duplicates" => ui::t!("cap_rem_duplicates"),
        "data-validation" => ui::t!("cap_data_validation"),
        "goal-seek" => ui::t!("cap_goal_seek"),
        "group" => ui::t!("cap_group"),
        "ungroup" => ui::t!("cap_ungroup"),
        "prot-encrypt" => ui::t!("cap_prot_encrypt"),
        "prot-sign" => ui::t!("cap_prot_sign"),
        "prot-doc" => ui::t!("cap_prot_doc"),
        "sheet-view" => ui::t!("cap_sheet_view"),
        "view-normal" => ui::t!("cap_view_normal"),
        "view-pagebreak" => ui::t!("cap_view_pagebreak"),
        "print-gridlines" => ui::t!("cap_print_gridlines"),
        "cell-lock" => ui::t!("cap_cell_lock"),
        "cell-hide-formula" => ui::t!("cap_cell_hide_formula"),
        "print-headings" => ui::t!("cap_print_headings"),
        "formula-bar" => ui::t!("cap_formula_bar"),
        "show-headings" => ui::t!("cap_show_headings"),
        "show-gridlines" => ui::t!("cap_show_gridlines"),
        "show-zeros" => ui::t!("cap_show_zeros"),
        "show-toolbar" => ui::t!("cap_show_toolbar"),
        "show-left" => ui::t!("cap_show_left"),
        "show-right" => ui::t!("cap_show_right"),
        "prot-book" => ui::t!("cap_prot_book"),
        "freeze" => ui::t!("cap_freeze"),
        "draw-select" => ui::t!("cap_draw_select"),
        "eraser" => ui::t!("cap_eraser"),
        _ => return None,
    })
}

impl Focusable for Calc {
    fn focus_handle(&self, _cx: &App) -> FocusHandle { self.focus.clone() }
}

/// はみ出して見せる所を決める(純粋な計算 — 試験はここを見る)。
///
/// - `x0`/`w`: セルの左端と幅、`need`: 文字に要る幅
/// - `left_ext`/`right_ext`: 左右へ伸ばせた幅
/// - 返り: (左端, 幅)
///
/// 中央は**セルの中心を軸に**置く。左右で伸ばせた量が違えば、
/// 足りない側の分だけ反対へ寄る(伸ばせる範囲で頭打ち)
pub(crate) fn spill_band(
    x0: f32, w: f32, need: f32, left_ext: f32, right_ext: f32, both: bool, to_left: bool,
) -> (f32, f32) {
    let avail = w + left_ext + right_ext;
    let wd = avail.min(need);
    let lx = if both {
        let want = x0 + w / 2.0 - wd / 2.0;
        let min_x = x0 - left_ext;
        let max_x = x0 + w + right_ext - wd;
        want.clamp(min_x.min(max_x), max_x.max(min_x))
    } else if to_left {
        x0 + w - wd
    } else {
        x0
    };
    (lx, wd)
}

impl EntityInputHandler for Calc {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>,
                      _w: &mut Window, _cx: &mut Context<Self>) -> Option<String> {
        handler::text_for_range(self, r, actual)
    }
    fn selected_text_range(&mut self, _i: bool, _w: &mut Window, _cx: &mut Context<Self>)
        -> Option<UTF16Selection> {
        Some(UTF16Selection { range: handler::selected_range_utf16(self), reversed: false })
    }
    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        handler::marked_range_utf16(self)
    }
    fn unmark_text(&mut self, _w: &mut Window, _cx: &mut Context<Self>) {
        if self.typing_in_cell() {
            self.typed_commit(None);
        }
        handler::unmark(self)
    }
    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str,
                             _w: &mut Window, cx: &mut Context<Self>) {
        // 空白キーはチェックボックス(Bool のセル)の切替。打ちかけ・パネル・
        // 小窓が無いときだけ(文字としての空白を奪わない)
        if text == " " && self.typing_in_cell() && !self.editing()
        {
            if let Some(Value::Bool(b)) =
                self.shown_cell(self.cursor).map(|c| c.value.clone())
            {
                if self.sheet().protected || self.part_ro() {
                    self.status =
                        ui::t!("sheet_protected_protection_tab").into();
                } else {
                    let p = self.cursor;
                    let mut cell = self.shown_cell(p).map(|c| c.into_owned()).unwrap_or_default();
                    cell.formula = None;
                    cell.value = Value::Bool(!b);
                    if self.is_large() {
                        // A table column of logical values takes it; the reason shows if not
                        match self.large_apply(vec![(p, cell)]) {
                            Ok(_) => self.status = ui::tf!("space_toggles", p.a1(), if b { "☐" } else { "☑" }).into(),
                            Err(why) => self.status = why.into(),
                        }
                    } else {
                        self.checkpoint();
                        self.book.sheets[self.active].set(p, cell);
                        recalc_book(&mut self.book, self.active);
                        self.dirty = true;
                        self.sync_input();
                        self.status = ui::tf!("space_toggles", p.a1(), if b { "☐" } else { "☑" })
                        .into();
                    }
                }
                cx.notify();
                return;
            }
        }
        // A read-only part takes no typing
        if self.part_ro() {
            return;
        }
        // キーヒントが出ている間、打った字は**札への返事**(セルへは行かない)
        if self.key_hint.is_some() {
            self.hint_type(text, cx);
            return;
        }
        // With a shape or text box selected the text goes into it, not into the cell under it
        if self.shape_takes_typing() {
            self.ime_replace(r, text);
            cx.notify();
            return;
        }
        // A selected shape, picture or chart whose text cannot be typed into takes no key
        if self.object_selected() {
            cx.notify();
            return;
        }
        let mut quick = false;
        // セルを選んで**打ち始めたら置き換え**(Excel の作法)。追記になるのは
        // 同じセルで編集を続けている間(edit_armed)だけ — F2・ダブルクリック・
        // 2打目以降。IME の変換途中(marked)は消さない
        // Only when the keys go to the cell: a field of a panel or a list (Find, the box of the
        // filter list) has its own editor, and the selected cell must keep its value
        if self.typing_in_cell()
            && !self.edit_armed && !self.editing()
            && handler::marked_range_utf16(self).is_none()
        {
            self.input = Editor::new("");
            self.typed_begin(false);
            self.edit_armed = true;
            // Typed over: the arrow keys end the entry until F2 or a click gives the
            // editor the focus (Euro-Office)
            self.edit_enter = true;
            self.bar_edit = false;
            // The text goes into the first cell of the selection (the active cell of Excel)
            self.edit_at_origin();
            quick = true;
        }
        self.ime_replace(r, text);
        if quick {
            self.percent_entry(text);
        }
        cx.notify();
    }
    fn replace_and_mark_text_in_range(&mut self, r: Option<Range<usize>>, text: &str,
                                      sel: Option<Range<usize>>, _w: &mut Window,
                                      cx: &mut Context<Self>) {
        if self.part_ro() {
            return;
        }
        // キーヒントが出ている間は**変換中の字もセルへ入れない。**
        // かな入力のまま Alt を押した人が、札を打とうとしてセルに
        // 「ち」を書き込んでしまうのを止める(札を辿るには直接入力が要る —
        // 本家の Alt も同じ)
        if self.key_hint.is_some() {
            return;
        }
        if self.shape_takes_typing() {
            self.ime_replace_and_mark(r, text, sel);
            cx.notify();
            return;
        }
        if self.object_selected() {
            cx.notify();
            return;
        }
        // IME の1打目も同じ(変換中の下線ごと、空にしてから始める)
        // Only when the keys go to the cell: a field of a panel or a list (Find, the box of the
        // filter list) has its own editor, and the selected cell must keep its value
        if self.typing_in_cell()
            && !self.edit_armed && !self.editing()
            && handler::marked_range_utf16(self).is_none()
        {
            self.input = Editor::new("");
            self.typed_begin(false);
            self.edit_armed = true;
            self.edit_enter = true;
            self.bar_edit = false;
            self.edit_at_origin();
        }
        self.ime_replace_and_mark(r, text, sel);
        cx.notify();
    }
    fn bounds_for_range(&mut self, _r: Range<usize>, bounds: Bounds<gpui::Pixels>,
                        _w: &mut Window, _cx: &mut Context<Self>)
        -> Option<Bounds<gpui::Pixels>> {
        Some(self.ime_rect(bounds))
    }
    fn character_index_for_point(&mut self, _p: gpui::Point<gpui::Pixels>,
                                 _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        None
    }
    fn text_length_utf16(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        Some(handler::text_len_utf16(self))
    }
}

impl Calc {
    /// A text came from the IME or the keyboard. The marked text it ends is noted for the
    /// reading of the cell
    pub(crate) fn ime_replace(&mut self, r: Option<Range<usize>>, text: &str) {
        if self.typing_in_cell() {
            if handler::marked_range_utf16(self).is_some() {
                self.typed_commit(Some(text));
            } else if !text.is_empty() {
                self.typed.plain(text);
            }
        }
        handler::replace(self, r, text);
    }

    /// Whether the keys go to the editor of the cell (not to a dialog or a field)
    fn typing_in_cell(&mut self) -> bool {
        let keys = self.editor() as *mut Editor as usize;
        let cell = &mut self.input as *mut Editor as usize;
        keys == cell
    }

    /// The IME shows marked text
    pub(crate) fn ime_replace_and_mark(&mut self, r: Option<Range<usize>>, text: &str,
                                       sel: Option<Range<usize>>) {
        if self.typing_in_cell() {
            self.typed.mark(text);
        }
        handler::replace_and_mark(self, r, text, sel);
    }

    /// The candidate window goes under the left edge of the selected cell.
    /// The rectangle is that left edge, one pixel wide: X11 puts the window at
    /// the rectangle's bottom right corner, and macOS under it. `bounds` is the
    /// input area (the grid) in the window.
    fn ime_rect(&self, bounds: Bounds<gpui::Pixels>) -> Bounds<gpui::Pixels> {
        // While a cell is edited the window goes under the caret of the editor (or of the
        // formula bar); the editor box tells where it stood in the last frame
        // The text of a shape: the window goes under its caret
        if self.shape_text_active() {
            let at = self.prompt.as_ref().map(|(_, ed)| ed.cursor()).unwrap_or(0);
            if let Some((x, y, h)) = self.shape_hit.borrow().as_ref().and_then(|hit| hit.caret(at)) {
                return Bounds::new(
                    gpui::point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                    size(px(1.0), px(h)),
                );
            }
        }
        if self.edit_armed || self.editing() {
            if let Some((x, y, h)) = self.caret_rect() {
                // The cell editor's place is in the grid; the formula bar's is in the window
                let (ox, oy) = if self.bar_edit {
                    (0.0, 0.0)
                } else {
                    (f32::from(bounds.origin.x), f32::from(bounds.origin.y))
                };
                return Bounds::new(gpui::point(px(ox + x), px(oy + y)), size(px(1.0), px(h)));
            }
        }
        Bounds::new(
            gpui::point(
                bounds.origin.x
                    + px(self.head_w() + self.col_x(self.cursor.col) - self.col_x(self.view.col)),
                bounds.origin.y
                    + px(self.head_h()
                        + (self.view.row..self.cursor.row)
                            .map(|r| self.row_px(r))
                            .sum::<f32>()),
            ),
            size(px(1.0), px(self.row_px(self.cursor.row))),
        )
    }
}

/// 入力ハンドラは paint のときに窓へ差す(GPUI の作法)。
pub(crate) struct InputSink { pub(crate) view: Entity<Calc> }
impl IntoElement for InputSink { type Element = Self; fn into_element(self) -> Self { self } }
/// マウスを載せたときの名札(本家のツールチップの形 — 黒地に白)
pub(crate) struct Tip(pub(crate) SharedString, pub(crate) f32);
impl gpui::Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        ui::theme::tooltip(self.0.clone(), self.1)
    }
}

impl gpui::Element for InputSink {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<gpui::ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App)
        -> (gpui::LayoutId, ()) {
        // **格子の上に全面で重ねる。** 流れの中に置くと格子の右へ押し出され、
        // bounds が格子とずれてマウスが一切当たらなくなる(踏んで直した)
        let mut s = gpui::Style {
            position: gpui::Position::Absolute,
            ..Default::default()
        };
        s.inset.top = gpui::px(0.0).into();
        s.inset.left = gpui::px(0.0).into();
        s.size.width = gpui::relative(1.0).into();
        s.size.height = gpui::relative(1.0).into();
        (window.request_layout(s, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>, _: Bounds<gpui::Pixels>,
        _: &mut (), _: &mut Window, _: &mut App) {}
    fn paint(&mut self, _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>, bounds: Bounds<gpui::Pixels>,
        _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let focus = self.view.read(cx).focus.clone();
        // 格子の面の場所を控える。リボンを押した窓の座標を、一覧を置く
        // 格子の面の座標に直すのに要る(pop_anchor が読む)
        self.view.read(cx).pane_box.set((
            f32::from(bounds.origin.x), f32::from(bounds.origin.y),
            f32::from(bounds.size.width), f32::from(bounds.size.height),
        ));
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
        // Tell the platform where the candidate window goes, when the cell
        // moved or the view got the keyboard (an unfocused view has no input
        // handler to ask)
        let v = self.view.read(cx);
        let at = focus.is_focused(window).then(|| v.ime_rect(bounds));
        if v.ime_told.replace(at) != at && at.is_some() {
            window.invalidate_character_coordinates();
        }
        // マウスは窓のレベルで受けて、座標からセルを逆算する(writer と同じ方式)。
        // セルごとのホバー判定に頼ると、ドラッグ中の移動を取り逃すことがある
        let view = self.view.clone();
        window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, _w, cx| {
            if phase != gpui::DispatchPhase::Bubble
                || e.button != gpui::MouseButton::Left
                || !bounds.contains(&e.position)
            {
                return;
            }
            let rel = e.position - bounds.origin;
            view.update(cx, |c, cx| {
                // The input method may have started after the first paint, so
                // tell it where the cell is again once the user clicks in
                c.ime_told.set(None);
                // A press on the sheet keeps the name being typed in a sheet tab, as Enter does
                if c.prompt.as_ref().is_some_and(|(k, _)| *k == "sheet-rename") {
                    c.finish_prompt(cx);
                }
                c.mouse_down_at(
                    f32::from(rel.x),
                    f32::from(rel.y),
                    e.modifiers.shift,
                    e.modifiers.control,
                    e.click_count,
                );
                cx.notify();
            });
        });
        let view = self.view.clone();
        window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _w, cx| {
            // ドラッグ中は格子の外でも受ける(端で選択が止まらないように、
            // 位置は格子の中のセルに丸められる)
            if phase == gpui::DispatchPhase::Bubble && e.pressed_button.is_none() {
                // The pointer rests on a cell with a comment: its card shows
                if bounds.contains(&e.position) {
                    let rel = e.position - bounds.origin;
                    view.update(cx, |c, cx| {
                        if c.hover_comment_at(f32::from(rel.x), f32::from(rel.y)) {
                            cx.notify();
                        }
                    });
                } else {
                    view.update(cx, |c, cx| {
                        if c.cm_hover.take().is_some() {
                            cx.notify();
                        }
                    });
                }
                return;
            }
            if phase != gpui::DispatchPhase::Bubble
                || e.pressed_button != Some(gpui::MouseButton::Left)
            {
                return;
            }
            let rel = e.position - bounds.origin;
            view.update(cx, |c, cx| {
                if c.edit_drag != 0 {
                    // A selection being dragged in the cell editor or the formula bar
                    if c.edit_drag == 2 {
                        c.edit_drag_to(f32::from(e.position.x), f32::from(e.position.y));
                    } else {
                        c.edit_drag_to(f32::from(rel.x), f32::from(rel.y));
                    }
                    cx.notify();
                } else if c.pt_drag.is_some() {
                    // ポイント編集のドラッグは**いちばん先**(点は図形の上)
                    c.point_drag_at(f32::from(rel.x), f32::from(rel.y));
                    cx.notify();
                } else if c.shape_rot.is_some() {
                    c.shape_rotate_at(f32::from(rel.x), f32::from(rel.y), e.modifiers.shift);
                    cx.notify();
                } else if c.shape_drag.is_some() {
                    c.shape_drag_at(f32::from(rel.x), f32::from(rel.y), e.modifiers.shift);
                    cx.notify();
                } else if c.rdrag.is_some() {
                    c.rshape_drag_at(f32::from(rel.x), f32::from(rel.y), e.modifiers.shift);
                    cx.notify();
                } else if c.img_drag.is_some() {
                    c.image_drag_at(f32::from(rel.x), f32::from(rel.y), e.modifiers.shift);
                    cx.notify();
                } else if c.fill_drag.is_some() {
                    c.fill_drag_at(f32::from(rel.x), f32::from(rel.y));
                    cx.notify();
                } else if c.slicer_drag.is_some() {
                    // スライサーの板の移動。板は格子の上に浮いているので、
                    // 押した所ではなく**窓の高さで**受ける
                    c.slicer_drag_at(f32::from(rel.x), f32::from(rel.y));
                    cx.notify();
                } else if c.size_drag.is_some() {
                    c.size_drag_at(f32::from(rel.x), f32::from(rel.y));
                    cx.notify();
                } else if c.drag.is_some()
                    || c.head_drag.is_some()
                    || c.ink_cur.is_some()
                    || c.shape_rubber.is_some()
                    || c.tool == Some(2)
                    // 関数の引数・式の直入力のセル掴み(範囲をなぞる)も
                    // ここを通す — この表に入れ忘れると「押せるのに伸びない」
                    // (writer で踏んだ罠)
                    || c.fn_args.as_ref().is_some_and(|a| a.pick_from.is_some())
                    || c.ref_pick.is_some()
                {
                    // 筆と消しゴムもここを通る(描きかけ・なぞり)
                    c.mouse_drag_at(f32::from(rel.x), f32::from(rel.y));
                    cx.notify();
                }
            });
        });
        let view = self.view.clone();
        window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _w, cx| {
            if phase != gpui::DispatchPhase::Bubble || e.button != gpui::MouseButton::Left {
                return;
            }
            view.update(cx, |c, cx| {
                c.mouse_up();
                cx.notify();
            });
        });
        // 右クリックでメニュー
        let view = self.view.clone();
        window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, _w, cx| {
            if phase != gpui::DispatchPhase::Bubble
                || e.button != gpui::MouseButton::Right
                || !bounds.contains(&e.position)
            {
                return;
            }
            let rel = e.position - bounds.origin;
            view.update(cx, |c, cx| {
                c.right_click_at(f32::from(rel.x), f32::from(rel.y));
                cx.notify();
            });
        });
    }
}

impl Calc {
    /// The font a cell is drawn in: its own, else the workbook's default
    /// font (styles.xml font 0, ECMA-376 18.8.23), as Excel does.
    pub(crate) fn eff_font(&self, f: &book::CellFormat) -> Option<String> {
        f.font.clone().or_else(|| self.book.default_font.as_ref().map(|(n, _)| n.clone()).filter(|n| !n.is_empty()))
    }

    /// **The family the screen draws the font `name` in** (a missing font is
    /// replaced within its family, as for the PDF), and a note that it has to
    /// be registered with GPUI; see [`Calc::fonts_want`].
    pub(crate) fn screen_family(&self, name: &str) -> Option<SharedString> {
        let (fam, _) = typeset::font::for_document(Some(name)).ok()?;
        if !self.fonts_added.borrow().contains(&fam.name) {
            let mut want = self.fonts_want.borrow_mut();
            if !want.contains(&fam.name) {
                want.push(fam.name.clone());
            }
        }
        // The window system groups faces by the typographic family name, so
        // that is the name to ask for (as the writer does); a face's own name
        // such as "ＭＳ Ｐ明朝" can find no family
        let kazoku = typeset::font::screen_face(&fam.name, false, false)
            .map(|(k, _)| k.to_string())
            .unwrap_or_else(|| fam.name.clone());
        Some(SharedString::from(kazoku))
    }

    /// The font `name` on an element, with the family its missing letters are drawn in
    pub(crate) fn in_face<E: Styled>(&self, mut d: E, name: &str) -> E {
        if let Some(fam) = self.screen_family(name) {
            d = d.font_family(fam);
            d.text_style().font_fallbacks = self.face_stand_in(name);
        }
        d
    }

    fn face_stand_in(&self, name: &str) -> Option<gpui::FontFallbacks> {
        let other = self.screen_family(&crate::slant::stand_in(name)?)?;
        Some(gpui::FontFallbacks::from_fonts(vec![other.to_string()]))
    }

    /// **What a number shows when its column is too narrow for it.** A number
    /// with no format takes fewer digits (`book::hyoujun_no_kouho`); one that
    /// still does not fit becomes a row of `#`, as many as fit. The `#` is as
    /// wide as Excel's face makes it where that is known, as on paper
    /// (`typeset::font::hash_em_face`). `col_px` is the column's width; the
    /// box keeps 2 pixels clear on each side and a pixel for the grid line, so
    /// a number is shown only when it can be seen whole.
    /// The width in pixels of `t` in the font and size of the cell format `f`, measured with
    /// GPUI's text system (the font the cell is drawn in), not estimated per character
    pub(crate) fn text_width(&self, window: &Window, f: &book::CellFormat, t: &str) -> f32 {
        let size = cell_font_px(f.size_c, self.zoom);
        let name = self.eff_font(f);
        let family = name.as_deref()
            .and_then(|name| self.screen_family(name))
            .unwrap_or_else(|| self.font_name.clone());
        let font = gpui::Font {
            family,
            features: Default::default(),
            fallbacks: name.as_deref().and_then(|n| self.face_stand_in(n)),
            weight: if f.bold { gpui::FontWeight::BOLD } else { gpui::FontWeight::NORMAL },
            style: if f.italic { gpui::FontStyle::Italic } else { gpui::FontStyle::Normal },
        };
        let run = gpui::TextRun {
            len: t.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(window.text_system().shape_line(SharedString::from(t.to_string()), px(size), &[run], None).width)
    }

    /// A justified or distributed text: each line is spread over `avail_px` by the routine
    /// the paper uses (`typeset::cellalign`); the lines break where left-aligned text breaks.
    pub(crate) fn spread_block(&self, window: &Window, f: &book::CellFormat, italic: bool, text: &str, avail_px: f32) -> gpui::AnyElement {
        use typeset::cellalign::{spread_for, spread_line};
        let name = self.eff_font(f);
        let size = cell_font_px(f.size_c, self.zoom);
        let cs: Vec<(char, f32)> = self.wrap_chars(window, f, text, &[]).into_iter().map(|c| c.0).collect();
        let distribute = f.align == HAlign::Distribute;
        let mut col = div().flex().flex_col().w(px(avail_px));
        for (r, last) in book::cell_wrap::cell_lines(&cs, avail_px - self.zoom) {
            let (chars, widths): (Vec<char>, Vec<f32>) = cs[r].iter().copied().unzip();
            let how = spread_for(distribute, f.align == HAlign::Justify, last);
            let xs = spread_line(&chars, &widths, avail_px, how);
            let mut line = div().relative().w(px(avail_px)).h(px(size * 1.25));
            for (i, ch) in chars.iter().enumerate() {
                if *ch == ' ' {
                    continue;
                }
                line = line.child(div().absolute().left(px(xs[i])).top(px(0.0)).child(crate::slant::text(ch.to_string(), italic, name.as_deref())));
            }
            col = col.child(line);
        }
        col.into_any_element()
    }

    /// Rotated text (`textRotation` other than 0, 90, 180 and 255): the characters stand upright
    /// on the slanted line the paper draws (`paper::grid`: the offset along the line turned by
    /// the angle), since gpui cannot turn a glyph. Up-slanting text starts at the cell's lower
    /// left, down-slanting text at its upper left.
    pub(crate) fn rot_block(&self, window: &Window, f: &book::CellFormat, text: &str, h_px: f32, deg: f32) -> Vec<gpui::AnyElement> {
        let size = cell_font_px(f.size_c, self.zoom);
        let (sin, cos) = deg.to_radians().sin_cos();
        let pad = 2.0 * self.zoom;
        let mut d = 0.0f32;
        let (x0, y0) = (pad, if deg > 0.0 { h_px - size * 1.25 - pad } else { pad });
        let mut out = Vec::new();
        for ch in text.chars() {
            let w = self.text_width(window, f, &ch.to_string());
            if ch != ' ' {
                out.push(div().absolute().left(px(x0 + d * cos)).top(px(y0 - d * sin)).child(SharedString::from(ch.to_string())).into_any_element());
            }
            // Upright glyphs on a slant: step far enough that neighbours' boxes do not overlap
            d += (w / cos.abs().max(0.05)).min(size / sin.abs().max(0.05));
        }
        out
    }

    /// The format of a run of rich text over the cell's own
    fn run_format(f: &book::CellFormat, r: &book::RichRun) -> book::CellFormat {
        let mut q = f.clone();
        q.font = r.font.clone().or(q.font);
        q.size_c = r.size_pt.map(|pt| (pt * 100.0) as u32).or(q.size_c);
        q.bold = r.bold.unwrap_or(q.bold);
        q.italic = r.italic.unwrap_or(q.italic);
        q
    }

    /// The characters of a wrapped text with their widths on the screen, and the run of each
    /// (`runs` hold the same text as `text`; none for a cell in one format)
    fn wrap_chars(&self, window: &Window, f: &book::CellFormat, text: &str, runs: &[book::RichRun]) -> Vec<((char, f32), usize)> {
        let mut seen: std::collections::HashMap<(char, usize), f32> = Default::default();
        let mut out = Vec::new();
        let mut put = |t: &str, k: usize, f: &book::CellFormat, small: f32| {
            for c in t.chars() {
                let w = if c == '\n' { 0.0 } else { *seen.entry((c, k)).or_insert_with(|| self.text_width(window, f, &c.to_string()) * small) };
                out.push(((c, w), k));
            }
        };
        if runs.is_empty() {
            put(text, 0, f, 1.0);
        }
        for (k, r) in runs.iter().enumerate() {
            put(&r.text, k, &Self::run_format(f, r), r.vert.map_or(1.0, |v| v.size_and_rise().0));
        }
        out
    }

    /// A wrapped text: the lines break where the paper breaks them (`book::cell_wrap`)
    /// and step by the pitch the paper uses (`paper::grid::masu_hiraki_mm`: Windows Excel steps
    /// the size plus 1.2pt), so a wrapped cell looks as it prints. `runs` are the parts of the
    /// text that have a format of their own.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn wrap_block(&self, window: &Window, f: &book::CellFormat, italic: bool, text: &str, runs: &[book::RichRun], avail_px: f32, is_num: bool) -> gpui::AnyElement {
        let name = self.eff_font(f);
        // The font's own line height (as the paper takes it) with the paper's line step rule
        let pitch_px = self.cell_line_px(f);
        let pitches: Vec<f32> = runs.iter().map(|r| self.cell_line_px(&Self::run_format(f, r))).collect();
        let chars = self.wrap_chars(window, f, text, runs);
        let cs: Vec<(char, f32)> = chars.iter().map(|c| c.0).collect();
        let right = f.align == HAlign::Right || (f.align == HAlign::General && is_num);
        // A little room above the first line: the glyphs of a line box this low touch the cell's top edge
        let mut col = div().flex().flex_col().w(px(avail_px)).flex_none().pt(px(1.0 * self.zoom));
        // (The grid line takes a pixel of the width, as on paper)
        for (r, _) in book::cell_wrap::cell_lines(&cs, avail_px - self.zoom) {
            let mut r = r;
            while r.end > r.start && cs[r.end - 1].0 == ' ' {
                r.end -= 1;
            }
            let pitch = chars[r.clone()].iter().filter_map(|c| pitches.get(c.1)).copied().reduce(f32::max).unwrap_or(pitch_px);
            let mut line = div().w(px(avail_px)).h(px(pitch)).flex_none().whitespace_nowrap().line_height(px(pitch));
            line = match f.align {
                HAlign::Center | HAlign::CenterContinuous => line.flex().flex_row().justify_center(),
                _ if right => line.flex().flex_row().justify_end(),
                _ => line.flex().flex_row(),
            };
            let part = |r: std::ops::Range<usize>| cs[r].iter().map(|c| c.0).collect::<String>();
            if runs.is_empty() {
                col = col.child(line.child(div().flex_none().child(crate::slant::text(part(r), italic, name.as_deref()))));
                continue;
            }
            line = line.items_baseline();
            let mut at = r.start;
            while at < r.end {
                let k = chars[at].1;
                let end = (at..r.end).find(|i| chars[*i].1 != k).unwrap_or(r.end);
                line = line.child(self.run_part(&runs[k], part(at..end), italic, name.as_deref()));
                at = end;
            }
            col = col.child(line);
        }
        col.into_any_element()
    }

    /// Stacked vertical text (`textRotation=255`): each character at the place
    /// `typeset::cellalign::tate_layout` gives, the same as on the paper.
    pub(crate) fn tate_block(&self, f: &book::CellFormat, text: &str, w_px: f32, h_px: f32) -> Vec<gpui::AnyElement> {
        use typeset::cellalign::{Side, tate_layout};
        let k = self.zoom * 96.0 / 72.0; // px per point
        let size_pt = f.size_c.map_or(self.default_pt(), |c| c as f32 / 100.0);
        let h_side = match f.align {
            HAlign::Left => Side::Start,
            HAlign::Right => Side::End,
            _ => Side::Center,
        };
        let v_side = match f.valign {
            book::VAlign::Top => Side::Start,
            book::VAlign::Middle => Side::Center,
            book::VAlign::Bottom => Side::End,
            book::VAlign::Distribute => Side::Spread,
        };
        let sz = size_pt * k;
        tate_layout(text, size_pt, w_px / k, h_px / k, h_side, v_side, f.wrap)
            .into_iter()
            .map(|g| {
                div().absolute().left(px(g.x * k)).top(px(g.y * k)).w(px(sz)).h(px(sz))
                    .flex().items_center().justify_center().text_size(px(sz))
                    .child(SharedString::from(g.ch.to_string()))
                    .into_any_element()
            })
            .collect()
    }

    pub(crate) fn fit_number(&self, window: &Window, f: &book::CellFormat, n: f64, shown: String, col_px: f32) -> String {
        let avail = col_px - 5.0;
        let size = cell_font_px(f.size_c, self.zoom);
        let width = |t: &str| -> f32 { self.text_width(window, f, t) };
        if width(&shown) <= avail {
            return shown;
        }
        if f.number_format.is_none() {
            if let Some(short) = book::hyoujun_no_kouho(n).into_iter().find(|s| width(s) <= avail) {
                return short;
            }
        }
        let named = f.font.clone().or_else(|| self.book.default_font.as_ref().map(|(n, _)| n.clone())).unwrap_or_default();
        let named = if named.is_empty() && book::unnamed_digit_em() > 0.55 { "游ゴシック".to_string() } else { named };
        let one = typeset::font::hash_em_face(&named, f.bold).map(|em| em * size).unwrap_or_else(|| width("#"));
        // The `#` fill the width Excel gives text: the column less 2 pixels on
        // each side, as on paper (`paper::grid::MASU_PAD_MM`)
        "#".repeat(if one > 0.0 { ((col_px - 4.0) / one).floor().max(1.0) as usize } else { 1 })
    }

    /// Registers every face of the families met while drawing (regular, bold,
    /// …, as the writer does), and says whether anything was added
    fn register_fonts(&self, cx: &mut Context<Self>) -> bool {
        let want: Vec<String> = self.fonts_want.borrow_mut().drain(..).collect();
        let mut added = self.fonts_added.borrow_mut();
        let mut bytes = Vec::new();
        for name in want {
            if !added.insert(name.clone()) {
                continue;
            }
            for f in typeset::font::faces(&name) {
                let key = format!("{}#{}", f.path.display(), f.index);
                if added.insert(key) {
                    if let Ok(b) = typeset::font::load(f) {
                        bytes.push(std::borrow::Cow::Owned(b));
                    }
                }
            }
        }
        !bytes.is_empty() && cx.text_system().add_fonts(bytes).is_ok()
    }
}

impl Render for Calc {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The runs of the text of a shape follow what was typed
        self.shape_sync();
        // A page of the advanced settings that was left without Apply keeps nothing
        if self.tab != 0 || self.file_view != 2 {
            ui::filemenu::discard_held();
        }
        self.set_dialog_shift();
        // A format command that a large table refused: the reason is what the status bar says
        if let Some(why) = self.fmt_refusal.take() {
            self.status = why;
        }
        // Only one drop-down stays open: the one opened last wins
        self.popups_settle();
        // The macros dialog's code follows a caret that moved
        if let Some(d) = self.macro_dlg.as_mut() {
            d.settle();
        }
        // **Register the sheet's fonts before drawing with them.** GPUI keeps
        // the answer to a family lookup, a failed one too, and adding fonts
        // later does not clear it; a family asked for before it is added
        // stays on the fallback font. So the fonts the cells and text boxes
        // name are gathered and added first, again whenever the sheet changes
        let key = {
            let sh = self.sheet();
            (self.active, self.edits, sh.cells.len(), sh.shapes.len() + sh.shapes_new.len(),
             self.book.path.clone())
        };
        // The notice for a sheet that has grown long: counted once after an edit
        if self.long_check {
            self.check_long_sheets();
        }
        if self.fonts_key.as_ref() != Some(&key) {
            self.fonts_key = Some(key);
            let names: std::collections::BTreeSet<String> = {
                let sh = self.sheet();
                sh.cells.values().filter_map(|c| c.fmt.font.clone())
                    .chain(sh.data.iter().flat_map(|d| (0..d.cols()).filter_map(|c| d.format(c).and_then(|f| f.font.clone()))))
                    .chain(self.book.default_font.as_ref().map(|(n, _)| n.clone()))
                    .chain(sh.rich_runs.values().flatten().filter_map(|r| r.font.clone()))
                    .chain(sh.shapes.iter().chain(sh.shapes_new.iter())
                        .filter_map(|sp| sp.text_fmt.font.clone()))
                    .collect()
            };
            for n in &names {
                let _ = self.screen_family(n);
            }
        }
        if !self.fonts_want.borrow().is_empty() {
            self.register_fonts(cx);
        }
        // **ボタンの場所の控えを毎回捨てる。** 貯めたままにすると段を移った
        // あとも前の段のボタンが残り、一覧をそこへ出したり、点検の道具が
        // 見当違いの所を押したりする(2026-08-08 一巡点検で踏んだ)
        self.btn_box.borrow_mut().clear();
        // 窓の大きさを控える(見える行数・列数がこれに追従する)
        // A part (Flet's OfficeworkSheet) takes the size of its own grid pane
        let part = self.part.is_some();
        let size_was = (self.view_w_px, self.view_h_px);
        if part {
            self.part_size(window);
            if size_was != (self.view_w_px, self.view_h_px) {
                // The room is known only after a frame is laid out: draw once more
                cx.notify();
            }
        } else {
            self.view_w_px = f32::from(window.viewport_size().width);
            self.view_h_px = f32::from(window.viewport_size().height);
        }
        // The on-screen text size (Ctrl+= / Ctrl+-, View tab). The text and buttons of the
        // ribbon, formula bar, menus, headings and status bar follow it. Separate from the
        // grid zoom
        let us = self.ui_scale;
        if std::env::var_os("JO_SELFTEST").is_some() {
            // 実際に描画が走った証拠を残す(notify だけでは画面は変わらない —
            // これが止まってティックが続くなら、提示(present)の停止)
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            eprintln!("render #{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        }
        // ---- 画面の組み立て(デスクトップ版の形。writer と同じ構成) ----
        // 1段目 = クイックアクセス+ブック名(この行が窓の取っ手)。
        // 表計算の色は緑(デスクトップ版の app 色分けと同じ)。
        // 2段目 = 白地のタブ+現在地の緑の下線。右端に 🔍。
        // 下端 = ステータスバー(シートのタブ+状態の文言+選択の生きた値)
        // 端末を開いた直後は、打鍵が端末へ行くように焦点を移す(1回だけ)
        if self.terminal_focus {
            self.terminal_focus = false;
            if let Some(t) = &self.terminal {
                let h = t.read(cx).focus_handle().clone();
                window.focus(&h, cx);
            }
        }
        // 画面の明暗(インターフェイステーマ)。**セルは白のまま** —
        // 暗くするのは周り(リボン・タブ・ボタン・見出し)だけ
        let dk = self.dark;
        // The colours are Euro-Office's (ui::theme): theme-white, or theme-night in dark mode
        let chrome = ui::theme::chrome(dk, ui::theme::App::Sheet);
        ui::theme::set_dark(dk);
        let th_band = chrome.toolbar;
        let th_fg = chrome.text;
        let th_gray = chrome.text3;
        let th_hover = chrome.hover;
        let th_line = chrome.divider;
        let th_head = chrome.cell_title_bg;
        let title = self
            .shown_path()
            .and_then(|q| q.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| ui::t!("untitled_workbook").into());
        let title = if self.damaged_now().is_some() { ui::tf!("damaged_title", title).to_string() } else { title };
        // The title row is the shared one (ui::winbar); the shell draws the window buttons.
        let top = ui::winbar::title_row(
            &[("save", "save"), ("pdf", "print"), ("undo", "undo"), ("redo", "redo")],
            &title, self.dirty, "", &chrome, us, cx,
            |this: &mut Calc, id, cx| {
                // The print icon opens the File > Print page, as in Euro-Office
                if id == "pdf" {
                    this.print_open();
                } else {
                    this.run_cmd(id, cx);
                }
                cx.notify()
            },
            (!ui::winbar::shell_has_controls()).then(|| {
                Box::new(|this: &mut Calc, _w: &mut Window, cx: &mut Context<Calc>| this.request_quit(cx)) as _
            }),
        );

        // ピボットテーブル・表のデザインは**文脈タブ**(本家 Toolbar.js の
        // _state.inpivot / intabledesign と同じ) — カーソルがピボット/
        // テーブルの上にあるときだけタブ行に現れる。常設にしない
        let on_pivot = self.pivot_at(self.cursor).is_some();
        let in_table = self.sheet().tables.iter().any(|t| t.contains(self.cursor));
        // タブは名前でなく中身の id で見分ける(名前は言語で変わる)。
        // 見分けは `ctx_tab_hidden_with` に1本 — キーヒントの札も同じ物を
        // 使う(別々に書くと、隠れた段に札が配られてずれる)
        // 押せるボタンが1つも無い段(文章だけの段)も、文脈タブと同じく隠す
        // (リボンは1つ。2026-09-04)
        // A tab that holds only the user's Python buttons (a tab made by the
        // ribbon settings file) stays shown
        let ctx_hidden = |i: usize| {
            let tb = &ribbon::calc_tabs()[i];
            Calc::ctx_tab_hidden_with(tb, on_pivot, in_table)
                || (!tb.cmds.iter().any(|c| c.ready && Calc::HANDLED.contains(&c.id))
                    && ribbon::user_cmds_for(ribbon::App::Calc, i).is_empty())
        };
        // A part with a ribbon has no File tab
        let part_ribbon = part && self.part_ribbon();
        self.part_leave_file_tab();
        // When the context of the open tab is gone, go back to the tab before it (as Euro-Office does)
        if ctx_hidden(self.tab) {
            self.tab = if ctx_hidden(self.prev_tab) {
                1 // ホーム
            } else {
                self.prev_tab
            };
        }
        // ---- Alt のキーヒントの札(2026-08-13、台帳の残件⑤) ----
        // **札はタブとボタンの中に描く。** 座標を控えて上に重ねる手もあるが、
        // `btn_box` は描き始めに空にする(前の段の場所が残らないように)ので、
        // 描いている最中は読めない。中に入れれば座標の計算も要らない
        let (mut hint_tab, mut hint_cmd) = (
            std::collections::HashMap::<usize, String>::new(),
            std::collections::HashMap::<&'static str, String>::new(),
        );
        for (h, to) in self.hint_targets() {
            match to {
                HintTo::Tab(i) => hint_tab.insert(i, h),
                HintTo::Cmd(id) => hint_cmd.insert(id, h),
            };
        }
        // 札の見た目(黒地に白。名札と同じ)
        let badge = move |h: &str, us: f32| {
            // 右肩に。**上へはみ出さない**(段の札が上のタブの行に掛かって読めない)
            div().absolute().top(px(0.0)).right(px(-2.0))
                .px_0p5().rounded_sm()
                .bg(rgb(0x2B2F33)).text_color(rgb(0xF2F5F7))
                .text_size(px(us * 9.5))
                .child(SharedString::from(h.to_string()))
        };
        // 小窓(…)が開いている間はリボン全体 — タブの切替も — を無効にする。
        // 一覧(▾)は外を押せば閉じる作りなので対象外
        let dlg_open = self.dialog_open();
        // ---- リボンのタブの行(実装は ui::tabrow に1本。統合の段6の後半)----
        let tabs = ui::tabrow::build(
            cx,
            ui::tabrow::Side::Sheet,
            self.tab,
            us,
            dlg_open,
            ui::tabrow::Look {
                row_bg: chrome.header_bg,
                tab_on_bg: chrome.tab_on,
                grey: th_gray,
                on_fg: chrome.text,
                idle_fg: th_fg,
                hover_fg: chrome.text,
                find_fg: chrome.text2,
                // Euro-Office draws the Table Design label like the other tabs
                ctx_fg: th_fg,
                ctx_bg: chrome.header_bg,
            },
            self.btn_box.clone(),
            // The File tab is left out of a part's tab row
            |i| ctx_hidden(i) || (part_ribbon && i == 0),
            |i| {
                // 文脈タブ(ピボット・表のデザイン)は色を付けて目に留める —
                // 出たり消えたりする物は、出た瞬間に分からないと意味がない
                ribbon::calc_tabs()[i]
                    .cmds
                    .iter()
                    .any(|c| c.id == "pivot-layout" || c.id == "td-header")
            },
            |i| hint_tab.get(&i).cloned(),
            |this: &mut Calc, i, cx| {
                // タブ切替でも開いている一覧は畳む(他を押したら閉じる)
                this.close_menus();
                if this.tab != 0 {
                    this.prev_tab = this.tab;
                }
                // A collapsed ribbon opens when its tab is pressed
                let reopen = !this.show_toolbar && i != 0 && !(this.tab == i && this.tb_peek);
                this.tab = i;
                this.tb_peek = reopen;
                cx.notify()
            },
            |this: &mut Calc, cx| {
                this.close_menus();
                this.run_cmd("replace", cx);
                cx.notify()
            },
        );

        // リボンのボタン: 本家のデスクトップ版の一段の絵ボタン(writer の写し)。
        // 主要なボタンは名札つきの大ボタン、他は絵だけ(乗ると名前が下のステータス
        // バーへ)。絵の無いボタンは小さな文字のボタン。ホームだけ2段(ボタンが多い)
        const LARGE: &[&str] = &[
            "instable", "insimage-c", "insshape",
            "inschart",
            "autosum", "recent", "cell-format",
            "pagemargins", "pageorient", "pagesize",
            "printarea", "macros",
            "data-from-text", "custom-sort",
            "setfilter", "python",
            "subtotal", "group",
            "pivot-insert",
            "td-header", "td-total",
            "coauth-mode", "co-addcomment",
            "co-chat", "co-history",
            "prot-encrypt", "prot-sign", "prot-doc",
            "freeze", "pen", "highlighter",
            "eraser",
            // The large buttons of Euro-Office's other tabs (2026-11-25)
            "add-pivot", "inscheckbox",
            "insrecommend", "inssparkline",
            "ins-comment", "inshyperlink",
            "insslicer", "instext",
            "editheader",
            "insequation", "inssymbol",
            "pagebreak", "printtitles",
            "rtl-sheet", "img-movefrwd",
            "img-movebkwd", "img-align",
            "img-group", "shapes-merge",
            "colorschemas", "additional-formula",
            "recent", "btn-finance", "btn-logic",
            "text", "datetime", "lookup",
            "math", "more",
            "named-range-huge", "watch-window",
            "calculate", "data-external-links",
            "text-column", "rem-duplicates",
            "data-validation", "goal-seek",
            "ungroup", "sheet-view",
            "view-normal", "view-pagebreak",
            "theme", "darkmode", "insertimage", "select-tool",
            "protect-workbook", "protect-sheet",
            "protect-range", "scale",
        ];
        // The tabs after Home, laid out as Euro-Office's spreadsheet editor lays them
        // out (its Toolbar.template and tab views). "‖" is a separator, "[" and "]"
        // hold the small buttons that stand over each other, "+id" is a small button
        // with its caption, and any other id is a large button when it has a caption
        // in BIG above. Buttons of the tab that the table does not name come last
        const TAB_ROWS: &[(&str, &[&str])] = &[
            ("Insert", &[
                "pivot-insert", "instable", "large-table", "‖", "insimage", "insshape",
                "inscheckbox", "‖", "insrecommend", "inschart", "inssparkline",
                "‖", "co-addcomment", "inshyperlink", "‖", "insslicer",
                "‖", "instext", "edit-header", "‖", "insequation", "inssymbol",
            ]),
            ("Draw", &["draw-select", "‖", "pen", "highlighter", "eraser"]),
            ("Layout", &[
                "pagemargins", "pageorient", "pagesize", "printarea", "pagebreak",
                "edit-header", "scale", "printtitles",
                "‖", "rtl-sheet", "‖", "[", "+print-gridlines", "+print-headings", "]",
                "‖", "img-movefrwd", "img-movebkwd", "img-align", "img-group",
                "shapes-merge", "‖", "colorschemas",
                // Buttons of this program that Euro-Office does not have
                "§", "[", "+fit-pages", "+printarea-add", "]", "[", "+show-breaks", "]",
            ]),
            ("Formula", &[
                "insert-function", "‖", "sum", "fn-recent", "fn-financial", "fn-logical",
                "fn-text", "fn-datetime", "fn-lookup", "fn-math", "fn-more",
                "‖", "defname",
                "‖", "[", "+trace-prec", "+trace-dep", "]",
                "[", "+remove-arrows", "+show-formulas", "]",
                "watch", "‖", "calc-mode",
            ]),
            ("Data", &[
                "data-from-text", "‖", "data-external-links", "‖",
                "[", "setfilter", "clear-filter", "]", "[", "sort-asc", "sort-desc", "]",
                "‖", "custom-sort", "‖", "text-column", "rem-duplicates", "data-validation",
                "‖", "goal-seek", "‖", "group", "ungroup",
                // Buttons of this program that Euro-Office does not have
                "§", "[", "+dv-mark", "]", "[", "+show-details", "+hide-details", "]", "subtotal",
            ]),
            ("Collaboration", &[
                "coauth-mode", "‖", "co-addcomment", "[", "co-delcomment", "co-showcomment", "]",
                "‖", "co-chat", "‖", "co-history",
                // Buttons of this program that Euro-Office does not have
                "§", "+track-changes",
            ]),
            ("Protection", &[
                "prot-encrypt", "prot-sign", "‖", "prot-book", "prot-doc", "prot-range",
                "‖", "[", "+cell-lock", "+cell-hide-formula", "]",
                // Buttons of this program that Euro-Office does not have
                "§", "[", "+prot-allow", "+read-only-rec", "]", "[", "+recover", "+recover-every", "]",
            ]),
            ("View", &[
                "sheet-view", "‖", "view-normal", "view-pagebreak", "‖",
                "zoom-in",
                "‖", "darkmode", "‖", "freeze",
                "‖", "[", "+formula-bar", "+show-headings", "]",
                "[", "+show-gridlines", "+show-zeros", "]",
                "‖", "[", "+show-toolbar", "]", "[", "+show-left", "+show-right", "]",
                // Buttons of this program that Euro-Office does not have
                "‖", "macros", "[", "+macros-record", "+macros-pause", "]",
                "§", "[", "+split", "]", "[", "ui-bigger", "ui-smaller", "]", "terminal",
            ]),
        ];
        let th_cmd_border = th_line;
        let mut cmds = div().flex().flex_col().gap_0p5()
            .px_3().py_1().bg(th_band);
        // 静的な表のボタン + **利用者が置いたマクロ**(~/.config/aiseed-office/ribbon)。
        // 段は ja の名前で照合する(表の内部の照合が ja なのと同じ)
        let items: Vec<&ribbon::Cmd> = ribbon::calc_tabs()[self.tab]
            .cmds
            .iter()
            .chain(ribbon::user_cmds_for(ribbon::App::Calc, self.tab))
            .collect();
        let items = &items[..];
        // 今のセルの書体と大きさ(ホームの欄に出す — 本家はコンボボックスで
        // **今の値が見える**。slot-field-fontname/fontsize)
        let on_large = self.sheet().data.is_some();
        // With a shape selected the buttons and boxes show the look of its text
        let cur_fmt = self
            .shape_look_peek()
            .or_else(|| self.shown_cell(self.cursor).map(|c| c.fmt.clone()))
            .unwrap_or_default();
        let cur_font: SharedString = self.eff_font(&cur_fmt)
            .unwrap_or_else(|| "Noto Sans JP".into()).into();
        let cur_numfmt: SharedString = self.numfmt_label().into();
        // While the font or size list is open, the field shows what is typed into it
        // (Euro-Office's list has no filter box: the field itself is the edit box)
        let typed = |kind: &str| -> Option<SharedString> {
            (self.pick.is_some() && self.pick_kind == kind)
                .then(|| self.pick_filter.as_ref().map(|e| e.text().to_string()))
                .flatten()
                .filter(|t| !t.is_empty())
                .map(Into::into)
        };
        let cur_font = typed("font").unwrap_or(cur_font);
        let cur_size: SharedString = {
            let pt = cur_fmt.size_c.map(|c| c as f32 / 100.0).unwrap_or(self.default_pt());
            if (pt - pt.round()).abs() < 0.05 {
                format!("{}", pt.round() as u32).into()
            } else {
                format!("{pt:.1}").into()
            }
        };
        let cur_size = typed("size").unwrap_or(cur_size);
        // Builds one button (a large button with a label / icon only / a small text button).
        // Used both by the paired layout on Home and by the single row on the other tabs.
        // ボタンの印は3値: ▾=一覧が真下に開く / …=小窓が開く / 無印=すぐ効く。
        // id からの導出(リボンの表は触らない)— 開かない物に開く印を出さない
        let marker_of = |id: &'static str| -> Option<&'static str> {
            // The buttons that open an existing menu through `cid` below carry the arrow too
            if Calc::MENU_IDS.contains(&id)
                || matches!(id, "fill-num" | "direction" | "cell-format" | "defname"
                    | "pagemargins" | "pageorient" | "pagesize" | "printarea" | "inschart")
            {
                Some("▾")
            } else if Calc::DIALOG_IDS.contains(&id) {
                Some("…")
            } else {
                None
            }
        };
        // 押せるボタンは、描くときに**自分の場所を控える**。一覧をその
        // ボタンの真下に出すのに要る(pop_under)。リボンの一巡点検
        // (tools/ribbon_sweep.py)もここを rpc 経由で読む
        let boxes = self.btn_box.clone();
        let mark = move |id: &'static str| {
            let rec = boxes.clone();
            gpui::canvas(move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                rec.borrow_mut().insert(id, (
                    f32::from(b.origin.x), f32::from(b.origin.y),
                    f32::from(b.size.width), f32::from(b.size.height),
                ));
            }, |_, _: (), _, _| {}).absolute().top(px(0.0)).left(px(0.0)).size_full()
        };
        let rec_on = self.rec.is_some();
        let rec_paused = self.rec_paused;
        // The Insert tab calls the comment button "Comment"; the Collaboration tab "Add comment"
        let on_insert_tab = ribbon::skeleton()[self.tab].name == "Insert";
        // Euro-Office locks these buttons while a cell is being edited (Common.enumLock.editCell
        // in the lock lists of spreadsheeteditor Toolbar.js)
        let cell_editing = self.editing() || self.edit_armed;
        const EDIT_LOCKED: &[&str] = &[
            "copystyle", "fillparag", "borders", "top", "middle", "bottom", "wrap", "text-orient",
            "phonetic-show", "phonetic-edit", "align-left", "align-center", "align-right", "align-just", "merge", "direction",
            "sort-desc", "sort-asc", "setfilter", "clear-filter", "format", "currency", "percents",
            "comma", "digit-dec", "digit-inc", "cell-ins", "cell-del", "cell-format", "condformat",
            "table-tpl", "cell-styles", "instable", "large-table", "insimage", "insshape", "inscheckbox",
            "insrecommend", "inschart", "inssparkline", "co-addcomment", "inshyperlink", "insslicer",
            "instext", "insequation", "colorschemas", "pageorient", "pagemargins", "pagesize",
            "printarea", "pagebreak", "scale", "printtitles", "rtl-sheet",
        ];
        // Whether the button that mk_btn_ex built last is a large one
        let last_large = std::cell::Cell::new(false);
        let mk_btn_ex = |cmd: &ribbon::Cmd, cap: bool, small: bool, cx: &mut Context<Self>| -> (gpui::AnyElement, f32) {
            last_large.set(false);
            // The record button becomes Stop while recording, and the pause
            // button becomes Resume while paused (Euro-Office: updateMacroState)
            let (label, icon) = match cmd.id {
                // The main part of the button applies the kind used last and shows its picture
                "subscript" if self.last_vert == "super" => (ui::t!("superscript"), "superscript"),
                "macros-record" if rec_on => (ui::t!("macro_view_stop"), "macros-stop"),
                "macros-record" => (ui::t!("macro_view_record"), cmd.icon),
                "macros-pause" if rec_paused => (ui::t!("macro_view_resume"), cmd.icon),
                _ => (cmd.label, cmd.icon),
            };
            // The large Format button opens its menu; "cell-format" itself is the dialog
            let cid = match cmd.id {
                "cell-format" => "format-menu",
                // Euro-Office's Fill and text direction buttons open a menu
                "fill-num" => "fill-menu",
                "direction" => "dir-menu",
                "pagemargins" => "margins-menu",
                "pageorient" => "orient-menu",
                "pagesize" => "size-menu",
                "printarea" => "area-menu",
                "inschart" => "chart-menu",
                // Euro-Office's Named ranges button opens a list of three entries
                "defname" => "names-menu",
                other => other,
            };
            // The element key must be unique in the row, not the icon name: two buttons
            // with the same icon would lose the press of the later one
            let key = SharedString::from(format!(
                "h-{}",
                if cmd.id.is_empty() { cmd.label } else { cmd.id }
            ));
            // The button whose list is open shows its caret turned up (the split button's
            // arrow opens `am`, the colour buttons' main part applies the last colour)
            let opens = |a: &str| self.open_btn == Some(a);
            let open_here = self.list_open()
                && (opens(cid)
                    || match cmd.id {
                        "paste" => opens("paste-menu"),
                        "sum" => opens("sum-menu"),
                        "phonetic-show" => opens("phonetic-menu"),
                        _ => false,
                    });
            ui::ribbonw::set_open_menu(open_here.then(|| key.to_string()));
            let hoverable = cx.listener(move |this: &mut Calc, on: &bool, _, cx| {
                if *on {
                    this.hover_hint = Some(label);
                } else if this.hover_hint == Some(label) {
                    this.hover_hint = None;
                }
                cx.notify()
            });
            // Font name, font size and number format are combo boxes that show the value
            // of the current cell (Euro-Office: slot-field-fontname, -fontsize, slot-btn-format)
            if matches!(cmd.id, "fontname" | "fontsize" | "format") {
                let (w, val) = match cmd.id {
                    "fontname" => (ui::ribbonw::FONT_NAME_W, cur_font.clone()),
                    "fontsize" => (ui::ribbonw::FONT_SIZE_W, cur_size.clone()),
                    _ => (ui::ribbonw::NUMBER_FORMAT_W, cur_numfmt.clone()),
                };
                let el = div().id(gpui::ElementId::Name(key.clone()))
                    .relative().w(px(us * w)).flex_none()
                    .child(ui::controls::combo(
                        SharedString::from(format!("{key}-combo")), val,
                        // The number format box has the focus border while its list is open
                        // (Euro-Office); the font boxes get theirs from the combo itself
                        open_here && cmd.id == "format",
                        !(cell_editing && cmd.id == "format"), &chrome, us, cx,
                        move |this: &mut Calc, cx| this.run_from_ribbon(cid, 0.0, cx),
                    ))
                    .child(mark(cid))
                    .children(hint_cmd.get(cid).map(|h| badge(h, us)))
                    .on_hover(hoverable)
                    .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), us)).into())
                    .tooltip_show_delay(std::time::Duration::from_millis(150));
                return (el.into_any_element(), us * w);
            }
            // The View tab's switches are check boxes (Euro-Office: Formula bar, Headings,
            // Gridlines, Zeros, Toolbar, Status bar, Left and Right panel)
            if cap && matches!(cmd.id, "formula-bar" | "show-toolbar" | "print-gridlines" | "print-headings" | "cell-lock" | "cell-hide-formula" | "show-headings" | "show-gridlines" | "show-zeros"
                | "show-left" | "show-right")
            {
                let on = self.is_on(cmd.id);
                let usable = cmd.ready && Calc::HANDLED.contains(&cmd.id);
                let label = eo_caption(cmd.id).unwrap_or(label);
                let el = ui::ribbonw::check_box(key, label, on, !usable, &chrome, us, cx,
                    move |this: &mut Calc, _on, cx| this.run_from_ribbon(cid, 0.0, cx))
                    .relative()
                    .child(mark(cid))
                    .children(hint_cmd.get(cid).map(|h| badge(h, us)));
                // The box, its gap and the caption
                let w = us * (16.0 + 10.0) + ui::ribbonw::text_width(label, ui::ribbonw::TEXT) * us;
                return (div().flex_none().w(px(w)).child(el).into_any_element(), w);
            }
            let has_icon = ui::icons::find(icon).is_some();
            let large = !small && !cap && has_icon && LARGE.contains(&icon);
            last_large.set(large);
            // A button the situation gives no meaning stays dimmed but presses (the command
            // explains why it refuses); one the screen cannot run is dead
            // Euro-Office dims Merge and Table while the selection is inside a table
            // (Toolbar.js: ruleMerge, formatTableInfo !== null)
            let in_table = matches!(cmd.id, "merge" | "instable") && {
                let c = self.cursor;
                self.sheet().tables.iter().any(|t| (t.a.row..=t.b.row).contains(&c.row) && (t.a.col..=t.b.col).contains(&c.col))
            };
            let locked = (on_pivot && Calc::PIVOT_LOCKED.contains(&cmd.id))
                || (on_large && Calc::large_locked(cmd.id))
                || in_table
                || !self.can_press(cmd.id)
                // Pause is for a recording that is going on
                || (cmd.id == "macros-pause" && !rec_on);
            let usable = cmd.ready && Calc::HANDLED.contains(&cmd.id)
                && !(cell_editing && EDIT_LOCKED.contains(&cmd.id));
            // A toggle stays pressed while it is on; the record button too while recording
            let on_of = (cmd.kind == ribbon::Kind::Toggle && self.is_on(cmd.id))
                || (cmd.id == "macros-record" && rec_on)
                // The View tab's Normal and Page Break Preview buttons: the one in effect is pressed
                || (cmd.id == "view-normal" && !self.page_preview)
                || (cmd.id == "view-pagebreak" && self.page_preview)
                // Merge stays pressed while the cursor is in a merged range (Euro-Office)
                || (cmd.id == "merge" && self.merge_of(self.cursor).is_some())
                || Calc::fmt_is_on(cmd.id, &cur_fmt);
            let menu = marker_of(cmd.id) == Some("▾");
            let st = ui::ribbonw::State { on: on_of, disabled: !usable };
            let press = move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon(cid, 0.0, cx);
            // Paste and AutoSum are split buttons: the icon acts, the arrow opens the list
            let split_menu = match cmd.id {
                "paste" => Some("paste-menu"),
                "sum" => Some("sum-menu"),
                // The phonetic guide button shows or hides; the arrow lists show/hide, edit and
                // the settings window (Excel)
                "phonetic-show" => Some("phonetic-menu"),
                // The font colour and fill colour buttons apply the last colour; the arrow
                // opens the palette. They carry a bar of that colour (Euro-Office)
                "fontcolor" | "fillparag" => Some(cid),
                // Merge, Borders and Currency act at once; the arrow opens the list
                "merge" | "borders" | "currency" | "subscript" => Some(cid),
                _ => None,
            };
            let bar = match cmd.id {
                "fontcolor" => Some(self.last_font_color.as_deref()),
                "fillparag" => Some(self.last_fill_color.as_deref()),
                _ => None,
            }
            .map(|h| h.and_then(|h| u32::from_str_radix(h, 16).ok()).map(gpui::rgb).unwrap_or(gpui::rgba(0)));
            let main_id = match cmd.id {
                "fontcolor" => "fontcolor-now",
                "fillparag" => "fillparag-now",
                "merge" => "merge-now",
                "borders" => "borders-now",
                "currency" => "currency-now",
                "subscript" => "subscript-now",
                _ => cid,
            };
            let press = move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon(main_id, 0.0, cx);
            let (b, w) = if cmd.id == "remove-arrows" && cap && has_icon {
                // Euro-Office's captioned split button: the main part removes all arrows, the
                // arrow part opens the list of the three kinds
                let arrow = move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon("remove-arrows", 0.0, cx);
                let lab = eo_caption(cmd.id).unwrap_or(label);
                (
                    ui::ribbonw::split_button_caption(key, icon, lab, st, &chrome, us, cx,
                        move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon("remove-arrows-now", 0.0, cx), arrow),
                    ui::ribbonw::split_caption_width(lab, us),
                )
            } else if let (Some(am), true) = (split_menu, has_icon && !large) {
                let arrow = move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon(am, 0.0, cx);
                (
                    ui::ribbonw::split_button_bar(key, icon, bar, st, &chrome, us, cx, press, arrow),
                    ui::ribbonw::small_width(true, None, true, us),
                )
            } else if large {
                // Euro-Office captions the Format button "Format", not "Format cells"
                let label = if cmd.id == "cell-format" {
                    ui::t!("ctx_clear_format")
                } else if cmd.id == "co-addcomment" && on_insert_tab {
                    ui::t!("cap_comment")
                } else {
                    eo_caption(cmd.id).unwrap_or(label)
                };
                // Euro-Office breaks a caption with a space in it (Watch Window) over two lines
                // The Page Break Preview caption breaks at its last space (改ページ / プレビュー)
                let shown: SharedString = if cmd.id == "watch" {
                    label.replace(' ', "\n").into()
                } else if cmd.id == "view-pagebreak" {
                    match label.rsplit_once(' ') {
                        Some((a, b)) => format!("{a}\n{b}").into(),
                        None => label.into(),
                    }
                } else {
                    label.into()
                };
                let widest = shown.split('\n').max_by_key(|l| l.chars().count()).unwrap_or("");
                let w = ui::ribbonw::large_width(widest, us);
                (ui::ribbonw::large_button(key, icon, &shown, menu, st, w, &chrome, us, cx, press), w)
            } else {
                // A caption goes beside the icon when asked for, and a button with no icon
                // in the set is its caption
                let lab = (cap || !has_icon).then(|| eo_caption(cmd.id).unwrap_or(label));
                (
                    ui::ribbonw::small_button(key, has_icon.then_some(icon), lab, menu, st, &chrome, us, cx, press),
                    ui::ribbonw::small_width(has_icon, lab, menu, us),
                )
            };
            let b = b
                .relative()
                .child(mark(cid))
                .children(hint_cmd.get(cid).map(|h| badge(h, us)))
                .when(usable && locked, |d| d.opacity(chrome.disabled_opacity))
                .on_hover(hoverable)
                .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), us)).into())
                .tooltip_show_delay(std::time::Duration::from_millis(150));
            (b.into_any_element(), w)
        };
        let mk_btn_cap = |cmd: &ribbon::Cmd, cap: bool, cx: &mut Context<Self>| mk_btn_ex(cmd, cap, false, cx);
        let mk_btn = |cmd: &ribbon::Cmd, cx: &mut Context<Self>| mk_btn_cap(cmd, false, cx);
        // Euro-Office's static panel: Copy and Cut over Paste and Format painter stand at the
        // left of every tab but Home (which has the same group in its own table)
        let clip_group = |cx: &mut Context<Self>| -> Option<ui::ribbonw::Group> {
            let find = |id: &str| ribbon::calc_tabs().iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == id);
            let rows: Vec<Vec<(gpui::AnyElement, f32)>> = [["copy", "cut"], ["paste", "copystyle"]]
                .iter()
                .map(|ids| ids.iter().filter_map(|id| find(id)).map(|c| mk_btn_ex(c, false, true, cx)).collect())
                .collect();
            if rows.iter().any(|r| r.len() != 2) {
                return None;
            }
            let col_w: Vec<f32> = (0..2).map(|i| rows.iter().map(|r| r[i].1).fold(0.0, f32::max)).collect();
            let mut col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP));
            let cw = col_w.iter().sum::<f32>() + us * 10.0;
            for r in rows {
                let mut row = div().flex().flex_row().items_center().gap(px(us * 10.0)).h(px(us * ui::ribbonw::SMALL_H));
                for (i, (el, _)) in r.into_iter().enumerate() {
                    row = row.child(div().w(px(col_w[i])).flex_none().flex().justify_start().child(el));
                }
                col = col.child(row);
            }
            let line_w = us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD);
            let el = div().flex().flex_row().items_center().child(col).child(ui::ribbonw::group_gap(&chrome, us));
            Some(ui::ribbonw::Group { el: el.into_any_element(), width: cw + line_w })
        };
        if ribbon::skeleton()[self.tab].name == "Home" {
            // Euro-Office's Home tab (Toolbar.template, data-tab="home"): every group is two
            // rows of small buttons, the Format button is large, and the cell styles
            // gallery stands before Replace and Select all. The groups go to the shared
            // card, and those that do not fit move into its "more" panel
            enum HG {
                Pair(&'static [&'static str], &'static [&'static str]),
                Large(&'static str),
                Styles,
            }
            const HOME_GROUPS: &[HG] = &[
                HG::Pair(&["copy", "cut"], &["paste", "copystyle"]),
                HG::Pair(
                    &["fontname", "fontsize", "incfont", "decfont", "changecase", "phonetic-show"],
                    &["bold", "italic", "underline", "strikeout", "subscript", "fontcolor",
                      "fillparag", "borders"],
                ),
                HG::Pair(
                    &["top", "middle", "bottom", "wrap", "text-orient"],
                    &["align-left", "align-center", "align-right", "align-just", "align-dist",
                      "merge", "direction"],
                ),
                HG::Pair(&["sum", "fill-num"], &["defname", "clear"]),
                HG::Pair(&["sort-asc", "sort-desc"], &["setfilter", "clear-filter"]),
                HG::Pair(&["format"], &["currency", "percents", "comma", "digit-dec", "digit-inc"]),
                HG::Pair(&["cell-ins"], &["cell-del"]),
                HG::Large("cell-format"),
                HG::Pair(&["condformat"], &["table-tpl"]),
                HG::Styles,
                HG::Pair(&["replace"], &["selectall"]),
            ];
            // Buttons the Home table has and Euro-Office's Home tab does not
            const NOT_ON_HOME: &[&str] = &["cell-styles"];
            // Large buttons lose their captions from the right before groups go to the more
            // panel (Euro-Office's narrow steps); the closure only builds, it changes nothing
            let avail = self.ribbon_room_w() - us * 32.0 + us * ui::ribbonw::TRAIL_W;
            let groups = ui::ribbonw::build_fitting(avail, || {
            let mut used: std::collections::HashSet<&str> = NOT_ON_HOME.iter().copied().collect();
            let mut groups: Vec<ui::ribbonw::Group> = Vec::new();
            let line_w = us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD);
            let btn_gap = us * ui::ribbonw::BTN_GAP;
            for g in HOME_GROUPS {
                match g {
                    HG::Pair(topr, botr) => {
                        let mut col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP));
                        let mut any = false;
                        // Build the two rows first: Euro-Office lines the Clipboard group up
                        // in columns (Copy above Paste, Cut above Format painter), each
                        // centred in the wider of the two
                        let mut rows: Vec<Vec<(gpui::AnyElement, f32)>> = Vec::new();
                        for ids in [*topr, *botr] {
                            let mut r = Vec::new();
                            for id in ids {
                                if let Some(cmd) = items.iter().find(|c| c.id == *id) {
                                    used.insert(cmd.id);
                                    r.push(mk_btn_ex(cmd, false, true, cx));
                                    any = true;
                                }
                            }
                            rows.push(r);
                        }
                        let by_column = topr.first() == Some(&"copy") && rows.iter().all(|r| r.len() == 2);
                        // Euro-Office's slot widths (toolbar.less `.btn-slot`): a plain button
                        // 24 px, a split button 40, `split-small` 30, `split-large` 41; slots
                        // stand side by side with no gap. The font group keeps the margin
                        // that `.font-attr` gives (4 px, 2 px after a split button)
                        let slot_rows = topr.first() == Some(&"top")
                            || topr.first() == Some(&"format")
                            || by_column;
                        let slot_w = |id: &str, w: f32| -> f32 {
                            us * match id {
                                "top" | "middle" | "bottom" | "wrap" | "align-left" | "align-center"
                                | "align-right" | "align-just" | "align-dist" | "percents" | "comma" | "digit-dec" => 30.0,
                                "currency" => 41.0,
                                _ => return w,
                            }
                        };
                        let col_w: Vec<f32> = if by_column {
                            (0..2).map(|i| rows.iter().map(|r| r[i].1).fold(0.0, f32::max)).collect()
                        } else {
                            Vec::new()
                        };
                        let mut cw = 0.0f32;
                        for (ri, r) in rows.into_iter().enumerate() {
                            let ids = if ri == 0 { *topr } else { *botr };
                            let gap = if by_column { us * 10.0 } else if slot_rows { 0.0 } else { btn_gap };
                            let mut row = div().flex().flex_row().items_center().gap(px(gap))
                                .h(px(us * ui::ribbonw::SMALL_H));
                            let (mut rw, mut n) = (0.0f32, 0usize);
                            // The ids that were found stand in the order of the row
                            let found: Vec<&str> = ids.iter().copied()
                                .filter(|id| items.iter().any(|c| c.id == *id)).collect();
                            for (i, (el, w)) in r.into_iter().enumerate() {
                                let sw = if by_column { col_w[i] } else if slot_rows {
                                    slot_w(found.get(i).copied().unwrap_or(""), w)
                                } else { w };
                                if by_column || slot_rows {
                                    // The button stands at the left of its slot
                                    row = row.child(div().w(px(sw)).flex_none().flex().justify_start().child(el));
                                } else {
                                    row = row.child(el);
                                }
                                rw += sw + if n > 0 { gap } else { 0.0 };
                                n += 1;
                            }
                            cw = cw.max(rw);
                            col = col.child(row);
                        }
                        if any {
                            let el = div().flex().flex_row().items_center().child(col)
                                .child(ui::ribbonw::group_gap(&chrome, us));
                            groups.push(ui::ribbonw::Group { el: el.into_any_element(), width: cw + line_w });
                        }
                    }
                    HG::Large(id) => {
                        if let Some(cmd) = items.iter().find(|c| c.id == *id) {
                            used.insert(cmd.id);
                            let (el, w) = mk_btn_ex(cmd, false, false, cx);
                            let el = div().flex().flex_row().items_center().child(el)
                                .child(ui::ribbonw::group_gap_pad(&chrome, us, ui::ribbonw::GROUP_PAD_LARGE));
                            groups.push(ui::ribbonw::Group {
                                el: el.into_any_element(),
                                width: w + us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD_LARGE),
                            });
                        }
                    }
                    HG::Styles => {
                        let (el, w) = self.cell_styles_gallery(&chrome, us, cx);
                        let el = div().flex().flex_row().items_center().child(el)
                            .child(ui::ribbonw::group_gap(&chrome, us));
                        groups.push(ui::ribbonw::Group { el: el.into_any_element(), width: w + line_w });
                    }
                }
            }
            // Buttons that the groups above do not name (the user's own buttons too) are
            // never dropped silently: they stand last
            let rest: Vec<&ribbon::Cmd> = items.iter().copied()
                .filter(|c| !used.contains(c.id))
                .filter(|c| c.id.starts_with(ribbon::USER_PREFIX) || Calc::HANDLED.contains(&c.id))
                .collect();
            if !rest.is_empty() {
                let half = rest.len().div_ceil(2);
                let mut col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP));
                let mut cw = 0.0f32;
                for chunk in rest.chunks(half.max(1)) {
                    let mut r = div().flex().flex_row().items_center().gap(px(btn_gap))
                        .h(px(us * ui::ribbonw::SMALL_H));
                    let mut rw = 0.0f32;
                    for (n, cmd) in chunk.iter().enumerate() {
                        let (el, w) = mk_btn_ex(cmd, false, true, cx);
                        r = r.child(el);
                        rw += w + if n > 0 { btn_gap } else { 0.0 };
                    }
                    cw = cw.max(rw);
                    col = col.child(r);
                }
                groups.push(ui::ribbonw::Group { el: col.into_any_element(), width: cw + line_w });
            }
            groups
            });
            cmds = cmds.child(ui::ribbonw::card("ribbon", groups, avail, self.more_open, &chrome, us, cx,
                |this: &mut Calc, open, _cx| this.more_open = open));
        } else if let Some((_, toks)) =
            TAB_ROWS.iter().find(|(n, _)| *n == ribbon::skeleton()[self.tab].name)
        {
            // Groups end at each separator; they go to the shared card, and those that do
            // not fit move into its "more" panel. A group's width is the sum of its buttons'
            let avail = self.ribbon_room_w() - us * 32.0 + us * ui::ribbonw::TRAIL_W;
            // "§" in a table row ends the buttons Euro-Office has: the buttons after it are
            // this program's own and give way first (they go to the more panel before any
            // Euro-Office group loses its caption)
            let (main_toks, extra_toks): (&[&'static str], &[&'static str]) =
                match toks.iter().position(|t| *t == "§") {
                    Some(i) => (&toks[..i], &toks[i + 1..]),
                    None => (toks, &[]),
                };
            let used: std::cell::RefCell<std::collections::HashSet<&str>> = Default::default();
            let btn_gap = us * ui::ribbonw::BTN_GAP;
            let line_w = us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD);
            let run = |toks: &[&'static str], cx: &mut Context<Self>| -> Vec<ui::ribbonw::Group> {
            let mut groups: Vec<ui::ribbonw::Group> = Vec::new();
            let mut cur: Vec<gpui::AnyElement> = Vec::new();
            let mut cur_w = 0.0f32;
            // Whether the last button added was large, and whether the group has any other
            let prev_large = std::cell::Cell::new(false);
            let prev_stack = std::cell::Cell::new(false);
            let cur_small = std::cell::Cell::new(false);
            // Whether the group before was a small one (the Copy and Paste group is)
            let prev_group_small = std::cell::Cell::new(true);
            let mut stack: Option<(Vec<gpui::AnyElement>, f32)> = None;
            let flush = |cur: &mut Vec<gpui::AnyElement>, w: &mut f32, groups: &mut Vec<ui::ribbonw::Group>| {
                if !cur.is_empty() {
                    // A group of large buttons only pads 6 px at each side of its line, a group
                    // with small buttons 10 px (`.group`, `.group.small`)
                    let pad = if cur_small.get() { ui::ribbonw::GROUP_PAD } else { ui::ribbonw::GROUP_PAD_LARGE };
                    // Between a large and a small group the line has 6 px on the side of the
                    // large one and 10 px on the other: this group's left margin moves by 4 px
                    let shift = if cur_small.get() == prev_group_small.get() {
                        0.0
                    } else if cur_small.get() {
                        us * 4.0
                    } else {
                        -us * 4.0
                    };
                    let el = div().flex().flex_row().items_center().ml(px(shift))
                        .children(std::mem::take(cur))
                        .child(ui::ribbonw::group_gap_pad(&chrome, us, pad));
                    groups.push(ui::ribbonw::Group { el: el.into_any_element(), width: *w + us * (1.0 + 2.0 * pad) + shift });
                    prev_group_small.set(cur_small.get());
                    *w = 0.0;
                    prev_large.set(false);
                    prev_stack.set(false);
                    cur_small.set(false);
                }
            };
            let add = |cur: &mut Vec<gpui::AnyElement>, w: &mut f32, el: gpui::AnyElement, bw: f32, large: bool, stack: bool| {
                // Two large buttons stand 1 px apart. A column of small buttons is a group of
                // its own in Euro-Office: 10 px from the next column, 10 px before it and 6 px
                // before a large button; other buttons 4 px
                let gap = if cur.is_empty() {
                    0.0
                } else if large && prev_large.get() {
                    us * ui::ribbonw::LARGE_GAP
                } else if stack {
                    us * 10.0
                } else if prev_stack.get() && large {
                    us * 6.0
                } else {
                    btn_gap
                };
                prev_stack.set(stack);
                *w += bw + gap;
                if !large {
                    cur_small.set(true);
                }
                prev_large.set(large);
                cur.push(div().ml(px(gap)).child(el).into_any_element());
            };
            for &tok in toks {
                match tok {
                    "‖" => flush(&mut cur, &mut cur_w, &mut groups),
                    "[" => stack = Some((Vec::new(), 0.0)),
                    "]" => {
                        if let Some((v, w)) = stack.take() {
                            let col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP)).children(v);
                            add(&mut cur, &mut cur_w, col.into_any_element(), w, false, true);
                        }
                    }
                    // Euro-Office's Zoom is a combo box with the caption "Zoom" under it; it
                    // stands for the zoom in, zoom out and 100 % buttons
                    "zoom-in" => {
                        for id in ["zoom-in", "zoom-out", "zoom100"] {
                            used.borrow_mut().insert(id);
                        }
                        let cap = ui::t!("cap_zoom");
                        let w = us * ui::ribbonw::ZOOM_W.max(ui::ribbonw::text_width(cap, ui::ribbonw::TEXT) + 8.0);
                        let val: SharedString = format!("{}%", (self.zoom * 100.0).round() as u32).into();
                        let el = div().id("h-zoom-combo").relative().flex().flex_col().items_center()
                            .justify_center().gap(px(us * 4.0)).w(px(w)).flex_none()
                            .child(if let Some(ed) = self.name_edit.as_ref().filter(|_| self.zoom_typing) {
                                // Typing a number: Enter applies it, Esc leaves it
                                div().w(px(us * ui::ribbonw::ZOOM_W))
                                    .child(ui::controls::field(SharedString::from(crate::form::with_caret(ed, true)), true, true, &chrome, us))
                            } else {
                                div().relative().w(px(us * ui::ribbonw::ZOOM_W)).child(ui::controls::combo(
                                    "h-zoom-combo-box", val, false, !dlg_open, &chrome, us, cx,
                                    move |this: &mut Calc, cx| this.run_from_ribbon("zoom-menu", 0.0, cx),
                                )).child(mark("zoom-menu"))
                                // The text part (not the arrow) takes typing
                                .when(!dlg_open, |d| d.child(div().id("h-zoom-text").absolute().top_0().left_0().bottom_0()
                                    .w(px(us * (ui::ribbonw::ZOOM_W - 16.0))).cursor_text()
                                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.commit();
                                        this.zoom_typing = true;
                                        this.name_edit = Some(Editor::new(&format!("{}", (this.zoom * 100.0).round() as u32)));
                                        cx.notify();
                                    })))
                                )
                            })
                            .child(div().text_size(px(us * ui::ribbonw::TEXT)).child(cap));
                        add(&mut cur, &mut cur_w, el.into_any_element(), w, false, false);
                    }
                    _ => {
                        let (id, cap) = match tok.strip_prefix('+') {
                            Some(r) => (r, true),
                            None => (tok, false),
                        };
                        if let Some(cmd) = items.iter().find(|c| c.id == id) {
                            used.borrow_mut().insert(cmd.id);
                            let (el, w) = mk_btn_ex(cmd, cap, stack.is_some(), cx);
                            match stack.as_mut() {
                                Some((v, sw)) => {
                                    v.push(el);
                                    *sw = sw.max(w);
                                }
                                None => add(&mut cur, &mut cur_w, el, w, last_large.get(), false),
                            }
                        }
                    }
                }
            }
            flush(&mut cur, &mut cur_w, &mut groups);
            groups
            };
            let mut groups = ui::ribbonw::build_fitting(avail, || {
                let mut g = run(main_toks, cx);
                g.splice(0..0, clip_group(cx));
                g
            });
            let n_main = groups.len();
            let mut extra = run(extra_toks, cx);
            // Buttons the table does not name (the user's own buttons too) stand last
            // (the buttons of the document screen that this screen does not handle are left out)
            let rest: Vec<&&ribbon::Cmd> = items
                .iter()
                .filter(|c| !used.borrow().contains(c.id))
                // Paste name is in the Named ranges list (as Euro-Office has it), so it
                // takes no room of its own in the Formula tab
                .filter(|c| c.id != "paste-name")
                .filter(|c| c.id.starts_with(ribbon::USER_PREFIX) || Calc::HANDLED.contains(&c.id))
                .collect();
            if !rest.is_empty() {
                let mut row = div().flex().flex_row().items_center().gap(px(btn_gap));
                let mut w = 0.0f32;
                for (n, cmd) in rest.into_iter().enumerate() {
                    let (el, bw) = mk_btn(cmd, cx);
                    row = row.child(el);
                    w += bw + if n > 0 { btn_gap } else { 0.0 };
                }
                extra.push(ui::ribbonw::Group {
                    el: row.child(ui::ribbonw::group_gap(&chrome, us)).into_any_element(),
                    width: w + line_w,
                });
            }
            // The buttons of this program that Euro-Office does not have go to the more panel
            // first. When they do not fit, the more button takes room of its own, so the groups of
            // Euro-Office (and their captions) are fitted to the row without it
            let all_w: f32 = groups.iter().chain(extra.iter()).map(|g| g.width).sum();
            if all_w > avail + 0.5 && !extra.is_empty() {
                groups = ui::ribbonw::build_fitting(avail - us * (ui::ribbonw::MORE_W + ui::ribbonw::TRAIL_W), || {
                    let mut g = run(main_toks, cx);
                    g.splice(0..0, clip_group(cx));
                    g
                });
            }
            let n_main = groups.len();
            let low: Vec<usize> = (n_main..n_main + extra.len()).collect();
            groups.extend(extra);
            cmds = cmds.child(ui::ribbonw::card_with_low("ribbon", groups, &low, avail, self.more_open, &chrome, us, cx,
                |this: &mut Calc, open, _cx| this.more_open = open));
        } else {
            // The other tabs (the context tabs and the user's Python buttons): one group
            // of buttons, in the shared card. The macro buttons stand last, whatever order the
            // merged table has them in (Euro-Office's View tab ends with them)
            let avail = self.ribbon_room_w() - us * 32.0 + us * ui::ribbonw::TRAIL_W;
            let groups = ui::ribbonw::build_fitting(avail, || {
            let is_macro = |c: &&ribbon::Cmd| matches!(c.id, "macros" | "macros-record" | "macros-pause");
            let all: Vec<&ribbon::Cmd> = items.iter().copied().collect();
            let mut items: Vec<&ribbon::Cmd> = all.iter().copied().filter(|c| !is_macro(c)).collect();
            for id in ["macros", "macros-record", "macros-pause"] {
                items.extend(all.iter().copied().filter(|c| c.id == id));
            }
            let btn_gap = us * ui::ribbonw::BTN_GAP;
            let line_w = us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD);
            let mut groups: Vec<ui::ribbonw::Group> = Vec::new();
            let mut row = div().flex().flex_row().items_center().gap(px(btn_gap));
            let (mut rw, mut n) = (0.0f32, 0usize);
            let mut i = 0;
            while i < items.len() {
                let cmd = items[i];
                // Euro-Office's View tab: a separator, Macros (large), and Record macro
                // over Pause recording as two small buttons with captions
                if cmd.id == "macros" && n > 0 {
                    row = row.child(ui::ribbonw::group_gap(&chrome, us));
                    rw += line_w;
                }
                if cmd.id == "macros-record" {
                    let mut col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP));
                    let (el, mut w) = mk_btn_cap(cmd, true, cx);
                    col = col.child(el);
                    if let Some(p) = items.get(i + 1).filter(|c| c.id == "macros-pause") {
                        let (el, pw) = mk_btn_cap(p, true, cx);
                        col = col.child(el);
                        w = w.max(pw);
                        i += 1;
                    }
                    row = row.child(col);
                    rw += w + if n > 0 { btn_gap } else { 0.0 };
                    n += 1;
                    i += 1;
                    continue;
                }
                let (el, w) = mk_btn(cmd, cx);
                row = row.child(el);
                rw += w + if n > 0 { btn_gap } else { 0.0 };
                n += 1;
                i += 1;
            }
            groups.push(ui::ribbonw::Group { el: row.into_any_element(), width: rw + line_w });
            groups.splice(0..0, clip_group(cx));
            groups
            });
            cmds = cmds.child(ui::ribbonw::card("ribbon", groups, avail, self.more_open, &chrome, us, cx,
                |this: &mut Calc, open, _cx| this.more_open = open));
        }
        let bar = if self.tab == 0 || (!self.show_toolbar && !self.tb_peek) {
            // The File page has no ribbon buttons (Euro-Office); a collapsed ribbon shows the tabs only
            div().flex().flex_col().children((!part).then_some(top)).child(tabs)
        } else if !self.show_toolbar {
            // Collapsed ribbon opened by a tab: drawn over the sheet, as Euro-Office does
            div().flex().flex_col().children((!part).then_some(top)).child(tabs)
                .child(div().relative().w_full().h(px(0.0)).child(gpui::deferred(
                    div().absolute().top_0().left_0().w_full().occlude()
                        .child(ui::theme::ribbon_card(cmds, &chrome, us))).with_priority(2)))
        } else {
            div().flex().flex_col().children((!part).then_some(top)).child(tabs)
                .child(ui::theme::ribbon_card(cmds, &chrome, us))
        };

        // ---- 数式バー ----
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
        let cond_prep: Vec<(book::CondRule, book::CondAux)> = self
            .sheet()
            .cond
            .iter()
            .map(|r| (r.clone(), r.aux(self.sheet())))
            .collect();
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
                    let Value::Text(t) = &cl.value else { continue };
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
                        .font_family(self.font_name.clone())
                        .whitespace_nowrap().overflow_hidden();
                    match f.valign {
                        book::VAlign::Top => d = d.items_start(),
                        book::VAlign::Middle => d = d.items_center(),
                        book::VAlign::Bottom => d = d.items_end(),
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
                   .bg(if all_on { (if dk { rgb(0x585858) } else { rgb(0xCFCFCF) }) } else { th_head })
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
                .bg(if on { (if dk { rgb(0x585858) } else { rgb(0xCFCFCF) }) } else { th_head })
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
                    .bg(if row_on { (if dk { rgb(0x585858) } else { rgb(0xCFCFCF) }) } else { th_head })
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
                // 付けた表示形式は画面に出す。出ないなら飾りでしかない
                let shown = if self.show_formulas {
                    // 数式の表示。式が無いセルは値のまま
                    cell.and_then(|x| x.formula.clone())
                        .map(|f| if self.book.r1c1 {
                            format!("={}", book::formula_to_r1c1(&f, p))
                        } else {
                            format!("={f}")
                        })
                        .unwrap_or_else(|| book::format_value(&v,
                            cell.and_then(|x| x.fmt.number_format.as_deref()),
                            self.book.date1904))
                } else {
                    book::format_value(&v, cell.and_then(|x| x.fmt.number_format.as_deref()), self.book.date1904)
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
                if let Some(tl) = book::table_style::look_at(&self.sheet().tables, &self.book.theme, p) {
                    tl.apply(&mut f);
                }
                let mut base = f.fill.as_deref().map(hex).unwrap_or(gpui::Rgba {
                    r: 1.0, g: 1.0, b: 1.0, a: 1.0,
                });
                // 条件付き書式。**付けた条件は画面に出す**(出ないなら飾り)
                // **当てはめは typeset::look の1本**(紙も同じ関数を通る)。
                // ここは決まった答えを GPUI の形に写すだけ
                let ck = typeset::look::resolve_cond(&cond_prep, p, &v);
                if let Some(f) = &ck.fill {
                    base = hex(f);
                }
                if found.contains(&(r, c)) {
                    base = rgb(0xFFEE80).into();
                }
                let cond_color: Option<gpui::Rgba> = ck.color.as_deref().map(hex);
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
                let own_filled = f.fill.is_some() || ck.fill.is_some();
                let (bl_r, fill_r) = if grid_r && vis_cols.contains(&(c + 1)) {
                    self.edge_look(Pos::new(r, c + 1))
                } else {
                    Default::default()
                };
                let (bl_b, fill_b) = if grid_b && visible.contains(&(r + 1)) {
                    self.edge_look(Pos::new(r + 1, c))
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
                let ink = rgb(0x1B1B1B);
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
                if eb.any() && in_merge.is_none() {
                    d = d.relative();
                    // 1辺を線種どおりに描く。破線系は gpui の破線、
                    // 二重線は1px2本(間1px)。太さは線種から(hair=細実線)
                    let edge_bars = |e: book::Edge, horiz: bool, start: bool, shift: f32|
                        -> Vec<gpui::AnyElement> {
                        if !e.on {
                            return Vec::new();
                        }
                        let col = e.color.map(rgb).unwrap_or(ink);
                        let w = e.style.px().max(1.0);
                        let place = |b: gpui::Div, off: f32| -> gpui::Div {
                            match (horiz, start) {
                                (true, true) => b.left(px(0.0)).top(px(off)).w_full(),
                                (true, false) => b.left(px(0.0)).bottom(px(off)).w_full(),
                                (false, true) => b.top(px(0.0)).left(px(off)).h_full(),
                                (false, false) => b.top(px(0.0)).right(px(off)).h_full(),
                            }
                        };
                        let solid = |off: f32, t: f32| -> gpui::AnyElement {
                            let b = div().absolute();
                            let b = place(b, off);
                            if horiz { b.h(px(t)) } else { b.w(px(t)) }
                                .bg(col).into_any_element()
                        };
                        if e.style == book::BStyle::Double {
                            return vec![solid(shift, 1.0), solid(shift + 2.0, 1.0)];
                        }
                        if e.style.dashed() {
                            // 破線: 1px の破線を太さぶん重ねる
                            return (0..w.round() as i32)
                                .map(|i| {
                                    let b = div().absolute();
                                    let b = place(b, i as f32 + shift);
                                    let b = if horiz {
                                        b.h(px(1.0)).border_t_1()
                                    } else {
                                        b.w(px(1.0)).border_l_1()
                                    };
                                    b.border_dashed().border_color(col).into_any_element()
                                })
                                .collect();
                        }
                        vec![solid(shift, w)]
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
                // 縦の揃え(既定は下 = xlsx の既定)
                match f.valign {
                    book::VAlign::Top => d = d.items_start(),
                    book::VAlign::Middle => d = d.items_center(),
                    book::VAlign::Bottom => d = d.items_end(),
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
                // 字下げ(indent)。1段 = 全角約1字ぶん左を空ける。
                // 右寄せのセルには掛けない(xlsx でも右寄せの indent は
                // 右からの空きだが、まずは左の階層 — 日本の帳票の使い方)
                if f.indent > 0 && !(is_num && f.align == HAlign::General)
                    && f.align != HAlign::Right
                {
                    let pt = cell_font_px(f.size_c, self.zoom);
                    d = d.pl(px(f32::from(f.indent) * pt * 0.9));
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
                    Value::Number(n) if !typing && !self.show_formulas && !f.wrap && !f.shrink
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
                } else if let Some(deg) = f.rotation
                    .map(|r| if (91..=180).contains(&r) { 90.0 - r as f32 } else { r as f32 })
                    .filter(|a| *a != 0.0 && a.abs() != 90.0 && a.abs() < 90.0)
                {
                    let cw = self.col_px(c);
                    let kids = match (!shown.is_empty()).then(|| self.rot_image(window, &f, &shown, cw, rh, deg)).flatten() {
                        Some(img) => vec![img],
                        None => self.rot_block(window, &f, &shown, rh, deg),
                    };
                    row = row.child(d.relative().children(kids));
                } else if f.rotation.is_some_and(|r| r != 0) {
                    let mut stack = d;
                    for ch in shown.chars() {
                        stack = stack.child(SharedString::from(ch.to_string()));
                    }
                    row = row.child(stack);
                } else if f.rtl_text {
                    // 右横書き: 1字ずつ右から並べる(昔の看板の書き方)。
                    // ラテン文字の bidi は扱わない — 日本語の右横書きのため
                    let rev: String = shown.chars().rev().collect();
                    row = row.child(d.justify_end().child(SharedString::from(rev)));
                } else if let Some((glyph, gc)) = cond_icon {
                    // The icon stands at the left edge of the cell, as on paper
                    // (`paper::grid`); left and centred text keeps clear of it
                    let isz = cell_font_px(f.size_c, self.zoom) * 0.95;
                    let right_al = f.align == HAlign::Right || (f.align == HAlign::General && is_num);
                    let icon = cond_icon_element(glyph, gc, isz)
                        .absolute().left(px(self.zoom * 2.0)).top(px((rh - isz) / 2.0));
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
                        let blk = self.wrap_block(window, &f, italic, &shown, rs, self.col_px(c) - 4.0 * self.zoom, is_num);
                        row.child(d.justify_start().child(blk))
                    } else {
                        row.child(d.child(self.rich_body(rs, italic, self.eff_font(&f).as_deref())))
                    };
                } else if f.wrap && !shown.is_empty() && !f.rtl_text {
                    // Wrapped text: broken and stepped as on paper
                    let blk = self.wrap_block(window, &f, italic, &shown, &[], self.col_px(c) - 4.0 * self.zoom, is_num);
                    row = row.child(d.justify_start().child(blk));
                } else {
                    row = row.child(d.child(crate::slant::text(shown, italic, self.eff_font(&f).as_deref())));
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

        // ---- オートフィルタの▼とパネル(格子の上に重ねる) ----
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

        // ---- the status bar ----
        // Euro-Office's order: the arrows that scroll the sheet tabs, add sheet and the
        // list of sheets, the tabs, then at the right the figures of the selection and
        // the zoom. The text the app says about what it just did stays between the tabs
        // and the figures (Euro-Office shows its saving status there).
        let status_h = us * ui::theme::size::STATUS_H;
        // The buttons of the status bar: 24 px, the icon of Euro-Office's status bar, dimmed
        // when it does nothing
        let sb_btn = |id: &'static str, icon: &'static str, on: bool| {
            div().id(id).w(px(us * 24.0)).h(px(us * 24.0))
                .flex().items_center().justify_center().rounded(px(3.0))
                .when(!on, |d| d.opacity(chrome.disabled_opacity))
                .when(on, |d| d.cursor_pointer().hover(move |s| s.bg(chrome.hover)).active(move |s| s.bg(chrome.pressed)))
                .child(ui::icon(icon, us * 24.0, &chrome))
        };
        let sel_math = self.sel_math();
        // The tab bar's room: the window minus the two button groups at the left and the
        // zoom (and the figures, when they are shown) at the right. Tab widths are
        // estimated from the names; only the arrows' enabled state depends on it.
        let right_w = us * 190.0
            + if sel_math.is_some() { us * 330.0 } else { 0.0 };
        let avail_w = (self.view_w_px - us * 160.0 - right_w).max(us * 120.0);
        let tab_w = |name: &str| {
            us * (name.chars().map(|c| if (c as u32) < 0x2E80 { 7.0 } else { 12.0 }).sum::<f32>()
                + 22.0)
        };
        let tab_first = self.tab_first.min(self.book.sheets.len().saturating_sub(1));
        let rest_w: f32 = self.book.sheets.iter().enumerate()
            .filter(|(i, s)| !s.hidden && *i >= tab_first)
            .map(|(_, s)| tab_w(&s.name))
            .sum();
        let can_back = self.book.sheets.iter().take(tab_first).any(|s| !s.hidden);
        let can_next = rest_w > avail_w;
        let mut sheets_bar = div().flex().flex_row().items_center()
            .h(px(status_h)).bg(chrome.toolbar)
            .border_t_1().border_color(chrome.border)
            .child(div().flex().flex_row().items_center().h_full()
                .pl(px(us * 10.0)).pr(px(us * 12.0))
                .child(sb_btn("tab-back", "sb-prev", can_back)
                    .when(can_back, |d| d.on_click(cx.listener(|this, _, _, cx| {
                        let mut i = this.tab_first;
                        while i > 0 {
                            i -= 1;
                            if !this.book.sheets[i].hidden {
                                break;
                            }
                        }
                        this.tab_first = i;
                        cx.notify()
                    }))))
                .child(sb_btn("tab-next", "sb-next", can_next)
                    .when(can_next, |d| d.on_click(cx.listener(|this, _, _, cx| {
                        let mut i = this.tab_first + 1;
                        while i + 1 < this.book.sheets.len() && this.book.sheets[i].hidden {
                            i += 1;
                        }
                        this.tab_first = i.min(this.book.sheets.len().saturating_sub(1));
                        cx.notify()
                    })))))
            .child(div().flex().flex_row().items_center().h_full().px(px(us * 8.0))
                .border_l_1().border_r_1().border_color(chrome.border)
                .child(sb_btn("addsheet", "sb-add", true)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.add_sheet();
                        cx.notify()
                    })))
                .child(sb_btn("sheet-list", "sb-list", true)
                    .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                        this.open_sheet_list(f32::from(e.position().x));
                        cx.notify()
                    }))));
        let mut tabs = div().flex().flex_row().h_full().overflow_hidden()
            .max_w(px(avail_w));
        for (i, s) in self.book.sheets.iter().enumerate() {
            if s.hidden || i < tab_first {
                continue; // a hidden sheet has no tab (Unhide brings it back); the tabs scrolled past are not drawn
            }
            let on = i == self.active;
            // タブの色(xlsx の tabColor)。選んでいるタブは白のまま、色は縁に出す
            let tabc = s.tab_color.as_deref().and_then(|h| {
                let h6 = h.get(h.len().saturating_sub(6)..)?;
                h6.chars().all(|c| c.is_ascii_hexdigit()).then(|| hex(h6))
            });
            let dark_bg = tabc
                .map(|c| c.r * 0.299 + c.g * 0.587 + c.b * 0.114 < 0.55)
                .unwrap_or(false);
            // Euro-Office renames in the tab itself: a box with the name selected
            if let Some(ed) = self.prompt.as_ref()
                .filter(|(k, _)| *k == "sheet-rename")
                .filter(|_| self.sheet_menu_at == Some(i))
                .map(|(_, ed)| ed)
            {
                let raw = ed.text();
                let sel = ed.selection();
                let (a, b) = (sel.start.min(raw.len()), sel.end.min(raw.len()));
                let cur = ed.cursor().min(raw.len());
                let mut inner = div().flex().flex_row().items_center().h(px(us * 18.0));
                if a < b {
                    inner = inner.child(SharedString::from(raw[..a].to_string()))
                        .child(div().bg(rgb(0x3A82F7)).text_color(rgb(0xFFFFFF)).child(SharedString::from(raw[a..b].to_string())))
                        .child(SharedString::from(raw[b..].to_string()));
                } else {
                    inner = inner.child(SharedString::from(format!("{}|{}", &raw[..cur], &raw[cur..])));
                }
                tabs = tabs.child(div()
                    .id(SharedString::from(format!("sheet{i}-edit")))
                    .px(px(us * 10.0)).h_full().flex().items_center().flex_shrink_0()
                    .bg(chrome.pane)
                    .border_l_1().border_color(chrome.border)
                    .border_t(px(4.0)).border_color(chrome.accent)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().min_w(px(us * 20.0)).bg(chrome.pane)
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_size(px(us * 12.0)).text_color(chrome.text)
                        .child(inner)));
                continue;
            }
            tabs = tabs.child(div()
                .id(SharedString::from(format!("sheet{i}")))
                .px(px(us * 10.0)).h_full().flex().items_center().flex_shrink_0()
                // Euro-Office: the selected sheet tab is the pane colour with a line in the
                // accent colour along its top edge, in bold; the others are in the
                // secondary text colour; every tab has a line at its sides
                .bg(match (on, tabc) {
                    (true, _) => chrome.pane,
                    (false, Some(c)) => c,
                    (false, None) => chrome.toolbar,
                })
                .border_l_1().border_color(chrome.border)
                .when(i + 1 == self.book.sheets.len(), |d| d.border_r_1())
                .border_t(px(if on { 4.0 } else { 0.0 }))
                .border_color(match (on, tabc) {
                    (_, Some(c)) => c,
                    (true, None) => chrome.accent,
                    (false, None) => chrome.border,
                })
                .text_size(px(us * 12.0))
                .when(on, |d| d.font_weight(gpui::FontWeight::BOLD))
                .text_color(if dark_bg && !on {
                    rgb(0xFFFFFF)
                } else if on {
                    chrome.text
                } else {
                    chrome.text2
                })
                .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                .on_drag(crate::movedlg::TabDrag(i), {
                    let label = SharedString::from(s.name.clone());
                    move |_, _, _, cx| cx.new(|_| crate::movedlg::TabGhost(label.clone()))
                })
                .on_drop(cx.listener(move |this, d: &crate::movedlg::TabDrag, _, cx| {
                    this.drag_sheet_tab(d.0, i);
                    cx.notify()
                }))
                .child(SharedString::from(format!(
                    "{}{}",
                    if s.protected { "🔒" } else { "" },
                    s.name
                )))
                // ダブルクリックで名前の変更(本家と同じ)。1度目は普通の切り替え
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                    move |this, e: &gpui::MouseDownEvent, _, cx| {
                        if e.click_count >= 2 {
                            cx.stop_propagation();
                            this.begin_sheet_rename(i);
                            cx.notify();
                        }
                    }))
                // 右クリックでタブのメニュー(挿入・削除・名前の変更・…)
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(
                    move |this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_sheet_menu(i, f32::from(e.position.x));
                        cx.notify()
                    }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch_sheet(i);
                    cx.notify()
                })));
        }
        sheets_bar = sheets_bar.child(tabs);

        // 描きかけの1筆(点の粒で見せる。離すと1本の線になる)
        let ink_preview: Vec<gpui::AnyElement> = self
            .ink_cur
            .as_ref()
            .map(|pts| {
                let marker = self.tool == Some(1);
                let (sz, col) = if marker {
                    (9.0, rgb(0xFFD54A))
                } else {
                    (2.5, rgb(0x1B1B1B))
                };
                pts.iter()
                    .map(|(x, y)| {
                        div()
                            .absolute()
                            .left(px(x - sz / 2.0))
                            .top(px(y - sz / 2.0))
                            .w(px(sz))
                            .h(px(sz))
                            .rounded_full()
                            .bg(col)
                            .into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default();

        // The rectangle of the shape being drawn from the gallery
        let rubber: Option<gpui::AnyElement> = self.shape_rubber.map(|((ax, ay), (bx, by))| {
            div().absolute().left(px(ax.min(bx))).top(px(ay.min(by)))
                .w(px((ax - bx).abs())).h(px((ay - by).abs()))
                .border_1().border_color(rgb(0x1B6E3C)).into_any_element()
        });

        // 見張り(ウォッチウィンドウ)。控えたセルの値を下に並べる
        let watch_bar = (!self.watch.is_empty()).then(|| {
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
        });

        // The bottom edge doubles as the status bar (the desktop layout): the status text
        // and the live values for the selection (sum, average, count).
        // **Recording has to be visible while it is on.** The owner decided this on
        // 2026-08-16. The status bar is replaced by the next operation, so the indicator
        // goes somewhere it will not disappear. A red dot and a count — without seeing how
        // many have piled up, you cannot tell whether the operation you pressed was picked up
        if let Some(n) = self.rec.as_ref().map(|v| v.len()) {
            sheets_bar = sheets_bar.child(
                div()
                    .id("rec-badge")
                    .ml_2()
                    .px_2()
                    .rounded_sm()
                    .bg(rgb(0xFDE7E7))
                    .border_1()
                    .border_color(rgb(0xC7433F))
                    .text_size(px(us * 11.0))
                    .text_color(rgb(0xC7433F))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .child(SharedString::from(ui::tf!("recording_lines_click_stop", n.to_string())))
                    .on_click(cx.listener(|this: &mut Calc, _, _, cx| {
                        this.run_cmd("macros-record", cx);
                        cx.notify()
                    })),
            );
        }
        // The figures of the selection (Euro-Office's average, count, minimum, maximum and
        // sum), each one switched by the status bar menu
        let math_labels: Vec<String> = sel_math.map(|m| {
            // The figures are shown in the number format of the active cell, as Euro-Office does
            let code = self.shown_cell(self.active_cell()).and_then(|c| c.fmt.number_format.clone());
            let num = |v: f64| book::format_value(&Value::Number(v), code.as_deref(), self.book.date1904);
            let mut v = vec![];
            if self.sb_show[1] && m.nums > 0 {
                v.push(format!("{}: {}", ui::t!("sb_average"), num((m.sum / m.nums as f64 * 1e5).round() / 1e5)));
            }
            if self.sb_show[2] {
                v.push(format!("{}: {}", ui::t!("sb_count"), m.count));
            }
            if self.sb_show[3] && m.nums > 0 {
                v.push(format!("{}: {}", ui::t!("sb_min"), num(m.min)));
            }
            if self.sb_show[4] && m.nums > 0 {
                v.push(format!("{}: {}", ui::t!("sb_max"), num(m.max)));
            }
            if self.sb_show[5] && m.nums > 0 {
                v.push(format!("{}: {}", ui::t!("sb_sum"), num(m.sum)));
            }
            v
        }).unwrap_or_default();
        let divider = move || div().w(px(1.0)).h(px(us * 14.0)).bg(chrome.divider);
        // The message of the last command shows for 5 seconds. The message a file leaves
        // while opening is not shown (Euro-Office has no text on its status bar)
        let status_fresh = {
            let now = std::time::Instant::now();
            if self.status_seen.as_ref().is_none_or(|(t, _)| *t != self.status) {
                let first = self.status_seen.is_none();
                self.status_seen = Some((
                    self.status.clone(),
                    if first { now - std::time::Duration::from_secs(3600) } else { now },
                ));
                if !first {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                }
            }
            self.status_seen.as_ref().is_some_and(|(_, at)| now.duration_since(*at).as_secs_f32() < 5.0)
        };
        sheets_bar = sheets_bar
            .child(div().id("status-text").flex_1().h_full().min_w_0().pl_3().flex().items_center()
                .text_size(px(us * 12.0)).text_color(chrome.text2)
                .whitespace_nowrap().overflow_hidden()
                // Euro-Office: the menu of the status bar opens on a right click here
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(
                    |this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_status_menu(f32::from(e.position.x));
                        cx.notify()
                    }))
                .child(SharedString::from(match self.hover_hint {
                    // ボタンに乗っている間はその名前(本家の作法)
                    Some(h) => h.to_string(),
                    None if !self.sb_show[0] || !status_fresh => String::new(),
                    None => format!(
                        "{}{}",
                        if self.dirty { "● " } else { "" },
                        self.status
                    ),
                })))
            // 絞り込み中は残りの行数を常に見せる(本家のステータスバーと同じ)
            .children(self.filter_counts().map(|(total, shown)| {
                div().pr_3().text_size(px(us * 12.0))
                    .text_color(chrome.text2).whitespace_nowrap()
                    .child(SharedString::from(ui::tf!("rows_shown", total, shown).to_string()))
            }))
            .children((!math_labels.is_empty()).then(|| {
                div().flex().flex_row().items_center().gap(px(us * 10.0))
                    .pl(px(us * 12.0)).pr(px(us * 14.0))
                    .text_size(px(us * 12.0)).text_color(chrome.text2).whitespace_nowrap()
                    .child(divider())
                    .children(math_labels.into_iter().map(SharedString::from))
            }))
            // ---- the zoom at the bottom right: the shared control (ui::zoom) ----
            .child(div().flex().flex_row().items_center().gap(px(us * 10.0)).pr(px(us * 12.0))
                .child(divider())
                .child(ui::zoom::control("zoom", (self.zoom * 100.0).round() as u32,
                    self.zoom_open, false, &chrome, us, cx,
                    |this: &mut Calc, a, _cx| {
                        let cur = (this.zoom * 100.0).round() as u32;
                        // The plus and minus buttons step by 10 % from 10 % to 500 %
                        let stepped = match a {
                            ui::zoom::ZoomAction::In => Some(ui::zoom::step_sheet(cur, true)),
                            ui::zoom::ZoomAction::Out => Some(ui::zoom::step_sheet(cur, false)),
                            other => other.apply(cur),
                        };
                        if let Some(p) = stepped {
                            // Euro-Office shows the zoom only in the zoom box, not in the status text
                            this.zoom = p as f32 / 100.0;
                        }
                        this.zoom_open = false;
                    },
                    |this: &mut Calc, open, _cx| this.zoom_open = open)));

        // ---- 右クリックのメニュー ----
        // **並びと名前は Euro-Office の右クリックメニューに合わせる**(リボンと
        // 同じ理由 — 乗り換える人が場所を覚え直さずに済む)。未実装は灰色。
        // AI・コメントなどの「入れないもの/まだ無いもの」も、場所だけは本家どおり。
        // InputSink より**後**に描く(bubble は後に登録した方が先に走るので、
        // 項目の stop_propagation が InputSink のセル選択より先に効く)
        let menu = self.menu_at.map(|(mx, my)| {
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
        });

        // ---- 参照のトレースの矢印(参照元 → 参照先。セルの中心から中心へ) ----
        let trace_arrows = self.trace_arrow_layer();
        // ---- 選択中の図形の枠と右下の掴み ----
        let img_frame = self.img_sel.and_then(|i| {
            let im = self.img_ref(i)?;
            let (x, y) = self.cell_origin_px(im.at)?;
            // Pictures scale with the zoom as the cells do
            let z = self.zoom;
            let (x, y) = (x + im.dx_px * z, y + im.dy_px * z);
            Some(
                div()
                    .absolute()
                    .left(px(x - 2.0))
                    .top(px(y - 2.0))
                    .w(px(im.width_px * z + 4.0))
                    .h(px(im.height_px * z + 4.0))
                    .border_2()
                    .border_dashed()
                    .border_color(chrome.accent)
                    .child(
                        div()
                            .absolute()
                            .right(px(-1.0))
                            .bottom(px(-1.0))
                            .w(px(10.0))
                            .h(px(10.0))
                            .bg(chrome.accent)
                            .cursor_nwse_resize(),
                    ),
            )
        });
        let rshape_frame = self.rsel.and_then(|i| {
            let (x, y, sw, sh) = self.rshape_rect(i)?;
            Some(
                div()
                    .absolute()
                    .left(px(x - 2.0))
                    .top(px(y - 2.0))
                    .w(px(sw + 4.0))
                    .h(px(sh + 4.0))
                    .border_2()
                    .border_dashed()
                    .border_color(chrome.accent)
                    .child(
                        div()
                            .absolute()
                            .right(px(-1.0))
                            .bottom(px(-1.0))
                            .w(px(10.0))
                            .h(px(10.0))
                            .bg(chrome.accent)
                            .cursor_nwse_resize(),
                    ),
            )
        });
        let shape_frame = self.shape_sel.and_then(|i| {
            let sp = self.sheet().shapes_new.get(i)?;
            let (x, y, sw, sh) = self.shape_rect(sp)?;
            let mut f = div()
                .absolute()
                .left(px(x - 2.0))
                .top(px(y - 2.0))
                .w(px(sw + 4.0))
                .h(px(sh + 4.0))
                .border_2()
                .border_dashed()
                .border_color(chrome.accent)
                .child(
                    div()
                        .absolute()
                        .right(px(-1.0))
                        .bottom(px(-1.0))
                        .w(px(10.0))
                        .h(px(10.0))
                        .bg(chrome.accent)
                        .cursor_nwse_resize(),
                );
            // 回転の取っ手(枠の上の丸。当たり判定は mouse_down_at 側)
            if self.shape_rot_handle(i).is_some() {
                let mid = (sw + 4.0) / 2.0;
                f = f
                    .child(
                        div()
                            .absolute()
                            .left(px(mid - 1.0))
                            .top(px(-12.0))
                            .w(px(2.0))
                            .h(px(10.0))
                            .bg(chrome.accent),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(mid - 5.0))
                            .top(px(-21.0))
                            .w(px(10.0))
                            .h(px(10.0))
                            .rounded_full()
                            .bg(chrome.primary)
                            .cursor_grab(),
                    );
            }
            Some(f)
        });
        // ---- ポイントの編集(頂点と制御点の取っ手) ----
        // **押す側と同じ `point_handles` から描く。** 別々に持つと、
        // 見えている丸と当たり判定がずれる
        let point_marks: Vec<gpui::AnyElement> = match self.point_edit {
            None => Vec::new(),
            Some(i) => {
                let hs = self.point_handles(i);
                // 頂点と制御点を結ぶ細い線(どの点の取っ手か分かるように)
                let vtx: std::collections::HashMap<usize, (f32, f32)> = hs
                    .iter()
                    .filter(|(_, k, _, _)| *k == PtHandle::Vertex)
                    .map(|(n, _, x, y)| (*n, (*x, *y)))
                    .collect();
                let mut out: Vec<gpui::AnyElement> = Vec::new();
                for (n, kind, hx, hy) in &hs {
                    if *kind != PtHandle::Vertex {
                        if let Some((vx, vy)) = vtx.get(n) {
                            // 斜めの線は div では引けないので、細い箱を
                            // 中点に置いて向きを示す(印であって線ではない)
                            out.push(
                                div()
                                    .absolute()
                                    .left(px((vx + hx) / 2.0 - 1.0))
                                    .top(px((vy + hy) / 2.0 - 1.0))
                                    .w(px(2.0))
                                    .h(px(2.0))
                                    .bg(chrome.accent)
                                    .into_any_element(),
                            );
                        }
                    }
                    let d = match kind {
                        // 頂点は四角、制御点は丸(Illustrator と同じ見分け)
                        PtHandle::Vertex => div()
                            .absolute()
                            .left(px(hx - 4.0))
                            .top(px(hy - 4.0))
                            .w(px(8.0))
                            .h(px(8.0))
                            .bg(gpui::white())
                            .border_2()
                            .border_color(chrome.accent)
                            .cursor_grab(),
                        _ => div()
                            .absolute()
                            .left(px(hx - 3.0))
                            .top(px(hy - 3.0))
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(chrome.primary)
                            .cursor_grab(),
                    };
                    out.push(d.into_any_element());
                }
                out
            }
        };
        // Ctrl+クリックで束ねた分は細い枠だけ(取っ手は主の1つに)
        let shape_frames_more: Vec<_> = self
            .shape_multi
            .iter()
            .filter_map(|&i| {
                let sp = self.sheet().shapes_new.get(i)?;
                let (x, y, sw, sh) = self.shape_rect(sp)?;
                Some(
                    div()
                        .absolute()
                        .left(px(x - 2.0))
                        .top(px(y - 2.0))
                        .w(px(sw + 4.0))
                        .h(px(sh + 4.0))
                        .border_1()
                        .border_dashed()
                        .border_color(chrome.primary),
                )
            })
            .collect();

        // ---- 関数を挿入の小窓(本家の FormulaDialog の形) ----
        // 検索 / 分類 / 一覧(↑↓で選ぶ・ダブルクリックで入る)/ 引数と説明
        let fn_panel = self.fn_dlg.as_ref().map(|d| {
            let list = fn_filtered(d.search.text(), d.group);
            let sel = d.sel.min(list.len().saturating_sub(1));
            let mut search_t = d.search.text().to_string();
            let cur = d.search.cursor().min(search_t.len());
            search_t.insert(cur, '|');
            // 分類は本家と同じ引き出し。開いている間は下の一覧の箱に
            // 分類を出す(重ね描きの順に頼らない)
            let cat_head = ui::controls::combo(
                "fn-cat",
                if d.group == FN_RECENT { ui::t!("fn_cat_last10") } else { fn_group_label(FN_GROUPS[d.group.min(FN_GROUPS.len() - 1)]) },
                d.open, true, &chrome, us, cx,
                |this: &mut Calc, _| {
                    if let Some(d) = &mut this.fn_dlg {
                        d.open = !d.open;
                    }
                },
            ).flex_1();
            // The list scrolls (wheel, thin bar, arrow keys keep the selected row in view)
            if !d.open {
                // Back to the row when the selection, the group or the search text changes
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (d.group, d.search.text()).hash(&mut h);
                self.thin_fn.keep_in_view(sel, h.finish());
            }
            let mut lst = div().id("fn-list").flex().flex_col().size_full().overflow_y_scroll()
                .track_scroll(&self.thin_fn.handle);
            if d.open {
                // "10 last used" stands first, as in Euro-Office
                for (gi, g) in std::iter::once(&"\u{1}recent").chain(FN_GROUPS.iter()).enumerate() {
                    let gi = if gi == 0 { FN_RECENT } else { gi - 1 };
                    let on = gi == d.group;
                    lst = lst.child(div()
                        .id(SharedString::from(format!("fng{gi}")))
                        .px_2().py_0p5().text_size(px(us * 12.5)).flex_none()
                        .bg(if on { chrome.hover } else { chrome.toolbar })
                        .text_color(chrome.text)
                        .cursor_pointer()
                        .hover(|s| s.bg(chrome.hover))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.thin_fn.reset();
                                if let Some(d) = &mut this.fn_dlg {
                                    d.group = gi;
                                    d.sel = 0;
                                    d.open = false;
                                }
                                cx.notify();
                            }))
                        .child(SharedString::from(if gi == FN_RECENT { ui::t!("fn_cat_last10") } else { fn_group_label(g) })));
                }
            } else if list.is_empty() {
                lst = lst.child(div().px_2().py_1().text_size(px(us * 12.5))
                    .text_color(chrome.text2)
                    .child(ui::t!("no_function_matches")));
            }
            for (i, f) in list.iter().enumerate().filter(|_| !d.open) {
                let on = i == sel;
                lst = lst.child(div()
                    .id(SharedString::from(format!("fnr{i}")))
                    .px(px(us * 6.0)).h(px(us * 23.0)).flex().items_center().flex_none()
                    .border_b_1().border_color(chrome.divider)
                    .text_size(px(us * 11.0))
                    .bg(if on { chrome.pressed } else { chrome.toolbar })
                    .text_color(chrome.text)
                    .cursor_pointer()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                        move |this, e: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if let Some(d) = &mut this.fn_dlg {
                                d.sel = i;
                            }
                            if e.click_count >= 2 {
                                this.fn_next();
                            }
                            cx.notify();
                        }))
                    .child(SharedString::from(f.name)));
            }
            let lst = div().relative().h(px(us * 168.0))
                .border_1().border_color(chrome.control_border).rounded_sm().bg(chrome.toolbar)
                .child(lst)
                .child(self.thin_fn.element("fn-bar", &chrome, us));
            let (syntax, desc) = list
                .get(sel)
                .map(|f| (format!("{}{}", f.name, f.args()), f.desc().to_string()))
                .unwrap_or_default();
            // Euro-Office's Insert function window: the search field first, the group, the
            // list, then the syntax and the description; OK and Cancel at the foot
            let close_x = div().id("fn-x")
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_dlg = None;
                    cx.notify();
                }));
            let ok_btn = crate::dlg::primary(&chrome, us, "fn-next", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_next();
                    cx.notify();
                }));
            let cancel_btn = crate::dlg::plain(&chrome, us, "fn-cancel", ui::t!("cancel"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_dlg = None;
                    cx.notify();
                }));
            let label = move |t: &'static str| {
                div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(chrome.text).child(t)
            };
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 375.0, ui::t!("ctx_insert_function"), close_x)
                    .child(crate::dlg::body(us)
                        .child(crate::dlg::field(&chrome, us, true)
                            .text_color(if search_t == "|" { chrome.text3 } else { chrome.text })
                            .child(SharedString::from(if search_t == "|" {
                                format!("|{}", ui::t!("fd_search"))
                            } else {
                                search_t
                            })))
                        .child(label(ui::t!("fd_group")))
                        .child(div().flex().flex_row().items_center().child(cat_head))
                        .child(label(ui::t!("fd_list")))
                        .child(lst)
                        .child(div().text_size(px(us * 12.0)).text_color(chrome.text)
                            .child(SharedString::from(syntax)))
                        .child(div().text_size(px(us * 12.0)).text_color(chrome.text)
                            .min_h(px(us * 40.0))
                            .child(SharedString::from(desc))))
                    .child(crate::dlg::footer(us, ok_btn, cancel_btn)))
        });

        // ---- 関数の引数の画面(本家の第2段) ----
        // 引数ごとの欄と説明、結果の下見。セルをクリックすると欄に参照が入る
        let fn_args_panel = self.fn_args.as_ref().map(|a| {
            // Euro-Office's window: the boxes stand in a bordered area, each with "= value" after it
            let mut rows_el = div().flex().flex_col().gap(px(us * 4.0)).p(px(us * 8.0)).h(px(us * 160.0))
                .border_1().border_color(chrome.control_border).rounded(px(2.0));
            for (i, (name, opt)) in a.names.iter().enumerate() {
                let on = i == a.focus;
                let mut t = a.eds[i].text().to_string();
                if on {
                    let cur = a.eds[i].cursor().min(t.len());
                    t.insert(cur, '|');
                }
                let shown = a.arg_results.get(i).filter(|v| !v.is_empty()).cloned();
                rows_el = rows_el.child(div()
                    .id(SharedString::from(format!("fna{i}")))
                    .flex().flex_row().items_center().gap(px(us * 6.0)).h(px(us * 28.0))
                    .cursor_text()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(a) = &mut this.fn_args {
                            a.focus = i;
                        }
                        cx.notify();
                    }))
                    .child(div().w(px(us * 70.0)).flex_none().text_size(px(us * 11.0))
                        .when(!*opt, |d| d.font_weight(gpui::FontWeight::BOLD))
                        .text_color(chrome.text)
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(name.clone())))
                    .child(div().w(px(us * 285.0)).flex_none().h(px(us * 22.0)).flex().items_center().px_2().bg(chrome.toolbar)
                        .border_1()
                        .border_color(if on { chrome.primary } else { chrome.control_border })
                        .rounded(px(2.0)).text_size(px(us * 12.0))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(t)))
                    .child(div().flex_1().min_w(px(0.0)).text_size(px(us * 11.0)).text_color(chrome.text2)
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(match shown { Some(v) => format!("= {v}"), None => String::new() }))));
            }
            // いまの欄の説明(本家の ad — 引数順。可変長は最後の1つが代表)
            let arg_hint = a
                .names
                .get(a.focus)
                .map(|(n, _)| {
                    let d = a.f.arg_desc().get(a.focus)
                        .or(a.f.arg_desc().last())
                        .copied()
                        .unwrap_or("");
                    format!("{n}: {d}")
                })
                .unwrap_or_default();
            let close_x = div().id("fna-x")
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_args = None;
                    cx.notify();
                }));
            let ok_btn = crate::dlg::primary(&chrome, us, "fna-ok", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_args_ok();
                    cx.notify();
                }));
            let cancel_btn = crate::dlg::plain(&chrome, us, "fna-cancel", ui::t!("cancel"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_args = None;
                    cx.notify();
                }));
            // Back to the list of functions is ours (Euro-Office closes the window)
            let back_btn = crate::dlg::plain(&chrome, us, "fna-back", ui::t!("back_2"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_args = None;
                    this.thin_fn.reset();
                    this.fn_dlg = Some(FnDlg {
                        search: Editor::new(""),
                        group: FN_RECENT,
                        sel: 0,
                        open: false,
                    });
                    cx.notify();
                }));
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 592.0, ui::t!("function_arguments"), close_x)
                    .child(crate::dlg::body(us)
                        .child(div().text_size(px(us * 11.0)).text_color(chrome.text)
                            .child(SharedString::from(format!("{}{}", a.f.name, a.f.args()))))
                        .child(div().text_size(px(us * 11.0)).text_color(chrome.text2)
                            .child(SharedString::from(a.f.desc())))
                        .child(rows_el)
                        .child(div().flex().justify_center().text_size(px(us * 11.0)).text_color(chrome.text)
                            .child(SharedString::from(ui::tf!("function_result", a.result))))
                        .child(div().p(px(us * 8.0)).min_h(px(us * 52.0)).rounded(px(2.0)).bg(chrome.hover)
                            .text_size(px(us * 11.0)).text_color(chrome.text2)
                            .child(SharedString::from(arg_hint)))
                        .child(div().text_size(px(us * 11.0)).text_color(chrome.text3)
                            .child(ui::t!("click_cell_insert_reference"))))
                    .child(div().h(px(1.0)).mb(px(us * 12.0)).bg(chrome.divider))
                    .child(crate::dlg::footer(us, ok_btn, cancel_btn)
                        .child(back_btn)))
        });

        // ---- 終了確認のパネル(窓の中の中央。rfd はスクリーン中央に出て遠い) ----
        // "The macros of this folder are stopped" with the button that trusts the
        // folder: a card at the lower right of the grid area (the notice box of
        // Euro-Office), shown while the open folder is stopped and the user did
        // not close the card for this folder
        let folder_notice = self.folder_notice().map(|d| {
            div().absolute().left(px(us * 24.0)).right(px(us * 24.0)).bottom(px(us * 12.0))
                .flex().flex_col().child(ui::notice::notice_card(
                us,
                &chrome,
                ui::t!("macros_folder_stopped").into(),
                ui::t!("trust_this_folder").into(),
                cx.listener(|this, _, _, cx| this.trust_open_folder(cx)),
                cx.listener(|this, _, _, cx| {
                    this.close_folder_notice();
                    cx.notify();
                }),
            ))
        });
        let msg_panel = self.msg_panel(&chrome, us, cx);
        let quit_panel = self.quit_ask.then(|| {
            let btn = |id: &'static str, label: String, primary: bool| {
                div().id(id).px_3().py_1().rounded_sm().text_size(px(us * 12.5))
                    .border_1()
                    .border_color(if primary { chrome.accent } else { chrome.control_border })
                    .bg(if primary { chrome.accent } else { chrome.toolbar })
                    .text_color(if primary { rgb(0xFFFFFF) } else { rgb(0x1B1B1B) })
                    .cursor_pointer()
                    .child(SharedString::from(label))
            };
            self.dialog_overlay()
                .child(div().w(px(us * 420.0)).p_3().rounded_md().bg(chrome.toolbar)
                    .border_1().border_color(chrome.divider).rounded(px(8.0)).shadow_lg()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .flex().flex_col().gap_2()
                    .child(div().text_size(px(us * 13.0)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(chrome.accent)
                        .child(ui::t!("there_unsaved_changes")))
                    .child(div().text_size(px(us * 12.0))
                        .child(ui::t!("save_quit_enter_save")))
                    .child(div().flex().flex_row().gap_2().justify_center()
                        .child(btn("q-save", ui::t!("save_quit").to_string(), true)
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.quit_ask = false;
                                this.save(true, cx);
                                cx.notify();
                            })))
                        .child(btn("q-drop", ui::t!("quit_without_saving").to_string(), false)
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.release_lock();
                                cx.quit();
                            })))
                        .child(btn("q-cancel", ui::t!("cancel").to_string(), false)
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.quit_ask = false;
                                this.status = ui::t!("quit_cancelled").into();
                                cx.notify();
                            })))))
        });

        // ---- 固定した枠の境目(表示タブの「固定した枠に影を付ける」) ----
        // 見た目だけ。マウスは受けない。本家の作法: 影あり=固定の開始
        // 位置にひかえめな緑の線+薄い影、影なし=灰色の線だけ
        let freeze_shadow: Vec<gpui::AnyElement> = {
            let mut bands = Vec::new();
            // 分割の仕切り。固定の線より太い灰色の帯にして、**動かせる境目**と
            // 留まっている境目を見分けられるようにする
            {
                let (top, left, _) = self.split_edge();
                let divider = rgb(0x9AA5AE);
                if let Some(y) = top {
                    bands.push(div().absolute().left(px(0.0)).top(px(y - 2.0))
                        .w_full().h(px(4.0)).bg(divider).into_any_element());
                }
                if let Some(x) = left {
                    bands.push(div().absolute().left(px(x - 2.0)).top(px(0.0))
                        .w(px(4.0)).h_full().bg(divider).into_any_element());
                }
            }
            if let Some(f) = self.frozen {
                let c0 = self.visible_cols().first().copied().unwrap_or(0);
                let r0 = self.visible_rows().first().copied().unwrap_or(0);
                // Euro-Office: a 1 px grey line on the edge and, with the shadow on (its default,
                // Main.js sse-freeze-shadow), a soft shadow of about 8 px fading away from it.
                // The horizontal line stops at the vertical scroll bar.
                let line = rgb(0x818181);
                let shadow = |angle: f32| {
                    let from: gpui::Hsla = gpui::rgba(0x00000021).into();
                    let to: gpui::Hsla = gpui::rgba(0x00000000).into();
                    gpui::linear_gradient(angle, gpui::linear_color_stop(from, 0.0), gpui::linear_color_stop(to, 1.0))
                };
                let (ext_r, _) = self.sheet().extent();
                let fit_r = self.rows_snug();
                let v_bar = ui::scrollbar::Metrics {
                    content: (ext_r.max(self.view.row + fit_r) + 1) as f32,
                    view: fit_r as f32, offset: self.view.row as f32, step: 1.0,
                }.scrolls();
                let bar_w = if v_bar && self.part.is_none() { us * ui::scrollbar::THICKNESS } else { 0.0 };
                if f.row > 0 {
                    if let Some((_, _, _, y1)) =
                        self.range_px(Pos::new(f.row - 1, c0), Pos::new(f.row - 1, c0))
                    {
                        if self.freeze_shadow {
                            bands.push(div().absolute().left(px(0.0)).right(px(bar_w)).top(px(y1))
                                .h(px(8.0)).bg(shadow(180.0))
                                .into_any_element());
                        }
                        bands.push(div().absolute().left(px(0.0)).right(px(bar_w)).top(px(y1 - 1.0))
                            .h(px(1.0)).bg(line)
                            .into_any_element());
                    }
                }
                if f.col > 0 {
                    if let Some((_, _, x1, _)) =
                        self.range_px(Pos::new(r0, f.col - 1), Pos::new(r0, f.col - 1))
                    {
                        if self.freeze_shadow {
                            bands.push(div().absolute().left(px(x1)).top(px(0.0)).bottom(px(0.0))
                                .w(px(8.0)).bg(shadow(90.0))
                                .into_any_element());
                        }
                        bands.push(div().absolute().left(px(x1 - 1.0)).top(px(0.0)).bottom(px(0.0))
                            .w(px(1.0)).bg(line)
                            .into_any_element());
                    }
                }
            }
            bands
        };

        // ---- 結合の重ね描き ----
        // 結合はモデル(merges)と保存が正しくても、格子のセル割りでは
        // 「左上のセル1コマに切れた値+残る格子線」にしか見えない(発注者
        // 報告 2026-08-08)。範囲全体を不透明で覆い、値・書式・選択の枠を
        // ここで描く — マウスは受けない(InputSink が上で受ける)
        // フィルハンドル(選択枠の右下の小さな四角)と、ドラッグ中の
        // 写し先の枠。押す側の当たり判定は state.rs の mouse_down_at
        // (±5px)— 見た目と当たりの中心を同じ range_px から取る
        let fill_handle_overlay: Vec<gpui::AnyElement> = {
            let mut out = Vec::new();
            if self.tool.is_none() && self.macro_dlg.is_none() && !self.object_selected() {
                let (fa, fb) = self.fill_corner();
                if let Some((_, _, x1, y1)) = self.range_px(fa, fb) {
                    out.push(
                        div().absolute()
                            .left(px(x1 - 4.0)).top(px(y1 - 4.0))
                            .w(px(7.0)).h(px(7.0))
                            .bg(chrome.accent)
                            .border_1().border_color(gpui::white())
                            .into_any_element(),
                    );
                }
                if let Some((a, _, to, _)) = self.fill_drag {
                    if let Some((x0, y0, x1, y1)) = self.range_px(a, to) {
                        out.push(
                            div().absolute()
                                .left(px(x0)).top(px(y0))
                                .w(px(x1 - x0)).h(px(y1 - y0))
                                .border_2().border_color(chrome.accent)
                                .into_any_element(),
                        );
                    }
                }
            }
            out
        };
        let merge_overlays: Vec<gpui::AnyElement> = {
            let mut out = Vec::new();
            let merges = self.sheet().merges.clone();
            for (a, b) in merges {
                let rect = self.range_px(a, b);
                if std::env::var_os("JO_MERGE_LOG").is_some() {
                    eprintln!("merge {}:{} rect={rect:?}", a.a1(), b.a1());
                }
                let Some((x0, y0, x1, y1)) = rect else { continue };
                let cell_hold = self.shown_cell(a);
                let cell = cell_hold.as_deref();
                let mut f = cell.map(|x| x.fmt.clone()).unwrap_or_default();
                if let Some(tl) = book::table_style::look_at(&self.sheet().tables, &self.book.theme, a) {
                    tl.apply(&mut f);
                }
                let v = cell.map(|x| x.value.clone()).unwrap_or(Value::Empty);
                let mut shown = book::format_value(&v, f.number_format.as_deref(), self.book.date1904);
                // 結合の上で編集中は、打ちかけを結合の枠の中に見せる(セルと同じ)
                // (not while it is only selected: it shows its value until editing starts)
                if self.cursor == a && (self.editing() || self.edit_armed) {
                    shown = String::new(); // the editor box draws it
                }
                // 下地: 塗り > 白。選択に入っていれば緑を混ぜる(セルと同じ)
                let mut base = f.fill.as_deref().map(hex).unwrap_or(gpui::Rgba {
                    r: 1.0, g: 1.0, b: 1.0, a: 1.0,
                });
                let sel_on = self.anchor.is_some() && !self.object_selected() && {
                    let (sa, sb) = self.sel_rect();
                    sa.row <= a.row && b.row <= sb.row && sa.col <= a.col && b.col <= sb.col
                };
                if sel_on && Some(a) != Some(self.active_cell()) {
                    base = tint(base, 0.20);
                }
                // The merged area takes its top-left cell's fill, gradients and
                // patterns included, as a single cell does (`cell_background`);
                // before 2026-10-15 only a solid fill was drawn here
                let (bgv, pat) = cell_background(&f, base);
                let mut d = div().absolute()
                    .left(px(x0)).top(px(y0))
                    .w(px((x1 - x0).max(2.0))).h(px((y1 - y0).max(2.0)))
                    .bg(bgv)
                    .px(px(2.0 * self.zoom)).flex().overflow_hidden()
                    .font_family(self.font_name.clone())
                    .text_size(px(cell_font_px(f.size_c, self.zoom)));
                if let Some(pt) = pat {
                    // A pattern lies over the fill and under the text
                    d = d.child(div().absolute().inset_0().bg(pt));
                }
                match f.valign {
                    book::VAlign::Top => d = d.items_start(),
                    book::VAlign::Middle => d = d.items_center(),
                    book::VAlign::Bottom => d = d.items_end(),
                    book::VAlign::Distribute => d = d.items_start(),
                }
                // A moment with a zone is a date and time: right-aligned like a
                // number, and never read as markdown (Los_Angeles has a `_`)
                let is_num = matches!(v, Value::Number(_) | Value::Zoned { .. });
                d = match f.align {
                    HAlign::Left => d.justify_start(),
                    HAlign::Center => d.justify_center(),
                    HAlign::Right => d.justify_end(),
                    HAlign::Justify => d.justify_between(),
                    // セルと同じ扱い(model.rs の断り書きのとおり、
                    // 選択範囲内で中央は今のところただの中央)
                    HAlign::CenterContinuous => d.justify_center(),
                    HAlign::Distribute => d.justify_between(),
                    HAlign::General if is_num => d.justify_end(),
                    HAlign::General => d.justify_start(),
                };
                if f.bold { d = d.font_weight(gpui::FontWeight::BOLD); }
                if f.italic { d = d.italic(); }
                if f.underline { d = d.underline(); }
                if f.strike { d = d.line_through(); }
                // A font with no colour is automatic (ECMA-376 18.8.22): black, as in a single cell
                d = d.text_color(f.color.as_deref().map(hex).unwrap_or(AUTO_CELL_TEXT));
                if let Some(name) = self.eff_font(&f) {
                    d = self.in_face(d, &name);
                }
                // カーソルが結合の上なら選択の枠(セルと同じ緑)
                if self.cursor == a && self.anchor.is_none() && !self.object_selected() {
                    d = d.border_2().border_color(chrome.accent);
                } else {
                    // 引いてある罫線の辺を外周に(実線で。細部の線種はセル側と同じ
                    // 描き分けまではしない — 結合の見た目の要は「1つに見える」こと)。
                    // **relative() は呼ばない** — この div は absolute で置いて
                    // あり、relative() は置き場の指定を打ち消して重ね描きごと
                    // 流してしまう(2026-08-14 発注者報告「中央に来ない」の正体。
                    // カーソルが乗っている時だけ if 枝を通って正しく見えていた)。
                    // absolute の親でも、中の absolute はそのまま効く
                    // The right and bottom edge of a merged cell are those of the cells on that
                    // side (a border laid on the outline sits on them, not on the top-left cell)
                    let mut bs = f.borders;
                    let edge_of = |p: Pos| self.sheet().get(p).map(|c| c.fmt.borders);
                    for p in [Pos::new(a.row, b.col), b] {
                        if let Some(e) = edge_of(p).filter(|e| e.right.on) {
                            bs.right = e.right;
                            break;
                        }
                    }
                    for p in [Pos::new(b.row, a.col), b] {
                        if let Some(e) = edge_of(p).filter(|e| e.bottom.on) {
                            bs.bottom = e.bottom;
                            break;
                        }
                    }
                    let bs = &bs;
                    let bar = |horiz: bool, start: bool, e: book::Edge| {
                        let col = e.color.map(rgb).unwrap_or(rgb(0x1B1B1B));
                        let t = e.style.px().max(1.0);
                        let b = div().absolute();
                        let b = match (horiz, start) {
                            (true, true) => b.left(px(0.0)).top(px(0.0)).w_full().h(px(t)),
                            (true, false) => b.left(px(0.0)).bottom(px(0.0)).w_full().h(px(t)),
                            (false, true) => b.top(px(0.0)).left(px(0.0)).h_full().w(px(t)),
                            (false, false) => b.top(px(0.0)).right(px(0.0)).h_full().w(px(t)),
                        };
                        b.bg(col)
                    };
                    let mut kids: Vec<gpui::AnyElement> = Vec::new();
                    if bs.top.on { kids.push(bar(true, true, bs.top).into_any_element()); }
                    if bs.bottom.on { kids.push(bar(true, false, bs.bottom).into_any_element()); }
                    if bs.left.on { kids.push(bar(false, true, bs.left).into_any_element()); }
                    if bs.right.on { kids.push(bar(false, false, bs.right).into_any_element()); }
                    d = d.children(kids);
                }
                if f.rotation == Some(255) {
                    let kids = self.tate_block(&f, &shown, x1 - x0, y1 - y0);
                    out.push(d.children(kids).into_any_element());
                } else if matches!(f.align, HAlign::Distribute | HAlign::Justify) && !shown.is_empty() {
                    let blk = self.spread_block(window, &f, f.italic, &shown, x1 - x0 - 4.0 * self.zoom);
                    out.push(d.justify_start().child(blk).into_any_element());
                } else {
                    out.push(d.child(self.one_line_body(a, shown, f.italic, self.eff_font(&f).as_deref())).into_any_element());
                }
            }
            out
        };

        // ---- ピボットの塊の枠 ----
        // 集計はただのセルに見えて紛らわしい(発注者 2026-08-07)。いつも薄い
        // 枠で「特別な塊」だと見せ、カーソルが載ったら濃く+「ピボット」の札。
        // マウスは受けない
        let pivot_frames: Vec<gpui::AnyElement> = {
            let name = &self.book.sheets[self.active].name;
            let mut out = Vec::new();
            for (pi, d) in self.book.pivots.iter().enumerate() {
                if d.sheet != *name || d.size.0 == 0 {
                    continue;
                }
                let a = d.dest;
                let b = Pos::new(a.row + d.size.0 - 1, a.col + d.size.1 - 1);
                let Some((x0, y0, x1, y1)) = self.range_px(a, b) else { continue };
                let inside = on_pivot
                    && self.cursor.row >= a.row && self.cursor.row <= b.row
                    && self.cursor.col >= a.col && self.cursor.col <= b.col;
                // No label is drawn; the owner decided on 2026-08-07 that it covers the
                // cell contents and gets in the way. A heavy border, the purple tab and
                // the note in the status bar are enough
                let mut f = div().absolute()
                    .left(px(x0)).top(px(y0))
                    .w(px((x1 - x0).max(2.0))).h(px((y1 - y0).max(2.0)))
                    .border_color(rgb(0x8A63C9)).rounded_sm();
                f = if inside { f.border_2() } else { f.border_1() };
                out.push(f.into_any_element());
                // 見出しの ▼(ピボット内の絞り込み)。Excel と同じく、
                // 1行目の札(合計 / 金額・月)がある形では、月の札に列の ▼、
                // 見出し行の行の欄に行の ▼ を置く
                let mut spots: Vec<(Pos, String)> = Vec::new();
                for (col, row, field) in crate::py::pivot_heads(d) {
                    if col < d.size.1 && row < d.size.0 {
                        spots.push((Pos::new(a.row + row, a.col + col), field));
                    }
                }
                for (hp, field) in spots {
                    let Some((hx0, hy0, hx1, hy1)) = self.range_px(hp, hp) else { continue };
                    if hx1 - hx0 < 30.0 {
                        continue; // 細すぎる列には出さない(文字に被る)
                    }
                    let hidden: std::collections::BTreeSet<String> = self
                        .book
                        .pivots[pi]
                        .hide
                        .iter()
                        .find(|(f, _)| *f == field)
                        .map(|(_, vs)| vs.iter().cloned().collect())
                        .unwrap_or_default();
                    let active = !hidden.is_empty();
                    out.push(
                        div().id(SharedString::from(format!("pflt{pi}-{}-{}", hp.row, hp.col)))
                            .absolute()
                            .left(px(hx1 - 15.0))
                            .top(px(hy0 + ((hy1 - hy0) - 13.0).max(0.0) / 2.0))
                            .w(px(13.0)).h(px(13.0)).rounded_sm()
                            .flex().items_center().justify_center()
                            .bg(if active { rgb(0xFFFFFF) } else { rgb(0x5C86D6) })
                            .text_color(if active { chrome.accent } else { chrome.toolbar })
                            .text_size(px(9.0))
                            .cursor_pointer()
                            .child("▼")
                            .on_mouse_down(gpui::MouseButton::Left, {
                                let field = field.clone();
                                let hidden = hidden.clone();
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.anchor = None;
                                    this.cursor = hp;
                                    this.sync_input();
                                    this.pivot_flt =
                                        Some((pi, field.clone(), hidden.clone()));
                                    this.pivot_filter_pick();
                                    cx.notify();
                                })
                            })
                            .into_any_element(),
                    );
                }
            }
            out
        };

        // ---- コピーした範囲の破線(蟻の行進の静止版) ----
        // セルの罫線と混ざらないよう、重ね描きの1枚で囲む。マウスは受けない
        let ants = self.clip_range.and_then(|(si, a, b)| {
            if si != self.active {
                return None;
            }
            self.range_px(a, b).map(|(x0, y0, x1, y1)| {
                div().absolute()
                    .left(px(x0)).top(px(y0))
                    .w(px((x1 - x0).max(2.0))).h(px((y1 - y0).max(2.0)))
                    .border_2().border_dashed().border_color(chrome.accent)
            })
        });

        // ---- 紙の切れ目(改ページプレビューの破線) ----
        // 刷る側と**同じ数え方**(paper::grid::page_starts)。手で入れた
        // 区切りは濃い実線、紙が尽きて自然に切れる所は薄い破線 —
        // 「自分で決めた線」と「勝手に決まった線」を見分けられるように
                let break_lines: Vec<gpui::AnyElement> = if self.show_breaks {
            let (rows, cols) = self.page_breaks_now();
            let sh = self.sheet();
            let (manual_r, manual_c) = (sh.row_breaks.clone(), sh.col_breaks.clone());
            let first_col = self.visible_cols().first().copied().unwrap_or(0);
            let first_row = self.visible_rows().first().copied().unwrap_or(0);
            let mut out: Vec<gpui::AnyElement> = Vec::new();
            for r in rows {
                let Some((_, y)) = self.cell_origin_px(Pos::new(r, first_col)) else { continue };
                let man = manual_r.contains(&r);
                // **幅は明示する。** left+right だけだと幅が 0 に潰れて
                // 何も描かれない(踏んで直した)
                // **1px だと破線が潰れて実線に見える**(実機で見て 2px に)
                let mut d = div().absolute().left(px(self.head_w())).top(px(y))
                    .w(px((self.view_w_px - self.head_w()).max(0.0)))
                    .h(px(2.0)).border_t_2()
                    .border_color(if man { chrome.accent } else { chrome.control_border });
                if !man {
                    d = d.border_dashed();
                }
                out.push(d.into_any_element());
            }
            for c in cols {
                let Some((x, _)) = self.cell_origin_px(Pos::new(first_row, c)) else { continue };
                let man = manual_c.contains(&c);
                let mut d = div().absolute().top(px(self.head_h())).left(px(x))
                    .h(px((self.view_h_px - self.head_h()).max(0.0)))
                    .w(px(2.0)).border_l_2()
                    .border_color(if man { chrome.accent } else { chrome.control_border });
                if !man {
                    d = d.border_dashed();
                }
                out.push(d.into_any_element());
            }
            out
        } else {
            Vec::new()
        };

        // ---- カーソルのセルの付記(コメント・リンク) ----
        let mut tip_lines: Vec<String> = Vec::new();
        if let Some(u) = self.sheet().links.get(&self.cursor) {
            tip_lines.push(ui::tf!("link_ctrl_click_opens", u));
        }
        let tip = if tip_lines.is_empty() {
            None
        } else {
            self.cell_origin_px(self.cursor).map(|(x, y)| {
                let mut t = div().absolute()
                    .left(px(x + self.col_px(self.cursor.col) + 6.0))
                    .top(px(y))
                    .max_w(px(280.0)).p_2().rounded_md()
                    .bg(rgb(0xFFF9DB)).border_1().border_color(rgb(0xE0C97F)).shadow_lg();
                for line in tip_lines {
                    t = t.child(div().text_size(px(us * 11.5)).text_color(rgb(0x5C4A00))
                        .child(SharedString::from(line)));
                }
                t
            })
        };

        // ---- The comment of the cell: the popup beside it (Euro-Office's comment window) ----
        let comment_popup = self.comment_popup(&chrome, us, cx);

        // ---- 入力のパネル(名前の定義など) ----
        let prompt_panel = self.prompt.as_ref().filter(|(k, _)| !matches!(*k, "comment" | "comment-reply" | "sheet-rename" | "shape-text")).map(|(kind, ed)| {
            let (a, b) = self.sel_rect();
            let range = if self.anchor.is_some() {
                format!("{}:{}", a.a1(), b.a1())
            } else {
                a.a1()
            };
            let title = match *kind {
                "name" => ui::tf!("define_name_name", range),
                "comment" => ui::tf!("comment_empty_enter_removes", self.cursor.a1()),
                "link" => ui::tf!("hyperlink_url_sheet_b5", self.cursor.a1()),
                "link-text" => ui::tf!("display_text_what_shows", self.cursor.a1()),
                "cond-gt" => ui::tf!("conditional_formatting_colour_values", range),
                "cond-lt" => ui::tf!("conditional_formatting_colour_values_less", range),
                "cond-between" => ui::tf!("conditional_format_fill_when", range),
                "cond-text" => ui::tf!("conditional_format_text_look", range),
                "cond-top" => ui::tf!("conditional_format_top_how", range),
                "cond-bottom" => ui::tf!("conditional_format_bottom_how", range),
                "split-delim" => ui::tf!("text_columns_split_what", range),
                "shape-text" => ui::t!("shape_text_empty_enter").to_string(),
                "shape-fill-rgb" => ui::t!("shape_fill_six_hex").to_string(),
                "shape-line-rgb" => ui::t!("shape_line_six_hex").to_string(),
                "shape-rot" => ui::t!("shape_rotation_angle_degrees").to_string(),
                "shape-alpha" => ui::t!("shape_alpha_percent").to_string(),
                "img-w" | "img-h" => ui::t!("rp_image_size_cm").to_string(),
                "py" => ui::t!("python_one_line_code").to_string(),
                "dt-col" => ui::t!("data_table_1_2").to_string(),
                "dt-row" => ui::t!("data_table_2_2").to_string(),
                "goal-target" => ui::t!("goal_seek_target_cell").to_string(),
                "goal-var" => ui::tf!("solving_which_cell_may", self.goal.map(|(p, v)| format!("{}={v}", p.a1())).unwrap_or_default()),
                "chat" => ui::t!("chat_leave_message_chat").to_string(),
                "equation" => ui::t!("equation_type_tex_typeset").to_string(),
                "table-resize" => ui::t!("resize_table_new_range").to_string(),
                "prop-author-add" => ui::t!("add_author_one_name").to_string(),
                "prop-add-name" => ui::t!("add_property_1_3").to_string(),
                "prop-add-type" => ui::t!("add_property_2_3").to_string(),
                "prop-add-value" => ui::tf!("add_property_3_3", self.prop_add.as_ref().map(|(n, k)| format!("{n}({})", k.label())).unwrap_or_default()),
                "prop-title" => ui::t!("workbook_info_title").to_string(),
                "prop-keywords" => ui::t!("workbook_info_tags").to_string(),
                "prop-subject" => ui::t!("workbook_info_subject").to_string(),
                "prop-desc" => ui::t!("workbook_info_comments").to_string(),
                "pw-open" => ui::t!("encrypted_workbook_password").to_string(),
                "pw-set" => ui::t!("encryption_1_2_password").to_string(),
                "pw-set2" => ui::t!("encryption_2_2_same").to_string(),
                "sheet-rename" => ui::t!("rename_sheet").to_string(),
                "large-table" => ui::t!("large_table_file_label").to_string(),
                "phonetic-edit" => ui::t!("phonetic_edit_label").to_string(),
                "sort-by" => ui::t!("sort_criteria_strongest_first").to_string(),
                "numfmt-custom" => ui::t!("number_format_code_e").to_string(),
                "border-color-rgb" => ui::t!("line_colour_6_hex").to_string(),
                "font-color-rgb" => ui::t!("font_colour_6_hex").to_string(),
                "fill-color-rgb" => ui::t!("fill_colour_6_hex").to_string(),
                "fill-bg-rgb" => ui::t!("pattern_background_colour_six").to_string(),
                "comment-reply" => ui::t!("add_reply_goes_end").to_string(),
                "user-name" => ui::t!("comment_signature_name_leave").to_string(),
                "time-zone" => ui::t!("time_zone_prompt").to_string(),
                "text-angle" => ui::t!("text_angle_number_90").to_string(),
                "hf-edit" => ui::t!("header_footer_text_section").to_string(),
                "name-range" => ui::t!("name_content_location_b12").to_string(),
                "csv-delim" => ui::t!("one_delimiter_character_e").to_string(),
                "csv-dest" => ui::t!("destination_top_left_cell").to_string(),
                "calc-iter" => ui::t!("iterative_calculation_max_passes_max").to_string(),
                "pivot-label" => ui::t!("label_filter_e_g").to_string(),
                "pivot-vfilter" => ui::t!("value_filter_e_g").to_string(),
                "pivot-group-width" => ui::t!("group_numeric_width_enter").to_string(),
                "col-width" => ui::t!("column_width_0_255").to_string(),
                "row-height" => ui::t!("row_height_0_409").to_string(),
                "subtotal-by" => ui::t!("subtotal_1_2_group").to_string(),
                "subtotal-vals" => ui::t!("subtotal_2_2_headings").to_string(),
                _ => String::new(),
            };
            // キャレットは | で見せる(writer の検索欄と同じ割り切り)。
            // パスワードは伏せ字
            // **キャレットは文字の数で置く。** `ed.cursor()` は打った字への
            // **バイト**位置で、伏せ字は `●`(3バイト)なので、そのまま
            // 差し込むと文字の途中を割ることになる — Rust はそこで落ちる。
            // 実際、パスワードを1文字打っただけで calc が落ちていた
            // (2026-08-12。3の倍数のときだけ偶然通っていた)
            let raw = ed.text();
            let before = raw[..ed.cursor().min(raw.len())].chars().count();
            // 伏せる欄かどうか。**伏せたまま打ち間違えると気づけない**ので、
            // 目のボタンで一時的に見せられる(2026-08-13、台帳
            // 「パスワード表示/非表示アイコン」)。小窓を開くたび伏せ字に戻る
            let is_pw = matches!(*kind, "pw-open" | "pw-set" | "pw-set2");
            let mut text = if is_pw && !self.pw_show {
                "●".repeat(raw.chars().count())
            } else {
                raw.to_string()
            };
            let at = text.char_indices().nth(before).map_or(text.len(), |(i, _)| i);
            text.insert(at, '|');
            // パネルは表の中央に出す(発注者 2026-08-06「表示位置を見直す」)。
            // 外側の受け皿は聞き手を持たない = 後ろのセルの操作を遮らない
            // Euro-Office's dialog window (calc/src/dlg.rs). The header is the short name
            // Euro-Office uses where it has one; the sentence that asks stays above the field.
            let head_title: SharedString = match *kind {
                "row-height" => ui::t!("ctx_custom_row").into(),
                "col-width" => ui::t!("ctx_custom_col").into(),
                "sheet-rename" => ui::t!("tabm_rename").into(),
                "large-table" => ui::t!("large_table").into(),
                "phonetic-edit" => ui::t!("phonetic_edit").into(),
                "name" | "name-range" => ui::t!("define_name").into(),
                "link" | "link-text" => ui::t!("hyperlink_menu").into(),
                _ => SharedString::from(title.clone()),
            };
            let show_label = head_title.as_ref() != title.as_str();
            let close_x = div().id("prompt-x")
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.cancel_now(cx);
                    cx.notify();
                }));
            let ok_btn = crate::dlg::primary(&chrome, us, "prompt-ok", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.finish_prompt(cx);
                    cx.notify();
                }));
            let cancel_btn = crate::dlg::plain(&chrome, us, "prompt-cancel", ui::t!("cancel"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.cancel_now(cx);
                    cx.notify();
                }));
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 380.0, head_title.clone(), close_x)
                .child(crate::dlg::body(us)
                .children(show_label.then(|| div().text_size(px(us * 12.0)).text_color(chrome.text2)
                    .child(SharedString::from(title.clone()))))
                .child(div().flex().flex_row().items_center().gap_1()
                    .child(crate::dlg::field(&chrome, us, true).flex_1()
                        .font_family(self.font_name.clone())
                        .child(SharedString::from(text)))
                    .when(is_pw, |d| {
                        // 伏せ字の入切。**押しても打鍵の行き先は小窓のまま**
                        let on = self.pw_show;
                        d.child(div().id("pw-eye")
                            .w(px(us * 28.0)).h(px(us * 28.0)).flex().items_center().justify_center()
                            .rounded_sm().cursor_pointer()
                            .border_1().border_color(chrome.control_border)
                            .bg(if on { chrome.hover } else { chrome.toolbar })
                            // Euro-Office's eye, crossed out while the password is shown
                            .child(ui::icon(if on { "btn-hide-password" } else { "btn-show-password" }, us * 20.0, &chrome))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                                |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.pw_show = !this.pw_show;
                                    cx.notify()
                                })))
                    }))
                .child(div().mt_1().text_size(px(us * 10.5)).text_color(chrome.text2)
                    .child(match *kind {
                        "name" => "Enter で決定 / Esc で取消。定義した名前は式の中で使えます(=単価*2)",
                        "split-delim" => "選択した列の文字を割って、右の列へ並べます(右は上書き)",
                        "shape-text" => "図形を選んで Enter でいつでも書き直せます",
                        "py" => "b=ブック s=シート / @edit 名前 で .py を編集 / @名前 実行 / @list 一覧 / @計算 手で計算",
                        "dt-col" | "dt-row" => "選んだ四角の左の列と上の行に入力値、上の行に式(2変数は角に式)。その時の値で埋めます",
                        "goal-target" | "goal-var" => "式のセルが目標の値になるよう、変えるセルの数を探します",
                        "chat" => "生放送ではありません — ファイル越しの言伝。最近の言伝は下の状態行に",
                        "equation" => "例: \\frac{a}{b} / \\sqrt{x^2+1} / \\sum_{i=1}^n i^2 / \\int_0^1 x\\,dx(計算はしません — セルの式とは別物)",
                        "pw-open" => "間違えると開けません(パネルは残ります)。Esc で開くのをやめる",
                        "pw-set" => "次の保存から AES-128 で包みます。Excel や LibreOffice でも開けます",
                        "pw-set2" => "打ち間違えたパスワードで包むと、そのファイルは誰にも開けません。だから2回聞きます",
                        "subtotal-by" => "使える見出しは下の状態行に出ています。並べ替えてから使うと区切りがまとまります",
                        "subtotal-vals" => "空のまま Enter = 数の列全部に入れます。畳んでも小計と総計は残ります",
                        "pivot-rows" | "pivot-cols" => "使える見出しは下の状態行に出ています。Enter で次へ / Esc で取消",
                        "pivot-val" => "例: 金額 合計。集計は 合計/平均/個数/最大/最小(省けば合計)",
                        // Euro-Office's dialogs carry no line about the keys
                        _ => "",
                    })))
                .child(crate::dlg::footer(us, ok_btn, cancel_btn)))
        });

        // ---- データの入力規則のパネル(本家の3タブのダイアログの形 —
        //      設定 / メッセージを入力 / エラー警告、OK・キャンセル) ----
        let dv_panel = self.dv_dlg.as_ref().map(|d| {
            let (tab, kindi, opi, styl, menu, focus) =
                (d.tab, d.kind, d.op, d.err_style, d.menu, d.focus);
            let (allow_blank, apply_same, hide_arrow) =
                (d.allow_blank, d.apply_same, d.hide_arrow);
            let show = |i: usize| -> String {
                let mut t = d.eds[i].text().to_string();
                if focus == i {
                    let cur = d.eds[i].cursor().min(t.len());
                    t.insert(cur, '|');
                }
                if t.is_empty() { t = " ".into() }
                t
            };
            // 欄(クリックで打鍵の宛先に。キャレットは | で見せる)
            let field = |i: usize, cx: &mut Context<Self>| {
                div().id(SharedString::from(format!("dv-f{i}")))
                    .w_full().px_2().py_1().bg(chrome.toolbar)
                    .border_1().rounded_sm()
                    .border_color(if focus == i { chrome.primary } else { chrome.control_border })
                    .text_size(px(us * 12.5)).font_family(self.font_name.clone())
                    .whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(show(i)))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(d) = &mut this.dv_dlg {
                            d.focus = i;
                            d.combo_focus = false;
                            d.menu = 0;
                        }
                        cx.notify();
                    }))
            };
            let label = |t: String| {
                div().text_size(px(us * 11.0)).text_color(chrome.text2)
                    .child(SharedString::from(t))
            };
            // ドロップダウンの頭(押すと下に選択肢が伸びる)
            // The Allow box has the focus ring while the window has no field to type in
            let ring = d.combo_focus && tab == 0 && matches!(kindi, 0 | 5);
            let drop = |mid: u8, text: String, cx: &mut Context<Self>| {
                ui::controls::combo(SharedString::from(format!("dv-m{mid}")), SharedString::from(text), menu == mid || (mid == 1 && ring), true, &chrome, us, cx,
                    move |this: &mut Calc, _| {
                        if let Some(d) = &mut this.dv_dlg {
                            d.menu = if d.menu == mid { 0 } else { mid };
                        }
                    })
                    .w_full()
            };
            // 開いた選択肢。mid=1 許可 / 2 データ / 3 スタイル
            //
            // **描くのは ui::picklist**(2026-08-20。DESIGN の手順3)。
            // リボンの一覧と同じ見た目・同じキー操作にします。
            // *流れの中に置きます*(`None`)— 小窓の中で下に伸びる形なので、
            // 浮かせると小窓の縁で切れます
            let options = |mid: u8, items: Vec<String>, cx: &mut Context<Self>| {
                let order: Vec<(String, String)> =
                    items.into_iter().enumerate().map(|(i, n)| (i.to_string(), n)).collect();
                let sel = match mid {
                    1 => kindi,
                    2 => opi,
                    _ => styl,
                };
                ui::picklist::panel(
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
                    None,
                    None,
                    None,
                    &order,
                    sel,
                    |_| ui::picklist::Deco::default(),
                    cx,
                    move |this: &mut Calc, key, _| {
                        let Ok(i) = key.parse::<usize>() else { return };
                        if let Some(d) = &mut this.dv_dlg {
                            match mid {
                                1 => d.kind = i,
                                2 => d.op = i,
                                _ => d.err_style = i,
                            }
                            d.menu = 0;
                        }
                    },
                )
            };
            // The check boxes: which 1 ignore blank, 2 apply to the other cells, 3 hide the arrow
            let check = |which: u8, on: bool, text: String, cx: &mut Context<Self>| {
                // Euro-Office greys "Ignore blank" and "apply to all" for "Any value"
                let toggle = move |this: &mut Calc, v: bool, _: &mut Context<Self>| {
                    if let Some(d) = &mut this.dv_dlg {
                        match which {
                            1 => d.allow_blank = v,
                            3 => d.hide_arrow = v,
                            _ => d.apply_same = v,
                        }
                    }
                };
                let (id, off) = (SharedString::from(format!("dv-c{which}")), kindi == 0 && which != 3);
                if which == 2 {
                    // Euro-Office wraps the long label of "apply to all" inside its column
                    ui::ribbonw::check_box_wrap(id, &text, on, off, 300.0, &chrome, us, cx, toggle).into_any_element()
                } else {
                    ui::ribbonw::check_box(id, &text, on, off, &chrome, us, cx, toggle).into_any_element()
                }
            };
            // 許可の見出し(読めない種類は「このまま保持」と正直に言う)
            let kind_label: String = if kindi == 8 {
                let k = d.keep.as_ref().map(|v| v.kind.clone()).unwrap_or_default();
                let name = match k.as_str() {
                    "date" => ui::t!("date").to_string(),
                    "time" => ui::t!("time").to_string(),
                    _ => ui::t!("custom").to_string(),
                };
                ui::tf!("kept", name).to_string()
            } else {
                dv_kinds()[kindi].to_string()
            };
            // 中身(右側)。タブごとに組む
            let mut pane = div().flex_1().flex().flex_col().gap_2().p_3()
                .text_color(chrome.text);
            match tab {
                0 => {
                    let mut row = div().flex().flex_row().gap_3()
                        .child(div().flex_1().flex().flex_col().gap_1()
                            .child(label(ui::t!("allow").to_string()))
                            .child(drop(1, kind_label, cx)));
                    // Euro-Office shows the Data box beside Allow at all times; it is off when the kind
                    // has no operator
                    if matches!(kindi, 1 | 2 | 4 | 5 | 6) {
                        row = row.child(div().flex_1().flex().flex_col().gap_1()
                            .child(label(ui::t!("data").to_string()))
                            .child(drop(2, dv_ops()[opi].1.to_string(), cx)));
                    } else {
                        row = row.child(div().flex_1().flex().flex_col().gap_1().opacity(chrome.disabled_opacity)
                            .child(label(ui::t!("data").to_string()))
                            .child(ui::controls::combo("dv-m2-off", SharedString::from(dv_ops()[0].1.to_string()), false, false, &chrome, us, cx, |_, _| {}).w_full()));
                    }
                    pane = pane.child(row);
                    if menu == 1 {
                        pane = pane.child(options(1,
                            dv_kinds().iter().map(|s| s.to_string()).collect(), cx));
                    }
                    if menu == 2 {
                        pane = pane.child(options(2,
                            dv_ops().iter().map(|(_, n)| n.to_string()).collect(), cx));
                    }
                    pane = pane.child(check(1, allow_blank, ui::t!("ignore_blank").to_string(), cx));
                    match kindi {
                        3 => {
                            pane = pane
                                .child(label(ui::t!("source").to_string()))
                                .child(field(0, cx))
                                .child(label(ui::t!("type_options_directly_b").to_string()))
                                .child(check(3, hide_arrow, ui::t!("hide_cell").to_string(), cx));
                        }
                        7 => {
                            pane = pane
                                .child(label(ui::t!("formula_2").to_string()))
                                .child(field(0, cx));
                        }
                        1 | 2 | 4 | 5 | 6 => {
                            // 間・間以外 = 最小と最大。等しい系 = 値。大小 = 片方
                            let (lo, hi) = match opi {
                                0 | 1 => (true, true),
                                2 | 3 => (true, false),
                                4 | 6 => (true, false),
                                _ => (false, true),
                            };
                            if lo {
                                let name = if matches!(opi, 2 | 3) { ui::t!("value") } else { ui::t!("minimum") };
                                pane = pane.child(label(name.to_string())).child(field(0, cx));
                            }
                            if hi {
                                pane = pane.child(label(ui::t!("maximum").to_string())).child(field(1, cx));
                            }
                            pane = pane.child(label(
                                ui::t!("ascii_digits_formula_isnt").to_string()));
                        }
                        _ => {}
                    }
                    pane = pane.child(div().flex_1())
                        .child(check(2, apply_same,
                            ui::t!("apply_changes_all_other").to_string(), cx));
                }
                1 => {
                    pane = pane
                        .child(label(ui::t!("title").to_string()))
                        .child(field(2, cx))
                        .child(label(ui::t!("message").to_string()))
                        .child(field(3, cx))
                        .child(label(ui::t!("shown_status_line_below").to_string()));
                }
                _ => {
                    pane = pane
                        .child(label(ui::t!("style").to_string()))
                        .child(drop(3, dv_styles()[styl].1.to_string(), cx));
                    if menu == 3 {
                        pane = pane.child(options(3,
                            dv_styles().iter().map(|(_, n)| n.to_string()).collect(), cx));
                    }
                    pane = pane
                        .child(label(ui::t!("title").to_string()))
                        .child(field(4, cx))
                        .child(label(ui::t!("error_message").to_string()))
                        .child(field(5, cx))
                        .child(label(ui::t!("stop_blocks_input_warning").to_string()));
                }
            }
            // 左のタブ(設定 / メッセージを入力 / エラー警告)
            // Euro-Office's list items are 36 px high, 3 px apart
            let mut tabs = div().w(px(us * 150.0)).flex().flex_col().p_1().gap(px(us * 3.0));
            for (i, name) in [ui::t!("settings"), ui::t!("input_message"), ui::t!("error_alert")]
                .into_iter().enumerate()
            {
                let on = tab == i as u8;
                tabs = tabs.child(
                    div().id(SharedString::from(format!("dv-t{i}")))
                        .h(px(us * 36.0)).px_2().flex().items_center().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .when(on, |s| s.bg(gpui::rgba(0x3494fb22)))
                        .hover(move |s| s.bg(chrome.hover))
                        .child(SharedString::from(name))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(d) = &mut this.dv_dlg {
                                d.tab = i as u8;
                                d.menu = 0;
                                d.focus = [0, 2, 4][i]; // タブの最初の欄へ
                                d.combo_focus = false;
                            }
                            cx.notify();
                        })),
                );
            }
            let close_x = div().id("dv-x")
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dv_dlg = None;
                    this.status = ui::t!("validation_cancelled").into();
                    cx.notify();
                }));
            let ok_btn = crate::dlg::primary(&chrome, us, "dv-ok", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dv_ok(cx);
                }));
            let cancel_btn = crate::dlg::plain(&chrome, us, "dv-cancel", ui::t!("cancel"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dv_dlg = None;
                    this.status = ui::t!("validation_cancelled").into();
                    cx.notify();
                }));
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 508.0, ui::t!("data_validation"), close_x)
                    // The body: the tabs at the left, the settings at the right
                    .child(div().flex().flex_row().items_stretch().p_2().gap_2()
                        .min_h(px(us * 244.0))
                        .child(tabs)
                        .child(div().w(px(1.0)).bg(chrome.divider))
                        .child(pane))
                    // A line above the buttons, as Euro-Office has it
                    .child(div().h(px(1.0)).bg(chrome.divider))
                    .child(div().pt(px(us * 12.0)).child(crate::dlg::footer(us, ok_btn, cancel_btn))))
        });

        let sort_panel = self.sort_dlg_view(&chrome, us, cx);
        let form_panel = self.form_view(&chrome, us, cx);

        // ---- ファイルの全面ページ(本家の File メニュー。タブ0で全面) ----
        // **埋め込みのときは aiseed-office が描きます**(統合の段8。2026-09-04)。
        // 文章の画面と同じ扱いです
        let filepage = (self.tab == 0 && !self.embedded).then(|| {
            let item_bg = chrome.hover;
            let gray = chrome.text3;
            let fg = chrome.text;
            // **左の列は ui::filemenu が描きます**(統合の段8 の本体)。
            // 文章の画面と同じ物を通します
            let sb = ui::filemenu::sidebar(
                &ui::filemenu::SideLook {
                    bg: chrome.pane,
                    border: chrome.border,
                    fg,
                    gray,
                    hover: item_bg,
                    scale: us,
                },
                &self.file_menu(),
                // 箱を控える。**点検の道具が座標を当てずに押せる**ように
                // (2026-08-21。リボンの側は前から控えていた)
                Some(self.btn_box.clone()),
                cx,
                |this: &mut Calc, id, cx| this.file_menu_click(id, cx),
            );
            // **巻けるようにする。** カスタムプロパティは何件でも増える —
            // 巻けないと、足した先から「プロパティを追加」が画面の外へ出て
            // 押せなくなる(2026-08-13、実機で下端が切れているのを見た)
            let pane = self.file_pane(cx);
            div().absolute().inset_0().bg(gpui::white())
                .flex().flex_row()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(sb)
                .child(pane)
        });

        // ---- コメントの一覧の板(2026-08-13、台帳「並べ替え・削除範囲」) ----
        // **ブック全体**を並べる(削除の「すべて」と範囲を揃えてある)。
        // 押すとそのシートのその場所へ跳ぶ — 一覧から現物へ行けないと、
        // 並べ替えても使い道がない

        // ---- スライサーの小窓(列の値のボタンで絞る) ----
        // **何枚でも並ぶ**(2026-08-13)。右から順に置き、いま触っている板は
        // 縁を太くする(Alt+S / Alt+C / Esc はその板に効く)
        let slicer_sel = self.slicer_sel.min(self.slicers.len().saturating_sub(1));
        let slicer_panels: Vec<gpui::AnyElement> = self.slicers.iter().enumerate().map(|(si, sl)| {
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
        }).collect();

        // ---- スライサーの設定(⚙ で出る) ----
        // 本家は右のサイドバー(SlicerSettings)。こちらは図形の設定と同じ
        // 「板の隣に出す」形にした — 右のパネルを常設しない造りなので
        let slicer_cfg_panel = if self.slicer_cfg {
            self.slicers.get(slicer_sel).map(|sl| {
                let si = slicer_sel;
                let (w, h, cols, ratio, style) = (sl.w, sl.h, sl.cols, sl.ratio, sl.style);
                let auto = sl.at.is_none();
                let (ox, oy) = self.slicer_origin(si);
                // 札の幅は 64px — 52px だと「一定の比率」「ボタンの列」が
                // 2行に折れる(実機で見た)
                let lab = |t: String| {
                    div().text_size(px(us * 10.5)).text_color(chrome.text2)
                        .w(px(us * 64.0)).flex_none()
                        .child(SharedString::from(t))
                };
                // ± の対。step は1押しぶん
                let bump = |id: String, t: &'static str| {
                    div().id(SharedString::from(id))
                        .px_2().py_0p5().rounded_sm().border_1().border_color(chrome.control_border)
                        .bg(chrome.toolbar).cursor_pointer().text_size(px(us * 12.0))
                        .hover(|s| s.bg(chrome.hover))
                        .child(t)
                };
                let mut p = div().id("slicer-cfg").absolute()
                    .left(px((ox - us * 210.0).max(0.0))).top(px(oy))
                    .w(px(us * 200.0))
                    .p_2().rounded_md().bg(gpui::white())
                    .border_1().border_color(chrome.divider).rounded(px(8.0)).shadow_lg()
                    .flex().flex_col().gap_1()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().flex().flex_row().items_center()
                        .child(div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                            .child(ui::t!("slicer_settings")))
                        .child(div().flex_1())
                        .child(div().id("sl-cfg-close").px_1p5().rounded_sm().cursor_pointer()
                            .text_size(px(us * 12.5)).hover(|s| s.bg(chrome.hover))
                            .child("✕")
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.slicer_cfg = false;
                                cx.notify();
                            }))));
                // 幅・高さ。**一定の比率**を入れていれば片方でもう片方も動く
                for (which, cur) in [("width", w), ("height", h)] {
                    let is_w = which == "width";
                    p = p.child(div().flex().flex_row().items_center().gap_1()
                        .child(lab(if is_w { ui::t!("width").to_string() } else { ui::t!("height").to_string() }))
                        .child(bump(format!("sl-{which}-minus"), "−")
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.slicer_resize(si, is_w, -20.0);
                                cx.notify();
                            })))
                        .child(div().w(px(us * 44.0)).text_size(px(us * 12.0))
                            .child(SharedString::from(format!("{cur:.0}px"))))
                        .child(bump(format!("sl-{which}-plus"), "＋")
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.slicer_resize(si, is_w, 20.0);
                                cx.notify();
                            }))));
                }
                p = p.child(div().flex().flex_row().items_center().gap_1()
                    .child(lab(ui::t!("keep_ratio").to_string()))
                    .child(div().id("sl-ratio").px_2().py_0p5().rounded_sm().border_1()
                        .border_color(if ratio { chrome.accent } else { chrome.control_border })
                        .bg(if ratio { chrome.hover } else { chrome.toolbar })
                        .cursor_pointer().text_size(px(us * 11.5))
                        .child(if ratio { ui::t!("switch") } else { ui::t!("off_switch") })
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.ratio = !sl.ratio;
                            }
                            cx.notify();
                        }))));
                // ボタンの列数(1〜4)
                let mut colrow = div().flex().flex_row().items_center().gap_1()
                    .child(lab(ui::t!("button_columns").to_string()));
                for n in 1..=4u32 {
                    let on = cols == n;
                    colrow = colrow.child(div().id(SharedString::from(format!("sl-cols{n}")))
                        .px_2().py_0p5().rounded_sm().border_1()
                        .border_color(if on { chrome.accent } else { chrome.control_border })
                        .bg(if on { chrome.hover } else { chrome.toolbar })
                        .cursor_pointer().text_size(px(us * 11.5))
                        .child(SharedString::from(n.to_string()))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.cols = n;
                            }
                            cx.notify();
                        })));
                }
                p = p.child(colrow);
                // スタイル(色の組)
                let mut strow = div().flex().flex_row().flex_wrap().items_center().gap_1()
                    .child(lab(ui::t!("style").to_string()));
                for (i, (_, label, _, sbg, edge)) in slicer_styles().into_iter().enumerate() {
                    let on = style == i;
                    strow = strow.child(div().id(SharedString::from(format!("sl-style{i}")))
                        .px_2().py_0p5().rounded_sm()
                        .border_2().border_color(if on { rgb(edge) } else { chrome.control_border })
                        .bg(rgb(sbg)).cursor_pointer().text_size(px(us * 11.0))
                        .child(SharedString::from(label))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.style = i;
                            }
                            cx.notify();
                        })));
                }
                p = p.child(strow);
                // 位置。**数を見せる**(引いて動かしたあと、どこに居るか分かる)
                p = p.child(div().flex().flex_row().items_center().gap_1()
                    .child(lab(ui::t!("position").to_string()))
                    .child(div().text_size(px(us * 11.5))
                        .child(SharedString::from(if auto {
                            ui::t!("automatic_right_left").to_string()
                        } else {
                            format!("{ox:.0}, {oy:.0}")
                        }))));
                p = p.child(div().id("sl-pos-auto")
                    .px_2().py_0p5().rounded_sm().border_1().border_color(chrome.control_border)
                    .bg(chrome.toolbar).cursor_pointer().text_size(px(us * 11.5))
                    .hover(|s| s.bg(chrome.hover))
                    .child(ui::t!("back_automatic_position"))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(sl) = this.slicers.get_mut(si) {
                            sl.at = None;
                        }
                        this.status = ui::t!("position_set_back_automatic").into();
                        cx.notify();
                    })));
                // **日付の単位**(タイムライン。2026-08-22 の D群)。
                // 日付の列を月・四半期・年の束にまとめて並べます
                let grain = self.slicers.get(si).map(|x| x.grain.clone()).unwrap_or_default();
                let grain_label = crate::util::slicer_grain_label(&grain);
                p = p.child(div().flex().flex_row().items_center().gap_1()
                    .child(lab(ui::t!("date_unit").to_string()))
                    .child(div().id("sl-grain")
                        .px_2().py_0p5().rounded_sm().border_1().border_color(chrome.control_border)
                        .bg(chrome.toolbar).cursor_pointer().text_size(px(us * 12.0))
                        .hover(|s| s.bg(chrome.hover))
                        .child(SharedString::from(grain_label))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.slicer_sel = si;
                            this.slicer_cycle_grain(cx);
                            cx.notify();
                        }))));
                // **レポートの接続**(2026-08-21 の D群)。つないだピボットは
                // このスライサーを押すたびに同じ絞りで作り直します
                let n_joins = self.slicers.get(si).map(|x| x.pivots.len()).unwrap_or(0);
                p = p.child(div().flex().flex_col().gap_0p5()
                    .child(div().text_size(px(us * 10.5)).text_color(chrome.text2)
                        .child(ui::t!("report_connections")))
                    .child(div().id("sl-refs")
                        .px_2().py_0p5().rounded_sm().border_1().border_color(chrome.control_border)
                        .bg(chrome.toolbar).cursor_pointer().text_size(px(us * 12.0))
                        .hover(|s| s.bg(chrome.hover))
                        .child(SharedString::from(if n_joins == 0 {
                            ui::t!("not_connected").to_string()
                        } else {
                            ui::tf!("connected", n_joins).to_string()
                        }))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.slicer_sel = si;
                            this.slicer_refs_pick();
                            cx.notify();
                        }))));
                p = p.child(div().text_size(px(us * 10.5)).text_color(chrome.text2)
                    .child(ui::t!("drag_heading_move_size")));
                p
            })
        } else {
            None
        };

        // ---- 図形の設定(選ぶと右に出る) ----
        // 塗り・線・太さ・不透明度・回転/反転・影。どのボタンも shape_edit を
        // 通る=1手ずつ戻せる。折れ線もの(スパークライン・ペン)は色と太さだけ
        // ---- 書式の小窓(セルをフォーマットする) ----
        // モーダルにしない: 範囲を選び直しながら続けて使える道具箱。
        // どのボタンも既存の書式の道(fmt / run_cmd)を通り、1手ずつ戻せる
        let fmt_panel = self.fmt_panel.map(|(fx, fy)| {
            let fx = fx.min(560.0);
            let fy = fy.min(320.0);
            let btn = |id: &'static str, label: &'static str| {
                div().id(id).px_2().py_1().rounded_sm()
                    .border_1().border_color(chrome.control_border)
                    .text_size(px(us * 11.5)).text_color(chrome.text)
                    .cursor_pointer().hover(|s| s.bg(chrome.hover))
                    .child(label)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.fmt_panel_action(id, cx);
                            cx.notify();
                        }))
            };
            let swatch = |id: &'static str, color: Option<&'static str>| {
                let mut s = div().id(id).w(px(20.0)).h(px(20.0)).rounded_sm()
                    .border_1().border_color(chrome.control_border)
                    .cursor_pointer();
                s = match color {
                    Some(c) => s.bg(hex(c)),
                    // 「なし」は斜線の代わりに白+薄字の×
                    None => s.bg(rgb(0xFFFFFF)).flex().items_center().justify_center()
                        .text_size(px(us * 10.0)).text_color(rgb(0x9AA5AE)).child("×"),
                };
                s.on_mouse_down(gpui::MouseButton::Left, cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.fmt_panel_action(id, cx);
                        cx.notify();
                    }))
            };
            let title = |t: &'static str| div().text_size(px(us * 10.5))
                .text_color(chrome.text2).mt_1p5().child(SharedString::from(ui::tr(t).to_string()));
            let row = || div().flex().flex_row().flex_wrap().gap_1().items_center();

            div().absolute().left(px(fx)).top(px(fy)).w(px(300.0))
                .p_3().rounded_md().bg(chrome.toolbar)
                .border_1().border_color(chrome.divider).rounded(px(8.0)).shadow_lg()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().flex().flex_row().items_center().justify_between()
                    .child(div().text_size(px(us * 12.5)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(chrome.accent)
                        .child(ui::t!("cell_formatting_applies_selected")))
                    .child(div().id("fmtclose").px_2().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.0)).text_color(chrome.text2)
                        .hover(|s| s.bg(chrome.divider))
                        .child("✕")
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.fmt_panel = None;
                                cx.notify();
                            }))))
                .child(title("罫線"))
                .child(row()
                    .child(btn("b-all", ui::t!("grid")))
                    .child(btn("b-out", ui::t!("outline")))
                    .child(btn("b-none", ui::t!("none"))))
                .child(title("fill_color"))
                .child(row()
                    .child(swatch("fill-none", None))
                    .child(swatch("fill-FFF2CC", Some("FFF2CC")))
                    .child(swatch("fill-DEEAF6", Some("DEEAF6")))
                    .child(swatch("fill-E2EFDA", Some("E2EFDA")))
                    .child(swatch("fill-FCE4D6", Some("FCE4D6")))
                    .child(swatch("fill-D9D9D9", Some("D9D9D9"))))
                .child(title("文字の色"))
                .child(row()
                    .child(swatch("color-none", None))
                    .child(swatch("color-C00000", Some("C00000")))
                    .child(swatch("color-1F4E79", Some("1F4E79")))
                    .child(swatch("color-1B6E3C", Some("1B6E3C")))
                    .child(swatch("color-7F7F7F", Some("7F7F7F"))))
                .child(title("character"))
                .child(row()
                    .child(btn("bold", ui::t!("bold")))
                    .child(btn("italic", ui::t!("italic")))
                    .child(btn("underline", ui::t!("underline")))
                    .child(btn("strikeout", ui::t!("strikethrough")))
                    .child(btn("incfont", ui::t!("bigger")))
                    .child(btn("decfont", ui::t!("smaller"))))
                .child(title("alignment"))
                .child(row()
                    .child(btn("align-left", ui::t!("left")))
                    .child(btn("align-center", ui::t!("centre")))
                    .child(btn("align-right", ui::t!("right")))
                    .child(btn("top", ui::t!("top")))
                    .child(btn("middle", ui::t!("middle")))
                    .child(btn("bottom", ui::t!("bottom")))
                    .child(btn("wrap", ui::t!("wrap"))))
                .child(title("number_format_menu"))
                .child(row()
                    .child(btn("comma", "1,000"))
                    .child(btn("currency", "¥"))
                    .child(btn("percents", "%"))
                    .child(btn("digit-inc", ".0+"))
                    .child(btn("digit-dec", ".0−"))
                    .child(btn("numfmt-none", ui::t!("none"))))
        });

        // ---- The Borders menu (Euro-Office: icons, and the Line Style and Line Color submenus) ----
        // A place closes the menu; the line style submenu holds drawn samples only
        let border_palette = self.border_pal.map(|(vx, vy)| {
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
        });

        // The left and right panels (2026-08-15)
        let (left_panel, right_panel) = if part && !part_ribbon { (None, None) } else { self.panels(window, cx) };
        let (strip_l, strip_r) = if (part && !part_ribbon) || self.tab == 0 {
            (None, None)
        } else {
            let (l, r) = self.side_strips(cx);
            (Some(l), Some(r))
        };
        let pick_panel = self.pick.as_ref().map(|(_, (vx, vy))| {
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
        });

        // The menu a ribbon button opens (the Format button) goes at the root, in the
        // window's coordinates, so that it can come out below the ribbon
        let rib_menu = self.menu_rib.map(|_| {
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
        });

        let notes = if self.notes.is_empty() { None } else {
            // 拾い集めたブックは**別の見出しと色**にします。読み飛ばしと
            // 拾い集めは重さが違います(2026-08-22。台帳「開いて修復」)
            let (bg, edge, fg, heading) = if self.damaged_now().is_some() {
                (0xFDECEA, 0xE9B0A8, 0x8A2A1B,
                 ui::t!("damaged_heading"))
            } else {
                (0xFFF6E6, 0xE8D5A8, 0x8A4B00, ui::t!("skipped_version"))
            };
            let mut n = div().px_4().py_2().bg(rgb(bg))
                .border_t_1().border_color(rgb(edge))
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                       .text_color(rgb(fg)).child(heading));
            for x in &self.notes {
                n = n.child(div().text_size(px(us * 11.0)).text_color(rgb(fg))
                            .child(x.clone()));
            }
            Some(n)
        };

        let me: Entity<Calc> = cx.entity();
        let wheel = cx.listener(|this, e: &gpui::ScrollWheelEvent, _, cx| {
                       // Ctrl+ホイール = 格子の拡大縮小(Excel と同じ)
                       if e.modifiers.control {
                           let up = match e.delta {
                               gpui::ScrollDelta::Pixels(p) => f32::from(p.y) > 0.0,
                               gpui::ScrollDelta::Lines(l) => l.y > 0.0,
                           };
                           this.run_cmd(if up { "zoom-in" } else { "zoom-out" }, cx);
                           cx.notify();
                           return;
                       }
                       let (dx, dy) = match e.delta {
                           // Smooth (touchpad) deltas are pixels: scroll by the size of a row
                           // and a column. Wheel deltas are lines: GPUI on Linux and Windows
                           // already sends 3 lines per notch, as Euro-Office scrolls 3 rows;
                           // macOS sends 1 per notch there
                           gpui::ScrollDelta::Pixels(p) => (
                               -f32::from(p.x) / (this.col_px(this.view.col)).max(1.0),
                               -f32::from(p.y) / this.row_px(this.view.row).max(1.0),
                           ),
                           gpui::ScrollDelta::Lines(l) => {
                               let k = if cfg!(target_os = "macos") { 3.0 } else { 1.0 };
                               (-l.x * k, -l.y * k)
                           }
                       };
                       this.wheel.0 += dy;
                       this.wheel.1 += dx;
                       let dr = this.wheel.0.trunc() as i32;
                       let dc = this.wheel.1.trunc() as i32;
                       this.wheel.0 -= dr as f32;
                       this.wheel.1 -= dc as f32;
                       if dr != 0 || dc != 0 {
                           // 分割しているときは、**指している側**を動かす。
                           // 上の帯の上でホイールを回せば上の帯が動く(Excel と同じ)
                           let (top, left, right_align) = this.split_edge();
                           let (mx, my) = {
                               let (bx, by, _, _) = this.pane_box.get();
                               (f32::from(e.position.x) - bx, f32::from(e.position.y) - by)
                           };
                           let band_top = top.is_some_and(|y| my < y)
                               || left.is_some_and(|x| if right_align { mx > x } else { mx < x });
                           let to = if band_top {
                               &mut this.split_view
                           } else {
                               &mut this.view
                           };
                           to.row = (to.row as i32 + dr).clamp(0, 9999) as u32;
                           to.col = (to.col as i32 + dc).clamp(0, 255) as u32;
                           cx.notify();
                       }
                   });
        // Scroll bars around the grid (ui::scrollbar), in rows and columns: the
        // vertical one at the right, the horizontal one along the bottom
        let scroll_bars: Vec<gpui::AnyElement> = if part { Vec::new() } else {
            let (ext_r, ext_c) = self.sheet().extent();
            let fit_r = self.rows_snug();
            let fit_c = self.cols_fit().saturating_sub(1).max(1);
            // Euro-Office's thumb is almost the whole track when the data fits the window
            let content_r = (ext_r.max(self.view.row + fit_r) + 1) as f32;
            let content_c = (ext_c.max(self.view.col + fit_c) + 1) as f32;
            let bw = us * ui::scrollbar::THICKNESS;
            let vm = ui::scrollbar::Metrics { content: content_r, view: fit_r as f32,
                offset: self.view.row as f32, step: 1.0 };
            let hm = ui::scrollbar::Metrics { content: content_c, view: fit_c as f32,
                offset: self.view.col as f32, step: 1.0 };
            let mut v = Vec::new();
            if vm.scrolls() {
                v.push(div().absolute().right(px(0.0)).top(px(self.head_h())).bottom(px(bw))
                    .child(ui::scrollbar::vbar("grid-vbar", &self.vbar, vm, &chrome, us, cx,
                        |this: &mut Calc, off, cx| {
                            this.view.row = off.round().max(0.0) as u32;
                            cx.notify();
                        })).into_any_element());
            }
            if hm.scrolls() {
                v.push(div().absolute().left(px(self.head_w())).right(px(bw)).bottom(px(0.0))
                    .child(ui::scrollbar::hbar("grid-hbar", &self.hbar, hm, &chrome, us, cx,
                        |this: &mut Calc, off, cx| {
                            this.view.col = off.round().max(0.0) as u32;
                            cx.notify();
                        })).into_any_element());
            }
            // The square where the two bars meet is empty (Euro-Office); without a fill the
            // grid shows through it
            if vm.scrolls() && hm.scrolls() {
                v.push(div().absolute().right(px(0.0)).bottom(px(0.0)).w(px(bw)).h(px(bw))
                    .bg(chrome.pane).into_any_element());
            }
            v
        };
        let pane_base = div().flex_1().min_w(px(0.0)).overflow_hidden().relative().on_scroll_wheel(wheel);
        // The window's base font is named, so bold text (panel headings, dialog titles)
        // finds its bold face; the default system font has no bold here
        let root = div().size_full().flex().flex_col().bg(chrome.toolbar).relative()
            .font_family(ui::uifont::ui_family().map(gpui::SharedString::from).unwrap_or_else(|| self.font_name.clone()))
            .key_context("jo_sheet")
            .track_focus(&self.focus)
            // A press that nothing handled closes the open drop-downs: the capture listener
            // notes what is open, the bubble listener (reached only when no popup or button
            // stopped the press) closes it if nothing changed
            .capture_any_mouse_down(cx.listener(|this: &mut Calc, _, _, _| this.popups_note_press()))
            .on_any_mouse_down(cx.listener(|this: &mut Calc, _, _, cx| this.popups_press_outside(cx)))
            ;
        let root = Calc::key_handlers(root, cx);
        root
            .children((!part || part_ribbon).then_some(bar))
            // 左右のパネルは**場所を取る**(重ねない)。格子が細くなるだけで
            // 行番号も A 列も隠れない(2026-08-15 実機 — 重ねたら A・B 列が
            // 消え、右は面の overflow_hidden に切られて出てこなかった)
            .child(div().flex_1().overflow_hidden().flex().flex_row()
                   .children(strip_l)
                   .children(left_panel)
                   .child(div().flex_1().min_w(px(0.0)).h_full().flex().flex_col()
                   .children((!part && self.tab != 0 && self.show_formula_bar).then_some(formula_bar))
                   .child(div().flex_1().min_h(px(0.0)).flex().flex_row()
                   // **min_w(0) が要る。** flex の既定(min-width: auto)だと
                   // 格子は中身の幅より縮まず、右のパネルが枠の外へ押し出されて
                   // 消える(2026-08-15 実機 — 左だけ出て右が出なかった)
                   .child({
                   pane_base
                   .child(grid)
                   .children(scroll_bars)
                   .children(merge_overlays)
                   .children(fill_handle_overlay)
                   .children(pivot_frames)
                   .children(freeze_shadow)
                   .children(ink_preview)
                   .children(rubber)
                   .children({
                       // 浮かぶ画像(グラフ)。アンカーのセルが見えている間だけ描く。
                       // マウスは受けない(セルの操作を遮らない)
                       // Pictures and shapes go in one stack. The ones read from
                       // the file keep the file's order (the first at the bottom,
                       // ECMA-376 Part 1 §20.5.2.35, §19.3.1.45); the ones made
                       // here come after, shapes then pictures, the order the
                       // xlsx writer uses. Key: (made here, z, picture), stable
                       let mut keyed: Vec<((u8, u32, u8), gpui::AnyElement)> = Vec::new();
                       let n_read_img = self.sheet().images.len();
                       for (k, im) in self.sheet().images.iter().chain(self.sheet().images_new.iter()).enumerate() {
                           let stack = if k < n_read_img { (0, im.z, 1) } else { (1, 0, 1) };
                           let Some((x, y)) = self.cell_origin_px(im.at) else { continue };
                           // Pictures scale with the zoom as the cells do
                           let z = self.zoom;
                           let (x, y) = (x + im.dx_px * z, y + im.dy_px * z);
                           let key = im.data.as_ptr() as usize;
                           let src = self
                               .img_cache
                               .borrow_mut()
                               .entry(key)
                               .or_insert_with(|| {
                                   let fmt = if book::image_format::is_svg(&im.data) {
                                       gpui::ImageFormat::Svg
                                   } else if im.data.starts_with(&[0xFF, 0xD8]) {
                                       gpui::ImageFormat::Jpeg
                                   } else if im.data.starts_with(b"GIF8") {
                                       gpui::ImageFormat::Gif
                                   } else if im.data.starts_with(b"BM") {
                                       gpui::ImageFormat::Bmp
                                   } else {
                                       gpui::ImageFormat::Png
                                   };
                                   std::sync::Arc::new(gpui::Image::from_bytes(
                                       fmt,
                                       im.data.clone(),
                                   ))
                               })
                               .clone();
                           keyed.push((
                               stack,
                               gpui::img(src)
                                   .absolute()
                                   .left(px(x))
                                   .top(px(y))
                                   .w(px(im.width_px * z))
                                   .h(px(im.height_px * z))
                                   .into_any_element(),
                           ));
                       }
                       // 図形(SVG)。大きさを織り込んで作るので、伸ばしても鮮明
                       for (i, sp) in self
                           .sheet()
                           .shapes
                           .iter()
                           .chain(self.sheet().shapes_new.iter())
                           .enumerate()
                       {
                           let Some((x, y)) = self.cell_origin_px(sp.at) else { continue };
                           // Shapes scale with the zoom as the cells do: position, size,
                           // outline width and the text inside
                           let z = self.zoom;
                           let scaled = {
                               let mut c = sp.clone();
                               c.dx_px *= z;
                               c.dy_px *= z;
                               c.width_px *= z;
                               c.height_px *= z;
                               c.line_w *= z;
                               c
                           };
                           let sp = &scaled;
                           let (x, y) = (x + sp.dx_px, y + sp.dy_px);
                           let stack = if i < self.sheet().shapes.len() { (0, sp.z, 0) } else { (1, 0, 0) };
                           // 回転・影のはみ出しぶんキャンバスが四方に広い
                           let pad = sp.pad();
                           let svg = sp.to_svg();
                           // **描き手は2つあります**(2026-08-29 発注者
                           // 「どちらにも縛られなくなる」)。既定は gpui の
                           // SVG、`OFFICEWORK_ZUKEI=vello` で vello の PNG。
                           // 控えの鍵は SVG から作ります — 同じ図形なら
                           // どちらの道でも同じ鍵になり、切り替えても
                           // 混ざりません(1回の起動で片方しか使いません)
                           let key = {
                               use std::hash::{Hash, Hasher};
                               let mut h = std::collections::hash_map::DefaultHasher::new();
                               svg.hash(&mut h);
                               h.finish() as usize
                           };
                           let src = self
                               .img_cache
                               .borrow_mut()
                               .entry(key)
                               .or_insert_with(|| {
                                   // **先に選んでから描きます。** 逆にすると
                                   // 使わない絵を毎回作ることになります
                                   let e = if vello_de_kaku() {
                                       zukei_png(sp, pad)
                                   } else {
                                       None
                                   };
                                   let (fmt, bytes) = match e {
                                       Some(png) => (gpui::ImageFormat::Png, png),
                                       None => (gpui::ImageFormat::Svg, svg.into_bytes()),
                                   };
                                   std::sync::Arc::new(gpui::Image::from_bytes(fmt, bytes))
                               })
                               .clone();
                           keyed.push((
                               stack,
                               gpui::img(src)
                                   .absolute()
                                   .left(px(x - pad))
                                   .top(px(y - pad))
                                   .w(px(sp.width_px.max(4.0) + pad * 2.0))
                                   .h(px(sp.height_px.max(4.0) + pad * 2.0))
                                   .into_any_element(),
                           ));
                           // While its text is edited the shape shows the editor's text, selection and caret
                           let nread = self.sheet().shapes.len();
                           let this_ref = if i < nread {
                               crate::shapetext::ShapeRef::Read(i)
                           } else {
                               crate::shapetext::ShapeRef::New(i - nread)
                           };
                           let editing_this = self.shape_text_active()
                               && self.shape_edit.as_ref().is_some_and(|e| e.target == this_ref);
                           if !sp.text_fmt.vertical && !sp.text_fmt.upright && (sp.text.is_some() || editing_this) {
                               let src = if editing_this { self.live_shape(this_ref) } else { None };
                               let mut shown = src.unwrap_or_else(|| sp.clone());
                               shown.width_px = sp.width_px;
                               shown.height_px = sp.height_px;
                               let editing = editing_this.then(|| {
                                   let ed = &self.prompt.as_ref().unwrap().1;
                                   (ed.selection(), ed.marked_range(), ed.cursor())
                               });
                               for el in self.shape_text_screen(window, &shown, (x, y, sp.width_px, sp.height_px), editing) {
                                   keyed.push((stack, el));
                               }
                           } else if let Some(t) = sp.text.as_ref() {
                               // 組み方(揃え・縦書き・箇条書き・文字効果)。
                               // **選べる物は描く** — 効かない設定を置かない
                               let tf = &sp.text_fmt;
                               // The same box as on paper: the body insets
                               // (a:bodyPr lIns/rIns/tIns/bIns), the box's
                               // font size in points, and its font (a
                               // missing font is replaced within its family,
                               // as for cells)
                               let mm_px = 96.0 / 25.4 * z;
                               let (il, ir, it, ib) = tf.ins_mm;
                               let (il, ir, it, ib) = (il * mm_px, ir * mm_px, it * mm_px, ib * mm_px);
                               let family = tf
                                   .font
                                   .as_deref()
                                   .and_then(|n| self.screen_family(n))
                                   .unwrap_or_else(|| self.font_name.clone());
                               let mut td = div()
                                   .absolute()
                                   .left(px(x + il))
                                   .top(px(y + it))
                                   .w(px((sp.width_px - il - ir).max(8.0)))
                                   .h(px((sp.height_px - it - ib).max(8.0)))
                                   .overflow_hidden()
                                   .text_size(px(tf.size_pt.unwrap_or(11.0) * 96.0 / 72.0 * z))
                                   .font_family(family)
                                   // The text colour the shape names (paper draws the same colour)
                                   .text_color(crate::util::shape_text_color(tf.color.as_deref(), AUTO_CELL_TEXT))
                                   .when(tf.bold, |d| d.font_weight(gpui::FontWeight::BOLD))
                                   .whitespace_normal()
                                   // 縦の揃えは flex の縦並びで取る
                                   .flex()
                                   .flex_col();
                               td = match tf.anchor {
                                   book::TextAnchor::Top => td.justify_start(),
                                   book::TextAnchor::Middle => td.justify_center(),
                                   book::TextAnchor::Bottom => td.justify_end(),
                               };
                               td = match tf.align {
                                   book::HAlign::Center => td.text_center(),
                                   book::HAlign::Right => td.text_right(),
                                   _ => td,
                               };
                               if tf.strike {
                                   td = td.line_through();
                               }
                               // 上付き・下付きは小さくして寄せる(セルと同じ手)
                               if tf.sup || tf.sub {
                                   td = td.text_size(px(us * 8.5 * z));
                                   td = if tf.sup { td.pb_2() } else { td.pt_2() };
                               }
                               // 縦書きは1字ずつ縦に並べる(セルの縦積みと同じ)。
                               // GPUI に字の回転が無いので、和文はこれが素直
                               if tf.vertical {
                                   let mut col = div().flex().flex_col().items_center();
                                   for ch in t.chars() {
                                       col = col
                                           .child(SharedString::from(ch.to_string()));
                                   }
                                   td = td.child(col);
                               } else {
                                   // 箇条書きは行の頭に印を付ける(実際に付けて見せる)
                                   let body = match tf.bullet {
                                       None => t.clone(),
                                       Some(num) => t
                                           .lines()
                                           .enumerate()
                                           .map(|(i, l)| {
                                               if num {
                                                   format!("{}. {l}", i + 1)
                                               } else {
                                                   format!("・{l}")
                                               }
                                           })
                                           .collect::<Vec<_>>()
                                           .join("\n"),
                                   };
                                   td = td.child(SharedString::from(body));
                               }
                               keyed.push((stack, td.into_any_element()));
                           }
                           let _ = i;
                       }
                       // 控えが育ちすぎたら捨てる(undo のクローンで鍵が増えるため)
                       if self.img_cache.borrow().len() > 64 {
                           self.img_cache.borrow_mut().clear();
                       }
                       keyed.sort_by_key(|(k, _)| *k);
                       keyed.into_iter().map(|(_, el)| el).collect::<Vec<_>>()
                   })
                   .child(InputSink { view: me })
                   .children(shape_frame)
                   .children(rshape_frame)
                   .children(shape_frames_more)
                   .children(point_marks)
                   .children(img_frame)
                   .children(trace_arrows)
                   .children(break_lines)
                   .children(ants)
                   .children(tip)
                   .children(comment_popup)
                   .children(fmt_panel)
                   .children(filter_overlay)
                   .children(menu)
                   .children(filepage)
                   .children(prompt_panel)
                   .children(dv_panel)
                   .children(sort_panel)
                   .children(form_panel)
                   .children(fn_panel)
                   .children(fn_args_panel)
                   .children(quit_panel)
                   .children(msg_panel)
                   .children(slicer_panels)
                   .children(slicer_cfg_panel)
                   .children(folder_notice)
                   })))
                   .children(right_panel)
                   .children(strip_r))
            // 端末のパネル(表示 > ターミナル)。格子の下、シートのタブの上
            .children((self.terminal_open && !part).then(|| {
                div().flex_none().h(px(us * 240.0)).border_t_1().border_color(th_line)
                    .children(self.terminal.clone())
            }))
            .children(watch_bar.filter(|_| !part))
            .children((!part && (self.tab != 0 || self.embedded)).then_some(sheets_bar))
            .children(notes.filter(|_| !part))
            // **The list and the border palette go at the root of the window**
            // (2026-08-15). Inside the grid area they were clipped by `overflow_hidden`,
            // so a list opened from the ribbon always came out at the top edge of the
            // grid. The owner decided it should open just below the text display. At the
            // root it can be drawn above the grid as well. The coordinates are the
            // window's (the grid's origin is already added). **Place it after the sheet
            // tabs and the status bar** — drawn later means in front, so a list opened
            // near the bottom is not hidden
            .children(border_palette)
            .children(pick_panel)
            .children(rib_menu)
            .children(self.symbol_menu_view(&chrome, us, cx))
            .child({
                let origin = self.root_origin.clone();
                let root_w = self.root_w.clone();
                gpui::canvas(move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                    origin.set((f32::from(b.origin.x), f32::from(b.origin.y)));
                    root_w.set(f32::from(b.size.width));
                }, |_, _: (), _, _| {}).absolute().size_full()
            })
            // The macros dialog goes over the whole window
            .children(self.macro_dlg.as_ref().map(|d| {
                let look = ui::macrodlg::Look::from_chrome(&chrome);
                ui::macrodlg::view(
                    d,
                    &look,
                    us,
                    self.font_name.clone(),
                    (self.view_w_px, self.view_h_px),
                    cx,
                    |v: &mut Calc, a, cx| v.macro_act(a, cx),
                )
            }))
            // 窓の縁のつかみ(最後に描く = 最初にマウスを受ける)
            .children(if part { Vec::new() } else { ui::resize_edges(window) })
    }
}

impl Calc {
    /// The runs of a cell with rich text, one after the other in a row. A look a run does not
    /// name is the cell's own, which the cell's box gives.
    /// The text of the cell `p` in one line: its runs each in their own look, when it has some
    fn one_line_body(&self, p: Pos, shown: String, italic: bool, font: Option<&str>) -> gpui::AnyElement {
        match self.sheet().rich_runs.get(&p) {
            Some(rs) if !shown.contains('\n') && rs.iter().map(|r| r.text.as_str()).collect::<String>() == shown => {
                self.rich_body(rs, italic, font)
            }
            _ => crate::slant::text(shown, italic, font),
        }
    }

    /// The runs of a rich text one after another on one line
    pub(crate) fn rich_body(&self, runs: &[book::RichRun], italic: bool, font: Option<&str>) -> gpui::AnyElement {
        let mut line = div().flex().flex_row().items_baseline();
        for r in runs {
            line = line.child(self.run_part(r, r.text.clone(), italic, font));
        }
        line.into_any_element()
    }

    /// A part of a run of rich text in the look of the run (`italic` and `font` are the cell's)
    fn run_part(&self, r: &book::RichRun, text: String, italic: bool, font: Option<&str>) -> gpui::Div {
        use gpui::prelude::*;
        let mut t = div().flex_none();
        match r.bold {
            Some(true) => t = t.font_weight(gpui::FontWeight::BOLD),
            Some(false) => t = t.font_weight(gpui::FontWeight::NORMAL),
            None => {}
        }
        match r.italic {
            Some(true) => t = t.italic(),
            Some(false) => t = t.not_italic(),
            None => {}
        }
        if r.underline == Some(true) {
            t = t.underline();
        }
        if r.strike == Some(true) {
            t = t.line_through();
        }
        if let Some(c) = &r.color {
            t = t.text_color(hex(c));
        }
        if let Some(pt) = r.size_pt {
            t = t.text_size(px(cell_font_px(Some((pt * 100.0) as u32), self.zoom)));
        }
        // Raised or lowered letters (vertAlign): smaller and moved up or down
        if let Some((k, rise)) = r.vert.map(|v| v.size_and_rise()).filter(|(k, _)| *k < 1.0) {
            let full = cell_font_px(r.size_pt.map(|pt| (pt * 100.0) as u32), self.zoom);
            t = t.text_size(px(full * k)).relative().top(px(-rise * full));
        }
        if let Some(name) = &r.font {
            t = self.in_face(t, name);
        }
        t.child(crate::slant::text(text, r.italic.unwrap_or(italic), r.font.as_deref().or(font)))
    }
}


/// **図形を画面に出すのに、どちらの描き手を使うか。**
///
/// 2026-08-29 発注者「gpui を使うか vello を使うかはテストをして決めて
/// いけばいい。その方が、どちらにも縛られなくなる」。
///
/// 既定は gpui(SVG)です。`OFFICEWORK_ZUKEI=vello` を付けて起動すると
/// vello に替わります。**画面には出しません** — 比べるための物なので、
/// 開発のときだけ環境変数で切り替えます(2026-08-29 発注者)。
pub(crate) fn vello_de_kaku() -> bool {
    static ERABI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ERABI.get_or_init(|| {
        let vello =
            std::env::var("OFFICEWORK_ZUKEI").is_ok_and(|v| v.eq_ignore_ascii_case("vello"));
        // **どちらで描いたかを言います。** 絵を見ただけでは分かりません —
        // XWayland では窓の画が古いことがあり、2つの描き手の絵が1バイトも
        // 違わない、という取り違えを実際にしました(2026-08-29)
        eprintln!("図形の描き手: {}", if vello { "vello" } else { "gpui(SVG)" });
        vello
    })
}

/// **図形1つを vello で絵にする。** 返りは PNG のバイト列です。
///
/// 出来上がりの大きさは SVG の側と同じ(図形の大きさ + `pad` が四方)に
/// します。並べたときに位置がずれないためです。
///
/// **図形の中の文字は描きません。** 画面では gpui が別に文字を出しており
/// (縦書き・箇条書き・文字効果はそちらが持っています)、両方描くと
/// 二重になります。ここで比べたいのは図形の形です。
pub(crate) fn zukei_png(sp: &book::SheetShape, pad: f32) -> Option<Vec<u8>> {
    const MM: f32 = 25.4 / 96.0; // px → mm
    // 画面の1画素に対して2画素で描きます(拡大しても粗く見えないように)
    const KOMAKASA: f32 = 2.0;

    let (w_px, h_px) = (sp.width_px.max(4.0) + pad * 2.0, sp.height_px.max(4.0) + pad * 2.0);
    let (w_mm, h_mm) = (w_px * MM, h_px * MM);
    // **線の太さの半分だけ内側に寄せます。** 寄せないと輪郭が絵の縁に
    // ちょうど乗り、線の外半分が切り落とされて**半分の太さに見えます**
    // (2026-08-29 に画面の絵を画素で数えて分かりました。SVG の側は
    // `SheetShape::to_svg` で同じことをしています)
    let uchi = (sp.line_w * 4.0 / 3.0 / 2.0).max(1.0); // pt → px、その半分
    // 文字とずらしを外した写しを渡します。置き場はこちらで決めます
    let mut hitotsu = sp.clone();
    hitotsu.text = None;
    hitotsu.dx_px = 0.0;
    hitotsu.dy_px = 0.0;
    hitotsu.width_px = (sp.width_px.max(4.0) - uchi * 2.0).max(1.0);
    hitotsu.height_px = (sp.height_px.max(4.0) - uchi * 2.0).max(1.0);
    let (mut ox, mut oy) = (pad + uchi, pad + uchi);
    if sp.kind == "line" {
        // A line is drawn exactly between its end points, centred in the
        // floored canvas, with no inset (as `SheetShape::to_svg` does)
        let (cw, ch) = (sp.width_px.max(4.0), sp.height_px.max(4.0));
        hitotsu.width_px = sp.width_px.max(0.0);
        hitotsu.height_px = sp.height_px.max(0.0);
        ox = pad + (cw - hitotsu.width_px) / 2.0;
        oy = pad + (ch - hitotsu.height_px) / 2.0;
    }
    // `y_top` は紙の下からの mm で、図形の上の端です
    let leaf = paper::grid::shapes_leaf(
        &[(hitotsu, ox * MM, h_mm - oy * MM)],
        paper::Paper::hitoshii(w_mm, h_mm, 0.0 ),
    );
    paper::raster::egaku(&leaf, w_mm, h_mm, KOMAKASA / MM).png().ok()
}

/// **A cell's gradient that follows the cell (`path`), as a picture.** gpui has only a linear
/// brush, so the rectangles that go out from the focus are painted by vello, the same wedges
/// the PDF has (`paper::grid::cell_gradient_leaf`). `w_px` and `h_px` are the cell's size on
/// the screen. Returns the PNG
pub(crate) fn cell_gradient_png(w_px: f32, h_px: f32, g: &book::Gradient) -> Option<Vec<u8>> {
    const MM: f32 = 25.4 / 96.0; // px to mm
    // Two pixels of the picture for one of the screen, as for the shapes
    const KOMAKASA: f32 = 2.0;
    let (w_mm, h_mm) = (w_px.max(1.0) * MM, h_px.max(1.0) * MM);
    let leaf = paper::grid::cell_gradient_leaf(w_mm, h_mm, g);
    paper::raster::egaku(&leaf, w_mm, h_mm, KOMAKASA / MM).png().ok()
}

impl Calc {
    /// トレースの矢印の線分(格子の左上が原点の px)。
    /// `trace` の true(参照元)の各セルから false(参照先)の各セルへ引きます。
    /// 参照元のトレースなら「参照元 → いまのセル」が参照元の数だけ、
    /// 参照先のトレースなら「いまのセル → 参照先」が参照先の数だけ。
    /// 画面の外のセルが端なら、その矢印は引きません
    pub(crate) fn trace_segments(&self) -> Vec<(f32, f32, f32, f32)> {
        let center = |p: Pos| {
            self.cell_origin_px(p)
                .map(|(x, y)| (x + self.col_px(p.col) / 2.0, y + self.row_px(p.row) / 2.0))
        };
        let from: Vec<(f32, f32)> =
            self.trace.iter().filter(|(_, prec)| *prec).filter_map(|(p, _)| center(*p)).collect();
        let to: Vec<(f32, f32)> =
            self.trace.iter().filter(|(_, prec)| !*prec).filter_map(|(p, _)| center(*p)).collect();
        let mut v = Vec::new();
        for f in &from {
            for t in &to {
                if f != t {
                    v.push((f.0, f.1, t.0, t.1));
                }
            }
        }
        v
    }

    /// 矢印を描く層(線と矢じり)。矢印が無ければ None。
    /// gpui の path で描きます — 線はセルの中心から中心へ、矢じりは先端の三角
    fn trace_arrow_layer(&self) -> Option<gpui::AnyElement> {
        let segs = self.trace_segments();
        if segs.is_empty() {
            return None;
        }
        let color = if self.dark { rgb(0x7FB3FF) } else { rgb(0x1B5FA8) };
        Some(
            gpui::canvas(
                |_, _, _| {},
                move |b: gpui::Bounds<gpui::Pixels>, _: (), window: &mut Window, _| {
                    let (ox, oy) = (f32::from(b.origin.x), f32::from(b.origin.y));
                    let pt = |x: f32, y: f32| gpui::point(px(ox + x), px(oy + y));
                    for (x1, y1, x2, y2) in &segs {
                        let (dx, dy) = (x2 - x1, y2 - y1);
                        let len = (dx * dx + dy * dy).sqrt();
                        if len < 1.0 {
                            continue;
                        }
                        let (ux, uy) = (dx / len, dy / len);
                        // 線は矢じりの根元まで(先端まで引くと矢じりが太って見える)
                        let (bx, by) = (x2 - ux * 9.0, y2 - uy * 9.0);
                        let mut line = gpui::PathBuilder::stroke(px(1.5));
                        line.move_to(pt(*x1, *y1));
                        line.line_to(pt(bx, by));
                        if let Ok(path) = line.build() {
                            window.paint_path(path, color);
                        }
                        // 起点の印(小さな四角)と、先端の矢じり
                        let mut marks = gpui::PathBuilder::fill();
                        marks.add_polygon(
                            &[pt(x1 - 2.5, y1 - 2.5), pt(x1 + 2.5, y1 - 2.5), pt(x1 + 2.5, y1 + 2.5), pt(x1 - 2.5, y1 + 2.5)],
                            true,
                        );
                        let (nx, ny) = (-uy * 4.5, ux * 4.5);
                        marks.add_polygon(
                            &[pt(*x2, *y2), pt(bx + nx, by + ny), pt(bx - nx, by - ny)],
                            true,
                        );
                        if let Ok(path) = marks.build() {
                            window.paint_path(path, color);
                        }
                    }
                },
            )
            .absolute()
            .left(px(0.0))
            .top(px(0.0))
            .size_full()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod trace_tests {
    /// 線分の向きの決め: true(参照元)→ false(参照先)。
    /// `trace_segments` は Calc の幾何(画面の幅)に依るので、ここでは
    /// 同じ組み合わせの規則だけを純粋な形で確かめる
    fn pairs(trace: &[((i32, i32), bool)]) -> Vec<((i32, i32), (i32, i32))> {
        let from: Vec<_> = trace.iter().filter(|(_, p)| *p).map(|(c, _)| *c).collect();
        let to: Vec<_> = trace.iter().filter(|(_, p)| !*p).map(|(c, _)| *c).collect();
        let mut v = Vec::new();
        for f in &from {
            for t in &to {
                if f != t {
                    v.push((*f, *t));
                }
            }
        }
        v
    }

    #[test]
    fn the_row_header_column_follows_the_digits_of_the_last_row() {
        assert_eq!(crate::util::head_width(38), 26.0);
        assert_eq!(crate::util::head_width(999), 26.0);
        assert_eq!(crate::util::head_width(1000), 33.0);
    }

    #[test]
    fn selected_cell_shows_formatted_value_until_edited() {
        assert_eq!(super::cell_text_for_selected(false, "53000", "53,000".into()), "53,000");
        // While edited, the editor box draws the text, not the cell
        assert_eq!(super::cell_text_for_selected(true, "53000", "53,000".into()), "");
    }

    #[test]
    fn precedents_point_at_the_origin() {
        // 参照元のトレース: 参照元2つ(true)+ 起点(false)→ 矢印は2本、先は起点
        let t = [((0, 0), true), ((1, 0), true), ((5, 5), false)];
        assert_eq!(pairs(&t), vec![((0, 0), (5, 5)), ((1, 0), (5, 5))]);
    }

    #[test]
    fn dependents_start_at_the_origin() {
        // 参照先のトレース: 起点(true)+ 参照先2つ(false)→ 起点から2本
        let t = [((7, 7), false), ((8, 8), false), ((5, 5), true)];
        assert_eq!(pairs(&t), vec![((5, 5), (7, 7)), ((5, 5), (8, 8))]);
    }

    #[test]
    fn a_trace_without_an_origin_draws_nothing() {
        // 古い形(片側だけ)は色だけで矢印は出ない
        assert!(pairs(&[((0, 0), true), ((1, 0), true)]).is_empty());
    }
}

/// The icon Euro-Office draws beside a line of its context menu (the cell menu; the
/// menus of the headings have icons on Cut, Copy, Paste and Clear only).
pub(crate) fn menu_icon(id: &str, heading: bool) -> Option<&'static str> {
    Some(match id {
        "cut" | "sh-cut" => "cut",
        "copy" | "sh-copy" => "copy",
        "paste" | "sh-paste" => "paste",
        "clr" => "eraser",
        "ins" if !heading => "cell-ins",
        "del" if !heading => "cell-del",
        "filter" => "setfilter",
        "co-addcomment" => "ctx-comment",
        "insert-function" => "ctx-function",
        "hyperlink" | "sh-link" => "inshyperlink",
        "sh-bool" => "shapes-merge",
        "sh-points" => "btn-edit-points",
        "sh-settings" => "btn-menu-shape",
        // The Format menu of the Home tab
        "fm-lock" => "cell-lock",
        "fm-cells" => "cell-format",
        _ => return None,
    })
}

/// Text drawn in the selected cell: the raw input only while it is being
/// edited, otherwise the formatted value (the formula bar shows the raw input).
fn cell_text_for_selected(editing: bool, _raw: &str, formatted: String) -> String {
    // The editor box (`Calc::cell_editor_overlay`) draws the text being edited over the cell
    if editing { String::new() } else { formatted }
}

impl Calc {
    /// The comments list, as the body of the left panel (Euro-Office: Comments).
    pub(crate) fn comment_body(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let chrome = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        let us = self.ui_scale;
        let cl = self.comment_list.as_ref()?;
            let (sort, desc) = (cl.sort, cl.desc);
            let rows = self.comment_rows();
            let n = rows.len();
            // Title and close button on the first line, the sort chips under them
            let head = div().flex().flex_row().items_center().gap_1()
                .child(div().text_size(px(us * 14.0)).font_weight(gpui::FontWeight::BOLD)
                    .child(SharedString::from(ui::t!("lp_comments"))))
                .child(div().flex_1())
                // Add comment on the cell at the cursor, as the button in Euro-Office's panel
                .child(div().id("cl-add").w(px(us * 24.0)).h(px(us * 24.0)).flex().items_center().justify_center()
                    .rounded_sm().cursor_pointer().hover(|s| s.bg(chrome.hover))
                    .tooltip(move |_, cx| { let t: SharedString = ui::t!("add_comment").into(); cx.new(|_| Tip(t, us)).into() })
                    .child(ui::icon("ctx-comment-add", us * 20.0, &chrome))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.run_cmd("co-addcomment", cx);
                        cx.notify();
                    })));
            let mut sorts = div().flex().flex_row().flex_wrap().gap_1().pb_1();
            // 並べ替えの鍵。**選んでいる鍵をもう一度押すと逆順**(表の見出しと同じ作法)
            for k in [CommentSort::Place, CommentSort::When, CommentSort::Who, CommentSort::Done] {
                let on = sort == k;
                let (key, label) = k.label();
                sorts = sorts.child(div()
                    .id(SharedString::from(format!("cl-sort-{key}")))
                    .px_1p5().py_0p5().rounded_sm().cursor_pointer()
                    .text_size(px(us * 11.0))
                    .bg(if on { chrome.hover } else { chrome.toolbar })
                    .hover(|s| s.bg(chrome.hover))
                    .child(SharedString::from(if on {
                        format!("{}{}", label, if desc { "↓" } else { "↑" })
                    } else {
                        label.to_string()
                    }))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(cl) = &mut this.comment_list {
                            if cl.sort == k {
                                cl.desc = !cl.desc;
                            } else {
                                cl.sort = k;
                                cl.desc = false;
                            }
                            this.status = ui::tf!("sorted", label).into();
                        }
                        cx.notify();
                    })));
            }
            let mut p = div().id("comment-list")
                .w_full().h_full()
                .overflow_y_scroll()
                .p_2().bg(chrome.toolbar)
                .flex().flex_col().gap_1()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(head.child(div().id("cl-close")
                    .w(px(us * 24.0)).h(px(us * 24.0)).flex().items_center().justify_center()
                    .rounded_sm().cursor_pointer()
                    .hover(|s| s.bg(chrome.hover))
                    .child(ui::glyph::glyph(ui::glyph::Glyph::Cross, us * 12.0, chrome.icon))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.comment_list = None;
                        this.left_open = false;
                        cx.notify();
                    }))))
                .child(sorts);
            if rows.is_empty() {
                p = p.child(div().px_2().py_1().text_size(px(us * 12.0))
                    .text_color(chrome.text2)
                    .child(ui::t!("workbook_no_comments_add")));
            }
            for (i, r) in rows.into_iter().enumerate() {
                let sheet_name = self
                    .book
                    .sheets
                    .get(r.sheet)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                let (si, at) = (r.sheet, r.at);
                // The head of the thread, then the replies under it, as the card of the cell. The
                // name and the time are written only when the file has them (no invented name).
                let thread = self.book.sheets.get(si).and_then(|s| s.comments.get(&at)).cloned().unwrap_or_default();
                let mark = div().id(SharedString::from(format!("cl-done{i}"))).w(px(us * 20.0)).h(px(us * 20.0))
                    .flex().items_center().justify_center()
                    .child(ui::icon(if r.done { "cmt-resolved" } else { "cmt-resolve" }, us * 16.0, &chrome))
                    .into_any_element();
                let mut item = div()
                    .id(SharedString::from(format!("cl{i}")))
                    .p(px(us * 8.0)).rounded_md().border_1()
                    .border_color(chrome.control_border)
                    .bg(chrome.toolbar)
                    .cursor_pointer()
                    .hover(|s| s.bg(chrome.hover))
                    .flex().flex_col().gap(px(us * 6.0))
                    .child(div().text_size(px(us * 10.0)).text_color(chrome.accent)
                        .child(SharedString::from(format!("{}!{}", sheet_name, at.a1()))));
                let mut mark = Some(mark);
                for (n, e) in thread.entries.iter().enumerate() {
                    let h = comment_head(&chrome, us, &e.who, &e.when, mark.take());
                    item = item.child(if n == 0 {
                        h
                    } else {
                        div().flex().flex_row().items_start().gap(px(us * 6.0))
                            .child(div().text_size(px(us * 11.0)).text_color(chrome.text3).child("\u{21b3}"))
                            .child(h)
                    });
                    item = item.child(div().text_size(px(us * 11.0)).text_color(chrome.text)
                        .child(SharedString::from(e.text.clone())));
                }
                p = p.child(item.on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.switch_sheet(si);
                        this.anchor = None;
                        this.cursor = at;
                        this.follow();
                        this.sync_input();
                        this.status = ui::tf!("jumped_2", at.a1()).into();
                        cx.notify();
                    })));
            }
            Some(p.into_any_element())
    }
}

/// The icon of an icon-set rule: the polygons of `typeset::look::icon_polys`, painted in the
/// colour of the level in a square as high as the text. The paper draws the same polygons.
fn cond_icon_element(glyph: &'static str, colour: gpui::Rgba, size: f32) -> gpui::Div {
    div().w(px(size)).h(px(size)).flex_none().child(
        gpui::canvas(
            |_, _, _| {},
            move |b: gpui::Bounds<gpui::Pixels>, _, window, _| {
                for poly in typeset::look::icon_polys(glyph) {
                    let mut p = gpui::PathBuilder::fill();
                    for (i, (x, y)) in poly.iter().enumerate() {
                        let pt = gpui::point(
                            b.origin.x + b.size.width * *x,
                            b.origin.y + b.size.height * *y,
                        );
                        if i == 0 { p.move_to(pt); } else { p.line_to(pt); }
                    }
                    p.close();
                    if let Ok(path) = p.build() {
                        window.paint_path(path, colour);
                    }
                }
            },
        )
        .size_full(),
    )
}

/// The head row of a comment: the round initial, the name, the time and, at the right edge,
/// the tools of the comment when it has them. The card and the comments panel share it.
fn comment_head(chrome: &ui::theme::Chrome, us: f32, name: &str, when: &str, tools: Option<gpui::AnyElement>) -> gpui::Div {
    let initial: SharedString =
        name.chars().next().map(|ch| ch.to_uppercase().collect::<String>()).unwrap_or_default().into();
    let chrome = *chrome;
    div().flex().flex_row().items_center().gap(px(us * 8.0))
        .child(div().w(px(us * 24.0)).h(px(us * 24.0)).rounded_full().bg(avatar_colour(name)).flex_none()
            .flex().items_center().justify_center().text_size(px(us * 11.0)).text_color(gpui::white())
            .child(initial))
        .child(div().flex().flex_col()
            .child(div().text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD).text_color(chrome.text)
                .child(SharedString::from(name.to_string())))
            .children((!when.is_empty()).then(|| div().text_size(px(us * 10.0)).text_color(chrome.text3)
                .child(SharedString::from(ui::comment_time_shown(when))))))
        .children(tools.map(|t| div().flex_1().flex().flex_row().justify_end().child(t)))
}

/// The colour of the round initial of a comment author: the same name always gets the same
/// colour, chosen from a fixed list (Euro-Office colours users by name in the same way).
fn avatar_colour(name: &str) -> gpui::Rgba {
    const LIST: [u32; 8] = [0x7D8CC4, 0x59A08C, 0xC47D7D, 0xB08A3E, 0x8C6EB0, 0x4E9AB5, 0xA66A9A, 0x6E9A4E];
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    gpui::rgb(LIST[(h % 8) as usize])
}

/// The colour of the gridlines of the sheet. The sheet keeps its white cells and its light grey
/// lines in the dark theme, as Euro-Office does (measured in its theme-night: CACACA); only the
/// chrome and the headings turn dark.
/// The heavier of two edges that face each other across a cell boundary; `a` wins a tie
fn heavier_edge(a: book::Edge, b: book::Edge) -> book::Edge {
    if !a.on {
        b
    } else if b.on && b.style.px() > a.style.px() {
        b
    } else {
        a
    }
}

fn sheet_gridline(_dark: bool) -> u32 {
    0xCACACA
}

impl Calc {
    /// The popup of a comment, beside the cursor cell as Euro-Office's: while a comment (or a
    /// reply) is typed, the window with the author's round initial, the name, the text box with
    /// its hint, Add (dimmed while the box is empty) and Cancel; otherwise the card of the
    /// comment of the cell with the actions the model has (edit, delete, resolve, reply).
    fn comment_popup(&self, chrome: &ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let chrome = *chrome;
        let typing = self.prompt.as_ref().filter(|(k, _)| matches!(*k, "comment" | "comment-reply"));
        // The card of a comment shows while the pointer rests on its cell, or while the
        // comment opened from the menu stays on the cursor cell
        let at = if typing.is_some() {
            self.cursor
        } else {
            self.cm_hover.or(self.cm_pin.filter(|p| *p == self.cursor)).unwrap_or(self.cursor)
        };
        let shown = typing.is_some() || self.cm_hover.is_some() || self.cm_pin == Some(self.cursor);
        let thread = if shown { self.sheet().comments.get(&at) } else { None };
        if typing.is_none() && thread.is_none() {
            self.cm_card_rect.set(None);
            return None;
        }
        let (x, y) = self.cell_origin_px(at)?;
        let card_w = us * 264.0;
        let mut left = x + self.col_px(at.col) + us * 6.0;
        let mut top = y;
        let (_, _, area_w, area_h) = self.pane_box.get();
        // Kept inside the grid area
        let card_h = if typing.is_some() { us * 150.0 } else { us * 120.0 };
        if area_w > 0.0 {
            if left + card_w > area_w - us * 8.0 {
                // Not enough room at the right: stand at the left of the cell
                left = (x - card_w - us * 6.0).max(us * 8.0);
            }
            top = top.min(area_h - card_h - us * 8.0).max(us * 8.0);
        }
        let at_cell = at;
        // The name of the comment's author is the one in the settings; the name of the machine's
        // user is never put in its place (an unnamed comment stays unnamed)
        let author = ui::comment_author();
        self.cm_card_rect.set(Some((left - us * 4.0, top, card_w + us * 4.0, card_h)));
        let head = |name: &str, when: &str, tools: Option<gpui::AnyElement>| comment_head(&chrome, us, name, when, tools);
        let mut card = div().id("cmt-popup").absolute().left(px(left)).top(px(top)).w(px(card_w))
            .p(px(us * 12.0)).rounded_md().bg(chrome.toolbar)
            .border_1().border_color(chrome.border).shadow_md()
            .flex().flex_col().gap(px(us * 8.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if let Some((_, ed)) = typing {
            let raw = ed.text();
            let empty = raw.trim().is_empty();
            let before = raw[..ed.cursor().min(raw.len())].chars().count();
            let mut text = raw.to_string();
            let at = text.char_indices().nth(before).map_or(text.len(), |(i, _)| i);
            text.insert(at, '|');
            // The date and time stay with the comment when it is added
            card = card.child(head(&author, &ui::now_stamp(), None));
            let field = crate::dlg::field(&chrome, us, true).w_full().min_h(px(us * 60.0)).items_start()
                .font_family(self.font_name.clone())
                .child(if empty && raw.is_empty() {
                    div().flex().flex_row()
                        .child(div().child("|"))
                        .child(div().text_color(chrome.text3).child(SharedString::from(ui::t!("cmt_enter_hint"))))
                } else {
                    div().child(SharedString::from(text))
                });
            let add = {
                // Saving the text of a comment that exists is Save, as Euro-Office's
                let editing = matches!(typing, Some((k, _)) if *k == "comment")
                    && self.sheet().comments.contains_key(&at_cell);
                let b = crate::dlg::primary(&chrome, us, "cmt-add", if editing { ui::t!("save") } else { ui::t!("add") }).min_w(px(us * 80.0));
                if empty {
                    b.opacity(chrome.disabled_opacity).cursor_default()
                } else {
                    b.on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.finish_prompt(cx);
                        cx.notify();
                    }))
                }
            };
            let cancel = crate::dlg::plain(&chrome, us, "cmt-cancel", ui::t!("cancel")).min_w(px(us * 80.0))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.cancel_now(cx);
                    cx.notify();
                }));
            card = card.child(field).child(div().flex().flex_row().gap(px(us * 8.0)).child(add).child(cancel));
        } else if let Some(t) = thread {
            let done = t.done;
            let tool = |id: &'static str, icon: &'static str, tip: SharedString| {
                div().id(id).w(px(us * 20.0)).h(px(us * 20.0)).flex().items_center().justify_center()
                    .rounded_sm().cursor_pointer()
                    .hover(|s| s.bg(chrome.hover))
                    .tooltip(move |_, cx| { let t = tip.clone(); cx.new(|_| Tip(t, us)).into() })
                    .child(ui::icon(icon, us * 16.0, &chrome))
            };
            let first_tools = div().flex().flex_row().items_center().gap(px(us * 4.0))
                .child(tool("cmt-edit", "cmt-edit", ui::t!("edit").into())
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.cursor = at_cell;
                        this.run_cmd("co-addcomment", cx);
                        cx.notify();
                    })))
                .child(tool("cmt-del", "cmt-delete", ui::t!("delete").into())
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.cursor = at_cell;
                        this.delete_comments("here");
                        this.cm_hover = None;
                        this.cm_pin = None;
                        cx.notify();
                    })))
                .child(tool("cmt-resolve", if done { "cmt-resolved" } else { "cmt-resolve" }, if done { ui::t!("unmark_resolved").into() } else { ui::t!("mark_resolved").into() })
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.cursor = at_cell;
                        this.menu_action("comment-done", window, cx);
                        cx.notify();
                    })));
            let mut first_tools = Some(first_tools.into_any_element());
            for (n, e) in t.entries.iter().enumerate() {
                let h = head(&e.who, &e.when, first_tools.take());
                // A reply stands under the comment with an arrow before the round initial, as
                // Euro-Office's
                card = card.child(if n == 0 {
                    h
                } else {
                    div().flex().flex_row().items_start().gap(px(us * 6.0))
                        .child(div().text_size(px(us * 11.0)).text_color(chrome.text3).child("\u{21b3}"))
                        .child(h)
                });
                card = card
                    .child(div().text_size(px(us * 11.0)).text_color(chrome.text).child(SharedString::from(e.text.clone())));
            }
            card = card.child(ui::controls::link("cmt-reply", ui::t!("add_reply"), &chrome).text_size(px(us * 11.0))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.menu_action("comment-reply", window, cx);
                        cx.notify();
                    })));
        }
        Some(card.into_any_element())
    }
}


impl Calc {
    /// The rows of the cell, heading and shape context menus, in the order they are drawn
    /// (the screen and the tests read this one list).
    #[allow(clippy::type_complexity)]
    pub(crate) fn ctx_menu_entries(&self) -> Vec<(&'static str, &'static str, &'static str, bool, bool)> {
        // 図形の上なら専用メニュー(本家の並び。未実装は灰色で場所だけ)
        let sh_poly = self.menu_shape
            && self.shape_sel.and_then(|i| self.sheet().shapes_new.get(i)).is_some_and(|s| {
                matches!(s.kind.as_str(), "spark" | "spark-col" | "spark-wl" | "ink" | "marker")
            });
        #[allow(clippy::type_complexity)]
        let shape_entries: Vec<(&'static str, &'static str, &'static str, bool, bool)> = vec![
            // Euro-Office's menu of a shape or picture: Cut, Copy, Paste; Arrange, Align,
            // Merge shapes, Rotate, Assign macro; Save as picture; Link; Edit points; the
            // advanced settings. Delete is ours (Euro-Office has the Del key only).
            ("sh-cut", ui::t!("cut"), "", true, false),
            ("sh-copy", ui::t!("copy"), "", true, false),
            ("sh-paste", ui::t!("paste"), "", self.shape_clip.is_some(), false),
            ("", "", "", false, false),
            ("sh-order", ui::t!("ctx_arrange"), "", true, true),
            // Aligning needs two or more shapes chosen
            ("sh-align", ui::t!("ctx_align"), "", self.shape_sel.is_some() && !self.shape_multi.is_empty(), true),
            // Merging needs two shapes chosen
            ("sh-bool", ui::t!("ctx_merge"), "",
                self.shape_sel.is_some() && !self.shape_multi.is_empty(), true),
            ("sh-rotate", ui::t!("ctx_rotate"), "", !sh_poly, true),
            ("sh-macro", ui::t!("ctx_macro"), "", false, false),
            ("", "", "", false, false),
            ("sh-save", ui::t!("ctx_save_picture"), "", true, false),
            ("", "", "", false, false),
            ("sh-link", ui::t!("ctx_link"), "", false, false),
            ("", "", "", false, false),
            // Only for shapes made of points (a preset shape has no points to grab)
            ("sh-points",
                if self.point_edit.is_some() { ui::t!("stop_edit_points") } else { ui::t!("ctx_edit_points") },
                "",
                self.shape_sel.is_some_and(|i| {
                    self.sheet().shapes_new.get(i)
                        .is_some_and(|sp| sp.points.len() >= 2)
                }),
                false),
            ("sh-settings", ui::t!("ctx_shape_adv"), "", true, false),
            ("", "", "", false, false),
            ("sh-del", ui::t!("delete"), "", true, false),
        ];
        // The cell menu follows Euro-Office's (DocumentHolderExt.js): Cut, Copy, Paste;
        // Insert, Delete, Clear; Sort, Filter, Reapply; Add comment; Format cells,
        // Number format, Conditional formatting, Select from drop-down list, Define
        // name; Insert function, Link; Freeze panes. What Euro-Office's menu does not
        // have follows after a last separator, so that no function is lost.
        let has_comment = self.sheet().comments.contains_key(&self.cursor);
        let total_ok = self.sheet().get(self.cursor).and_then(|c| c.formula.as_deref()).is_some_and(
            |f| {
                let f = f.trim_start_matches('=').trim_start().to_ascii_uppercase();
                f.starts_with("SUM(") || f.starts_with("SUBTOTAL(")
            },
        ) || self.total_row_table(self.cursor).is_some();
        let head = self.menu_head;
        #[allow(clippy::type_complexity)]
        let mut entries: Vec<(&'static str, &'static str, &'static str, bool, bool)> = vec![
            ("cut", ui::t!("cut"), "", true, false),
            ("copy", ui::t!("copy"), "", true, false),
            ("paste", ui::t!("paste"), "", true, false),
            ("", "", "", false, false),
        ];
        match head {
            // the row and column headings (Euro-Office: insert above or left, delete,
            // clear; no sort and filter)
            Some(true) => {
                entries.push(("inscol", ui::t!("ctx_insert_left"), "", true, false));
                entries.push(("delcol", ui::t!("delete"), "", true, false));
                entries.push(("clr", ui::t!("clear_menu"), "", true, true));
            }
            Some(false) => {
                entries.push(("insrow", ui::t!("ctx_insert_above"), "", true, false));
                entries.push(("delrow", ui::t!("delete"), "", true, false));
                entries.push(("clr", ui::t!("clear_menu"), "", true, true));
            }
            None => {
                // In a table the menu starts with Select (Euro-Office: row, entire column,
                // column data, table)
                if self.sheet().tables.iter().any(|t| t.contains(self.cursor)) {
                    entries.push(("tsel", ui::t!("ctx_select"), "", true, true));
                }
                entries.push(("ins", ui::t!("insert"), "", true, true));
                entries.push(("del", ui::t!("delete"), "", true, true));
                entries.push(("clr", ui::t!("clear_menu"), "", true, true));
                entries.push(("", "", "", false, false));
                entries.push(("sort", ui::t!("sort_2"), "", true, true));
                entries.push(("filter", ui::t!("filter_menu"), "", true, true));
                entries.push(("reapply", ui::t!("reapply"), "", self.filter_active(), false));
                entries.push(("", "", "", false, false));
                entries.push(("co-addcomment", ui::t!("add_comment"), "", true, false));
            }
        }
        entries.push(("", "", "", false, false));
        entries.push(("fmtcells", ui::t!("ctx_format_cells"), "", true, false));
        entries.push(("numfmt", ui::t!("number_format_menu"), "", true, true));
        // Euro-Office opens the new rule window directly
        entries.push(("cond-new", ui::t!("conditional_formatting"), "", true, false));
        entries.push(("picklist", ui::t!("pick_from_list"), "", true, false));
        if head.is_none() {
            entries.push(("defname", ui::t!("define_name"), "", true, false));
            entries.push(("", "", "", false, false));
            entries.push(("insert-function", ui::t!("ctx_insert_function"), "", true, false));
            entries.push(("hyperlink", ui::t!("hyperlink_menu"), "", true, false));
        }
        // Row height / column width and Hide / Show (Euro-Office, headings only)
        match head {
            Some(true) => {
                entries.push(("", "", "", false, false));
                entries.push(("colw-sub", ui::t!("ctx_col_width"), "", true, true));
                entries.push(("hide-cols", ui::t!("ctx_hide"), "", true, false));
                entries.push(("unhide-cols", ui::t!("ctx_show"), "", true, false));
            }
            Some(false) => {
                entries.push(("", "", "", false, false));
                entries.push(("rowh-sub", ui::t!("ctx_row_height"), "", true, true));
                entries.push(("hide-rows", ui::t!("ctx_hide"), "", true, false));
                entries.push(("unhide-rows", ui::t!("ctx_show"), "", true, false));
            }
            None => {}
        }
        entries.push(("", "", "", false, false));
        entries.push(("freeze-ctx",
            if self.frozen.is_some() { ui::t!("ctx_unfreeze") } else { ui::t!("freeze_panes") }, "", true, false));
        // Ours only, and only where they apply (Euro-Office's menu has no such lines): the
        // total of a SUM cell, the reply and the resolve mark of a comment, the hide
        // formula mark of a formula cell. Paste special is in the Paste button's menu and
        // the list of comments is on the left strip.
        if head.is_none() && !self.menu_shape {
            let mut ours: Vec<(&'static str, &'static str, &'static str, bool, bool)> = Vec::new();
            if total_ok {
                ours.push(("subtotal", ui::t!("total_how"), "", true, true));
            }
            if has_comment {
                ours.push(("comment-reply", ui::t!("add_reply"), "", true, false));
                ours.push((
                    "comment-done",
                    if self.sheet().comments.get(&self.cursor).is_some_and(|t| t.done) {
                        ui::t!("unmark_resolved")
                    } else {
                        ui::t!("mark_resolved")
                    },
                    "",
                    true,
                    false,
                ));
            }
            if self.sheet().get(self.cursor).is_some_and(|c| c.formula.is_some()) {
                ours.push((
                    "cell-hide-formula",
                    if self.sheet().get(self.cursor).is_some_and(|c| c.fmt.formula_hidden) {
                        ui::t!("stop_hide_formula")
                    } else {
                        ui::t!("hide_formula_protected")
                    },
                    "",
                    true,
                    false,
                ));
            }
            if !ours.is_empty() {
                entries.push(("", "", "", false, false));
                entries.extend(ours);
            }
        }
        if self.menu_shape {
            entries = shape_entries;
        }
        entries
    }
}

impl Calc {
    /// The rows of the Borders menu (Euro-Office's drop-down): the places with their icons, then
    /// the Line Style submenu of drawn samples (a check mark on the pen's style) and the Line Color
    /// submenu with the colour grid.
    pub(crate) fn border_menu_items(&self) -> Vec<ui::menu::Item> {
        use ui::menu::Item;
        let place = |key: &str, label: &str, icon: &str| Item::new(key.to_string(), label.to_string()).icon(icon.to_string());
        let styles = border_styles()
            .iter()
            .map(|(k, _, b)| Item::line(format!("bs:{k}"), border_sample(*b)).checked(*b == self.pen_style))
            .collect();
        let pen = self.pen_color.map(|v| format!("{v:06X}"));
        if self.border_style_only {
            return styles;
        }
        vec![
            place("bottom_border", &ui::t!("cb_bottom"), "border-bottom"),
            place("top_border", &ui::t!("cb_top"), "border-top"),
            place("left_border", &ui::t!("cb_left"), "border-left"),
            place("right_border", &ui::t!("cb_right"), "border-right"),
            Item::separator(),
            place("no_border", &ui::t!("cb_none"), "border-no"),
            place("all_borders_grid", &ui::t!("cb_all"), "border-all"),
            place("outline", &ui::t!("cb_outer"), "border-out"),
            place("inside_borders", &ui::t!("cb_inside"), "border-inside"),
            Item::separator(),
            place("inside_horizontal_border", &ui::t!("cb_inside_h"), "border-insidehor"),
            place("inside_vertical_border", &ui::t!("cb_inside_v"), "border-insidevert"),
            place("diag_down", &ui::t!("cb_diag_down"), "border-diagdown"),
            place("diag_up", &ui::t!("cb_diag_up"), "border-diagup"),
            Item::separator(),
            Item::new("bp-style", ui::t!("cb_style").to_string()).submenu(styles).sub_from_top(),
            Item::new("bp-color", ui::t!("cb_color").to_string()).palette(ui::menu::PaletteSub {
                top: Some((ui::t!("automatic").into(), Some("000000".to_string()))),
                theme: self.book.theme.clone(),
                recent: self.recent_colors.clone(),
                selected: pen,
                extra: Vec::new(),
                labels: ui::palette::Labels {
                    theme: ui::t!("pal_theme_colours").into(),
                    standard: ui::t!("pal_standard_colours").into(),
                    recent: ui::t!("pal_recent_colours").into(),
                    more: ui::t!("pal_more_colours").into(),
                },
            }),
            Item::separator(),
            Item::new("bp-more", ui::t!("cb_more").to_string()),
        ]
    }

    /// The pressable rows of the Borders menu as `(key, label)`, the submenu rows flattened (the
    /// colour grid by its first row). The sweep of the lists in the tests walks these.
    pub(crate) fn border_palette_items(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for it in self.border_menu_items() {
            if it.divider {
                continue;
            }
            if it.palette.is_some() {
                out.push((format!("{}:top", it.id), it.label.to_string()));
            } else if !it.sub.is_empty() {
                out.extend(it.sub.iter().map(|s| (s.id.to_string(), format!("{} > {}", it.label, s.id))));
            } else {
                out.push((it.id.to_string(), it.label.to_string()));
            }
        }
        out
    }

    /// A press on a row of the Borders menu. A place closes the menu after it is applied; a line
    /// style goes into the pen and leaves the menu open (Euro-Office's items stop the click).
    pub(crate) fn border_pal_pick(&mut self, key: &str, _cx: &mut Context<Self>) {
        if let Some(style) = key.strip_prefix("bs:") {
            self.set_pen_style(style);
            // The list of the Cell settings panel closes after a pick; the Borders menu stays
            if self.border_style_only {
                self.border_pal = None;
                self.border_style_only = false;
            }
            return;
        }
        if key == "bp-more" {
            // Euro-Office opens its Format Cells dialog on the Border tab; our borders
            // (style, colour and the places) are in the Cell settings panel on the right
            self.border_pal = None;
            self.right_open = true;
            self.right_face = 0;
            return;
        }
        if let Some(c) = key.strip_prefix("bp-color:") {
            self.border_pal = None;
            match c {
                "top" => self.set_pen_color(font_colors()[0].0),
                "more" => self.set_pen_color(ui::item!("other_type_rrggbb").0),
                hex => {
                    self.add_recent_color(hex);
                    self.set_pen_color(&format!("#{hex}"));
                }
            }
            return;
        }
        self.border_pal = None;
        self.apply_borders(key);
    }
}


impl Calc {
    /// The key and action handlers of the sheet. The editor's own root and the File page (drawn by
    /// aiseed-office when embedded) both take them, so keys reach the focused field alike.
    pub(crate) fn key_handlers(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root
            // **Alt を単独で押して離したらキーヒント**(本家と同じ作法)。
            // 押した時に旗を立て、離した時にまだ立っていれば出す — Alt+S の
            // ような組み合わせを使ったら、その受け口が旗を倒す。
            // **焦点を持つこの div に付ける** — 修飾の変化は焦点から根へ
            // 配られるので、格子の受け皿(子)に付けても届かない
            .on_modifiers_changed(cx.listener(
                |this, e: &gpui::ModifiersChangedEvent, _, cx| {
                    if e.modifiers.alt {
                        // 他の修飾と一緒なら数えない(Ctrl+Alt などは別の鍵)
                        this.alt_armed = this.part.is_none()
                            && !e.modifiers.control
                            && !e.modifiers.shift
                            && !e.modifiers.platform;
                    } else if std::mem::take(&mut this.alt_armed) {
                        this.toggle_key_hints();
                        cx.notify();
                    }
                },
            ))
            .on_action(cx.listener(Calc::a_backspace))
            .on_action(cx.listener(Calc::a_delete))
            .on_action(cx.listener(Calc::a_copy))
            .on_action(cx.listener(Calc::a_cut))
            .on_action(cx.listener(Calc::a_paste))
            .on_action(cx.listener(Calc::a_paste_values))
            .on_action(cx.listener(Calc::a_left))
            .on_action(cx.listener(Calc::a_right))
            .on_action(cx.listener(Calc::a_up))
            .on_action(cx.listener(Calc::a_down))
            .on_action(cx.listener(Calc::a_page_up))
            .on_action(cx.listener(Calc::a_page_down))
            .on_action(cx.listener(Calc::a_home))
            .on_action(cx.listener(Calc::a_end))
            .on_action(cx.listener(Calc::a_select_home))
            .on_action(cx.listener(Calc::a_select_end))
            .on_action(cx.listener(Calc::a_select_page_up))
            .on_action(cx.listener(Calc::a_select_page_down))
            .on_action(cx.listener(Calc::a_doc_home))
            .on_action(cx.listener(Calc::a_doc_end))
            // Ctrl+矢印(データの端へ)と Ctrl+Shift+矢印(端まで選ぶ)。
            // 左右は WordLeft/WordRight の割り当てを表の意味で受ける
            .on_action(cx.listener(Calc::a_word_left))
            .on_action(cx.listener(Calc::a_word_right))
            .on_action(cx.listener(Calc::a_sel_word_left))
            .on_action(cx.listener(Calc::a_sel_word_right))
            .on_action(cx.listener(Calc::a_edge_up))
            .on_action(cx.listener(Calc::a_edge_down))
            .on_action(cx.listener(Calc::a_sel_edge_up))
            .on_action(cx.listener(Calc::a_sel_edge_down))
            .on_action(cx.listener(Calc::a_tab))
            .on_action(cx.listener(Calc::a_shift_tab))
            .on_action(cx.listener(Calc::a_enter))
            .on_action(cx.listener(Calc::a_shift_enter))
            .on_action(cx.listener(Calc::a_select_all))
            .on_action(cx.listener(Calc::a_redo))
            .on_action(cx.listener(Calc::a_select_left))
            .on_action(cx.listener(Calc::a_select_right))
            .on_action(cx.listener(Calc::a_select_up))
            .on_action(cx.listener(Calc::a_select_down))
            .on_action(cx.listener(Calc::a_undo))
            .on_action(cx.listener(Calc::a_save))
            .on_action(cx.listener(Calc::a_open))
            .on_action(cx.listener(Calc::a_quit))
            .on_action(cx.listener(Calc::a_context_menu))
            .on_action(cx.listener(Calc::a_cancel))
            .on_action(cx.listener(Calc::a_edit_cell))
            .on_action(cx.listener(Calc::a_array_enter))
            .on_action(cx.listener(Calc::a_flash_fill))
            .on_action(cx.listener(Calc::a_zoom_reset))
            .on_action(cx.listener(Calc::a_help))
            .on_action(cx.listener(Calc::a_ins_date))
            .on_action(cx.listener(Calc::a_ins_time))
            .on_action(cx.listener(Calc::a_prev_sheet))
            .on_action(cx.listener(Calc::a_next_sheet))
            .on_action(cx.listener(Calc::a_cycle_ref))
            .on_action(cx.listener(Calc::a_slicer_multi))
            .on_action(cx.listener(Calc::a_slicer_clear))
            .on_action(cx.listener(Calc::a_insert_fn))
            .on_action(cx.listener(Calc::a_percent))
            .on_action(cx.listener(Calc::a_print))
            .on_action(cx.listener(Calc::a_fullscreen))
            .on_action(cx.listener(Calc::a_save_as))
            .on_action(cx.listener(Calc::a_find))
            .on_action(cx.listener(Calc::a_find_replace))
            .on_action(cx.listener(Calc::a_bold))
            .on_action(cx.listener(Calc::a_italic))
            .on_action(cx.listener(Calc::a_underline))
            .on_action(cx.listener(Calc::a_strikeout))
            .on_action(cx.listener(Calc::a_recalc))
            .on_action(cx.listener(Calc::a_recalc_sheet))
            .on_action(cx.listener(Calc::a_newline))
            .on_action(cx.listener(Calc::a_ui_bigger))
            .on_action(cx.listener(Calc::a_ui_smaller))
            .on_action(cx.listener(Calc::a_ins_link))
            // 定番の増強(2026-08-14)
            .on_action(cx.listener(Calc::a_cell_format))
            .on_action(cx.listener(Calc::a_auto_sum))
            .on_action(cx.listener(Calc::a_fill_down))
            .on_action(cx.listener(Calc::a_fill_right))
            .on_action(cx.listener(Calc::a_make_table))
            .on_action(cx.listener(Calc::a_add_comment))
            .on_action(cx.listener(Calc::a_toggle_filter))
            .on_action(cx.listener(Calc::a_jump))
            .on_action(cx.listener(Calc::a_select_col))
            .on_action(cx.listener(Calc::a_select_row))
    }
}

/// The triangle of a cell that has a comment: a right angle in the top right corner, orange or
/// grey (solved), 6 px as in Euro-Office
fn comment_mark(solved: bool) -> impl IntoElement {
    use std::sync::{Arc, OnceLock};
    static MARKS: OnceLock<[Arc<gpui::Image>; 2]> = OnceLock::new();
    let marks = MARKS.get_or_init(|| {
        let svg = |c: &str| {
            let s = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="6" viewBox="0 0 6 6"><path d="M0 0H6V6Z" fill="{c}"/></svg>"##);
            Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg, s.into_bytes()))
        };
        [svg("#FF9000"), svg("#CACACA")]
    });
    gpui::img(marks[solved as usize].clone()).w(px(6.0)).h(px(6.0))
}

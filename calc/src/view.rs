//! main.rs からの純移動(2026-08-06 の分割)。挙動は変えない。

use crate::*;

/// Euro-Office's caption of a ribbon button, where it differs from the tooltip text the
/// ribbon table holds (the table has the tooltip's wording).
/// Text colour of cell content whose font colour is automatic: black on the white sheet,
/// whatever the UI theme is (the sheet stays white in the dark theme, as in Euro-Office).
pub(crate) const AUTO_CELL_TEXT: gpui::Rgba = gpui::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };

pub(crate) fn eo_caption(id: &str) -> Option<&'static str> {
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
        let family_name = typeset::font::screen_face(&fam.name, false, false)
            .map(|(k, _)| k.to_string())
            .unwrap_or_else(|| fam.name.clone());
        Some(SharedString::from(family_name))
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
    /// with no format takes fewer digits (`book::general_candidates`); one that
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
    /// The lines step as in a wrapped cell, and the last one is as high as the line of a text on
    /// one line in the same row (`row_px`), so that both stand on one baseline.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spread_block(&self, window: &Window, f: &book::CellFormat, italic: bool, text: &str, avail_px: f32, row_px: f32) -> gpui::AnyElement {
        use typeset::cellalign::{spread_for, spread_line};
        let name = self.eff_font(f);
        let cs: Vec<(char, f32)> = self.wrap_chars(window, f, text, &[]).into_iter().map(|c| c.0).collect();
        let distribute = f.align == HAlign::Distribute;
        let mut col = div().flex().flex_col().w(px(avail_px));
        let lines = book::cell_wrap::cell_lines(&cs, avail_px - self.zoom);
        let count = lines.len();
        for (n, (r, last)) in lines.into_iter().enumerate() {
            let step = if n + 1 == count { self.row_line_px(f, row_px) } else { self.cell_line_px(f) };
            let (chars, widths): (Vec<char>, Vec<f32>) = cs[r].iter().copied().unzip();
            let how = spread_for(distribute, f.align == HAlign::Justify, last);
            let xs = spread_line(&chars, &widths, avail_px, how);
            let mut line = div().relative().w(px(avail_px)).h(px(step)).flex_none().line_height(px(step));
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
    /// and step by the pitch the paper uses (`paper::grid::cell_line_step_mm`: Windows Excel steps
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
    /// `typeset::cellalign::vertical_layout` gives, the same as on the paper.
    pub(crate) fn vertical_block(&self, f: &book::CellFormat, text: &str, w_px: f32, h_px: f32) -> Vec<gpui::AnyElement> {
        use typeset::cellalign::{Side, vertical_layout};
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
        vertical_layout(text, size_pt, w_px / k, h_px / k, h_side, v_side, f.wrap)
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
            if let Some(short) = book::general_candidates(n).into_iter().find(|s| width(s) <= avail) {
                return short;
            }
        }
        let named = f.font.clone().or_else(|| self.book.default_font.as_ref().map(|(n, _)| n.clone())).unwrap_or_default();
        let named = if named.is_empty() && book::unnamed_digit_em() > 0.55 { "游ゴシック".to_string() } else { named };
        let one = typeset::font::hash_em_face(&named, f.bold).map(|em| em * size).unwrap_or_else(|| width("#"));
        // The `#` fill the width Excel gives text: the column less 2 pixels on
        // each side, as on paper (`paper::grid::CELL_PAD_MM`)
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
        let th_line = chrome.divider;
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

        let (bar, part_ribbon) = self.view_ribbon(part, top, chrome, us, cx);
        let formula_bar = self.view_formula_bar(chrome, us, window, cx);
        let (grid, filter_overlay) = self.view_grid(chrome, us, dk, window, cx);
        let sheets_bar = self.view_status_bar(chrome, us, cx);

        // 描きかけの1筆(点の粒で見せる。離すと1本の線になる)
        let ink_preview: Vec<gpui::AnyElement> = self.view_ink_preview();

        // The rectangle of the shape being drawn from the gallery
        let rubber: Option<gpui::AnyElement> = self.shape_rubber.map(|((ax, ay), (bx, by))| {
            div().absolute().left(px(ax.min(bx))).top(px(ay.min(by)))
                .w(px((ax - bx).abs())).h(px((ay - by).abs()))
                .border_1().border_color(rgb(0x1B6E3C)).into_any_element()
        });

        // 見張り(ウォッチウィンドウ)。控えたセルの値を下に並べる
        let watch_bar = self.view_watch_bar(us, chrome, cx);

        // ---- 右クリックのメニュー ----
        // **並びと名前は Euro-Office の右クリックメニューに合わせる**(リボンと
        // 同じ理由 — 乗り換える人が場所を覚え直さずに済む)。未実装は灰色。
        // AI・コメントなどの「入れないもの/まだ無いもの」も、場所だけは本家どおり。
        // InputSink より**後**に描く(bubble は後に登録した方が先に走るので、
        // 項目の stop_propagation が InputSink のセル選択より先に効く)
        let menu = self.view_menu(us, chrome, cx);

        // ---- 参照のトレースの矢印(参照元 → 参照先。セルの中心から中心へ) ----
        let trace_arrows = self.trace_arrow_layer();
        // ---- 選択中の図形の枠と右下の掴み ----
        let img_frame = self.view_img_frame(chrome);
        let rshape_frame = self.view_rshape_frame(chrome);
        let shape_frame = self.view_shape_frame(chrome);
        // ---- ポイントの編集(頂点と制御点の取っ手) ----
        // **押す側と同じ `point_handles` から描く。** 別々に持つと、
        // 見えている丸と当たり判定がずれる
        let point_marks: Vec<gpui::AnyElement> = self.view_point_marks(chrome);
        // Ctrl+クリックで束ねた分は細い枠だけ(取っ手は主の1つに)
        let shape_frames_more: Vec<_> = self.view_shape_frames_more(chrome);

        // ---- 関数を挿入の小窓(本家の FormulaDialog の形) ----
        // 検索 / 分類 / 一覧(↑↓で選ぶ・ダブルクリックで入る)/ 引数と説明
        let fn_panel = self.view_fn_panel(us, chrome, cx);

        // ---- 関数の引数の画面(本家の第2段) ----
        // 引数ごとの欄と説明、結果の下見。セルをクリックすると欄に参照が入る
        let fn_args_panel = self.view_fn_args_panel(us, chrome, cx);

        // ---- 終了確認のパネル(窓の中の中央。rfd はスクリーン中央に出て遠い) ----
        // "The macros of this folder are stopped" with the button that trusts the
        // folder: a card at the lower right of the grid area (the notice box of
        // Euro-Office), shown while the open folder is stopped and the user did
        // not close the card for this folder
        let folder_notice = self.folder_notice().map(|_d| {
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
        let quit_panel = self.view_quit_panel(us, chrome, cx);

        // ---- 固定した枠の境目(表示タブの「固定した枠に影を付ける」) ----
        // 見た目だけ。マウスは受けない。本家の作法: 影あり=固定の開始
        // 位置にひかえめな緑の線+薄い影、影なし=灰色の線だけ
        let freeze_shadow: Vec<gpui::AnyElement> = self.view_freeze_shadow(us);

        // ---- 結合の重ね描き ----
        // 結合はモデル(merges)と保存が正しくても、格子のセル割りでは
        // 「左上のセル1コマに切れた値+残る格子線」にしか見えない(発注者
        // 報告 2026-08-08)。範囲全体を不透明で覆い、値・書式・選択の枠を
        // ここで描く — マウスは受けない(InputSink が上で受ける)
        // フィルハンドル(選択枠の右下の小さな四角)と、ドラッグ中の
        // 写し先の枠。押す側の当たり判定は state.rs の mouse_down_at
        // (±5px)— 見た目と当たりの中心を同じ range_px から取る
        let fill_handle_overlay: Vec<gpui::AnyElement> = self.view_fill_handle_overlay(chrome);
        let merge_overlays: Vec<gpui::AnyElement> = self.view_merge_overlays(chrome, window);

        // ---- ピボットの塊の枠 ----
        // 集計はただのセルに見えて紛らわしい(発注者 2026-08-07)。いつも薄い
        // 枠で「特別な塊」だと見せ、カーソルが載ったら濃く+「ピボット」の札。
        // マウスは受けない
        let pivot_frames: Vec<gpui::AnyElement> = self.view_pivot_frames(chrome, cx);

        // ---- コピーした範囲の破線(蟻の行進の静止版) ----
        // セルの罫線と混ざらないよう、重ね描きの1枚で囲む。マウスは受けない
        let ants = self.view_ants(chrome);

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
            // The ScreenTip written for the link stands in front, as in Excel
            if let Some(t) = self.sheet().link_tips.get(&self.cursor).filter(|t| !t.is_empty()) {
                tip_lines.push(t.clone());
            }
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
        let prompt_panel = self.view_prompt_panel(us, chrome, cx);

        // ---- データの入力規則のパネル(本家の3タブのダイアログの形 —
        //      設定 / メッセージを入力 / エラー警告、OK・キャンセル) ----
        let dv_panel = self.view_dv_panel(us, chrome, cx);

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
        let slicer_panels: Vec<gpui::AnyElement> = self.view_slicer_panels(us, chrome, slicer_sel, cx);

        // ---- スライサーの設定(⚙ で出る) ----
        // 本家は右のサイドバー(SlicerSettings)。こちらは図形の設定と同じ
        // 「板の隣に出す」形にした — 右のパネルを常設しない造りなので
        let slicer_cfg_panel = self.view_slicer_cfg_panel(us, chrome, slicer_sel, cx);

        // ---- 図形の設定(選ぶと右に出る) ----
        // 塗り・線・太さ・不透明度・回転/反転・影。どのボタンも shape_edit を
        // 通る=1手ずつ戻せる。折れ線もの(スパークライン・ペン)は色と太さだけ
        // ---- 書式の小窓(セルをフォーマットする) ----
        // モーダルにしない: 範囲を選び直しながら続けて使える道具箱。
        // どのボタンも既存の書式の道(fmt / run_cmd)を通り、1手ずつ戻せる
        let fmt_panel = self.view_fmt_panel(us, chrome, cx);

        // ---- The Borders menu (Euro-Office: icons, and the Line Style and Line Color submenus) ----
        // A place closes the menu; the line style submenu holds drawn samples only
        let border_palette = self.view_border_palette(us, chrome, cx);

        // The left and right panels (2026-08-15)
        let (left_panel, right_panel) = if part && !part_ribbon { (None, None) } else { self.panels(window, cx) };
        let (strip_l, strip_r) = if (part && !part_ribbon) || self.tab == 0 {
            (None, None)
        } else {
            let (l, r) = self.side_strips(cx);
            (Some(l), Some(r))
        };
        let pick_panel = self.view_pick_panel(us, chrome, cx);

        // The menu a ribbon button opens (the Format button) goes at the root, in the
        // window's coordinates, so that it can come out below the ribbon
        let rib_menu = self.view_rib_menu(us, chrome, cx);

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
                           // A picture that is cut or turned is made anew for its size
                           if !im.look.is_whole() {
                               let size = (im.width_px * z, im.height_px * z);
                               let key = {
                                   use std::hash::{Hash, Hasher};
                                   let mut h = std::collections::hash_map::DefaultHasher::new();
                                   (key, format!("{:?}{size:?}", im.look)).hash(&mut h);
                                   h.finish() as usize
                               };
                               let made = self.cut_pictures.borrow_mut().entry(key).or_insert_with(|| {
                                   let (png, at) = paper::svg::cut_and_turned(&im.data, &im.look, size, 2.0)?;
                                   Some((std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png)), at))
                               }).clone();
                               if let Some((src, [dx, dy, w, h])) = made {
                                   let el = gpui::img(src).absolute().left(px(x + dx)).top(px(y + dy)).w(px(w)).h(px(h));
                                   keyed.push((stack, el.into_any_element()));
                               }
                               continue;
                           }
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
                                   let e = if draws_with_vello() {
                                       shape_png(sp, pad)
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
                           // Turned text and text that runs down are a picture made by the
                           // paper's own routine (gpui cannot turn letters)
                           let down = sp.text_fmt.vertical || sp.text_fmt.upright;
                           let turned = down || (sp.rot.rem_euclid(360.0) > 0.01 && !editing_this);
                           if !turned && (sp.text.is_some() || editing_this) {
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
                           } else if let Some(shown) = self.live_shape(this_ref).filter(|s| s.text.is_some()) {
                               if let Some((img, side)) = self.shape_text_picture(&shown) {
                                   keyed.push((
                                       stack,
                                       gpui::img(img)
                                           .absolute()
                                           .left(px(x + (sp.width_px - side) / 2.0))
                                           .top(px(y + (sp.height_px - side) / 2.0))
                                           .w(px(side))
                                           .h(px(side))
                                           .into_any_element(),
                                   ));
                               }
                           }
                           let _ = i;
                       }
                       // 控えが育ちすぎたら捨てる(undo のクローンで鍵が増えるため)
                       if self.img_cache.borrow().len() > 64 {
                           self.img_cache.borrow_mut().clear();
                       }
                       if self.cut_pictures.borrow().len() > 64 {
                           self.cut_pictures.borrow_mut().clear();
                       }
                       keyed.sort_by_key(|(k, _)| *k);
                       keyed.into_iter().map(|(_, el)| el).collect::<Vec<_>>()
                   })
                   // Over the merged cells, the pictures and the shapes, which can reach under them
                   .children(scroll_bars)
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
    pub(crate) fn one_line_body(&self, p: Pos, shown: String, italic: bool, font: Option<&str>) -> gpui::AnyElement {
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
pub(crate) fn draws_with_vello() -> bool {
    static CHOSEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHOSEN.get_or_init(|| {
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
pub(crate) fn shape_png(sp: &book::SheetShape, pad: f32) -> Option<Vec<u8>> {
    const MM: f32 = 25.4 / 96.0; // px → mm
    // 画面の1画素に対して2画素で描きます(拡大しても粗く見えないように)
    const FINENESS: f32 = 2.0;

    let (w_px, h_px) = (sp.width_px.max(4.0) + pad * 2.0, sp.height_px.max(4.0) + pad * 2.0);
    let (w_mm, h_mm) = (w_px * MM, h_px * MM);
    // **線の太さの半分だけ内側に寄せます。** 寄せないと輪郭が絵の縁に
    // ちょうど乗り、線の外半分が切り落とされて**半分の太さに見えます**
    // (2026-08-29 に画面の絵を画素で数えて分かりました。SVG の側は
    // `SheetShape::to_svg` で同じことをしています)
    let inside = (sp.line_w * 4.0 / 3.0 / 2.0).max(1.0); // pt → px、その半分
    // 文字とずらしを外した写しを渡します。置き場はこちらで決めます
    let mut single = sp.clone();
    single.text = None;
    single.dx_px = 0.0;
    single.dy_px = 0.0;
    single.width_px = (sp.width_px.max(4.0) - inside * 2.0).max(1.0);
    single.height_px = (sp.height_px.max(4.0) - inside * 2.0).max(1.0);
    let (mut ox, mut oy) = (pad + inside, pad + inside);
    if sp.kind == "line" {
        // A line is drawn exactly between its end points, centred in the
        // floored canvas, with no inset (as `SheetShape::to_svg` does)
        let (cw, ch) = (sp.width_px.max(4.0), sp.height_px.max(4.0));
        single.width_px = sp.width_px.max(0.0);
        single.height_px = sp.height_px.max(0.0);
        ox = pad + (cw - single.width_px) / 2.0;
        oy = pad + (ch - single.height_px) / 2.0;
    }
    // `y_top` は紙の下からの mm で、図形の上の端です
    let leaf = paper::grid::shapes_leaf(
        &[(single, ox * MM, h_mm - oy * MM)],
        paper::Paper::uniform(w_mm, h_mm, 0.0 ),
    );
    paper::raster::render_leaf(&leaf, w_mm, h_mm, FINENESS / MM).png().ok()
}

/// **A cell's gradient that follows the cell (`path`), as a picture.** gpui has only a linear
/// brush, so the rectangles that go out from the focus are painted by vello, the same wedges
/// the PDF has (`paper::grid::cell_gradient_leaf`). `w_px` and `h_px` are the cell's size on
/// the screen. Returns the PNG
pub(crate) fn cell_gradient_png(w_px: f32, h_px: f32, g: &book::Gradient) -> Option<Vec<u8>> {
    const MM: f32 = 25.4 / 96.0; // px to mm
    // Two pixels of the picture for one of the screen, as for the shapes
    const FINENESS: f32 = 2.0;
    let (w_mm, h_mm) = (w_px.max(1.0) * MM, h_px.max(1.0) * MM);
    let leaf = paper::grid::cell_gradient_leaf(w_mm, h_mm, g);
    paper::raster::render_leaf(&leaf, w_mm, h_mm, FINENESS / MM).png().ok()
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
pub(crate) fn cell_text_for_selected(editing: bool, _raw: &str, formatted: String) -> String {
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
pub(crate) fn cond_icon_element(glyph: &'static str, colour: gpui::Rgba, size: f32) -> gpui::Div {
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

/// The heavier of two edges that face each other across a cell boundary; `a` wins a tie
pub(crate) fn heavier_edge(a: book::Edge, b: book::Edge) -> book::Edge {
    if !a.on {
        b
    } else if b.on && b.style.px() > a.style.px() {
        b
    } else {
        a
    }
}

/// One border of a cell for the screen: a box as long as its parent, to be put on its edge.
/// The dashes are painted here one by one: a dashed border of gpui has one pattern only, and in a
/// box one pixel high it shows nothing when it is the border of the top or the left side
pub(crate) fn edge_line(e: book::Edge, horiz: bool) -> gpui::Div {
    let col = e.color.map(rgb).unwrap_or(rgb(0x1B1B1B));
    let double = e.style == book::BStyle::Double;
    let t = if double { 3.0 } else { e.style.px().max(1.0) };
    let b = div().absolute();
    let b = if horiz { b.w_full().h(px(t)) } else { b.h_full().w(px(t)) };
    if double {
        let one = |far: bool| {
            let l = div().absolute().bg(col);
            match (horiz, far) {
                (true, false) => l.left(px(0.0)).top(px(0.0)).w_full().h(px(1.0)),
                (true, true) => l.left(px(0.0)).bottom(px(0.0)).w_full().h(px(1.0)),
                (false, false) => l.top(px(0.0)).left(px(0.0)).h_full().w(px(1.0)),
                (false, true) => l.top(px(0.0)).right(px(0.0)).h_full().w(px(1.0)),
            }
        };
        return b.child(one(false)).child(one(true));
    }
    let dashes = e.style.screen_dashes();
    if dashes.is_empty() {
        return b.bg(col);
    }
    let paint = move |at: gpui::Bounds<gpui::Pixels>, _: (), window: &mut Window, _: &mut App| {
        // Dots as long as their gaps: one box with a pattern instead of a box for each dot
        if dashes.len() == 2 && dashes[0] == dashes[1] && t <= dashes[0] {
            let dot = dashes[0] * window.scale_factor();
            window.paint_quad(gpui::fill(at, gpui::checkerboard(col, dot)));
            return;
        }
        let end = f32::from(if horiz { at.size.width } else { at.size.height });
        let mut x = 0.0;
        for (i, len) in dashes.iter().cycle().enumerate() {
            if x >= end {
                break;
            }
            if i % 2 == 0 {
                let len = px(len.min(end - x));
                let (off, size) = match horiz {
                    true => (gpui::point(px(x), px(0.0)), gpui::size(len, px(t))),
                    false => (gpui::point(px(0.0), px(x)), gpui::size(px(t), len)),
                };
                window.paint_quad(gpui::fill(gpui::Bounds::new(at.origin + off, size), col));
            }
            x += len;
        }
    };
    b.child(gpui::canvas(|_, _, _| (), paint).size_full())
}

/// The colour of the gridlines of the sheet. The sheet keeps its white cells and its light grey
/// lines in the dark theme, as Euro-Office does (measured in its theme-night: CACACA); only the
/// chrome and the headings turn dark.
pub(crate) fn sheet_gridline(_dark: bool) -> u32 {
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
    #[cfg(test)]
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
pub(crate) fn comment_mark(solved: bool) -> impl IntoElement {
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

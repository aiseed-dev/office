//! writer の画面(main.rs から純移動 2026-08-08。部屋割りの2歩目)。
//! impl Render(紙面の描画・リボン・パネル)と InputSink(入力とマウスの受け皿)。
//! **純移動** — 挙動と文言は一切変えない

use crate::*;

/// 段の箱の鍵(`&'static str` が要るので表で持つ。calc と同じ綴り)
/// カーソルの上端(文字の大きさに対する割合。ベースラインからの上向き)と高さ。
/// **画面で測って決めた値です**(2026-08-17)。gpui が文字を箱の中で下寄りに
/// 置くぶんを含んでいます。文字の描画位置を変えたら、ここも測り直してください。
pub(crate) const CARET_TOP: f32 = 0.53;
pub(crate) const CARET_H: f32 = 1.00;
/// The same for the page pictures. Their letters stand on the true baseline
/// (the print's), about 0.4 of a letter above where gpui puts its text box,
/// so the caret and the selection go up by as much (2026-09-27)
pub(crate) const CARET_TOP_PIC: f32 = 0.95;
pub(crate) const CARET_H_PIC: f32 = 1.15;
/// Where the selection starts under the letter box's top (`y - 0.88 * size`),
/// as a share of the size: gpui's text, and the page pictures
pub(crate) const SEL_DROP: f32 = HALF_LEADING;
pub(crate) const SEL_DROP_PIC: f32 = -0.10;


impl Render for Writer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut lap = paper::timing::Lap::new("render");
        // The web pictures of a document just opened are fetched in the background
        self.web_start(cx);
        // Only one drop-down stays open: the one opened last wins
        self.popups_settle();
        let anchor = self.zoom_anchor();
        self.sync_page_gap();
        if let Some(a) = anchor {
            self.zoom_restore(a);
        }
        // The macros dialog's code follows a caret that moved
        if let Some(d) = self.macro_dlg.as_mut() {
            d.settle();
        }
        // A page of the advanced settings that was left without Apply keeps nothing
        if self.tab != 0 || self.file_view != 2 {
            ui::filemenu::discard_held();
        }
        let us = self.ui_scale;
        let me: Entity<Writer> = cx.entity();
        // 編集領域の高さを実測しておく(キャレット追従・スクロールの止めに使う)。
        // リボンのぶん(約110px)を引いた近似で足りる
        // A part (Flet's OfficeworkDoc) takes the size of its own page pane
        let part = self.part.is_some();
        let size_was = (self.view_h_px, self.view_w_px, self.zoom);
        if part {
            self.part_size(window);
            if size_was != (self.view_h_px, self.view_w_px, self.zoom) {
                // The room is known only after a frame is laid out: draw once more
                cx.notify();
            }
        } else {
            self.view_h_px = (f32::from(window.viewport_size().height) - 136.0).max(100.0);
            self.view_w_px = f32::from(window.viewport_size().width).max(200.0);
        }
        // 画面の倍率(紙のミリは変えず、画素への写像だけ変える)
        let pxmm = PX_PER_MM * self.zoom;
        // What is put on the paper below is made for the lines and cells in this stretch of the
        // scroll (mm): the window and a screen either side. The rest of a long document is out of
        // sight, and making it for every frame made a key as long as the document
        let (win_from, win_to) = {
            let view_mm = self.view_h_px / pxmm;
            (self.scroll_mm - view_mm, self.scroll_mm + 2.0 * view_mm)
        };
        // A part with a ribbon stands in its control's room (the ribbon's width follows it)
        let part_ribbon = part && self.part_ribbon();
        let (_, _, rw, rh) = self.root_box.get();
        self.win_wh.set(if part_ribbon && rw > 0.0 && rh > 0.0 {
            (rw, rh)
        } else {
            (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height))
        });
        // **点検の道具へ、ボタンの場所を渡す。** 環境変数が無ければ何もしない
        self.dump_ui();
        // Give back to the GPU the page pictures no longer shown (gpui keeps
        // a picture's texture until it is dropped with the window)
        self.release_pictures(window, cx);
        // An .adoc beside its pages: make the pages again when the text
        // has changed, and draw them in the right pane (src/code.rs)
        self.code_tick(cx);
        let code_pane = self.code.is_some().then(|| self.code_pane(window.scale_factor(), cx));
        // Register the fonts the layout resolved, so the screen draws the
        // faces the print uses (Word's bundled fonts are not system fonts)
        if !self.fonts_pending.is_empty() {
            let mut fonts = Vec::new();
            for (name, bytes) in self.fonts_pending.drain(..) {
                if self.fonts_added.insert(name) {
                    fonts.push(std::borrow::Cow::Owned(bytes));
                }
            }
            if !fonts.is_empty() {
                let _ = cx.text_system().add_fonts(fonts);
            }
        }
        // 端末を開いた直後は、打鍵が端末へ行くように焦点を移す(1回だけ)
        if self.terminal_focus {
            self.terminal_focus = false;
            if let Some(t) = &self.terminal {
                let h = t.read(cx).focus_handle().clone();
                window.focus(&h, cx);
            }
        }
        let marked = self.ed.marked_range();
        let (cx_mm, cy_mm, caret_pt) = self.caret_xy();

        // ---- リボン(Euro-Office に名前と並びを合わせる) ----
        // **タブの行そのものが窓の取っ手**(掴んで移動・二度押しで最大化)。
        // 空いている所だけを取っ手にすると、タブが多い窓では幅がゼロになり
        // 掴む場所が無くなる(踏んで直した)。ボタンの類いは stop_propagation で
        // 取っ手より先に効く
        // ダークモードは**紙以外**を暗くする — 紙は白いまま(印刷と同じ)。
        // 文書は何も変わらない(見え方だけ)
        let dk = self.dark;
        // The colours are Euro-Office's (ui::theme): theme-white, or theme-night in dark mode
        let chrome = ui::theme::chrome(dk, ui::theme::App::Doc);
        ui::theme::set_dark(dk);
        let th_cmd_border = chrome.divider;
        let th_btn = chrome.accent;
        let th_btn_hover = chrome.hover;
        let th_status = chrome.text2;
        let th_desk = chrome.canvas;
        let th_top_fg = chrome.header_fg;
        let th_qa_hover = chrome.header_hover;
        let bar = self.view_ribbon(part, part_ribbon, chrome, us, cx);
        let files_bar = self.view_files_bar(chrome, us, cx);
        let docs_bar = self.view_docs_bar(us, cx);
        let papers_bar = self.view_papers_bar(us, cx);
        let statusbar = self.view_status_bar(chrome, us, cx);
        let filepage = self.view_file_page(chrome, us, cx);

        // 紙。スクロールは紙ごと上へずらすだけ(中身は全部この容器の子)。
        // ページの色は文書の設定(紙も同じ色に塗られる)
        let paper_bg = match self.dress_page.1.as_deref() {
            Some(c) => gpui::Rgba { r: hex(c, 0), g: hex(c, 1), b: hex(c, 2), a: 1.0 },
            None => gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 },
        };
        // 紙を1枚ずつ子として敷く(容器は透明)。中身の座標は変えない
        // (容器が原点のまま)ので、他は触らずに済む。紙を先に足すので、
        // あとから足す字や画像はその上に載る。Web の形(区切り=なし)と
        // 縦書きと見開きは1枚の長い紙のまま
        let mut paper = div().absolute()
            .left(px(self.page_box().left)).top(px(self.page_box().top))
            .w(px(self.paper_w_mm() * pxmm)).h(px(self.content_mm() * pxmm));
        // **画面はセクションを 1 つずつ見せます。** その範囲の外にある紙も
        // 字も描きません(Excel のシートと同じ見せ方)
        let (open_above, open_below) = self.sect_span_mm();
        if self.sheets() {
            for (k, top) in self.page_tops.clone().iter().enumerate() {
                if *top < open_above - 0.01 || *top >= open_below { continue; }
                let q = self.page_papers.get(k).copied().unwrap_or(paper::Paper::from_page(&self.pg));
                paper = paper.child(div().absolute()
                    .left(px(0.0)).top(px(top * pxmm))
                    .w(px(q.width_mm * pxmm)).h(px(q.height_mm * pxmm))
                    .bg(paper_bg));
                // Euro-Office draws a flat 1 px line just outside the page and no shadow
                paper = paper.child(div().absolute()
                    .left(px(-1.0)).top(px(top * pxmm - 1.0))
                    .w(px(q.width_mm * pxmm + 2.0)).h(px(q.height_mm * pxmm + 2.0))
                    .border_1().border_color(chrome.page_border));
            }
        } else {
            paper = paper.bg(paper_bg).child(div().absolute()
                .left(px(-1.0)).top(px(-1.0)).right(px(-1.0)).bottom(px(-1.0))
                .border_1().border_color(chrome.page_border));
        }

        // **The page pictures** (docs/design/display-as-picture.ja.adoc). A docx is shown
        // as the pages the PDF prints; what the page draws itself is skipped
        // below, and the editing marks are drawn over the pictures.
        lap.mark("before pictures");
        let pics = self.pictures_ready(pxmm, open_above, open_below);
        lap.mark("pictures_ready");
        if pics {
            paper = self.put_page_pictures(paper, pxmm, window.scale_factor(), open_above, open_below);
            lap.mark("put_page_pictures");
            // The pages out of the window that were left as they were are drawn in a frame of
            // their own
            if std::mem::take(&mut self.pic_stale) {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
                    this.update(cx, |_, cx| cx.notify()).ok();
                })
                .detach();
            }
        }

        let shown = Shown { pxmm, win_from, win_to, open_above, open_below, pics };
        paper = self.paper_own_content(paper, shown);
        paper = self.paper_page_lines(paper, shown);
        paper = self.paper_watermark(paper, shown);
        paper = self.paper_change_bars(paper, shown);
        paper = self.paper_comment_marks(paper, shown);
        paper = self.paper_hidden_borders(paper, shown);
        paper = self.paper_lines(paper, shown, marked);
        paper = self.paper_shape_text_marks(paper, shown);
        paper = self.paper_caret(paper, shown, (cx_mm, cy_mm, caret_pt));
        paper = self.paper_shapes(paper, shown);
        paper = self.paper_head_foot(paper, shown);
        paper = self.paper_head_foot_caret(paper, shown);
        paper = self.paper_selected_drawing(paper, shown);
        paper = self.paper_drags(paper, shown);
        paper = self.paper_ink(paper, shown);

        // パネル群は部屋割りで panels.rs へ(純移動 2026-08-12)。名前も順も元のまま
        let Panels {
            find_panel, cmt_panel, wm_panel, bm_panel, style_new_panel, hist_panel,
            chat_panel, pw_panel, url_panel, fm_panel, nav_panel, rp_panel,
            lk_panel, sd_panel, rb_panel, eq_panel, xr_panel,
            font_panel, size_panel, style_panel, symbol_panel, sym_win, proof_panel,
            tbl_panel, date_panel, export_panel, fl_panel, user_font_panel,
        } = self.panels(dk, th_btn, th_btn_hover, th_cmd_border, th_status, th_top_fg, cx);
        let dlg_panel = self.dlg_overlay(dk, cx);

        // ---- 右クリックのメニュー ----
        // InputSink より後に描く(bubble は後に登録した方が先に走るので、
        // 項目の stop_propagation がクリック処理より先に効く — calc と同じ)
        // The items, the order and the look follow Euro-Office's menus (src/ctxmenu.rs)
        let form_ov = self.form_overlay(pics, cx);
        let menu = self.ctx_menu(dk, f32::from(window.viewport_size().width), f32::from(window.viewport_size().height), cx);

        // The window's base font is named so bold text finds its bold face (the default system
        // family has none here); `ui::uifont` picks it for the UI language and the OS
        let ui_font: SharedString = ui::uifont::ui_family().map(SharedString::from)
            .unwrap_or_else(|| self.font_name.clone());
        let root = div().size_full().flex().flex_col().bg(th_desk)
            .font_family(ui_font)
            // **一覧は窓の根に置きます**(2026-08-20。手順2)。編集の面の
            // 中に置くとリボンの高さぶん下から始まるので、押したボタンの
            // 真下に出せません。表の画面が 2026-08-15 に通った道と同じです
            .relative()
            .key_context("jo_doc")
            .track_focus(&self.focus)
            // A press that nothing handled closes the open drop-downs. The capture
            // listener notes what is open; the bubble listener (reached only when no
            // popup or button stopped the press) closes it if nothing changed
            .capture_any_mouse_down(cx.listener(|this: &mut Writer, _, _, _| {
                // Every mouse press starts a new action of Undo, whichever path handles it
                this.new_action();
                this.popups_note_press()
            }))
            // The same for every key press except a modifier alone (Shift held in a drag
            // must not end the drag's step)
            .capture_key_down(cx.listener(|this: &mut Writer, e: &gpui::KeyDownEvent, _, _| {
                if !matches!(e.keystroke.key.as_str(), "shift" | "control" | "alt" | "platform" | "function" | "cmd" | "ctrl") {
                    this.new_action();
                }
            }))
            .on_any_mouse_down(cx.listener(|this: &mut Writer, _, _, cx| this.popups_press_outside(cx)))
            ;
        let root = Writer::key_handlers(root, cx);
        let out = root
            // (the key handlers are added by `Writer::key_handlers`)
            .children((!part || part_ribbon).then_some(bar))
            // **ファイルのタブはリボンのすぐ下**(Zed と同じ位置)
            .children(files_bar.filter(|_| !part))
            .child(if let Some(fp) = filepage {
                fp
            } else {
                // 左右のパネルは**場所を取る**(重ねない)。紙の上に被せると
                // 本文が隠れる — calc で 2026-08-15 に同じ物を直した。
                // 紙の側に min_w(0) が要る(flex の既定 min-width:auto だと
                // 紙が縮まず、右のパネルが枠の外へ押し出されて消える)
                // The pane the pages are drawn in; the rulers and the scroll bars stand
                // around it (see `doc_area`)
                let viewport = div().flex_1().min_w(px(us * 0.0)).min_h(px(0.0)).relative().overflow_hidden()
                    .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, _, cx| {
                        // Ctrl+wheel zooms by the same steps as the plus and minus buttons
                        if e.modifiers.control {
                            let up = match e.delta {
                                gpui::ScrollDelta::Pixels(p) => f32::from(p.y) > 0.0,
                                gpui::ScrollDelta::Lines(l) => l.y > 0.0,
                            };
                            this.run_cmd(if up { "zoom-in" } else { "zoom-out" }, cx);
                            this.relayout_keep();
                            cx.notify();
                            return;
                        }
                        let (dx, dy) = ui::scrollbar::wheel(e, 40.0);
                        this.scroll_px(dy);
                        this.scroll_x(dx);
                        cx.notify();
                    }))
                    .child(paper)
                    // The pane takes the presses on the page; what is drawn after it stands over it
                    .child(InputSink { view: me })
                    .children(form_ov)
                    .children(find_panel)
                    .children(cmt_panel)
                    .children(wm_panel)
                    .children(bm_panel)
                    .children(style_new_panel)
                    .children(xr_panel)
                    .children(hist_panel)
                    .children(chat_panel)
                    .children(pw_panel)
                    .children(rb_panel)
                    .children(eq_panel)
                    .children(sd_panel)
                    .children(url_panel)
                    .children(fm_panel)
                    .children(lk_panel)
                    .children(proof_panel)
                    // A notice about the file, as the cards of Euro-Office: white, rounded, with the
                    // message and an OK button
                    // Both notice cards stand in one column at the lower right, the folder
                    // notice (macros stopped, with the button that trusts the folder) above
                    // the file notice
                    .children({
                        let folder_card = self.folder_notice().map(|_d| {
                            ui::notice::notice_card(
                                us,
                                &chrome,
                                ui::t!("macros_folder_stopped").into(),
                                ui::t!("trust_this_folder").into(),
                                cx.listener(|this, _, _, cx| this.trust_open_folder(cx)),
                                cx.listener(|this, _, _, cx| {
                                    this.close_folder_notice();
                                    cx.notify();
                                }),
                            )
                        });
                        let file_card = self.file_notice.clone().map(|m| {
                            div().flex().flex_row().justify_end().child(div().occlude()
                                .flex_shrink(1.0).min_w(px(0.0)).max_w(px(us * 420.0))
                                .p(px(us * 14.0)).rounded(px(us * 6.0)).bg(chrome.toolbar)
                                .border_1().border_color(chrome.border).shadow_md()
                                .flex().flex_col().gap(px(us * 10.0))
                                .text_size(px(us * 12.0)).text_color(chrome.text)
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(div().child(m))
                                .child(div().id("notice-ok").w(px(us * 56.0)).h(px(us * 24.0)).flex().items_center().justify_center()
                                    .rounded(px(us * 3.0)).border_1().border_color(chrome.border).cursor_pointer()
                                    .hover(move |s| s.bg(th_qa_hover))
                                    .child("OK")
                                    .on_click(cx.listener(|this, _, _, cx| { this.file_notice = None; cx.notify() }))))
                        });
                        (folder_card.is_some() || file_card.is_some()).then(|| {
                            // The column spans the pane, so that a card is never wider
                            // than a narrow pane (the code view of an .adoc)
                            div().absolute().left(px(us * 24.0)).right(px(us * 24.0)).bottom(px(us * 12.0))
                                .flex().flex_col().gap(px(us * 8.0))
                                .children(folder_card)
                                .children(file_card)
                        })
                    })
                    // What a part has to say over its pages (it has no status
                    // bar): a refused save. A click takes it away
                    .children(self.part.as_ref().and_then(|p| p.notice.clone()).map(|m| {
                        div().absolute().top(px(us * 8.0)).left(px(us * 8.0)).right(px(us * 8.0))
                            .p_2().rounded_md().bg(rgb(0xFFF4CE)).border_1()
                            .border_color(rgb(0xC9A227)).shadow_md()
                            .text_size(px(us * 12.0)).text_color(crate::dk::lc(0x1B1B1B))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                if let Some(p) = this.part.as_mut() {
                                    p.notice = None;
                                }
                                cx.notify();
                            }))
                            .child(m)
                    }))
                    // 終了確認のパネル(窓の中の中央。rfd はスクリーン中央に出て遠い)
                    .children(self.quit_ask.then(|| {
                        let btn = |id: &'static str, label: String, primary: bool| {
                            div().id(id).px_3().py_1().rounded_sm().text_size(px(us * 12.5))
                                .border_1()
                                .border_color(if primary { crate::dk::lc(0x165E83) } else { crate::dk::lc(0xC6CDD3) })
                                .bg(if primary { crate::dk::lc(0x165E83) } else { crate::dk::lc(0xFFFFFF) })
                                .text_color(if primary { rgb(0xFFFFFF) } else { crate::dk::lc(0x1B1B1B) })
                                .cursor_pointer()
                                .child(SharedString::from(label))
                        };
                        div().absolute().inset_0().flex().items_center().justify_center()
                            .child(div().w(px(us * 420.0)).p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                                .border_1().border_color(crate::dk::lc(0x165E83)).shadow_lg()
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation()
                                })
                                .flex().flex_col().gap_2()
                                .child(div().text_size(px(us * 13.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(crate::dk::lc(0x165E83))
                                    .child(ui::t!("there_unsaved_changes")))
                                .child(div().text_size(px(us * 12.0))
                                    .child(ui::t!(
                                        "save_quit_enter_save")))
                                .child(div().flex().flex_row().gap_2().justify_center()
                                    .child(btn("q-save", ui::t!("save_quit").to_string(), true)
                                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                                            |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.quit_ask = false;
                                                this.save(true, cx);
                                                cx.notify();
                                            })))
                                    .child(btn("q-drop", ui::t!("quit_without_saving").to_string(), false)
                                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                                            |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.release_lock();
                                                cx.quit();
                                            })))
                                    .child(btn("q-cancel", ui::t!("cancel").to_string(), false)
                                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                                            |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.quit_ask = false;
                                                this.status = ui::t!("quit_cancelled").into();
                                                cx.notify();
                                            })))))
                    }))
                    .children(menu);
                let area = self.doc_area(viewport, (cx_mm, cy_mm), &chrome, cx);
                div().flex_1().overflow_hidden().flex().flex_row()
                .children(nav_panel.filter(|_| !part || (part_ribbon && self.nav_open)))
                .child(area)
                .children(code_pane.filter(|_| !part))
                .children(rp_panel.filter(|_| !part || part_ribbon))
            })
            // 端末のパネル(表示 > ターミナル)。本文の下、文書のタブの上
            .children((self.terminal_open && !part).then(|| {
                div().flex_none().h(px(us * 240.0)).border_t_1().border_color(th_cmd_border)
                    .children(self.terminal.clone())
            }))
            // **紙の束と文書のタブはステータスバーの上**(calc のシートの
            // タブと同じ位置)。用紙が変わる文書は束のタブが先に来ます
            .children(papers_bar.filter(|_| !part))
            .children(docs_bar.filter(|_| !part))
            .children((self.show_statusbar && !part && self.tab != 0).then_some(statusbar))
            // 窓の縁のつかみ(最後に描く = 最初にマウスを受ける)。
            // GNOME の Wayland は外枠を付けないので、これが無いと
            // 大きさを変えられない(calc と共通 — ui::resize_edges)
            // **一覧はいちばん最後に描きます。** 先に描くとリボンが上から
            // 塗ってしまい、真下に出したはずの一覧が隠れます
            // (2026-08-20 に実際にそうなった)
            .children(font_panel)
            .children(size_panel)
            .children(style_panel)
            .children(symbol_panel)
            .children(sym_win)
            .children(tbl_panel)
            .children(dlg_panel)
            .children(self.msg_panel(dk, cx))
            // The question before saving into a folder with a format of the same name
            .children(self.format_ask_panel(cx))
            .children(fl_panel)
            .children(user_font_panel)
            .children(date_panel)
            .children(export_panel)
            // The macros dialog goes over the whole window
            .children(self.macro_dlg.as_ref().map(|d| {
                let look = ui::macrodlg::Look::from_chrome(&chrome);
                ui::macrodlg::view(
                    d,
                    &look,
                    us,
                    self.font_name.clone(),
                    if part_ribbon { self.win_wh.get() } else {
                        (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height))
                    },
                    cx,
                    |v: &mut Writer, a, cx| v.macro_act(a, cx),
                )
            }))
            // Notes where the root is (a part's root starts where its control does)
            .child({
                let root_box = self.root_box.clone();
                gpui::canvas(move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                    root_box.set((f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)));
                }, |_, _: (), _, _| {}).absolute().size_full()
            })
            .children(if part { Vec::new() } else { ui::resize_edges(window) });
        lap.mark("elements");
        out
    }
}

impl Writer {
    /// **The family and the weight to draw a run with on the screen.**
    ///
    /// The print picks a face file; the screen names a family and a weight
    /// and lets the window system pick. Faces of one family share the
    /// typographic family name, which is the name the window system groups
    /// them by, so asking by the face's own name can find no family at all.
    /// Word's business plan template names its body face "Avenir Next LT
    /// Pro Light" and its heading face "Avenir Next LT Pro Demi", and both
    /// files say "Avenir Next LT Pro" is the family; the 48pt Light title
    /// was drawn in a heavy fallback face (2026-09-21).
    pub(crate) fn screen_face(&self, name: Option<&str>, bold: bool, italic: bool) -> (SharedString, gpui::FontWeight) {
        let thickness = |w: u16| gpui::FontWeight(w as f32);
        match name.and_then(|n| typeset::font::screen_face(n, bold, italic)) {
            // A family with no bold face of its own still has to look bold:
            // the window system thickens the outline, as it did before the
            // weight was asked for
            Some((family, weight)) => {
                let weight = if bold { weight.max(700) } else { weight };
                (SharedString::from(family.to_string()), thickness(weight))
            }
            None => {
                let family = name
                    .map(|n| SharedString::from(typeset::font::plain_name(n).to_string()))
                    .unwrap_or_else(|| self.font_name.clone());
                let weight = if bold { gpui::FontWeight::BOLD } else { gpui::FontWeight::NORMAL };
                (family, weight)
            }
        }
    }

    /// **Whether the kana of a run are shaped with `palt` on the screen**, as the layout measured
    /// them: the run's face (or the document's) is an absent proportional font, the document is
    /// not an odt and its text runs horizontally
    pub(crate) fn screen_palt(&self, font: Option<&str>) -> bool {
        !self.doc.odf_source
            && !self.doc.vertical
            && font
                .or(self.doc.font.as_deref())
                .is_some_and(|n| typeset::font::has_palt_mark(n) || typeset::font::kana_palt_wanted(n))
    }

    /// The document's own drawings, ready to place on the paper: the image
    /// of each shape and its box in px, `[left, top, width, height]`.
    ///
    /// `with_text` picks which half to return. The print separates them: a
    /// shape's fill is written first and its text last, so a page-wide band
    /// ends up under the body text and a text box's words over it. The
    /// screen draws a whole shape as one picture, so it calls this twice —
    /// once for the plain bands before the text, once for the text boxes
    /// after it (2026-09-20)
    pub(crate) fn foreign_images(
        &self,
        pxmm: f32,
        with_text: bool,
    ) -> Vec<(std::sync::Arc<gpui::Image>, [f32; 4], i32)> {
        let mut out = Vec::new();
        for sp in &self.foreign {
            let has_text = sp.look.text.as_deref().is_some_and(|t| !t.trim().is_empty());
            if has_text != with_text {
                continue;
            }
            let oy = self.page_top(sp.page);
            let mut look = sp.look.clone();
            look.width_px = sp.w_mm * PX_PER_MM;
            look.height_px = sp.h_mm * PX_PER_MM;
            let pad = look.pad();
            let svg = look.to_svg();
            let key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                svg.hash(&mut h);
                h.finish() as usize
            };
            let src = self
                .shape_cache
                .borrow_mut()
                .entry(key)
                .or_insert_with(|| {
                    std::sync::Arc::new(gpui::Image::from_bytes(
                        gpui::ImageFormat::Svg,
                        svg.into_bytes(),
                    ))
                })
                .clone();
            // **The picture goes on the paper at the size it was drawn
            // for.** `to_svg` floors a side and adds the padding, so a
            // shape with no area still has a canvas; measuring the box
            // from `sp` alone gave a `prstGeom prst="line"` a picture zero
            // pixels high and the tear line of Word's ticket template
            // never appeared (2026-09-21)
            let (cw, ch) = look.canvas_px();
            let k = pxmm / PX_PER_MM;
            let (x, y) = (sp.x_mm * pxmm, (sp.y_mm + oy) * pxmm);
            let pd = pad * k;
            out.push((src, [x - pd, y - pd, cw * k, ch * k], sp.z));
        }
        out
    }
}

/// ホバーで出す小さな札。**絵だけの釦には要る** — 左右のパネルの柱は
/// アイコンしか出さないので、これが無いと何の面か分からない(2026-08-15)。
/// calc の `Tip` と同じ作り(2例から抽象は作らない — 部屋が別々のまま)
pub(crate) struct Tip(pub(crate) SharedString, pub(crate) f32);
impl gpui::Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        // 2つ目は画面の文字の大きさ(2026-08-21)。表の `Tip` と同じ形です
        let us = self.1;
        ui::theme::tooltip(self.0.clone(), us)
    }
}

/// 入力ハンドラは **paint のときに窓へ差す**(GPUI の作法)。
/// 何も描かない要素だが、これが無いと IME もキー入力も届かない。
pub(crate) struct InputSink {
    pub(crate) view: Entity<Writer>,
}

impl IntoElement for InputSink {
    type Element = Self;
    fn into_element(self) -> Self { self }
}

impl gpui::Element for InputSink {
    type RequestLayoutState = ();
    type PrepaintState = Option<gpui::Hitbox>;

    fn id(&self) -> Option<gpui::ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        let mut style = gpui::Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = gpui::relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut Window,
        _cx: &mut App,
    ) -> Option<gpui::Hitbox> {
        // A shape waits to be drawn: the pointer is a cross over the page
        // The pane has a hitbox always: a card or panel that stands over the page
        // (`.occlude()`) hides it, and a press on the card does not reach the page
        Some(window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<gpui::Pixels>,
        _: &mut (),
        hit: &mut Option<gpui::Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(hit) = hit {
            if self.view.read(cx).shape_draw.is_some() {
                window.set_cursor_style(gpui::CursorStyle::Crosshair, hit);
            } else if let Some(s) = self.view.read(cx).table_drag.map(|d| d.spot).or(self.view.read(cx).table_hover) {
                window.set_cursor_style(s.cursor(), hit);
            }
        }
        let pane_hit = hit.clone();
        let focus = self.view.read(cx).focus.clone();
        // The pane the pages are drawn in; a part takes its size from it
        self.view.read(cx).pane_box.set((
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        ));
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        // Tell the platform where the candidate window goes, only when the
        // caret moved or the view got the keyboard (an unfocused view has no
        // input handler to ask)
        let v = self.view.read(cx);
        let at = focus.is_focused(window).then(|| v.ime_rect(bounds));
        if v.ime_told.replace(at) != at && at.is_some() {
            window.invalidate_character_coordinates();
        }
        // クリックでカーソルを置く。編集領域の座標を知っているのはここだけ
        let view = self.view.clone();
        window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, w, cx| {
            if phase != gpui::DispatchPhase::Bubble
                || e.button != gpui::MouseButton::Left
                || !bounds.contains(&e.position)
            {
                return;
            }
            // Something that stands over the page took the press
            if pane_hit.as_ref().is_some_and(|h| !h.is_hovered(w)) {
                return;
            }
            let rel = e.position - bounds.origin;
            let clicks = e.click_count;
            let shift = e.modifiers.shift;
            // Ctrl+クリックは図形を選択に足す・外す(表の画面と同じ)
            let ctrl = e.modifiers.control;
            view.update(cx, |w, cx| {
                // The input method may have started after the first paint, so
                // tell it where the caret is again once the user clicks in
                w.ime_told.set(None);
                if w.tab == 0 {
                    // ファイルのページ。紙は無いのでキャレットも筆も動かさない
                    return;
                }
                w.menu_at = None;
                // A press in the page takes the keyboard from the search box
                w.find_focus = false;
                if w.shape_draw.is_some() {
                    // A shape is being drawn: the press is its first corner
                    let pb = w.page_box();
                    let (x, y) = (pb.mm_x(f32::from(rel.x)), pb.mm_y(f32::from(rel.y)));
                    w.shape_draw_press(x, y);
                    cx.notify();
                    return;
                }
                if w.tool.is_some() {
                    // 道具の間、マウスは筆になる(文字は選ばない)
                    let pb = w.page_box();
                    let x = pb.mm_x(f32::from(rel.x));
                    let y = pb.mm_y(f32::from(rel.y));
                    w.ink_begin(x, y);
                    cx.notify();
                    return;
                }
                // A new press ends a selection across texts
                w.extent = None;
                w.pressed = None;
                w.text_press = true;
                match clicks {
                    // 二度押しは語、三度押しは行を選ぶ
                    2 => {
                        // Euro-Office: a double click in the header or footer band of a page
                        // opens it for editing
                        let band = w.hf_band_at(w.page_box().mm_y(f32::from(rel.y)));
                        if let Some(footer) = band.filter(|f| w.hf_open() != Some(*f) && w.code.is_none() && !w.view_only) {
                            let pb = w.page_box();
                            let (x, y) = (pb.mm_x(f32::from(rel.x)), pb.mm_y(f32::from(rel.y)));
                            w.open_hf(footer);
                            // The caret goes to the letter pressed, in a cell of a table too
                            w.hf_press(x, y);
                            cx.notify();
                            return;
                        }
                        w.click_at(f32::from(rel.x), f32::from(rel.y), false);
                        // A double click in the text typed in a shape selects the word
                        if w.keys_go_to_shape() {
                            w.shape_ed.select_word();
                            w.drag_select = false;
                            cx.notify();
                            return;
                        }
                        // A double click on a shape types in it (Euro-Office)
                        if let Some(i) = w.shape_sel {
                            w.shape_text_begin(i);
                            w.drag_select = false;
                            cx.notify();
                            return;
                        }
                        // A double click on a text box of the file types in it
                        if let Some((kind, i)) = w.draw_sel {
                            if w.box_text_begin(kind, i) {
                                // the caret goes to the letter pressed, in a table cell of the box too
                                let pb = w.page_box();
                                let (ax, ay) = (pb.mm_x(f32::from(rel.x)), pb.mm_y(f32::from(rel.y)));
                                w.shape_text_point(ax, ay, false, false);
                                w.drag_select = false;
                                cx.notify();
                                return;
                            }
                        }
                        // The word of the letter under the pointer, also when the pointer is on the
                        // right half of its last letter
                        if w.hf_edit.is_none() {
                            if let Some((at, byte)) = w.text_letter(f32::from(rel.x), f32::from(rel.y)) {
                                if at == w.target && byte < w.ed.cursor() {
                                    w.ed.move_to(byte, false);
                                }
                            }
                        }
                        w.select_word();
                        w.drag_select = false;
                    }
                    c if c >= 3 => {
                        w.click_at(f32::from(rel.x), f32::from(rel.y), false);
                        w.select_paragraph();
                        w.drag_select = false;
                    }
                    // The lines and the sides of a table (a shape over them is picked first)
                    1 if !shift && !ctrl && !w.shape_at(f32::from(rel.x), f32::from(rel.y)) && w.table_press(f32::from(rel.x), f32::from(rel.y)) => {
                        w.text_press = false;
                    }
                    _ => {
                        w.click_at_ctrl(f32::from(rel.x), f32::from(rel.y), shift, ctrl);
                        // Ctrl+クリックの後は引いても選択を伸ばしません。伸ばすと
                        // 図形の上で動いた拍子に、足した選択が1つに戻ります
                        w.drag_select = !ctrl;
                        // Where the drag starts: the caret the press just set,
                        // in the text it set it in
                        if !ctrl && !shift && w.shape_drag.is_none() {
                            w.pressed = Some(w.caret_point());
                        }
                    }
                }
                cx.notify();
            });
        });
        // The pointer over a line or a side of a table shows what a press does there
        let view = self.view.clone();
        let over = hit.clone();
        window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, win, cx| {
            if phase != gpui::DispatchPhase::Bubble || e.pressed_button.is_some() {
                return;
            }
            let on = bounds.contains(&e.position) && over.as_ref().is_none_or(|h| h.is_hovered(win));
            let rel = e.position - bounds.origin;
            let (x, y) = (f32::from(rel.x), f32::from(rel.y));
            let v = view.read(cx);
            let now = if on && v.tab != 0 && !v.shape_at(x, y) { v.table_spot(x, y) } else { None };
            if now.map(|s| s.cursor()) != v.table_hover.map(|s| s.cursor()) {
                view.update(cx, |w, cx| {
                    w.table_hover = now;
                    cx.notify();
                });
            }
        });
        // 押したまま動かすと選択が伸びる(文字の選択の通り相場)
        let view = self.view.clone();
        window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _w, cx| {
            if phase != gpui::DispatchPhase::Bubble
                || e.pressed_button != Some(gpui::MouseButton::Left)
            {
                return;
            }
            let rel = e.position - bounds.origin;
            view.update(cx, |w, cx| {
                if w.table_drag.is_some() {
                    w.table_drag_to(f32::from(rel.x), f32::from(rel.y));
                    cx.notify();
                    return;
                }
                if w.shape_draw_rect.is_some() {
                    let pb = w.page_box();
                    let (x, y) = (pb.mm_x(f32::from(rel.x)), pb.mm_y(f32::from(rel.y)));
                    w.shape_draw_move(x, y);
                    cx.notify();
                    return;
                }
                if w.tool.is_some() {
                    let pb = w.page_box();
                    let x = pb.mm_x(f32::from(rel.x));
                    let y = pb.mm_y(f32::from(rel.y));
                    w.ink_move(x, y);
                    cx.notify();
                    return;
                }
                // **図形をつまんでいる間は図形が動きます**(2026-08-30)。
                // 本文の選択より先に見ないと、図形を掴んだまま字が選ばれます
                if w.shape_drag.is_some() {
                    let pb = w.page_box();
                    let y = pb.mm_y(f32::from(rel.y));
                    let x = pb.mm_x(f32::from(rel.x)) - w.left_at(y);
                    w.shape_move(x, y);
                    cx.notify();
                    return;
                }
                // A drawing that stands on a paragraph follows the pointer
                if w.draw_drag.is_some() {
                    let pb = w.page_box();
                    let y = pb.mm_y(f32::from(rel.y));
                    let x = pb.mm_x(f32::from(rel.x)) - w.left_at(y);
                    w.drawing_move(x, y);
                    cx.notify();
                    return;
                }
                if w.drag_select {
                    // A drag that leaves the text it started in selects across
                    // texts; back in that text it extends the plain selection
                    // (also when both ends are in one text and another lies
                    // between them, such as a table between two headings)
                    let here = w.ten_at(f32::from(rel.x), f32::from(rel.y));
                    w.extent = match (w.pressed, here) {
                        (Some(a), Some(b)) => Some((a, b)),
                        _ => None,
                    };
                    if !w.extent_is_mixed() {
                        w.extent = None;
                        w.click_at(f32::from(rel.x), f32::from(rel.y), true);
                    }
                    cx.notify();
                }
            });
        });
        let view = self.view.clone();
        window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _w, cx| {
            if phase != gpui::DispatchPhase::Bubble || e.button != gpui::MouseButton::Left {
                return;
            }
            view.update(cx, |w, cx| {
                if w.table_drag.is_some() {
                    w.table_drop();
                    // The format painter takes the cells that were selected
                    if w.painter.is_some() && (w.extent.is_some() || w.ed.has_selection()) {
                        w.painter_apply();
                    }
                    cx.notify();
                    return;
                }
                if w.shape_draw_rect.is_some() {
                    w.shape_draw_release();
                    w.lay();
                    cx.notify();
                    return;
                }
                if w.tool.is_some() {
                    w.ink_end();
                    cx.notify();
                }
                w.drag_select = false;
                let in_text = std::mem::take(&mut w.text_press);
                // The format painter takes the selection the mouse just made
                // (a click in the text without a selection takes it too)
                if w.painter.is_some() && (w.ed.has_selection() || in_text) {
                    w.painter_apply();
                    cx.notify();
                }
                // The highlight pen paints the selection the mouse just made
                if in_text && w.pen.is_some() && w.ed.has_selection() {
                    w.pen_apply();
                    cx.notify();
                }
                // A shape let go where it was dragged: the page pictures
                // and the PDF are made again from its new place
                if let Some(i) = w.shape_group_click.take() {
                    w.shape_pick = vec![i];
                    w.shape_sel = Some(i);
                    w.status = ui::t!("shape_selected_drag_move").into();
                }
                if w.shape_drag.take().is_some() {
                    w.lay();
                    cx.notify();
                }
                // A drawing that stands on a paragraph is put where it was let go
                if w.draw_drag.is_some() {
                    w.drawing_drop();
                    cx.notify();
                }
            });
        });
        // 右クリックでメニュー。選択があれば選択への操作、無ければ押した所へ
        let view = self.view.clone();
        window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, _w, cx| {
            if phase != gpui::DispatchPhase::Bubble
                || e.button != gpui::MouseButton::Right
                || !bounds.contains(&e.position)
            {
                return;
            }
            let rel = e.position - bounds.origin;
            view.update(cx, |w, cx| {
                // A modal dialog blocks the document
                if w.dlg.is_some() || w.dialog_open() {
                    return;
                }
                let (x, y) = (f32::from(rel.x), f32::from(rel.y));
                w.right_press(x, y);
                w.menu_sub = None;
                w.menu_origin_y = f32::from(bounds.origin.y);
                w.menu_at = Some((f32::from(rel.x), f32::from(rel.y)));
                cx.notify();
            });
        });
    }
}

/// **Where the run of letters drawn as one piece ends** (exclusive), for a
/// line's `cells` starting at `i`.
///
/// The screen hands a run to the window system as one string, and the
/// window system places the letters by the face's own widths. That is only
/// right while the layout placed them the same way, so a run ends where the
/// format, size or face changes, at a tab or line break, where the letters'
/// x jumps (a justified line), and around a letter whose advance the file
/// changes: `w:spacing` (ECMA-376 17.3.2.35) or `w:w` (17.3.2.43). Such a
/// letter is drawn on its own at the x the layout gave it. `Heading 1` of
/// the business plan e22e6b47 sets its letters 1pt closer (`w:spacing
/// w:val="-20"`), and the screen drew "Executive summary" 17pt wider than
/// the layout, so a selection covering the whole word stopped at "summa"
/// (2026-09-23)
pub(crate) fn run_end(cells: &[typeset::Cell], i: usize) -> usize {
    let c0 = &cells[i];
    let own = |c: &typeset::Cell| c.fmt.spacing_pt != 0.0 || (c.fmt.w_pct != 0.0 && c.fmt.w_pct != 100.0);
    if own(c0) {
        return i + 1;
    }
    let mut j = i + 1;
    while j < cells.len()
        && !matches!(cells[j].ch, '\t' | '\n')
        && cells[j].fmt == c0.fmt
        && cells[j].size_pt == c0.size_pt
        && cells[j].font == c0.font
        // A kerned letter, or one followed by the automatic space between
        // East Asian text and Latin letters or digits, ends the stretch:
        // gpui would draw the next letter at the face's own advance
        && cells[j - 1].kern_mm == 0.0
        // 字間が広げられた行(均等割付)は1本で描けない —
        // x が飛んだら連なりを切る
        && (cells[j].x_mm - cells[j - 1].x_mm - cells[j - 1].w_mm).abs() < 0.05
    {
        j += 1;
    }
    j
}


impl Writer {
    /// The key and action handlers of the editor. Both the editor's own root and the File page
    /// (drawn by aiseed-office when embedded) take them, so keys reach the focused field alike.
    pub(crate) fn key_handlers(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root
            // Keys on a selection across texts, the way Word takes them.
            // Delete, Backspace, Cut and Copy have their own actions. A letter
            // or Enter replaces the selection: it goes, and the key then puts
            // its text where it began. Any other key (the arrows and the
            // like) ends the selection
            .capture_key_down(cx.listener(|this: &mut Writer, e: &gpui::KeyDownEvent, _, cx| {
                if this.extent.is_none() {
                    return;
                }
                let k = &e.keystroke;
                let mods = k.modifiers.platform || k.modifiers.control;
                let own_action = matches!(k.key.as_str(), "backspace" | "delete")
                    || (mods && matches!(k.key.as_str(), "c" | "x"));
                let is_modifier = matches!(k.key.as_str(), "shift" | "control" | "alt" | "platform" | "function" | "cmd" | "ctrl");
                if own_action || is_modifier {
                    return;
                }
                let types_text = !mods && (k.key_char.as_deref().is_some_and(|c| !c.is_empty()) || k.key == "enter");
                if types_text {
                    this.extent_turn();
                } else {
                    this.extent = None;
                }
                cx.notify();
            }))
            // The format painter takes a selection made with the keyboard when the key that
            // extended it (or Shift) is let go
            .on_key_up(cx.listener(|this: &mut Writer, e: &gpui::KeyUpEvent, _, cx| {
                if this.painter.is_some() && this.ed.has_selection() && !this.drag_select {
                    let k = e.keystroke.key.as_str();
                    if matches!(k, "shift" | "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown") {
                        this.painter_apply();
                        cx.notify();
                    }
                }
            }))
            .on_action(cx.listener(Writer::backspace))
            .on_action(cx.listener(Writer::delete))
            .on_action(cx.listener(Writer::left))
            .on_action(cx.listener(Writer::right))
            .on_action(cx.listener(Writer::select_left))
            .on_action(cx.listener(Writer::select_right))
            .on_action(cx.listener(Writer::select_all))
            .on_action(cx.listener(Writer::up))
            .on_action(cx.listener(Writer::down))
            .on_action(cx.listener(Writer::select_up))
            .on_action(cx.listener(Writer::select_down))
            .on_action(cx.listener(Writer::word_left))
            .on_action(cx.listener(Writer::word_right))
            .on_action(cx.listener(Writer::select_word_left))
            .on_action(cx.listener(Writer::select_word_right))
            .on_action(cx.listener(Writer::a_tab))
            .on_action(cx.listener(Writer::a_shift_tab))
            .on_action(cx.listener(Writer::page_up))
            .on_action(cx.listener(Writer::page_down))
            .on_action(cx.listener(Writer::select_page_up))
            .on_action(cx.listener(Writer::select_page_down))
            .on_action(cx.listener(Writer::select_home))
            .on_action(cx.listener(Writer::select_end))
            .on_action(cx.listener(Writer::do_find))
            .on_action(cx.listener(Writer::do_find_replace))
            .on_action(cx.listener(Writer::do_print))
            .on_action(cx.listener(Writer::do_fullscreen))
            .on_action(cx.listener(Writer::do_save_as_key))
            .on_action(cx.listener(Writer::do_zoom_reset))
            .on_action(cx.listener(Writer::do_help))
            .on_action(cx.listener(Writer::do_ins_date))
            .on_action(cx.listener(Writer::do_ins_time))
            .on_action(cx.listener(Writer::do_update_fields))
            .on_action(cx.listener(Writer::do_bold))
            .on_action(cx.listener(Writer::do_italic))
            .on_action(cx.listener(Writer::do_underline))
            .on_action(cx.listener(Writer::do_strikeout))
            .on_action(cx.listener(Writer::do_ins_link))
            .on_action(cx.listener(Writer::a_context_menu))
            .on_action(cx.listener(Writer::a_cancel))
            .on_action(cx.listener(Writer::doc_home))
            .on_action(cx.listener(Writer::doc_end))
            .on_action(cx.listener(Writer::select_doc_home))
            .on_action(cx.listener(Writer::select_doc_end))
            .on_action(cx.listener(Writer::home))
            .on_action(cx.listener(Writer::end))
            .on_action(cx.listener(Writer::enter))
            .on_action(cx.listener(Writer::copy))
            .on_action(cx.listener(Writer::cut))
            .on_action(cx.listener(Writer::paste))
            .on_action(cx.listener(Writer::paste_plain))
            .on_action(cx.listener(Writer::undo))
            .on_action(cx.listener(Writer::redo))
            .on_action(cx.listener(Writer::do_save))
            .on_action(cx.listener(Writer::do_open))
            .on_action(cx.listener(Writer::do_quit))
            // 定番の増強(2026-08-14)
            .on_action(cx.listener(Writer::do_align_left))
            .on_action(cx.listener(Writer::do_align_center))
            .on_action(cx.listener(Writer::do_list_bullet))
            .on_action(cx.listener(Writer::do_indent_more))
            .on_action(cx.listener(Writer::do_indent_less))
            .on_action(cx.listener(Writer::do_superscript))
            .on_action(cx.listener(Writer::do_subscript))
            .on_action(cx.listener(Writer::do_clear_look))
            .on_action(cx.listener(Writer::do_show_marks))
            .on_action(cx.listener(Writer::do_heading1))
            .on_action(cx.listener(Writer::do_heading2))
            .on_action(cx.listener(Writer::do_heading3))
            .on_action(cx.listener(Writer::delete_word_left))
            .on_action(cx.listener(Writer::delete_word_right))
            .on_action(cx.listener(Writer::line_break))
            .on_action(cx.listener(Writer::column_break))
            .on_action(cx.listener(Writer::do_align_right))
            .on_action(cx.listener(Writer::do_align_justify))
            .on_action(cx.listener(Writer::do_page_break))
            .on_action(cx.listener(Writer::do_font_bigger))
            .on_action(cx.listener(Writer::do_font_smaller))
            .on_action(cx.listener(Writer::do_ins_em_dash))
            .on_action(cx.listener(Writer::do_ins_en_dash))
            .on_action(cx.listener(Writer::do_ins_nb_hyphen))
            .on_action(cx.listener(Writer::do_ins_nb_space))
            .on_action(cx.listener(Writer::do_ins_copyright))
            .on_action(cx.listener(Writer::do_ins_registered))
            .on_action(cx.listener(Writer::do_ins_trademark))
            .on_action(cx.listener(Writer::do_ins_ellipsis))
            .on_action(cx.listener(Writer::do_toggle_code_view))
    }
}

/// Whether line `li` is the last line of its paragraph: the one the paragraph mark stands at
pub(crate) fn is_paragraph_end(lines: &[typeset::Line], li: usize) -> bool {
    match (lines.get(li), lines.get(li + 1)) {
        (Some(line), Some(next)) => next.para0 != line.para0 || !next.from_body,
        _ => true,
    }
}

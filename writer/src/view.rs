//! writer の画面(main.rs から純移動 2026-08-08。部屋割りの2歩目)。
//! impl Render(紙面の描画・リボン・パネル)と InputSink(入力とマウスの受け皿)。
//! **純移動** — 挙動と文言は一切変えない

use crate::*;

/// 段の箱の鍵(`&'static str` が要るので表で持つ。calc と同じ綴り)
/// カーソルの上端(文字の大きさに対する割合。ベースラインからの上向き)と高さ。
/// **画面で測って決めた値です**(2026-08-17)。gpui が文字を箱の中で下寄りに
/// 置くぶんを含んでいます。文字の描画位置を変えたら、ここも測り直してください。
pub(crate) const CARET_TOP: f32 = 0.53;
const CARET_H: f32 = 1.00;
/// The same for the page pictures. Their letters stand on the true baseline
/// (the print's), about 0.4 of a letter above where gpui puts its text box,
/// so the caret and the selection go up by as much (2026-09-27)
const CARET_TOP_PIC: f32 = 0.95;
const CARET_H_PIC: f32 = 1.15;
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
        let th_tab_on_bg = chrome.header_bg;
        let th_tab_on_fg = chrome.text;
        let th_cmd_bg = chrome.toolbar;
        let th_cmd_border = chrome.divider;
        let th_btn = chrome.accent;
        let th_btn_hover = chrome.hover;
        let th_gray_border = chrome.divider;
        let th_gray_fg = chrome.text3;
        let th_status = chrome.text2;
        let th_desk = chrome.canvas;
        let th_top_bg = chrome.header_bg;
        let th_top_fg = chrome.header_fg;
        let th_qa_hover = chrome.header_hover;
        let title = self
            .shown_path()
            .and_then(|q| q.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| ui::t!("untitled_document").into());
        let title = if self.damaged_now().is_some() { ui::tf!("damaged_title", title).to_string() } else { title };
        // The title row is the shared one (ui::winbar); the window buttons are the shell's
        let mut dimmed: Vec<&str> = Vec::new();
        if !self.can_press("undo") {
            dimmed.push("undo");
        }
        if !self.can_press("redo") {
            dimmed.push("redo");
        }
        let top = ui::winbar::title_row_with(
            &[("save", "save"), ("print", "print"), ("undo", "undo"), ("redo", "redo")],
            &dimmed,
            &title,
            self.dirty,
            "",
            &chrome,
            us,
            cx,
            |v: &mut Writer, id, cx| {
                if id == "print" {
                    v.print_page_open(cx);
                } else {
                    v.run_cmd(id, cx);
                }
                cx.notify()
            },
            (!ui::winbar::shell_has_controls()).then(|| Box::new(|v: &mut Writer, _w: &mut Window, cx: &mut Context<Writer>| v.request_quit(cx)) as _),
        );

        let th_tab_idle = chrome.text;
        // 小窓(…)が開いている間はリボン全体 — タブの切替も — を無効にする。
        // 一覧(▾)は他を押せば閉じる作りなので対象外
        let dlg_open = self.dialog_open();
        // ボタンの印は3値: ▾=一覧が開く / …=小窓が開く / 無印=すぐ効く。
        // id からの導出(リボンの表は触らない)
        let marker_of = |id: &'static str| -> Option<&'static str> {
            if Writer::MENU_IDS.contains(&id) {
                Some("▾")
            } else if Writer::DIALOG_IDS.contains(&id) {
                Some("…")
            } else {
                None
            }
        };
        // A tab with no button that can be pressed (a contextual tab too) is hidden. When the
        // open tab goes away, Home is shown.
        // A part with a ribbon has no File tab: it is left out of the row
        self.part_leave_file_tab();
        let hidden_tabs: Vec<bool> =
            (0..ribbon::tabs().len()).map(|i| self.tab_hidden_now(i) || (part_ribbon && i == 0)).collect();
        if hidden_tabs.get(self.tab).copied().unwrap_or(false) {
            self.tab = 1;
        }
        // The Header & Footer tab comes with the editing of a header or footer
        if (self.hf_open().is_some()) != self.hf_seen {
            self.hf_seen = self.hf_open().is_some();
            self.hf_ribbon = self.hf_seen;
        }
        // ---- リボンのタブの行(実装は ui::tabrow に1本。統合の段6の後半)----
        // The contextual Header & Footer tab stands right after the last tab while a header or
        // footer is edited (Euro-Office places its contextual tabs there)
        let hf_chip = (self.hf_open().is_some() && self.tab != 0).then(|| {
            let on = self.hf_ribbon;
            div().id("hf-tab").flex_none().h(px(us * ui::theme::size::RIBBON_TABS_H)).px(px(us * 12.0))
                .flex().items_center().text_size(px(us * 12.0)).cursor_pointer()
                .rounded_t(px(ui::theme::size::RADIUS_TAB))
                .bg(if on { chrome.tab_on } else { th_tab_on_bg })
                .text_color(if on { th_tab_on_fg } else { th_tab_idle })
                .child(SharedString::from(Writer::hf_tab_name()))
                .on_click(cx.listener(|this, _, _, cx| { this.hf_ribbon = true; cx.notify() }))
                .into_any_element()
        });
        let tabs = ui::tabrow::build_with(
            cx,
            ui::tabrow::Side::Doc,
            // No tab of the row is selected while the contextual tab is
            if self.hf_ribbon { usize::MAX } else { self.tab },
            us,
            dlg_open,
            ui::tabrow::Look {
                row_bg: th_tab_on_bg,
                tab_on_bg: chrome.tab_on,
                grey: th_gray_fg,
                on_fg: th_tab_on_fg,
                idle_fg: th_tab_idle,
                hover_fg: th_tab_on_fg,
                find_fg: th_tab_idle,
                ctx_fg: th_gray_fg,
                ctx_bg: th_tab_on_bg,
            },
            self.btn_box.clone(),
            // 文脈タブと、押せるボタンの無い段は隠す(リボンは1つ。2026-09-04)
            move |i| hidden_tabs.get(i).copied().unwrap_or(false),
            |_| false,
            |_| None,
            |this: &mut Writer, i, cx| {
                // タブ切替でも開いている一覧は畳む(他を押したら閉じる)
                this.close_menus();
                if i == 0 && this.tab != 0 {
                    this.prev_tab = this.tab;
                    this.file_view = 0;
                    this.file_field = None;
                }
                let was = this.tab;
                this.tab = i;
                this.hf_ribbon = false;
                // With the toolbar collapsed a click on a tab shows the ribbon for the moment;
                // a click on the tab that shows it puts it away again (Euro-Office)
                this.tb_peek = !this.show_toolbar && i != 0 && !(this.tb_peek && was == i);
                // **置き場を見直す**(~/.config/aiseed-office/ribbon)。
                // .py を足したのに次に起こすまでボタンが出ない、では手が
                // 止まります。表は定期的に見ていますが、文章は打鍵ごとに
                // 置き場を stat したくないので、タブを替えた時に見ます
                ribbon::refresh_user_cmds();
                cx.notify()
            },
            |this: &mut Writer, cx| {
                this.run_from_ribbon("replace", cx);
                cx.notify()
            },
            hf_chip.into_iter().collect(),
        );

        // The ribbon: groups in a card (src/rib.rs), laid out like Euro-Office's
        let cmds = {
            let name = ribbon::skeleton()[self.tab].name;
            let user = if self.hf_ribbon { Vec::new() } else { ribbon::user_cmds_for(ribbon::App::Writer, self.tab) };
            let groups = if self.hf_ribbon { Some(Writer::hf_groups()) } else { Writer::tab_groups(name) };
            let groups = groups.unwrap_or_else(|| {
                // A tab this ribbon has no table for: its buttons two over two
                let ids: Vec<&'static str> = ribbon::writer_tabs()[self.tab].cmds.iter().map(|c| c.id).collect();
                ids.chunks(2)
                    .map(|c| vec![rib::Cell::Rows(c.iter().map(|id| vec![rib::Sm::Btn(id, true)]).collect())])
                    .collect()
            });
            // The card's inner width: the window minus the ribbon's own padding
            let avail = (self.win_wh.get().0 - us * 24.0).max(300.0);
            self.ribbon_card(groups, user, avail, dlg_open, &chrome, cx)
        };
        let bar = if self.tab == 0 || (!self.show_toolbar && !self.tb_peek) {
            // The File page (Euro-Office's File menu) and a collapsed ribbon have no ribbon
            // buttons. The tabs stay, and a tab opens its buttons.
            div().flex().flex_col().children((!part).then_some(top)).child(tabs)
        } else {
            div().flex().flex_col().children((!part).then_some(top)).child(tabs)
                .child(ui::theme::ribbon_card(div().px(px(us * 6.0)).child(cmds), &chrome, us))
        };

        // ---- ファイルのタブ(何枚も開いているとき) ----
        //
        // **Zed と同じように何枚も開いて行き来します**(2026-08-19 発注者)。
        // 1枚しか開いていないときは出しません
        let files_bar = (self.file_count() > 1).then(|| {
            let mut bar = div().flex().flex_row().items_center().gap_1()
                .px_2().py_0p5().bg(th_top_bg)
                .border_b_1().border_color(th_cmd_border);
            for i in 0..self.file_count() {
                let on = i == self.file_at;
                let draft = self.file_dirty(i);
                let mut label_text = self.file_name(i);
                if draft {
                    // **書きかけの印。** 閉じる前に気づけるように
                    label_text.push('*');
                }
                bar = bar.child(div()
                    .id(SharedString::from(format!("file{i}")))
                    .px_2p5().py_0p5().rounded_sm().cursor_pointer()
                    .bg(if on { crate::dk::lc(0xFFFFFF) } else { gpui::transparent_black().into() })
                    .border_1().border_color(if on { th_cmd_border } else { gpui::transparent_black().into() })
                    .text_size(px(us * 11.5))
                    .text_color(if on { th_top_fg } else { th_status })
                    .child(SharedString::from(label_text))
                    .on_click(cx.listener(move |t, _, _, cx| { t.show_file(i); cx.notify() })));
                // 閉じる(×)。書きかけがあるときは断ります
                bar = bar.child(div()
                    .id(SharedString::from(format!("filex{i}")))
                    .px_1().rounded_sm().cursor_pointer()
                    .text_size(px(us * 11.0)).text_color(th_status)
                    .hover(move |s| s.bg(th_qa_hover))
                    .child("×")
                    .on_click(cx.listener(move |t, _, _, cx| { t.close_file(i); cx.notify() })));
            }
            bar
        });

        // ---- 文書のタブ(1つのファイルに何枚も入っているとき) ----
        //
        // **calc のシートのタブと同じ位置・同じ動き**にしてあります
        // (2026-08-19)。表の画面と文章の画面で、下のタブの意味が揃います。
        // 1枚しか入っていないときは出しません — 何も選べないタブは邪魔です
        let docs_bar = (self.doc_count() > 1).then(|| {
            let mut bar = div().flex().flex_row().items_center().gap_1()
                .px_3().py_1().bg(crate::dk::lc(0xF1F3F5))
                .border_t_1().border_color(crate::dk::lc(0xD5DBE0));
            for i in 0..self.doc_count() {
                let on = i == self.doc_at;
                bar = bar.child(div()
                    .id(SharedString::from(format!("doc{i}")))
                    .px_3().py_1().rounded_sm().cursor_pointer()
                    .bg(if on { crate::dk::lc(0xFFFFFF) } else { crate::dk::lc(0xEFF2F4) })
                    .border_1().border_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xD5DBE0) })
                    .text_size(px(us * 11.5))
                    .text_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0x4A5560) })
                    .child(SharedString::from(self.doc_name(i)))
                    .on_click(cx.listener(move |t, _, _, cx| { t.show_doc(i); cx.notify() })));
            }
            bar
        });

        // ---- セクションのタブ(用紙が変わる所で区切る) ----
        //
        // Word の文書は節ごとに用紙を変えられます。向きが変わる所は必ず
        // 改頁なので、セクションの先頭はいつも頁の先頭です。文書は 1 つの
        // まま(`doc.blocks` は分けません)で、画面はそのうち 1 つの
        // セクションだけを見せます。1 つしか無い文書ではタブを出しません
        let groups = self.sections();
        let ima = self.sect_view.min(groups.len().saturating_sub(1));
        let papers_bar = (groups.len() > 1).then(|| {
            let mut bar = div().flex().flex_row().items_center().gap_1()
                .px_3().py_1().bg(crate::dk::lc(0xF1F3F5))
                .border_t_1().border_color(crate::dk::lc(0xD5DBE0));
            for (gi, (first, _last)) in groups.iter().copied().enumerate() {
                let on = gi == ima;
                let yoko = self
                    .page_papers
                    .get(first)
                    .is_some_and(|q| q.width_mm > q.height_mm);
                let muki = if yoko { ui::t!("orient_landscape") } else { ui::t!("orient_portrait") };
                // Count the tabs, do not print the pages they hold. A page
                // number moves as soon as the text above it changes, so a tab
                // named after one renames itself while you edit (2026-09-22).
                let na = format!("{} {muki}", ui::tf!("section_n", gi + 1));
                bar = bar.child(div()
                    .id(SharedString::from(format!("paper{gi}")))
                    .px_3().py_1().rounded_sm().cursor_pointer()
                    .bg(if on { crate::dk::lc(0xFFFFFF) } else { crate::dk::lc(0xEFF2F4) })
                    .border_1().border_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xD5DBE0) })
                    .text_size(px(us * 11.5))
                    .text_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0x4A5560) })
                    .child(SharedString::from(na))
                    .on_click(cx.listener(move |t, _, _, cx| { t.show_section(gi); cx.notify() })));
            }
            bar
        });

        // ---- 下のステータスバー(デスクトップ版: ページ・文字数・ズーム) ----
        let (total_pages, cur_page) = match self.code.as_ref().filter(|c| c.pages_only).and_then(|c| c.pages.as_ref().map(|p| (c, p))) {
            // A workbook shown as the pages it prints has no document of its own: its
            // pages are the ones the pane shows, and the page is the one at the top of the pane
            Some((c, pv)) => {
                let at = c.tops.iter().rposition(|t| *t <= c.scroll_px + 40.0).unwrap_or(0);
                (pv.pages.len().max(1), at.min(pv.pages.len().saturating_sub(1)) + 1)
            }
            None => (
                self.page_offsets.len().max(1),
                (0..self.page_offsets.len()).rposition(|k| self.scroll_mm >= self.page_top(k) - 0.01).unwrap_or(0) + 1,
            ),
        };
        // A 24 px icon button of the status bar, pressed while `on`
        let sb_icon = |id: &'static str, icon: &str, on: bool, tip: &'static str| {
            div().id(id).tooltip(move |_, cx| cx.new(|_| Tip(tip.into(), us)).into()).w(px(us * 24.0)).h(px(us * 24.0)).flex().items_center().justify_center()
                .rounded(px(us * 3.0)).cursor_pointer()
                .when(on, |d| d.bg(chrome.pressed))
                .hover(move |s| s.bg(th_qa_hover))
                .child(ui::icon(icon, us * 24.0, &chrome))
        };
        let track_on = self.toggled("track-changes");
        let statusbar = div().flex().flex_row().items_center().gap_3()
            .px_3().h(px(us * ui::theme::size::STATUS_H)).bg(chrome.toolbar)
            .border_t_1().border_color(chrome.border)
            .text_size(px(us * 12.0)).text_color(th_status)
            .child(div().pr(px(us * 12.0)).border_r_1().border_color(chrome.border).h(px(us * 24.0)).flex().items_center()
                .child(SharedString::from(ui::tf!("page", cur_page, total_pages))))
            .child(div().id("sb-count").relative().flex().items_center().gap(px(us * 6.0)).cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| { this.wc_open = !this.wc_open; cx.notify() }))
                .child(ui::icon("sb-wordcount", us * 24.0, &chrome))
                .child(SharedString::from(ui::t!("sb_wordcount")))
                .when(self.wc_open, |d| {
                    // Euro-Office's menu: pages, paragraphs, words, symbols, symbols with spaces
                    let text = self.ed.text();
                    let paras = text.split('\n').filter(|l| !l.trim().is_empty()).count();
                    let all = text.chars().filter(|c| *c != '\n').count();
                    let ink = text.chars().filter(|c| !c.is_whitespace()).count();
                    let mut words = 0usize;
                    let mut in_word = false;
                    for c in text.chars() {
                        let cjk = typeset::font::east_asian_slot(c, true) && !c.is_ascii();
                        if cjk {
                            words += 1;
                            in_word = false;
                        } else if c.is_alphanumeric() {
                            if !in_word {
                                words += 1;
                            }
                            in_word = true;
                        } else {
                            in_word = false;
                        }
                    }
                    let rows = [
                        ("pages", ui::t!("sb_pages"), total_pages),
                        ("paras", ui::t!("sb_paragraphs"), paras),
                        ("words", ui::t!("sb_words"), words),
                        ("sym", ui::t!("sb_symbols"), ink),
                        ("sp", ui::t!("sb_spaces"), all),
                    ];
                    let items: Vec<ui::menu::Item> = rows.iter().map(|(id, l, n)| ui::menu::Item::new(*id, *l).shortcut(n.to_string())).collect();
                    let h = ui::menu::height(&items, us);
                    d.child(gpui::deferred(
                        div().absolute().left(px(0.0)).top(px(-(h + us * 6.0)))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(ui::menu::menu("sb-wc-menu", &items, None, &chrome, us, cx,
                                |v: &mut Writer, _id, _w, cx| { v.wc_open = false; cx.notify() },
                                |_v: &mut Writer, _sub, _cx| {})),
                    ).with_priority(3))
                }))
            // Which format the open file is in. What can be done depends on
            // it (an adoc file turns direct formatting into styles), and
            // nothing else on screen said so (the owner asked for this label
            // on 2026-08-17). Euro-Office has no such label; this is our own
            // feature, so it stays. Format names are the same in every
            // language and do not go through the translation table
            .child(
                div()
                    .px_1p5()
                    .rounded_sm()
                    .bg(if self.native { rgb(0xE3F0F6) } else { th_cmd_bg })
                    .text_color(if self.native { crate::dk::lc(0x165E83) } else { th_status })
                    .child(if self.code.as_ref().is_some_and(|c| c.pages_only) {
                        if self.path.as_ref().and_then(|q| q.extension()).is_some_and(|e| e.eq_ignore_ascii_case("xls")) {
                            "xls"
                        } else {
                            "xlsx"
                        }
                    } else if self.fmt_is_md() {
                        // Also a new Markdown document that has no file yet
                        "md"
                    } else if self.is_html_doc() {
                        "html"
                    } else if self.native || self.code.is_some() {
                        "adoc"
                    } else if self.odt_source {
                        "odt"
                    } else if self.path.is_none() && self.doc_hint.as_ref().and_then(|p| p.extension()).is_some_and(|e| e.eq_ignore_ascii_case("doc")) {
                        "doc"
                    } else {
                        "docx"
                    }),
            )
            .child(div().flex_1().whitespace_nowrap().overflow_hidden()
                .child(SharedString::from(match self.hover_hint {
                    Some(h) => h.to_string(),
                    // (An unsaved change shows as * before the title, as in Euro-Office)
                    None => self.status.to_string(),
                })))
            .child(sb_icon("sb-spell", "sb-spell", false, ui::t!("spell")).on_click(cx.listener(|this, _, _, cx| {
                this.run_cmd("spell", cx);
                cx.notify()
            })))
            .child(sb_icon("sb-track", "sb-review", track_on, self.rb_cmd("track-changes").map(|c| c.label).unwrap_or("")).on_click(cx.listener(|this, _, _, cx| {
                this.run_cmd("track-changes", cx);
                cx.notify()
            })))
            .child(sb_icon("sb-multipage", "multipage", self.toggled("multipage"), self.rb_cmd("multipage").map(|c| c.label).unwrap_or("")).on_click(cx.listener(|this, _, _, cx| {
                this.run_cmd("multipage", cx);
                cx.notify()
            })))
            // The view switch of an .adoc, like the view buttons of Word's status bar
            .when(self.can_switch_code_view(), |d| {
                let key = "Ctrl+Alt+Shift+P";
                let on_code = self.code.is_some();
                let btn = |id: &'static str, label: SharedString, tip: SharedString, on: bool| {
                    div().id(id)
                        .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone(), us)).into())
                        .h(px(us * 24.0)).px(px(us * 8.0)).flex().items_center().justify_center()
                        .rounded(px(us * 3.0)).cursor_pointer().whitespace_nowrap()
                        .when(on, |d| d.bg(chrome.pressed))
                        .hover(move |s| s.bg(th_qa_hover))
                        .child(label)
                };
                d.child(div().flex().flex_row().items_center().gap(px(us * 2.0))
                    .child(btn("sb-view-page", ui::t!("sb_page_view").into(), ui::tf!("sb_page_view_tip", key).into(), !on_code)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.code.is_some() { this.run_cmd("code-view", cx); }
                            cx.notify()
                        })))
                    .child(btn("sb-view-code", ui::t!("code_view").into(), ui::tf!("sb_code_view_tip", key).into(), on_code)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.code.is_none() { this.run_cmd("code-view", cx); }
                            cx.notify()
                        }))))
            })
            .child(ui::zoom::control(
                "sb-zoomc",
                (self.zoom * 100.0).round() as u32,
                self.zoom_menu_open,
                true,
                &chrome,
                us,
                cx,
                |this: &mut Writer, a, cx| {
                    match a {
                        ui::zoom::ZoomAction::FitPage => this.fit_zoom(false),
                        ui::zoom::ZoomAction::FitWidth => this.fit_zoom(true),
                        other => {
                            let now = (this.zoom * 100.0).round() as u32;
                            if let Some(p) = other.apply(now) {
                                this.zoom = (p as f32 / 100.0).clamp(0.25, 5.0);
                                this.relayout_keep();
                            }
                        }
                    }
                    this.zoom_menu_open = false;
                    cx.notify()
                },
                |this: &mut Writer, open, cx| {
                    this.zoom_menu_open = open;
                    cx.notify()
                },
            ));

        // ---- ファイルのページ(本家の File メニュー。タブ0で全面に出す) ----
        // **埋め込みのときは aiseed-office が描きます**(統合の段8。2026-09-04)。
        // 左の列は aiseed-office の持ち物で、右側だけ [`Writer::file_pane`] を
        // 呼ばれます。ここで組むと、同じページが2つの持ち主から出ます
        let filepage: Option<gpui::Div> = if self.tab != 0 || self.embedded {
            None
        } else {
            let item_bg = th_qa_hover;
            // **左の列は ui::filemenu が描きます**(統合の段8 の本体)。
            // 前は同じ 40 行が表の画面にも写してあり、片方だけ直る型でした。
            // **場所の控えは渡します** — 点検の道具が座標を当てずに押せる
            // ように(2026-08-17。リボンのボタンと同じ形)
            let sb = ui::filemenu::sidebar(
                &ui::filemenu::SideLook {
                    bg: chrome.pane,
                    border: chrome.border,
                    fg: th_top_fg,
                    gray: th_gray_fg,
                    hover: item_bg,
                    scale: us,
                },
                &self.file_menu(),
                Some(self.btn_box.clone()),
                cx,
                |this: &mut Writer, id, cx| this.file_menu_click(id, cx),
            );

            let pane = self.file_pane(cx);
            Some(div().flex_1().relative().overflow_hidden()
                .child(div().absolute().inset_0().flex().flex_row()
                    .child(sb)
                    .child(pane))
                .child(InputSink { view: me.clone() }))
        };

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
        let (mi_ue, mi_sita) = self.sect_span_mm();
        if self.sheets() {
            for (k, top) in self.page_tops.clone().iter().enumerate() {
                if *top < mi_ue - 0.01 || *top >= mi_sita { continue; }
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
        let pics = self.pictures_ready(pxmm, mi_ue, mi_sita);
        lap.mark("pictures_ready");
        if pics {
            paper = self.put_page_pictures(paper, pxmm, window.scale_factor(), mi_ue, mi_sita);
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

        // Shown as page pictures (src/pages.rs), the page's own content is in the picture
        if !pics {
            // The document's own drawings without text (page-wide bands, rules
            // under headings) and the pictures, in one order.
            //
            // A group draws its children in the order the file lists them, and
            // that order is the z order (ECMA-376 20.1.2.2.x). The print sorts
            // the same way: by z first, and within one z the shapes' fills
            // before the pictures. Everything the body makes carries 0, so a
            // band still goes under the body pictures (2026-09-20)
            let bands = self.yosomono_imgs(pxmm, false);
            // (picture, box in px, z, the box to cut it to in px)
            let mut ehon: Vec<(std::sync::Arc<gpui::Image>, [f32; 4], i32, Option<[f32; 4]>)> = Vec::new();
            // The pictures that fill shapes, in the box of the shape
            type Photo = (std::sync::Arc<Vec<u8>>, [f32; 4], i32, Option<[f32; 4]>);
            let photos: Vec<Photo> = self
                .yosomono
                .iter()
                .filter_map(|sp| {
                    let photo = sp.look.photo.as_ref()?;
                    let y0 = sp.y_mm + self.page_top(sp.page);
                    let x0 = sp.x_mm - self.left_at(y0);
                    let at = |[x, y, w, h]: [f32; 4]| [x0 + x * sp.w_mm, y0 + y * sp.h_mm, w * sp.w_mm, h * sp.h_mm];
                    Some((photo.bytes.clone(), at(photo.at), sp.z, photo.clip.map(at)))
                })
                .collect();
            for (bytes, [x, top, w_mm, h_mm], z, clip) in self
                .page
                .images
                .iter()
                .map(|(b, a, f)| {
                    // An inline picture stretched to its fill rectangle
                    // (a:fillRect) is drawn there and cut to its box
                    let [x, y, w, h] = *a;
                    match f {
                        Some([l, t, r, bo]) => (
                            b,
                            [x + w * l, y + h * t, w * (1.0 - l - r), h * (1.0 - t - bo)],
                            0i32,
                            Some(*a),
                        ),
                        None => (b, *a, 0i32, None),
                    }
                })
                .chain(self.page.float_images.iter().map(|f| (&f.bytes, f.rect, f.z, f.clip)))
                .chain(photos.iter().map(|(b, a, z, c)| (b, *a, *z, *c)))
            {
                let src = self.image_cache.entry(std::sync::Arc::as_ptr(bytes) as usize)
                    .or_insert_with(|| {
                        let format = match bytes.get(..4) {
                            Some([0x89, b'P', b'N', b'G']) => gpui::ImageFormat::Png,
                            Some([0xFF, 0xD8, ..]) => gpui::ImageFormat::Jpeg,
                            _ => gpui::ImageFormat::Png,
                        };
                        std::sync::Arc::new(gpui::Image::from_bytes(format, bytes.to_vec()))
                    })
                    .clone();
                let at = [
                    (self.left_at(top) + x) * pxmm,
                    top * pxmm,
                    w_mm * pxmm,
                    h_mm * pxmm,
                ];
                let clip = clip.map(|[cx0, ct, cw, ch]: [f32; 4]| {
                    [(self.left_at(top) + cx0) * pxmm, ct * pxmm, cw * pxmm, ch * pxmm]
                });
                ehon.push((src, at, z, clip));
            }
            let mut junban: Vec<(i32, u8, usize)> =
                bands.iter().enumerate().map(|(k, (_, _, z))| (*z, 0u8, k)).collect();
            junban.extend(ehon.iter().enumerate().map(|(k, (_, _, z, _))| (*z, 2u8, k)));
            junban.sort_unstable();
            for (_, kind, k) in junban {
                let (src, at, clip) = if kind == 0 {
                    (bands[k].0.clone(), bands[k].1, None)
                } else {
                    (ehon[k].0.clone(), ehon[k].1, ehon[k].3)
                };
                let top = clip.map_or(at[1], |c| c[1]);
                if top / pxmm < mi_ue - 0.01 || top / pxmm > mi_sita { continue; }
                paper = match clip {
                    // A picture stretched past its shape (a:fillRect) is cut to
                    // the shape's box
                    Some(c) => paper.child(
                        div().absolute().left(px(c[0])).top(px(c[1])).w(px(c[2])).h(px(c[3])).overflow_hidden().child(
                            gpui::img(src)
                                .absolute()
                                .left(px(at[0] - c[0]))
                                .top(px(at[1] - c[1]))
                                .w(px(at[2]))
                                .h(px(at[3])),
                        ),
                    ),
                    None => paper.child(
                        gpui::img(src).absolute().left(px(at[0])).top(px(at[1])).w(px(at[2])).h(px(at[3])),
                    ),
                };
            }

            // **セルの塗り**(組んだ紙の fills)。前は PDF だけが描き、画面は
            // 落としていた — 表スタイルの帯もセルの塗りも紙にだけ出ていた
            // (2026-09-04、的の順で writer の表にセルの塗りを入れて気づいた)。
            // 罫線と文字より先に敷く
            for (at, c) in &self.page.fills {
                let [x, y, w, h] = *at;
                paper = paper.child(div().absolute()
                    .left(px((self.left_at(y) + x) * pxmm)).top(px(y * pxmm))
                    .w(px(w * pxmm)).h(px(h * pxmm))
                    .bg(gpui::Rgba { r: hex(c, 0), g: hex(c, 1), b: hex(c, 2), a: 1.0 }));
            }

            // 表の罫線。紙面の座標をそのまま引く
            for r in &self.page.rules {
                let [x1, y1, x2, y2] = r.at;
                let lm = self.left_at(y1);
                let (x1, y1) = ((lm + x1) * pxmm, y1 * pxmm);
                let (x2, y2) = ((lm + x2) * pxmm, y2 * pxmm);
                // The width the rule carries, else the 0.5pt of an ordinary edge
                let w = if r.pt > 0.0 { (r.pt * 25.4 / 72.0) * pxmm } else { 1.0 };
                // The colour the border names; `auto` keeps the screen's grey
                let iro = match r.rgb {
                    Some(c) => gpui::Rgba {
                        r: c[0] as f32 / 255.0,
                        g: c[1] as f32 / 255.0,
                        b: c[2] as f32 / 255.0,
                        a: 1.0,
                    },
                    None => gpui::Rgba { r: 0.266, g: 0.294, b: 0.322, a: 1.0 },
                };
                paper = paper.child(div().absolute()
                    .left(px(x1.min(x2))).top(px(y1.min(y2)))
                    .w(px((x2 - x1).abs().max(w))).h(px((y2 - y1).abs().max(w)))
                    .bg(iro));
            }

            // 段落の背景色と囲み枠。行の下地として敷く(文字より下に来るよう先に描く)。
            // 元は `lay` が合成後の段落から控えた `para_deco`(テンプレートの背景も含む)
            {
                let deco = &self.para_deco;
                if !deco.is_empty() {
                    let (bx0, bx1) = (self.pg.left_mm, self.pg.w_mm - self.pg.right_mm);
                    for line in self.page.lines.iter().filter(|l| l.from_body) {
                        let Some((r, shade, boxed)) = deco
                            .iter()
                            .find(|(r, ..)| r.start <= line.byte0 && line.byte0 <= r.end)
                            .map(|(r, sh, b)| (r.clone(), sh.clone(), *b))
                        else {
                            continue;
                        };
                        let band_top = (line.y_mm - LINE_MM * 0.75) * pxmm;
                        let band_h = LINE_MM * pxmm;
                        if let Some(c) = &shade {
                            paper = paper.child(div().absolute()
                                .left(px(bx0 * pxmm)).top(px(band_top))
                                .w(px((bx1 - bx0) * pxmm)).h(px(band_h))
                                .bg(gpui::Rgba {
                                    r: hex(c, 0), g: hex(c, 1), b: hex(c, 2), a: 1.0,
                                }));
                        }
                        if boxed {
                            let ink = rgb(0x444B52);
                            for x in [bx0, bx1] {
                                paper = paper.child(div().absolute()
                                    .left(px(x * pxmm)).top(px(band_top))
                                    .w(px(1.0)).h(px(band_h)).bg(ink));
                            }
                            if line.byte0 == r.start {
                                paper = paper.child(div().absolute()
                                    .left(px(bx0 * pxmm)).top(px(band_top))
                                    .w(px((bx1 - bx0) * pxmm)).h(px(1.0)).bg(ink));
                            }
                            if line.byte_end() >= r.end {
                                paper = paper.child(div().absolute()
                                    .left(px(bx0 * pxmm)).top(px(band_top + band_h))
                                    .w(px((bx1 - bx0) * pxmm)).h(px(1.0)).bg(ink));
                            }
                        }
                    }
                }
            }
        }

        // **紙を 1 枚ずつ積む表示では、境の線は引きません。** 紙どうしの
        // 間が空いていて、影も付いているので切れ目は見えます。線は「どの紙も
        // 同じ高さ」として引いていたので、節で紙が変わる文書では紙の途中を
        // 横切っていました(2026-09-21 発注者「フッターの上に横線があるのは
        // おかしくないか」。Word の PDF にもうちの PDF にも線はありません)
        if !self.sheets() {
            let mut pno = 1;
            loop {
                let y = pno as f32 * self.pg.h_mm;
                if y >= self.content_mm() {
                    break;
                }
                paper = paper.child(div().absolute()
                    .left(px(0.0)).top(px(y * pxmm))
                    .w(px(self.pg.w_mm * pxmm)).h(px(1.0))
                    .bg(crate::dk::lc(0xD5DBE0)));
                pno += 1;
            }
        }

        // 透かし。1字ずつ対角線に沿って置く(画面の近似。紙は回転した字)
        if let Some(text) = self.dress_page.0.as_deref().filter(|t| !t.is_empty() && !pics) {
            let n = text.chars().count().max(1) as f32;
            let wpt = (520.0 / n).clamp(36.0, 120.0);
            let em_mm = wpt * 25.4 / 72.0;
            let k = std::f32::consts::FRAC_1_SQRT_2;
            let (cx0, cy0) = (self.pg.w_mm / 2.0, self.pg.h_mm / 2.0);
            for (i, ch) in text.chars().enumerate() {
                let t = (i as f32 - (n - 1.0) / 2.0) * em_mm;
                let x = cx0 + t * k - em_mm / 2.0;
                let y = cy0 - t * k - em_mm / 2.0;
                paper = paper.child(div().absolute()
                    .left(px(x * pxmm)).top(px(y * pxmm))
                    .text_size(px(wpt * 96.0 / 72.0 * self.zoom))
                    .font_family(self.font_name.clone())
                    .text_color(gpui::Rgba { r: 0.62, g: 0.62, b: 0.62, a: 0.5 })
                    .child(SharedString::from(ch.to_string())));
            }
        }

        // 変更履歴の記録中: 変わった段落の左に橙の棒(Word の変更バー)。
        // Final and Original show a copy of the document, which is not an edit
        if self.track && !self.review_locked() {
            // A paragraph with a recorded change of its own (an insertion, a deletion or a
            // changed paragraph mark) has the bar; the changes stand in the model at once
            {
                let mut starts: Vec<(usize, bool)> = Vec::new();
                let mut at = 0usize;
                for p in self.doc.paragraphs() {
                    let t = para_text(p);
                    let changed = !p.rev.deleted.is_empty()
                        || !p.rev.mark.is_empty()
                        || p.runs.iter().any(|r| r.fmt.rev.is_some() || r.fmt.rpr_change.is_some());
                    starts.push((at, changed));
                    at += t.len() + 1;
                }
                for line in self.page.lines.iter().filter(|l| l.from_body) {
                    let changed = starts
                        .iter()
                        .rev()
                        .find(|(b, _)| *b <= line.byte0)
                        .map(|(_, c)| *c)
                        .unwrap_or(false);
                    if changed {
                        paper = paper.child(div().absolute()
                            .left(px((self.left_at(line.y_mm) - 5.0).max(0.5) * pxmm))
                            .top(px((line.y_mm - LINE_MM * 0.7) * pxmm))
                            .w(px(2.0)).h(px(LINE_MM * pxmm))
                            .bg(rgb(0xE08A00)));
                    }
                }
            }
        }

        // コメントの印。付いた段落の1行目の右余白にオレンジの角を出す
        if self.show_comments {
            let mut at = 0usize;
            let mut heads: Vec<usize> = Vec::new(); // コメント付き段落の頭のバイト
            for p in self.doc.paragraphs() {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                if !p.comments.is_empty() {
                    heads.push(at);
                }
                at += len + 1;
            }
            for s0 in heads {
                if let Some(line) = self.page.lines.iter()
                    .filter(|l| l.from_body)
                    .find(|l| l.byte0 == s0)
                {
                    paper = paper.child(div().absolute()
                        .left(px((self.pg.w_mm - self.pg.right_mm + 2.0) * pxmm))
                        .top(px(line.y_mm * pxmm - 8.0))
                        .w(px(6.0)).h(px(6.0)).rounded_sm()
                        .bg(rgb(0xE08A00)));
                }
            }
        }

        // The edges of table cells that have no border, dashed on the screen only (Euro-Office's
        // "Hidden table borders", which it draws by default). A cell edge is open when no rule
        // lies along it
        if self.show_table_lines && !self.page.vertical {
            let near = |a: f32, b: f32| (a - b).abs() < 0.6;
            // Only the rules near the cells that are looked at can lie along their edges
            let rules: Vec<&typeset::Rule> = self
                .page
                .rules
                .iter()
                .filter(|r| r.at[1].max(r.at[3]) >= win_from - 1.0 && r.at[1].min(r.at[3]) <= win_to + 1.0)
                .collect();
            let h_rule = |y: f32, xm: f32| rules.iter().any(|r| near(r.at[1], y) && near(r.at[3], y) && r.at[0].min(r.at[2]) - 0.6 <= xm && xm <= r.at[0].max(r.at[2]) + 0.6);
            let v_rule = |x: f32, ym: f32| rules.iter().any(|r| near(r.at[0], x) && near(r.at[2], x) && r.at[1].min(r.at[3]) - 0.6 <= ym && ym <= r.at[1].max(r.at[3]) + 0.6);
            // Euro-Office's dots: 2 px on, 2 px off, in a grey-blue. Each dot is a small box, so a
            // very large table is not dotted (the cap keeps the frame time bounded)
            let ink = gpui::Rgba { r: 0.541, g: 0.635, b: 0.749, a: 1.0 };
            let mut dots = 0usize;
                'cells: for b in &self.page.cell_boxes {
                if b.top_mm + b.h_mm < win_from || b.top_mm > win_to {
                    continue;
                }
                let lm = self.left_at(b.top_mm);
                let (x0, y0, x1, y1) = (b.x_mm, b.top_mm, b.x_mm + b.w_mm, b.top_mm + b.h_mm);
                let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                for (open, horizontal, left, top, len) in [
                    (!h_rule(y0, xm), true, x0, y0, x1 - x0),
                    (!h_rule(y1, xm), true, x0, y1, x1 - x0),
                    (!v_rule(x0, ym), false, x0, y0, y1 - y0),
                    (!v_rule(x1, ym), false, x1, y0, y1 - y0),
                ] {
                    if !open {
                        continue;
                    }
                    let n = (len * pxmm / 4.0) as usize;
                    dots += n;
                    if dots > 6000 {
                        break 'cells;
                    }
                    let (px0, py0) = ((lm + left) * pxmm, top * pxmm);
                    for k in 0..n {
                        let o = k as f32 * 4.0;
                        let d = div().absolute().bg(ink);
                        paper = paper.child(if horizontal {
                            d.left(px(px0 + o)).top(px(py0)).w(px(2.0)).h(px(1.0))
                        } else {
                            d.left(px(px0)).top(px(py0 + o)).w(px(1.0)).h(px(2.0))
                        });
                    }
                }
            }
        }

        // 未確定(変換中)の下線は、行が持つバイト位置(byte0)で結ぶ
        // What a selection across texts takes: the body range, drawn on the
        // body lines, and whole cells, drawn as boxes (Word's way)
        let hani = self.hani();
        if let Some(h) = &hani {
            for b in &self.page.cell_boxes {
                if crate::keys::Hani::fukumu(h, b.table, b.row, b.col) {
                    paper = paper.child(div().absolute()
                        .left(px((self.left_at(b.top_mm) + b.x_mm) * pxmm)).top(px(b.top_mm * pxmm))
                        .w(px(b.w_mm * pxmm)).h(px(b.h_mm * pxmm))
                        .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                }
            }
        }
        // The hits of the search panel, all marked (Euro-Office marks every match yellow)
        let hits = if self.find_open && self.nav_open && self.nav_tab == 2 { self.find_hits() } else { Vec::new() };
        // A match in a note is marked where the note is printed
        let note_hit = self.find_note.clone().and_then(|(p, s, e)| match p {
            crate::findall::Place::Note(i) => Some((self.note_block(i)?, s, e)),
            _ => None,
        }).or_else(|| {
            // and so is the selection in the note that is edited
            let sel = self.hf_ed.selection();
            Some((self.note_block(self.note_here()?)?, sel.start, sel.end)).filter(|(_, s, e)| s < e)
        });
        for (li, line) in self.page.lines.iter().enumerate() {
            // (a line out of the window is not looked at, not even for its characters)
            if !self.page.vertical && (line.y_mm < win_from || line.y_mm > win_to) {
                continue;
            }
            if line.cells.is_empty() {
                continue;
            }
            if line.y_mm < mi_ue - 0.01 || line.y_mm > mi_sita {
                continue;
            }
            if self.page.vertical && self.page.vert_w.get(li).copied().unwrap_or(0.0) >= 0.0 {
                // 縦書き: 列の x に1字ずつ正立で置く。選択は縦の下地、
                // キャレットは横棒(変換下線は初版では出さない)
                let colx = self.page.vert_x.get(li).copied().unwrap_or(0.0);
                let mine = match self.target {
                    Target::Body => line.from_body,
                    Target::Cell { table, row, col } => {
                        line.cell == Some((table, row, col))
                    }
                };
                let (ls, le) = (line.byte0, line.byte_end());
                let yr = |upto: usize| -> f32 { line.x_at(upto) };
                let selr = self.ed.selection();
                if mine && !selr.is_empty() && selr.start < le && selr.end > ls {
                    let a = selr.start.max(ls) - ls;
                    let b = selr.end.min(le) - ls;
                    paper = paper.child(div().absolute()
                        .left(px(colx * pxmm))
                        .top(px((line.y_mm + yr(a)) * pxmm))
                        .w(px(LINE_MM * 0.9 * pxmm))
                        .h(px((yr(b) - yr(a)).max(1.5) * pxmm))
                        .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                }
                if mine {
                    let cur = self.ed.cursor();
                    if cur >= ls && cur <= le {
                        paper = paper.child(div().absolute()
                            .left(px(colx * pxmm))
                            .top(px((line.y_mm + yr(cur - ls)) * pxmm))
                            .w(px(LINE_MM * 0.9 * pxmm))
                            .h(px(1.5))
                            .bg(crate::dk::lc(0x165E83)));
                    }
                }
                for c in &line.cells {
                    let spt = c.size_pt * 96.0 / 72.0 * self.zoom;
                    let (kazoku, omosa) = self.screen_face(c.font.as_deref(), c.fmt.bold, false);
                    let mut d = div().absolute()
                        .left(px(colx * pxmm))
                        .top(px((line.y_mm + c.x_mm) * pxmm))
                        .text_size(px(spt))
                        .font_family(kazoku)
                        .font_weight(omosa)
                        .whitespace_nowrap()
                        .child(SharedString::from(c.ch.to_string()));
                    d = match &c.fmt.color {
                        Some(cl) => d.text_color(gpui::Rgba {
                            r: hex(cl, 0), g: hex(cl, 1), b: hex(cl, 2), a: if self.hf_open().is_some() { 0.4 } else { 1.0 },
                        }),
                        None => d.text_color({ let mut c: gpui::Rgba = crate::dk::lc(0x1B1B1B).into(); if self.hf_open().is_some() { c.a = 0.4; } c }),
                    };
                    paper = paper.child(d);
                }
                continue;
            }
            let pt = line.cells[0].size_pt;
            let sz = pt * 96.0 / 72.0 * self.zoom;
            let x0 = self.left_at(line.y_mm) + line.cells[0].x_mm;
            // 字は行の箱の中の置き場(`dip_mm`)だけ下げて描く(紙と同じ。2026-09-08)
            let top = (line.y_mm + line.dip_mm) * pxmm - sz * 0.88;

            if let Some(m) = &marked {
                let mine = match self.target {
                    Target::Body => line.from_body,
                    Target::Cell { table, row, col } => line.cell == Some((table, row, col)),
                };
                if !mine {
                    // 編集していない行に変換下線は出さない
                } else {
                let (ls, le) = (line.byte0, line.byte_end());
                if m.start < le && m.end > ls {
                    let a = m.start.max(ls) - ls;
                    let b = m.end.min(le) - ls;
                    // 幅は x 位置から出す(均等割付で字間が広がってもずれない)。
                    // 頭の印は飛ばす(2026-09-11)
                    let xr = |upto: usize| -> f32 { line.x_at(upto) - line.cells[0].x_mm };
                    paper = paper.child(div().absolute()
                        .left(px((x0 + xr(a)) * pxmm))
                        .top(px(top + sz * (1.05 + if pics { 0.0 } else { HALF_LEADING })))
                        .w(px((xr(b) - xr(a)).max(1.0) * pxmm))
                        .h(px(2.0)).bg(crate::dk::lc(0x165E83)));
                }
                }
            }
            // 選択の色。**選択が見えないと、コピーも切り取りも信用できない**
            // (ドラッグで選べるようにしても、色が出なければ「できない」に見える)
            // A selection across texts is drawn instead of the plain one
            let (selr, kakeru) = match &hani {
                Some(h) if line.from_body => (h.body.clone(), true),
                Some(_) => (0..0, false),
                None => (self.ed.selection(), false),
            };
            if !hits.is_empty() && (line.from_body || line.cell.is_some()) {
                let (ls, le) = (line.byte0, line.byte_end());
                let here = match line.cell {
                    Some((t, r, c)) => crate::findall::Place::Cell(t, r, c),
                    None => crate::findall::Place::Body,
                };
                for h in hits.iter().filter(|h| h.place == here && h.start < le && h.end > ls) {
                    let (a, b) = (h.start.max(ls) - ls, h.end.min(le) - ls);
                    let xr = |upto: usize| -> f32 { line.x_at(upto) - line.cells[0].x_mm };
                    paper = paper.child(div().absolute()
                        .left(px((x0 + xr(a)) * pxmm))
                        .top(px(top + sz * if pics { SEL_DROP_PIC } else { SEL_DROP }))
                        .w(px((xr(b) - xr(a)).max(1.5) * pxmm))
                        .h(px(sz * 1.2))
                        .bg(gpui::Rgba { r: 1.0, g: 0.93, b: 0.0, a: 0.55 }));
                }
            }
            if !selr.is_empty() {
                let mine = kakeru || match self.target {
                    Target::Body => line.from_body,
                    Target::Cell { table, row, col } => line.cell == Some((table, row, col)),
                };
                let (ls, le) = (line.byte0, line.byte_end());
                if mine && selr.start < le && selr.end > ls {
                    let a = selr.start.max(ls) - ls;
                    let b = selr.end.min(le) - ls;
                    let xr = |upto: usize| -> f32 { line.x_at(upto) - line.cells[0].x_mm };
                    paper = paper.child(div().absolute()
                        .left(px((x0 + xr(a)) * pxmm))
                        .top(px(top + sz * if pics { SEL_DROP_PIC } else { SEL_DROP }))
                        .w(px((xr(b) - xr(a)).max(1.5) * pxmm))
                        .h(px(sz * 1.2))
                        // 半透明の青。文字より下・蛍光ペンより上に敷く
                        .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                }
            }
            // 文字は**同じ書式の連なり**ごとに描く(部分書式。太字・大きさ・
            // 書体・色が行の中で混ざっても、その通りに出る)
            if !pics {
                let mut i = 0usize;
                while i < line.cells.len() {
                    // **タブと改行は描きません。** 字の並びは gpui が書体の幅で
                    // 置くので、タブを混ぜるとその幅で後ろが全部ずれます。目次の
                    // 行は「見出し + タブ + 点線 + 頁番号」で、点線が頁番号を
                    // 追い越して紙の外まで伸びていました(2026-09-22)。
                    // 紙の側は 1 字ずつ置くので、ここだけの違いでした
                    if matches!(line.cells[i].ch, '\t' | '\n') {
                        i += 1;
                        continue;
                    }
                    let c0 = &line.cells[i];
                    let j = tsuranari_no_owari(&line.cells, i);
                    let seg = &line.cells[i..j];
                    let text: String = seg.iter().map(|c| c.ch).collect();
                    let w_mm: f32 = seg.iter().map(|c| c.w_mm).sum();
                    let f = &c0.fmt;
                    let sx = self.left_at(line.y_mm) + c0.x_mm;
                    let spt = c0.size_pt * 96.0 / 72.0 * self.zoom;
                    // A superscript or subscript letter is already set smaller
                    // by the layout; it is moved by the same amount as on
                    // paper (`typeset::raised_rise_mm`)
                    let stop = (line.y_mm + line.dip_mm - typeset::raised_rise_mm(f, c0.size_pt)) * pxmm
                        - spt * 0.88;
                    // (A content control is framed only while it has the caret: `form_overlay`)
                    // 参照(フィールド)はうっすら網掛け(Word の作法)。
                    // 「ここは計算された値」と分かるように
                    if f.field.is_some() {
                        paper = paper.child(div().absolute()
                            .left(px(sx * pxmm)).top(px(stop + spt * HALF_LEADING))
                            .w(px(w_mm * pxmm)).h(px(spt * 1.15))
                            .bg(gpui::Rgba { r: 0.55, g: 0.6, b: 0.65, a: 0.16 }));
                    }
                    // 蛍光ペン。字の下に色を敷く
                    if let Some(h) = &f.highlight {
                        let bg = match h.as_str() {
                            "green" => rgb(0xC9F0C9),
                            "cyan" => rgb(0xC9EEF0),
                            _ => rgb(0xF7EFA8),
                        };
                        paper = paper.child(div().absolute()
                            .left(px(sx * pxmm)).top(px(stop + spt * HALF_LEADING))
                            .w(px(w_mm * pxmm)).h(px(spt * 1.15))
                            .bg(bg));
                    }
                    let (kazoku, omosa) = self.screen_face(c0.font.as_deref(), f.bold, f.italic);
                    let mut d = div().absolute()
                        .left(px(sx * pxmm)).top(px(stop))
                        .text_size(px(spt))
                        .font_family(kazoku)
                        .font_weight(omosa)
                        .whitespace_nowrap()
                        .child(SharedString::from(text));
                    if f.italic {
                        d = d.italic();
                    }
                    d = match &f.color {
                        Some(c) => d.text_color(gpui::Rgba {
                            r: hex(c, 0), g: hex(c, 1), b: hex(c, 2), a: if self.hf_open().is_some() { 0.4 } else { 1.0 },
                        }),
                        None => d.text_color({ let mut c: gpui::Rgba = crate::dk::lc(0x1B1B1B).into(); if self.hf_open().is_some() { c.a = 0.4; } c }),
                    };
                    paper = paper.child(d);
                    // 下線・取り消し線は連なりごとに引く(gpui の text に無い)
                    // 位置は紙と同じ定数(ベースラインは `stop` から 0.88 字下)
                    for (on, dy) in [
                        (f.underline, spt * (0.88 - typeset::UNDERLINE_EM + HALF_LEADING)),
                        (f.strike, spt * (0.88 - typeset::STRIKE_EM + HALF_LEADING)),
                    ] {
                        if on {
                            paper = paper.child(div().absolute()
                                .left(px(sx * pxmm)).top(px(stop + dy))
                                .w(px(w_mm * pxmm)).h(px(1.0))
                                .bg(crate::dk::lc(0x1B1B1B)));
                        }
                    }
                    i = j;
                }
            }

            // Nonprinting characters (the view only, the document is not changed): a dot at each
            // space and the paragraph mark at the end of the last line of a paragraph, as Euro-Office
            // draws them. A wrapped line has no mark at its end
            if self.show_marks && line.from_body {
                let ink = rgb(0x5A6B7B);
                for c in &line.cells {
                    if c.ch == ' ' {
                        let d = (sz * 0.13).max(2.0);
                        paper = paper.child(div().absolute()
                            .left(px((self.left_at(line.y_mm) + c.x_mm + c.w_mm * 0.5) * pxmm - d / 2.0))
                            .top(px(top + sz * 0.72 - d / 2.0))
                            .w(px(d)).h(px(d)).rounded_full().bg(ink));
                    } else if c.ch == '\u{3000}' {
                        paper = paper.child(div().absolute()
                            .left(px((self.left_at(line.y_mm) + c.x_mm + c.w_mm * 0.3) * pxmm))
                            .top(px(top + sz * 0.35))
                            .text_size(px(sz * 0.6)).text_color(ink)
                            .child("□"));
                    }
                }
                if is_paragraph_end(&self.page.lines, li) {
                    let end_x = line.cells.last().map(|c| c.x_mm + c.w_mm).unwrap_or(0.0);
                    paper = paper.child(div().absolute()
                        .left(px((self.left_at(line.y_mm) + end_x) * pxmm)).top(px(top))
                        .text_size(px(sz * 0.9)).text_color(ink)
                        .child("\u{b6}"));
                }
            }
        }
        {
            // ヘッダー・フッター。画面の紙は巻物なので、ヘッダーは紙の頭、
            // フッターは紙の末尾の頁の位置に出す(番号は1ページ目のもの。
            // 各ページの本当の番号は PDF で入る)。編集中は青、普段は灰色
            //
            // **頁ごとに、その頁の部品を出します**(2026-09-21 発注者)。行の
            // `y_mm` はその紙の中の位置なので、紙の上端(`page_tops`)を足します
            for (pages, footer) in [(&self.header_lines, false), (&self.footer_lines, true)] {
                let active = self.hf_open() == Some(footer);
                for (k, lines) in pages.iter().enumerate() {
                    let dy = self
                        .page_tops
                        .get(k)
                        .or_else(|| self.page_offsets.get(k))
                        .copied()
                        .unwrap_or(0.0);
                    // The left edge of the page: the right page of a spread stands to the right
                    let dx = self.page_lefts.get(k).copied().unwrap_or(0.0);
                    let kind = self.hf_kinds.get(k);
                    for line in lines.iter() {
                        let slot = kind.map(|h| crate::findall::Place::HeadFoot { key: h.key, part: h.part, footer, cell: line.cell });
                        // The matches of the search, and the selection while it is edited
                        let (ls, le) = (line.byte0, line.byte_end());
                        let top = (line.y_mm + line.dip_mm + dy) * pxmm;
                        let mark = |from: usize, to: usize, color: gpui::Rgba| {
                            let (a, b) = (from.max(ls) - ls, to.min(le) - ls);
                            let size = line.cells.first().map_or(SIZE_PT, |c| c.size_pt) * 96.0 / 72.0 * self.zoom;
                            let (xa, xb) = (line.x_at(a), line.x_at(b));
                            div().absolute()
                                .left(px((dx + self.left_at(dy) + xa) * pxmm))
                                .top(px(top - size * 0.9))
                                .w(px((xb - xa).max(0.3) * pxmm))
                                .h(px(size * 1.2))
                                .bg(color)
                        };
                        for h in hits.iter().filter(|h| Some(&h.place) == slot.as_ref() && h.start < le && h.end > ls) {
                            paper = paper.child(mark(h.start, h.end, gpui::Rgba { r: 1.0, g: 0.93, b: 0.0, a: 0.55 }));
                        }
                        let sel = self.hf_ed.selection();
                        if active && k == self.hf_page && line.cell == self.hf_cell && sel.start < le && sel.end > ls {
                            paper = paper.child(mark(sel.start, sel.end, gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                        }
                        // **A line is drawn in pieces, as the body is.** One
                        // string from the first cell's x lost everything a tab
                        // does: the page number of Word's business plan
                        // template sits at a right stop and came out right
                        // after the company name (2026-09-21). A piece ends at
                        // a tab and where the face or the size changes
                        // With page pictures the letters are in the picture already
                        let mut i = 0usize;
                        while !pics && i < line.cells.len() {
                            let c0 = &line.cells[i];
                            if c0.ch == '\t' || c0.ch == '\n' {
                                i += 1;
                                continue;
                            }
                            let mut j = i + 1;
                            while j < line.cells.len() {
                                let c = &line.cells[j];
                                if c.ch == '\t'
                                    || c.ch == '\n'
                                    || c.font != c0.font
                                    || c.fmt.bold != c0.fmt.bold
                                    || c.fmt.italic != c0.fmt.italic
                                    || (c.size_pt - c0.size_pt).abs() > 0.01
                                {
                                    break;
                                }
                                j += 1;
                            }
                            let sz = c0.size_pt * 96.0 / 72.0 * self.zoom;
                            let x0 = dx + self.left_at(dy) + c0.x_mm;
                            let top = (line.y_mm + line.dip_mm + dy) * pxmm - sz * 0.88;
                            let (kazoku, omosa) =
                                self.screen_face(c0.font.as_deref(), c0.fmt.bold, c0.fmt.italic);
                            let text: String = line.cells[i..j].iter().map(|c| c.ch).collect();
                            paper = paper.child(div().absolute()
                                .left(px(x0 * pxmm)).top(px(top))
                                .text_size(px(sz))
                                .font_family(kazoku)
                                .font_weight(omosa)
                                .whitespace_nowrap()
                                .text_color(if active { crate::dk::lc(0x165E83) } else { rgb(0x8899A6) })
                                .child(SharedString::from(text)));
                            i = j;
                        }
                    }
                }
            }
            // 脚注。**紙(PDF)と同じ割り当て**で、そのページの下に仕切り線とともに出す。
            // 割り当ては paginate_full から受け取っているので、画面と紙で
            // 脚注の出るページが食い違わない
            for (k, idx) in self.page_notes.iter().enumerate() {
                if idx.is_empty() {
                    continue;
                }
                // The corner of the page the notes belong to: the paper's top (`page_tops`) and, in
                // the spread, its left edge, and the paper that page is made on, as the header
                // lines of the page are placed
                if k >= self.page_offsets.len() {
                    continue;
                }
                let (dx, off, q) = self.page_corner(k);
                let tops = self.note_tops(k);
                // The line above the notes, a third of their width as on paper
                if !pics {
                    let bottom = off + q.height_mm - q.bottom_mm;
                    for (x, up, w) in self.page.note_places(idx).seps {
                        paper = paper.child(div().absolute()
                            .left(px((dx + q.margin_mm + x) * pxmm))
                            .top(px((bottom - up) * pxmm))
                            .w(px(w / 3.0 * pxmm))
                            .h(px(1.0))
                            .bg(rgb(0x99A5AE)));
                    }
                }
                for (i, note_top) in &tops {
                    let Some(nb) = self.page.notes.get(*i) else { continue };
                    for nl in &nb.lines {
                        if nl.cells.is_empty() {
                            continue;
                        }
                        let pt = nl.cells[0].size_pt;
                        let sz = pt * 96.0 / 72.0 * self.zoom;
                        let y = off + note_top + nl.y_mm;
                        // The match of the search in this note
                        let (ls, le) = (nl.byte0, nl.byte_end());
                        if let Some(&(_, s, e)) = note_hit.as_ref().filter(|(n, s, e)| n == i && *s < le && *e > ls) {
                            let (xa, xb) = (nl.x_at(s.max(ls) - ls), nl.x_at(e.min(le) - ls));
                            paper = paper.child(div().absolute()
                                .left(px((dx + q.margin_mm + nb.x_mm + xa) * pxmm))
                                .top(px(y * pxmm - sz * 0.9))
                                .w(px((xb - xa).max(0.3) * pxmm))
                                .h(px(sz * 1.2))
                                .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                        }
                        if !pics {
                            paper = paper.child(div().absolute()
                                .left(px((dx + q.margin_mm + nb.x_mm + nl.cells[0].x_mm) * pxmm))
                                .top(px(y * pxmm - sz * 0.88))
                                .text_size(px(sz))
                                .font_family(self.font_name.clone())
                                .whitespace_nowrap()
                                .text_color(rgb(0x1C1C1C))
                                .child(SharedString::from(
                                    nl.cells.iter().map(|c| c.ch).collect::<String>())));
                        }
                    }
                }
            }
        }

        // The text being composed in a shape is underlined
        for [x, y, w, h] in self.shape_marked_rects() {
            paper = paper.child(div().absolute()
                .left(px(x * pxmm)).top(px((y + h) * pxmm - 1.0)).w(px(w * pxmm)).h(px(1.0))
                .bg(crate::dk::lc(0x165E83)));
        }
        // The selected part of the text typed in a shape
        for [x, y, w, h] in self.shape_sel_rects() {
            paper = paper.child(div().absolute()
                .left(px(x * pxmm)).top(px(y * pxmm)).w(px(w * pxmm)).h(px(h * pxmm))
                .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
        }

        // カーソル。その場の文字の大きさに合わせて描きます(縦書きは行の側)。
        //
        // **位置は実際に画面で測って決めました**(2026-08-17。発注者
        // 「カーソルの位置が上すぎる」)。文字を描く箱の上端は
        // `y_mm - 0.88 * 大きさ` ですが、gpui はその箱の中で文字をさらに下に
        // 置くので、同じ式をカーソルに使うと上へ 0.4 文字ぶんずれます。
        // 実測では上端が 16px 高く、下端が 7px 足りませんでした。
        //
        // 点滅は 530 ミリ秒ごと(Windows の既定と同じ間隔)。打っている間は
        // 消しません — 消えると打ち間違いに気づきにくくなります。
        // A docx shown only takes no typing, so it shows no caret
        if !self.page.vertical && self.caret_on && !self.view_only && self.hf_edit.is_none() {
            let sz = caret_pt * 96.0 / 72.0 * self.zoom;
            paper = paper.child(div().absolute()
                .left(px(cx_mm * pxmm))
                .top(px(cy_mm * pxmm - sz * if pics { CARET_TOP_PIC } else { CARET_TOP }))
                .w(px(1.5)).h(px(sz * if pics { CARET_H_PIC } else { CARET_H }))
                .bg(match self.shape_caret_rgb() { Some(c) => gpui::rgb(c).into(), None => crate::dk::lc(0x165E83) }));
        }

        // **ページに貼り付く図形**(2026-08-30)。calc と同じ SVG の道です —
        // 大きさを織り込んで作るので、拡げても鮮明です。
        // 選んでいる図形には枠を出します
        // The document's own text boxes, over the body text as the print
        // puts them. The plain bands went under the text, further up
        if !pics {
            for (src, at, _) in self.yosomono_imgs(pxmm, true) {
                paper = paper.child(
                    gpui::img(src).absolute().left(px(at[0])).top(px(at[1])).w(px(at[2])).h(px(at[3])),
                );
            }
        }
        for (i, sp) in self.doc.shapes.iter().enumerate() {
            let oy = self.page_top(sp.page);
            // 模型は mm、画面は px。図形の見た目は px で作るので直します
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
            let (x, y) = (sp.x_mm * pxmm, (sp.y_mm + oy) * pxmm);
            let (w, h) = (sp.w_mm * pxmm, sp.h_mm * pxmm);
            let pd = pad / PX_PER_MM * pxmm;
            // In the page pictures the shape is already drawn; its frame stays
            if !pics {
                paper = paper.child(
                    gpui::img(src)
                        .absolute()
                        .left(px(x - pd))
                        .top(px(y - pd))
                        .w(px(w + pd * 2.0))
                        .h(px(h + pd * 2.0)),
                );
            }
            // 選んでいる図形には枠を出します。Ctrl+クリックで足した図形も
            // 同じ枠で、主(最後に押した図形)だけ太くします
            let picked = self.shape_pick.contains(&i);
            if self.shape_sel == Some(i) || picked {
                let frame = div()
                    .absolute()
                    .left(px(x - 2.0))
                    .top(px(y - 2.0))
                    .w(px(w + 4.0))
                    .h(px(h + 4.0))
                    .border_color(crate::dk::lc(0x1B6E3C));
                paper = paper.child(if self.shape_sel == Some(i) {
                    frame.border_2()
                } else {
                    frame.border_1()
                });
            }
        }

        // **The header or the footer is edited where it stands on the page**, as in Euro-Office
        // (no panel over the page): a dashed line under the header (over the footer) on every
        // page, a small label at its left end in the margin, and the caret in the text. The
        // body shows no caret then, because the typing goes to the header or the footer
        // The header and the footer of a page are drawn faint while they are not edited, as in
        // Euro-Office. A page picture cannot be drawn faint, so a white veil of 55% goes over
        // each band that holds text
        if pics && self.hf_open().is_none() {
            let pages = if self.sheets() || !self.page_lefts.is_empty() { self.page_tops.len() } else { 1 };
            for k in 0..pages {
                let (page_left_mm, top, q) = self.page_corner(k);
                if self.sheets() && (top < mi_ue - 0.01 || top >= mi_sita) {
                    continue;
                }
                let (band_top, band_bottom) = self.hf_band(k);
                let veil = |y0: f32, y1: f32| div().absolute().left(px(page_left_mm * pxmm)).top(px(y0 * pxmm))
                    .w(px(q.width_mm * pxmm)).h(px(((y1 - y0) * pxmm).max(0.0)))
                    .bg(gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 0.55 });
                if self.header_lines.get(k).is_some_and(|l| !l.is_empty()) {
                    paper = paper.child(veil(top, top + band_top));
                }
                if self.footer_lines.get(k).is_some_and(|l| !l.is_empty()) {
                    paper = paper.child(veil(top + band_bottom, top + q.height_mm));
                }
            }
        }
        if let Some(footer) = self.hf_open() {
            // (The spread is one long sheet, but its pages have corners of their own)
            let pages = if self.sheets() || !self.page_lefts.is_empty() { self.page_tops.len() } else { 1 };
            for k in 0..pages {
                let (page_left_mm, top, q) = self.page_corner(k);
                if self.sheets() && (top < mi_ue - 0.01 || top >= mi_sita) {
                    continue;
                }
                let (band_top, band_bottom) = self.hf_band(k);
                let y = (top + if footer { band_bottom } else { band_top }) * pxmm;
                // The left edge of the page: the right page of a spread stands to the right
                let page_left = page_left_mm * pxmm;
                // The rest of the page is shown at 40% as Euro-Office draws it. A page picture
                // cannot be drawn faint, so a white veil of 60% goes over the part that is not edited
                if pics {
                    let (y0, y1) = if footer { (top * pxmm, y) } else { (y, (top + q.height_mm) * pxmm) };
                    paper = paper.child(div().absolute().left(px(page_left)).top(px(y0))
                        .w(px(q.width_mm * pxmm)).h(px((y1 - y0).max(0.0)))
                        .bg(gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 0.6 }));
                }
                // Dashes of 6px with gaps of 3px, in the grey of the ruler's outline, as Euro-Office
                // draws the line
                let mut dx = 0.0f32;
                let full = q.width_mm * pxmm;
                while dx < full {
                    paper = paper.child(div().absolute().left(px(page_left + dx)).top(px(y))
                        .w(px(6.0f32.min(full - dx))).h(px(1.0)).bg(rgb(0xCBCBCB)));
                    dx += 9.0;
                }
                // The label is a box with a grey fill and an outline, 2mm from the page's left
                // edge, hanging from the line of a header and standing on the line of a footer.
                // Euro-Office's measures about 69 x 25 px with 12 px text in the interface face
                // and 11 px of room on each side, whatever the zoom is. The box is always drawn
                // in this one place, also when it is longer than the margin and so covers the
                // first letters of the body, as Euro-Office does
                let h = 25.0;
                let label = self.hf_label(footer, k);
                let left = page_left + 2.0 * pxmm;
                let below = !footer;
                paper = paper.child(div().absolute().left(px(left))
                    .top(px(if below { y } else { y - h }))
                    .h(px(h)).px(px(11.0)).bg(rgb(0xE1E1E1)).border_1().border_color(rgb(0xCBCBCB))
                    .text_size(px(11.0)).text_color(rgb(0x000000)).whitespace_nowrap()
                    .flex().items_center()
                    .child(SharedString::from(label)));
            }
        }
        // The caret in the header, the footer or the note being edited
        if let Some((x, y, pt)) = self.hf_caret().filter(|_| self.caret_on) {
            let sz = pt * 96.0 / 72.0 * self.zoom;
            let left = self.page_corner(self.hf_page.min(self.page_offsets.len().max(1) - 1)).2.margin_mm;
            paper = paper.child(div().absolute()
                .left(px((left + x) * pxmm))
                .top(px(y * pxmm - sz * if pics { CARET_TOP_PIC } else { CARET_TOP }))
                .w(px(1.5)).h(px(sz * if pics { CARET_H_PIC } else { CARET_H }))
                .bg(crate::dk::lc(0x165E83)));
        }
        // The drawing that stands on a paragraph and is selected: a frame with handles. While
        // it is held the frame is where it would be put, and its old place stays as a thin line
        if let Some(b) = self.selection_box().filter(|b| !matches!(b.kind, paper::BoxKind::HeadFoot(f, _) if self.hf_open() != Some(f))) {
            let b = &b;
            let here = self.drawing_rect(b);
            let held = self.draw_drag.as_ref().filter(|d| (d.kind, d.index) == (b.kind, b.index));
            let rect = held.map_or(here, |d| self.drawing_drag_rect(d));
            // Euro-Office draws a 1 px grey (#939393) frame and 9 px white squares with a grey
            // border (the tracking overlay of sdkjs); there is no rotation handle because the
            // model cannot rotate a picture
            let grey = crate::dk::lc(0x939393);
            let edge = |r: [f32; 4], wide: bool| {
                let f = div()
                    .absolute()
                    .left(px(r[0] * pxmm))
                    .top(px(r[1] * pxmm))
                    .w(px(r[2] * pxmm))
                    .h(px(r[3] * pxmm))
                    .border_1()
                    .border_color(grey);
                if wide { f } else { f.opacity(0.6) }
            };
            if held.is_some() {
                paper = paper.child(edge(here, false));
            }
            paper = paper.child(edge(rect, true));
            for (hx, hy) in Self::handle_points(rect) {
                let half = 4.5;
                paper = paper.child(
                    div()
                        .absolute()
                        .left(px(hx * pxmm - half))
                        .top(px(hy * pxmm - half))
                        .w(px(half * 2.0))
                        .h(px(half * 2.0))
                        .bg(crate::dk::lc(0xFFFFFF))
                        .border_1()
                        .border_color(grey),
                );
            }
        }

        // The line of a table that is dragged
        if let Some(d) = self.table_drag {
            let line = div().absolute().bg(crate::dk::lc(0x7F7F7F));
            match d.spot {
                tablemouse::Spot::Col { .. } => {
                    let left = self.left_at(self.scroll_mm);
                    paper = paper.child(line.left(px((d.now + left) * pxmm)).top_0().w(px(1.0)).h_full());
                }
                tablemouse::Spot::Row { .. } => paper = paper.child(line.left_0().top(px(d.now * pxmm)).h(px(1.0)).w_full()),
                _ => {}
            }
        }

        // The outline of the shape that is being drawn
        if let Some((_, x0, y0, x1, y1, oy)) = self.shape_draw_rect {
            paper = paper.child(
                div().absolute().left(px(x0.min(x1) * pxmm)).top(px((y0.min(y1) + oy) * pxmm))
                    .w(px((x1 - x0).abs() * pxmm)).h(px((y1 - y0).abs() * pxmm))
                    .border_1().border_color(crate::dk::lc(0x165E83)),
            );
        }

        // 手描きの線。gpui の Path は「塗り」なので、折れ線を
        // 幅のある四角形の連なりとして塗る(画面も紙も同じ座標)
        {
            let mut strokes: Vec<(bool, Vec<(f32, f32)>)> = Vec::new();
            // Strokes already made are in the page pictures when those are drawn; only the one being
            // drawn is put over them
            let in_pictures = self.pictures_on() && self.pic_leaves.is_some();
            let made: &[typeset::Stroke] = if in_pictures { &[] } else { &self.doc.ink };
            for st in made.iter().chain(self.ink_cur.iter()) {
                let oy = self.page_top(st.page);
                strokes.push((
                    st.highlighter,
                    st.points.iter().map(|(x, y)| (x * pxmm, (y + oy) * pxmm)).collect(),
                ));
            }
            if !strokes.is_empty() {
                let pxmm2 = pxmm;
                paper = paper.child(
                    gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
                        for (hl, pts) in &strokes {
                            let w_px = if *hl { 3.0 } else { 0.45 } * pxmm2;
                            let color = if *hl {
                                gpui::Rgba { r: 1.0, g: 0.9, b: 0.35, a: 0.35 }
                            } else {
                                gpui::Rgba { r: 0.11, g: 0.23, b: 0.32, a: 1.0 }
                            };
                            let o = bounds.origin;
                            let mut path: Option<gpui::Path<gpui::Pixels>> = None;
                            for seg in pts.windows(2) {
                                let (x1, y1) = seg[0];
                                let (x2, y2) = seg[1];
                                let (dx, dy) = (x2 - x1, y2 - y1);
                                let len = (dx * dx + dy * dy).sqrt().max(0.01);
                                let (nx, ny) = (-dy / len * w_px / 2.0, dx / len * w_px / 2.0);
                                let a = gpui::point(o.x + px(x1 + nx), o.y + px(y1 + ny));
                                let b = gpui::point(o.x + px(x2 + nx), o.y + px(y2 + ny));
                                let c = gpui::point(o.x + px(x2 - nx), o.y + px(y2 - ny));
                                let d = gpui::point(o.x + px(x1 - nx), o.y + px(y1 - ny));
                                let p = path.get_or_insert_with(|| gpui::Path::new(a));
                                p.move_to(a);
                                p.line_to(b);
                                p.line_to(c);
                                p.line_to(d);
                            }
                            if let Some(p) = path {
                                window.paint_path(p, color);
                            }
                        }
                    })
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .size_full(),
                );
            }
        }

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
                        let folder_card = self.folder_notice().map(|d| {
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
    fn screen_face(&self, name: Option<&str>, bold: bool, italic: bool) -> (SharedString, gpui::FontWeight) {
        let futosa = |w: u16| gpui::FontWeight(w as f32);
        match name.and_then(|n| typeset::font::screen_face(n, bold, italic)) {
            // A family with no bold face of its own still has to look bold:
            // the window system thickens the outline, as it did before the
            // weight was asked for
            Some((kazoku, omosa)) => {
                let omosa = if bold { omosa.max(700) } else { omosa };
                (SharedString::from(kazoku.to_string()), futosa(omosa))
            }
            None => {
                let kazoku = name
                    .map(|n| SharedString::from(typeset::font::plain_name(n).to_string()))
                    .unwrap_or_else(|| self.font_name.clone());
                let omosa = if bold { gpui::FontWeight::BOLD } else { gpui::FontWeight::NORMAL };
                (kazoku, omosa)
            }
        }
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
    fn yosomono_imgs(
        &self,
        pxmm: f32,
        with_text: bool,
    ) -> Vec<(std::sync::Arc<gpui::Image>, [f32; 4], i32)> {
        let mut out = Vec::new();
        for sp in &self.yosomono {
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
        cx: &mut App,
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
                w.hirosa = None;
                w.oshita = None;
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
                            w.oshita = Some(w.ten_ima());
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
                    let koko = w.ten_at(f32::from(rel.x), f32::from(rel.y));
                    w.hirosa = match (w.oshita, koko) {
                        (Some(a), Some(b)) => Some((a, b)),
                        _ => None,
                    };
                    if !w.hirosa_mazaru() {
                        w.hirosa = None;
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
                    if w.painter.is_some() && (w.hirosa.is_some() || w.ed.has_selection()) {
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
pub(crate) fn tsuranari_no_owari(cells: &[typeset::Cell], i: usize) -> usize {
    let c0 = &cells[i];
    let jibun = |c: &typeset::Cell| c.fmt.spacing_pt != 0.0 || (c.fmt.w_pct != 0.0 && c.fmt.w_pct != 100.0);
    if jibun(c0) {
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
                if this.hirosa.is_none() {
                    return;
                }
                let k = &e.keystroke;
                let mods = k.modifiers.platform || k.modifiers.control;
                let own_action = matches!(k.key.as_str(), "backspace" | "delete")
                    || (mods && matches!(k.key.as_str(), "c" | "x"));
                let shushoku = matches!(k.key.as_str(), "shift" | "control" | "alt" | "platform" | "function" | "cmd" | "ctrl");
                if own_action || shushoku {
                    return;
                }
                let utsu = !mods && (k.key_char.as_deref().is_some_and(|c| !c.is_empty()) || k.key == "enter");
                if utsu {
                    this.hirosa_kaeru();
                } else {
                    this.hirosa = None;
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

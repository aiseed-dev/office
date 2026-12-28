//! The parts above the page: the ribbon, the tabs of files, documents and sections, and the File page

use crate::*;
use crate::view::*;

impl Writer {
    /// The top of the window: the title row, the tabs and the buttons of the open tab
    pub(crate) fn view_ribbon(&mut self, part: bool, part_ribbon: bool, chrome: ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> gpui::Div {
        let th_tab_on_bg = chrome.header_bg;
        let th_tab_on_fg = chrome.text;
        let th_gray_fg = chrome.text3;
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
        bar
    }

    /// The tabs of the open files
    pub(crate) fn view_files_bar(&self, chrome: ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let th_cmd_border = chrome.divider;
        let th_status = chrome.text2;
        let th_top_bg = chrome.header_bg;
        let th_top_fg = chrome.header_fg;
        let th_qa_hover = chrome.header_hover;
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
        files_bar
    }

    /// The tabs of the documents in one file
    pub(crate) fn view_docs_bar(&self, us: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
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
        docs_bar
    }

    /// The tabs of the sections
    pub(crate) fn view_papers_bar(&self, us: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        // ---- セクションのタブ(用紙が変わる所で区切る) ----
        //
        // Word の文書は節ごとに用紙を変えられます。向きが変わる所は必ず
        // 改頁なので、セクションの先頭はいつも頁の先頭です。文書は 1 つの
        // まま(`doc.blocks` は分けません)で、画面はそのうち 1 つの
        // セクションだけを見せます。1 つしか無い文書ではタブを出しません
        let groups = self.sections();
        let now_at = self.sect_view.min(groups.len().saturating_sub(1));
        let papers_bar = (groups.len() > 1).then(|| {
            let mut bar = div().flex().flex_row().items_center().gap_1()
                .px_3().py_1().bg(crate::dk::lc(0xF1F3F5))
                .border_t_1().border_color(crate::dk::lc(0xD5DBE0));
            for (gi, (first, _last)) in groups.iter().copied().enumerate() {
                let on = gi == now_at;
                let horizontal = self
                    .page_papers
                    .get(first)
                    .is_some_and(|q| q.width_mm > q.height_mm);
                let direction = if horizontal { ui::t!("orient_landscape") } else { ui::t!("orient_portrait") };
                // Count the tabs, do not print the pages they hold. A page
                // number moves as soon as the text above it changes, so a tab
                // named after one renames itself while you edit (2026-09-22).
                let the_name = format!("{} {direction}", ui::tf!("section_n", gi + 1));
                bar = bar.child(div()
                    .id(SharedString::from(format!("paper{gi}")))
                    .px_3().py_1().rounded_sm().cursor_pointer()
                    .bg(if on { crate::dk::lc(0xFFFFFF) } else { crate::dk::lc(0xEFF2F4) })
                    .border_1().border_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xD5DBE0) })
                    .text_size(px(us * 11.5))
                    .text_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0x4A5560) })
                    .child(SharedString::from(the_name))
                    .on_click(cx.listener(move |t, _, _, cx| { t.show_section(gi); cx.notify() })));
            }
            bar
        });
        papers_bar
    }

    /// The File page, where the window of the app does not draw it
    pub(crate) fn view_file_page(&mut self, chrome: ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let me: Entity<Writer> = cx.entity();
        let th_gray_fg = chrome.text3;
        let th_top_fg = chrome.header_fg;
        let th_qa_hover = chrome.header_hover;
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
        filepage
    }
}

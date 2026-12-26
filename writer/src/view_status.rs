//! The status bar of the document window

use crate::*;
use crate::view::*;

impl Writer {
    /// The row at the bottom: the page, the counts, the message, the view and the zoom
    pub(crate) fn view_status_bar(&self, chrome: ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> gpui::Div {
        let th_cmd_bg = chrome.toolbar;
        let th_status = chrome.text2;
        let th_qa_hover = chrome.header_hover;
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
        statusbar
    }
}

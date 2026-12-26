//! The boxes that stand over the page: search, watermark, bookmarks, history, chat

use crate::*;

impl Writer {
    /// Find and replace
    pub(crate) fn find_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.find_open || (self.nav_open && self.nav_tab == 2) {
            None
        } else {
            let field = |label: &str, ed: &Editor, active: bool| {
                // caret は | で見せる(専用の入力部品を作らない割り切り)
                let mut s = ed.text().to_string();
                let cur = ed.cursor().min(s.len());
                if active {
                    s.insert(cur, '|');
                }
                div().flex().flex_row().items_center().gap_2()
                    .child(div().w(px(us * 64.0)).text_size(px(us * 11.5))
                        .text_color(crate::dk::lc(0x66707A)).child(SharedString::from(label.to_string())))
                    .child(div().flex_1().px_2().py_1().rounded_sm()
                        .border_1()
                        .border_color(if active { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xC6CDD3) })
                        .bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(s)))
            };
            let btn = |id: &str, label: &str| {
                div().id(SharedString::from(id.to_string()))
                    .px_2p5().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                    .text_size(px(us * 11.5)).cursor_pointer()
                    .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                    .child(SharedString::from(label.to_string()))
            };
            // 範囲の選び。**選んでいる物は塗る**(押せる物と見分けが付くように)
            let range_button = |id: &'static str, label: &str, on: bool| {
                div().id(id)
                    .px_2p5().py_0p5().rounded_sm()
                    .border_1()
                    .border_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xC6CDD3) })
                    .bg(if on { crate::dk::lc(0xCFE6D8) } else { crate::dk::lc(0xFFFFFF) })
                    .text_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0x66707A) })
                    .text_size(px(us * 11.0)).cursor_pointer()
                    .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                    .child(SharedString::from(label.to_string()))
            };
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 430.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(field(ui::t!("find"), &self.find_ed, self.find_field == 0)
                    .id("find-f").cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| { this.find_field = 0; cx.notify() })))
                .child(field(ui::t!("replace_2"), &self.repl_ed, self.find_field == 1)
                    .id("find-r").cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| { this.find_field = 1; cx.notify() })))
                // **探す範囲**(2026-08-20 発注者「検索には3種類必要です」)。
                // この文書 / このファイル / フォルダ。**「シート」とは呼ばない** —
                // 文章の画面の言葉は「文書」です
                .child(div().flex().flex_row().items_center().gap_2()
                    .child(div().text_size(px(us * 11.0)).text_color(crate::dk::lc(0x66707A))
                        .child(ui::t!("search")))
                    .child(range_button("sc-doc", ui::t!("document_5"), !self.find_file)
                        .on_click(cx.listener(|t, _, _, cx| { t.find_file = false; cx.notify() })))
                    .child(range_button("sc-file", ui::t!("file_2"), self.find_file)
                        .on_click(cx.listener(|t, _, _, cx| { t.find_file = true; cx.notify() })))
                    .child(range_button("sc-dir", ui::t!("folder_3"), false)
                        .on_click(cx.listener(|t, _, _, cx| {
                            // フォルダ全体はファイルのページの「フォルダから探す」
                            t.tab = 0;
                            t.file_view = 2;
                            cx.notify()
                        }))))
                .child(div().flex().flex_row().gap_2()
                    .child(btn("f-next", ui::t!("next_enter"))
                        .on_click(cx.listener(|this, _, _, cx| { this.find_next(); cx.notify() })))
                    .child(btn("f-one", ui::t!("replace"))
                        .on_click(cx.listener(|this, _, _, cx| { this.replace_current(); cx.notify() })))
                    .child(btn("f-all", ui::t!("replace_all"))
                        .on_click(cx.listener(|this, _, _, cx| { this.replace_all(); cx.notify() })))
                    .child(div().flex_1())
                    .child(btn("f-close", ui::t!("close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.find_open = false; cx.notify()
                        })))))
        }
    }

    /// The watermark
    pub(crate) fn wm_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.wm_edit {
            None
        } else {
            let mut t = self.wm_ed.text().to_string();
            let cur = self.wm_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("watermark_close_empty_remove")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x165E83)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t)))
                .child(div().flex().flex_row()
                    .child(div().flex_1())
                    .child(div().id("wm-close").px_2p5().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x165E83)).text_color(crate::dk::lc(0x165E83))
                        .text_size(px(us * 11.5)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                        .child(ui::t!("close_esc"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.wm_edit = false;
                            this.status = "".into();
                            cx.notify()
                        })))))
        }
    }

    /// A new style of an AsciiDoc document
    pub(crate) fn style_new_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        self.style_new.as_ref().map(|d| {
            let mut t = self.style_ed.text().to_string();
            let cur = self.style_ed.cursor().min(t.len());
            t.insert(cur, '|');
            let renaming = !d.name.is_empty();
            // 何を掛けるのかを人の言葉で1行に
            let mut what: Vec<String> = Vec::new();
            if let Some(s) = d.size_pt {
                what.push(ui::tf!("size_pt_2", s.to_string()).to_string());
            }
            if let Some(f) = &d.font {
                what.push(ui::tf!("typeface", f.clone()).to_string());
            }
            if d.bold {
                what.push(ui::t!("bold").to_string());
            }
            if d.italic {
                what.push(ui::t!("italic").to_string());
            }
            if d.underline {
                what.push(ui::t!("underline").to_string());
            }
            if let Some(c) = &d.color {
                what.push(ui::tf!("colour", c.clone()).to_string());
            }
            if let Some(c) = &d.shade {
                what.push(ui::tf!("shading_2", c.clone()).to_string());
            }
            div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 400.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    // 名前があれば「名前を変える」の途中。無ければ新設
                    .child(SharedString::from(if renaming {
                        ui::tf!("rename_style_give_new_name", d.name.clone()).to_string()
                    } else {
                        ui::t!("new_style_give_look").to_string()
                    })))
                .child(div().text_size(px(us * 11.0)).text_color(crate::dk::lc(0x66707A))
                    .child(SharedString::from(if renaming {
                        String::new()
                    } else {
                        ui::tf!("what_applies", what.join("・")).to_string()
                    })))
                .child(div().flex().flex_row().gap_2().items_center()
                    .child(div().flex_1().px_2().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(t)))
                    .child(div().id("style-ok").px_2p5().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                        .text_size(px(us * 11.5)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                        .child(ui::t!("confirm_enter"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.style_commit();
                            cx.notify()
                        }))))
                .child(div().text_size(px(us * 11.0)).text_color(crate::dk::lc(0x66707A))
                    .child(if renaming { "" } else { ui::t!("existing_name_replaced_goes") }))
        })
    }

    /// The bookmarks: a name to type and the list
    pub(crate) fn bm_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.bm_open {
            None
        } else {
            let mut t = self.bm_ed.text().to_string();
            let cur = self.bm_ed.cursor().min(t.len());
            t.insert(cur, '|');
            // The list: the name and the byte where the bookmark starts
            let mut items: Vec<(String, usize)> = Vec::new();
            let mut at = 0usize;
            for p in self.doc.paragraphs() {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                for m in p.bookmarks.iter().filter(|m| m.start && m.is_bookmark()) {
                    let pos = if m.place == typeset::MarkPlace::After { at + len + 1 } else { at + m.off.min(len) };
                    items.push((m.name.clone(), pos));
                }
                at += len + 1;
            }
            let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 340.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("bookmarks_type_name_add_click")))
                .child(div().flex().flex_row().gap_2().items_center()
                    .child(div().flex_1().px_2().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(t)))
                    .child(div().id("bm-add").px_2p5().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                        .text_size(px(us * 11.5)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                        .child(ui::t!("add_enter"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.bm_add();
                            cx.notify()
                        }))));
            if items.is_empty() {
                d = d.child(div().text_size(px(us * 11.5)).text_color(crate::dk::lc(0x66707A))
                    .child(ui::t!("no_bookmarks_yet")));
            }
            for (i, (name, b0)) in items.into_iter().enumerate() {
                let name2 = name.clone();
                d = d.child(div().flex().flex_row().items_center().gap_2()
                    .child(div()
                        .id(SharedString::from(format!("bm-{i}")))
                        .flex_1().px_2().py_0p5().rounded_sm()
                        .text_size(px(us * 12.5)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                        .child(SharedString::from(name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.switch_target(Target::Body);
                            this.ed.move_to(b0, false);
                            this.follow_caret();
                            this.status = ui::tf!("jumped_bookmark", name).into();
                            cx.notify()
                        })))
                    .child(div()
                        .id(SharedString::from(format!("bmx-{i}")))
                        .px_1p5().py_0p5().rounded_sm()
                        .text_size(px(us * 11.5)).text_color(crate::dk::lc(0x9AA5AE)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xF6E5E2)).text_color(crate::dk::lc(0xC0392B)))
                        .child("✕")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.doc.remove_bookmark(&name2);
                            this.dirty = true;
                            this.status = ui::t!("bookmark_removed").into();
                            cx.notify()
                        }))));
            }
            Some(d)
        }
    }

    /// The version history
    pub(crate) fn hist_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.hist_open {
            None
        } else {
            let items = self.versions();
            let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("version_history_copy_per")));
            if items.is_empty() {
                d = d.child(div().text_size(px(us * 11.5)).text_color(crate::dk::lc(0x66707A))
                    .child(ui::t!("no_copies_yet_overwrite")));
            }
            for (i, (disp, q)) in items.into_iter().enumerate() {
                d = d.child(div()
                    .id(SharedString::from(format!("hist-{i}")))
                    .px_2().py_0p5().rounded_sm()
                    .text_size(px(us * 12.5)).cursor_pointer()
                    .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                    .child(SharedString::from(disp))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_version(&q);
                        cx.notify()
                    })));
            }
            Some(d)
        }
    }

    /// The chat: the last lines and a box
    pub(crate) fn chat_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.chat_open {
            None
        } else {
            let mut t = self.chat_ed.text().to_string();
            let cur = self.chat_ed.cursor().min(t.len());
            t.insert(cur, '|');
            let lines = self.chat_lines();
            let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 420.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("chat_message_file_next")));
            if lines.is_empty() {
                d = d.child(div().text_size(px(us * 11.5)).text_color(crate::dk::lc(0x66707A))
                    .child(ui::t!("no_messages_yet")));
            }
            for l in lines {
                d = d.child(div().text_size(px(us * 12.0))
                    .whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(l)));
            }
            d = d.child(div().flex().flex_row().gap_2().items_center()
                .child(div().flex_1().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t)))
                .child(div().id("chat-send").px_2p5().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                    .text_size(px(us * 11.5)).cursor_pointer()
                    .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                    .child(ui::t!("send_enter"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chat_send();
                        cx.notify()
                    }))));
            Some(d)
        }
    }

    /// The password of a protected file
    pub(crate) fn pw_panel(&self) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.pw_open {
            None
        } else {
            let text = self.pw_ed.text();
            let before = text[..self.pw_ed.cursor().min(text.len())].chars().count();
            let total = text.chars().count();
            let masked = format!(
                "{}|{}",
                "●".repeat(before),
                "●".repeat(total - before)
            );
            let title = if self.pw_unprotect { ui::t!("unprotect_document") } else { ui::t!("password_document_encrypted") };
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 380.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(SharedString::from(title.to_string())))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(masked)))
                .child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0x66707A))
                    .child(if self.pw_unprotect { self.status.clone() } else { SharedString::from(ui::t!("scheme_ecma_376_agile").to_string()) })))
        }
    }

    /// The address of a page to open
    pub(crate) fn url_panel(&self) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.url_open {
            None
        } else {
            let mut t = self.url_ed.text().to_string();
            let cur = self.url_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 460.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("open_url_enter_fetches")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t))))
        }
    }

    /// The fields of a form of an HTML page
    pub(crate) fn fm_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.fm_open || self.html_forms.is_empty() {
            None
        } else {
            let fm = self.html_forms[0].clone();
            let mut d = div().absolute().occlude().right(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 340.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("fill_click_field_type")));
            for (i, f) in fm.fields.iter().enumerate() {
                if f.hidden {
                    continue;
                }
                let editing = self.fm_field == Some(i);
                let shown = if editing {
                    let mut t = self.fm_ed.text().to_string();
                    let cur = self.fm_ed.cursor().min(t.len());
                    t.insert(cur, '|');
                    t
                } else {
                    f.value.clone()
                };
                let hint = if f.options.is_empty() {
                    String::new()
                } else {
                    format!("({})", f.options.join(" / "))
                };
                let val = f.value.clone();
                d = d.child(div().flex().flex_row().items_center().gap_2()
                    .child(div().w(px(us * 90.0)).text_size(px(us * 11.5))
                        .text_color(crate::dk::lc(0x66707A))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(format!("{}{hint}", f.name))))
                    .child(div()
                        .id(SharedString::from(format!("fm-{i}")))
                        .flex_1().px_2().py_0p5().rounded_sm()
                        .border_1()
                        .border_color(if editing { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xC6CDD3) })
                        .bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5)).cursor_pointer()
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(shown))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.fm_ed = Editor::new(&val);
                            this.fm_field = Some(i);
                            cx.notify()
                        }))));
            }
            d = d.child(div().flex().flex_row().gap_2()
                .child(div().id("fm-send").px_3().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                    .text_size(px(us * 12.0)).cursor_pointer()
                    .hover(|st| st.bg(crate::dk::lc(0xEAF5EE)))
                    .child(ui::tf!("submit", fm.method.to_uppercase(), fm.action))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fm_submit(cx);
                        cx.notify()
                    }))));
            Some(d)
        }
    }
}

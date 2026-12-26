//! The small boxes: links, choices, ruby, equations, cross-references, table size

use crate::*;

impl Writer {
    /// The links of an HTML page
    pub(crate) fn lk_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.lk_open || self.html_links.is_empty() {
            None
        } else {
            let mut d = div().absolute().occlude().right(px(us * 16.0)).bottom(px(us * 8.0)).w(px(us * 340.0))
                .max_h(px(us * 300.0)).overflow_hidden()
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_1()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(SharedString::from(ui::tf!("links_click_follow_esc", self.html_links.len()))));
            for (i, (href, text)) in self.html_links.iter().take(16).enumerate() {
                let href2 = href.clone();
                d = d.child(div()
                    .id(SharedString::from(format!("lk-{i}")))
                    .px_2().py_0p5().rounded_sm().cursor_pointer()
                    .text_size(px(us * 12.0)).text_color(crate::dk::lc(0x165E83))
                    .whitespace_nowrap().overflow_hidden()
                    .hover(|st| st.bg(crate::dk::lc(0xEAF2F7)))
                    .child(SharedString::from(text.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.follow_link(href2.clone(), cx);
                        cx.notify()
                    })));
            }
            if self.html_links.len() > 16 {
                d = d.child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0x66707A))
                    .child(SharedString::from(ui::tf!("more_not_shown", self.html_links.len() - 16))));
            }
            Some(d)
        }
    }

    /// The choices of a form field
    pub(crate) fn sd_panel(&self) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.sd_open {
            None
        } else {
            let mut t = self.sd_ed.text().to_string();
            let cur = self.sd_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 400.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(SharedString::from(if self.sd_naming {
                        ui::t!("field_name_type_press").to_string()
                    } else {
                        ui::tf!("choices_comma_separated_enter", self.sd_kind.label())
                    })))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t))))
        }
    }

    /// The reading of a word (ruby)
    pub(crate) fn rb_panel(&self) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.rb_open {
            None
        } else {
            let mut t = self.rb_ed.text().to_string();
            let cur = self.rb_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("ruby_type_reading_press_enter")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t))))
        }
    }

    /// An equation, typed as LaTeX
    pub(crate) fn eq_panel(&self) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.eq_open {
            None
        } else {
            let mut t = self.eq_ed.text().to_string();
            let cur = self.eq_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 460.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("equation_type_latex_press")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t)))
                .child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0x60707C))
                    .child(ui::t!("e_g_frac_sqrt"))))
        }
    }

    /// The cross-references
    pub(crate) fn xr_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.xr_open {
            None
        } else {
            let names: Vec<String> = self.doc.bookmark_names();
            let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().flex().flex_row().items_center()
                    .child(div().flex_1().text_size(px(us * 11.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(crate::dk::lc(0x165E83))
                        .child(ui::t!("cross_reference_insert_bookmarks")))
                    .child(div().id("xr-refresh").px_2().py_0p5().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                        .text_size(px(us * 11.0)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                        .child(ui::t!("update_references"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_refs();
                            cx.notify()
                        }))));
            if names.is_empty() {
                d = d.child(div().text_size(px(us * 11.5)).text_color(crate::dk::lc(0x66707A))
                    .child(ui::t!("no_bookmarks_add_them")));
            }
            for (i, name) in names.into_iter().enumerate() {
                let n1 = name.clone();
                let n2 = name.clone();
                d = d.child(div().flex().flex_row().items_center().gap_2()
                    .child(div().flex_1().text_size(px(us * 12.5))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(name)))
                    .child(div().id(SharedString::from(format!("xrt-{i}")))
                        .px_2().py_0p5().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x165E83)).text_color(crate::dk::lc(0x165E83))
                        .text_size(px(us * 11.0)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                        .child(ui::t!("character"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.insert_ref(&n1, false);
                            cx.notify()
                        })))
                    .child(div().id(SharedString::from(format!("xrp-{i}")))
                        .px_2().py_0p5().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x165E83)).text_color(crate::dk::lc(0x165E83))
                        .text_size(px(us * 11.0)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                        .child(ui::t!("page_2"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.insert_ref(&n2, true);
                            cx.notify()
                        }))));
            }
            Some(d)
        }
    }

    /// The box to make, rename or delete a file of the folder panel
    pub(crate) fn fl_panel(&self) -> Option<gpui::Div> {
        let us = self.ui_scale;
        match &self.fl_job {
            None => None,
            Some(job) => {
                use crate::FlJob as J;
                let erase_at = matches!(job, J::Delete(_));
                let heading = match job {
                    J::NewFolder => ui::t!("name_new_folder_type").to_string(),
                    J::NewDoc => ui::t!("name_new_document_type").to_string(),
                    J::Rename(_) => ui::t!("new_name_type_press").to_string(),
                    J::Delete(p) => ui::tf!("delete_enter_delete_esc_cancel",
                        p.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string(),
                    J::Footnote(_) => ui::t!("footnote_type_note_press_enter").to_string(),
                };
                let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 400.0))
                    .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                    .border_1().border_color(crate::dk::lc(0xC6CDD3))
                    .flex().flex_col().gap_2()
                    .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(crate::dk::lc(0x165E83))
                        .child(SharedString::from(heading)));
                if !erase_at {
                    let mut t = self.fl_ed.text().to_string();
                    let cur = self.fl_ed.cursor().min(t.len());
                    t.insert(cur, '|');
                    d = d.child(div().px_2().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(t)));
                } else {
                    // **ごみ箱には入りません。** そう書いておきます
                    d = d.child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0xB00020))
                        .child(ui::t!("not_go_trash_cannot")));
                }
                Some(d)
            }
        }
    }

    /// The size of a table to insert
    pub(crate) fn tbl_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if self.open_list == Some("instable") {
            Some(self.table_picker(cx))
        } else if !self.tbl_open {
            None
        } else {
            let mut t = self.tbl_ed.text().to_string();
            let cur = self.tbl_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("table_size_type_rows_columns")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t)))
                .child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0x5A6672))
                    .child(ui::t!("table_spans_text_width"))))
        }
    }

    /// The list of the standard faces of this computer
    pub(crate) fn user_font_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        self
            .open_list
            .filter(|k| {
                k.starts_with("sp-") || matches!(
                    *k,
                    "user-font" | "img-align" | "img-wrapping" | "prot-doc" | "pagebreak" | "casemenu" | "hf-menu" | "pagemargins" | "pageorient" | "insimage" | "pagenum" | "add-text"
                        | "pagesize" | "columns" | "hyphenation" | "line-numbers" | "insshape" | "insshape-2" | "toc"
                        | "review-accept" | "review-reject"
                        | "review-view"
                )
            })
            .map(|k| self.draw_list(k, cx))
    }

    /// What the proofreading found
    pub(crate) fn proof_panel(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if self.proof.is_empty() && self.proof_msg.is_empty() {
            None
        } else {
            // The panel stands in a column that spans the pane, so that it shrinks with a
            // narrow pane (the text beside the pages of an .adoc) and scrolls when its
            // list is taller than the pane, instead of being cut off at the edges
            let mut d = div().id("proof-panel").flex_shrink(1.0).min_w(px(0.0)).max_h_full().overflow_y_scroll()
                .w(px(us * 300.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xFFFFFF))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                       .text_color(crate::dk::lc(0x165E83))
                       .child(SharedString::from(ui::tf!("proofread", self.proof_msg))))
                .child(div().id("proof-close").absolute().top(px(us * 8.0)).right(px(us * 8.0)).w(px(us * 20.0)).h(px(us * 20.0))
                    .flex().items_center().justify_center().rounded_sm().text_size(px(us * 12.0)).cursor_pointer()
                    .text_color(crate::dk::lc(0x66707A)).hover(|s| s.bg(crate::dk::lc(0xEAF2F7))).child("✕")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.proof_close();
                        cx.notify()
                    })));
            for n in &self.proof {
                let tool = match n.source {
                    ui::check::Source::Dictionary => ui::t!("dictionary"),
                };
                let cand = if n.candidates.is_empty() {
                    ui::t!("no_suggestions").to_string()
                } else {
                    n.candidates.join(" / ")
                };
                d = d.child(div().mt_1p5().text_size(px(us * 11.5))
                    .child(SharedString::from(
                        ui::tf!("from_to_pair", n.found, cand, n.kind.label(), tool))));
            }
            Some(div().absolute().occlude().left(px(us * 16.0)).right(px(us * 16.0)).top(px(us * 16.0)).bottom(px(us * 16.0))
                .flex().flex_row().justify_end().items_end().child(d))
        }
    }
}

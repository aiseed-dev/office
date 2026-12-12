//! The left panel of the document as Euro-Office draws it (LeftMenu.js, SearchPanel.js,
//! Navigation.js, Comments.js): a strip of icons at the left edge (find, comments, headings, and
//! the agent as ours), and beside it the panel with its title and a close button. The search tab
//! is the search panel itself: the two fields, the number of results with the previous and next
//! buttons, Replace and Replace All, the two options and the list of the places found.

use crate::rpanel::Look;
use crate::*;

impl Writer {
    /// Opens the tab `tab` of the left panel (0 headings, 1 comments, 2 find, 3 agent). The keys of
    /// the keyboard go to the find field while the search tab is open
    pub(crate) fn lp_select(&mut self, tab: u8) {
        self.rp_commit();
        self.left_off = false;
        self.nav_open = true;
        self.nav_tab = tab;
        if tab == 2 {
            self.find_open = true;
            self.find_focus = true;
            self.find_field = 0;
            self.switch_target(Target::Body);
        } else {
            self.find_open = false;
        }
    }

    /// The strip of icons at the far left, always drawn as in Euro-Office (LeftMenu.js): find,
    /// comments, headings, and the agent as ours. A button is pressed while its panel is open and
    /// a second press closes the panel.
    pub(crate) fn lp_rail(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        let open = self.nav_open;
        let tab = self.nav_tab;
        let toggle = |t: &mut Self, which: u8| {
            if t.nav_open && t.nav_tab == which {
                t.nav_open = false;
                t.find_open = false;
            } else {
                t.lp_select(which);
            }
        };
        div().flex_none().w(px(us * 40.0)).h_full().flex().flex_col().items_center().gap(px(us * 10.0)).py(px(us * 12.0)).bg(c.pane)
            .child(self.rail_button(look, "nf-find", "rail-search", ui::t!("lp_find").to_string(), open && tab == 2, true)
                .on_click(cx.listener(move |t, _, _, cx| { toggle(t, 2); cx.notify() })))
            .child(self.rail_button(look, "nf-cmt", "rail-comments", ui::t!("lp_comments").to_string(), open && tab == 1, true)
                .on_click(cx.listener(move |t, _, _, cx| { toggle(t, 1); cx.notify() })))
            .child(self.rail_button(look, "nf-head", "rail-nav", ui::t!("lp_headings").to_string(), open && tab == 0, true)
                .on_click(cx.listener(move |t, _, _, cx| { toggle(t, 0); cx.notify() })))
            // Ours only: the agent
            .child(self.rail_button(look, "nf-ai", "ai-ask", ui::t!("ai").to_string(), open && tab == 3, true)
                .on_click(cx.listener(move |t, _, _, cx| { toggle(t, 3); cx.notify() })))
    }

    /// The left edge: the strip of icons and, when a panel is open, the panel beside it with its
    /// title and the close button (flat, with an edge on the right, as Euro-Office's)
    pub(crate) fn lp_frame(&self, cx: &mut Context<Self>, look: &Look, panel: Option<(&str, gpui::AnyElement)>) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        if self.left_off {
            return div();
        }
        let rail = self.lp_rail(cx, look);
        let Some((title, body)) = panel else {
            return div().flex_none().h_full().flex().flex_row().bg(c.pane).child(rail).border_r_1().border_color(c.divider);
        };
        let nav = self.nav_tab == 0;
        let mut head = div().flex_none().h(px(us * 45.0)).flex().flex_row().items_center().px(px(us * 12.0)).gap(px(us * 4.0))
            // Euro-Office draws a line under the header of the headings and comments panels
            .when(self.nav_tab <= 1, |d| d.border_b_1().border_color(c.border))
            .child(div().flex_1().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(SharedString::from(title.to_string())));
        let icon_btn = |id: &'static str, icon: &'static str, tip: String| {
            div().id(id).h(px(us * 24.0)).px(px(us * 4.0)).flex().flex_row().items_center().gap(px(us * 2.0)).rounded(px(us * 3.0))
                .cursor_pointer().hover(move |s| s.bg(c.hover))
                .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(tip.clone().into(), us)).into())
                .child(gpui::svg().path(SharedString::from(format!("icons/{icon}.svg"))).size(px(us * 18.0)).text_color(c.icon))
        };
        if self.nav_tab == 1 {
            // Euro-Office's comments panel has the add button in its header
            head = head.child(icon_btn("lp-add-comment-head", "ctx-comment-add", ui::t!("lp_add_comment_doc").to_string())
                .on_click(cx.listener(|t, _, _, cx| { t.run_cmd("comment", cx); cx.notify() })));
        }
        if nav {
            head = head.child(icon_btn("lp-nav-set", "nav-settings", ui::t!("nav_settings").to_string())
                .child(div().text_size(px(us * 8.0)).text_color(c.text2).child("\u{25BE}"))
                .on_click(cx.listener(|t, _, _, cx| { t.nav_menu = !t.nav_menu; cx.notify() })));
        }
        head = head.child(icon_btn("lp-close", "nav-close", if nav { ui::t!("nav_close").to_string() } else { ui::t!("close").to_string() })
            .on_click(cx.listener(|t, _, _, cx| {
                t.nav_open = false;
                t.find_open = false;
                t.nav_menu = false;
                cx.notify()
            })));
        let mut card = div().relative().flex_1().min_w(px(0.0)).h_full().flex().flex_col().bg(c.toolbar).border_l_1().border_color(c.divider)
            .child(head)
            .child(div().id("lp-card").flex_1().min_h(px(0.0)).overflow_y_scroll().px(px(us * if nav || self.nav_tab == 2 { 0.0 } else { 12.0 })).pb(px(us * 10.0)).child(body));
        if nav && self.nav_menu {
            card = card.child(self.lp_nav_menu(cx, look));
        }
        div().flex_none().w(px(us * 300.0)).h_full().flex().flex_row().bg(c.pane).border_r_1().border_color(c.divider)
            .child(rail)
            .child(card)
    }

    /// The menu of the headings settings (Navigation.js): expand all, collapse all, font size,
    /// wrap long headings
    fn lp_nav_menu(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        let item = |id: &'static str, label: &str, on: bool, cx: &mut Context<Self>| {
            div().id(id).h(px(us * 26.0)).px(px(us * 10.0)).flex().flex_row().items_center().gap(px(us * 6.0)).cursor_pointer()
                .hover(move |s| s.bg(c.hover)).text_size(px(us * 11.5)).text_color(c.text)
                .child(div().w(px(us * 12.0)).child(if on { "\u{2713}" } else { "" }))
                .child(SharedString::from(label.to_string()))
                .on_click(cx.listener(move |t, _, _, cx| {
                    match id {
                        "nm-expand" => t.nav_folded.clear(),
                        "nm-collapse" => {
                            let h = t.headings();
                            t.nav_folded = (0..h.len()).filter(|&i| h.get(i + 1).is_some_and(|n| n.0 > h[i].0)).map(|i| h[i].2).collect();
                        }
                        "nm-small" => t.nav_font = 0,
                        "nm-medium" => t.nav_font = 1,
                        "nm-large" => t.nav_font = 2,
                        _ => t.nav_wrap = !t.nav_wrap,
                    }
                    t.nav_menu = false;
                    cx.notify()
                }))
        };
        let sep = || div().h(px(1.0)).my(px(us * 3.0)).bg(c.divider);
        div().absolute().top(px(us * 38.0)).right(px(us * 40.0)).w(px(us * 210.0)).py(px(us * 4.0)).bg(c.toolbar)
            .border_1().border_color(c.control_border).rounded(px(us * 4.0)).shadow_md()
            .child(item("nm-expand", ui::t!("nav_expand_all"), false, cx))
            .child(item("nm-collapse", ui::t!("nav_collapse_all"), false, cx))
            .child(sep())
            .child(div().px(px(us * 10.0)).h(px(us * 22.0)).flex().items_center().text_size(px(us * 10.5)).text_color(c.text2).child(ui::t!("nav_font_size")))
            .child(item("nm-small", ui::t!("nav_small"), self.nav_font == 0, cx))
            .child(item("nm-medium", ui::t!("nav_medium"), self.nav_font == 1, cx))
            .child(item("nm-large", ui::t!("nav_large"), self.nav_font == 2, cx))
            .child(sep())
            .child(item("nm-wrap", ui::t!("nav_wrap"), self.nav_wrap, cx))
    }

    /// The body of the headings tab: "Beginning of document", then the headings with the arrows
    /// that fold the sub-headings
    pub(crate) fn lp_nav_body(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        let heads = self.headings();
        let fs = [10.0, 11.5, 13.5][self.nav_font.min(2) as usize];
        let caret = self.ed.cursor();
        let current = heads.iter().rposition(|(_, _, b)| *b <= caret);
        let mut d = div().flex().flex_col();
        let row = |id: SharedString| {
            div().id(id).min_h(px(us * 29.5)).pr(px(us * 6.0)).flex().flex_row().items_center().gap(px(us * 3.5)).cursor_pointer()
                .text_size(px(us * fs)).text_color(c.text).hover(move |st| st.bg(c.hover))
        };
        d = d.child(row(SharedString::from("nav-begin")).pl(px(us * 24.0)).italic()
            .bg(if current.is_none() { c.pressed } else { gpui::transparent_black().into() })
            .child(ui::t!("nav_beginning"))
            .on_click(cx.listener(|t, _, _, cx| {
                t.switch_target(Target::Body);
                t.ed.move_to(0, false);
                t.follow_caret();
                cx.notify()
            })));
        if heads.is_empty() {
            return d.child(div().px(px(us * 12.0)).pt(px(us * 8.0)).text_size(px(us * 11.0)).text_color(c.text2).child(ui::t!("lp_no_headings")));
        }
        let mut skip: Option<u8> = None;
        for (i, (lv, text, byte)) in heads.iter().enumerate().take(200) {
            if let Some(s) = skip {
                if *lv > s { continue }
                skip = None;
            }
            let has_kids = heads.get(i + 1).is_some_and(|n| n.0 > *lv);
            let folded = self.nav_folded.contains(byte);
            if has_kids && folded { skip = Some(*lv) }
            let b = *byte;
            let arrow = div().id(SharedString::from(format!("nav-arrow-{i}"))).flex_none().w(px(us * 16.0)).h(px(us * 20.0)).flex().items_center().justify_center()
                .text_size(px(us * 11.0)).text_color(c.text2)
                .child(if !has_kids { "" } else if folded { "\u{25B8}" } else { "\u{25BE}" })
                .when(has_kids, |s| s.on_click(cx.listener(move |t, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(at) = t.nav_folded.iter().position(|x| *x == b) { t.nav_folded.remove(at); } else { t.nav_folded.push(b); }
                    cx.notify()
                })));
            let mut r = row(SharedString::from(format!("nav-{i}")))
                .pl(px(us * (5.5 + 16.0 * (*lv as f32 - 1.0).max(0.0))))
                .bg(if current == Some(i) { c.pressed } else { gpui::transparent_black().into() })
                .child(arrow)
                .child(div().flex_1().min_w(px(0.0)).child(SharedString::from(text.clone())))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch_target(Target::Body);
                    this.ed.move_to(b.min(this.ed.text().len()), false);
                    this.follow_caret();
                    cx.notify()
                }));
            r = if self.nav_wrap { r.py(px(us * 3.0)) } else { r.whitespace_nowrap().overflow_hidden() };
            d = d.child(r);
        }
        d
    }

    /// A field of the search panel: the text of the editor with its caret, or the hint
    fn lp_field(&self, cx: &mut Context<Self>, look: &Look, which: usize, hint: &str) -> gpui::Stateful<gpui::Div> {
        let (c, us) = (look.c, look.us);
        let (ed, active) = if which == 0 { (&self.find_ed, self.find_field == 0) } else { (&self.repl_ed, self.find_field == 1) };
        let mut text = ed.text().to_string();
        let empty = text.is_empty();
        if active {
            let at = ed.cursor().min(text.len());
            text.insert(at, '|');
        }
        // 24 px high as Euro-Office's boxes in this panel; the focus line is 2 px
        div().id(SharedString::from(format!("lp-field-{which}"))).w_full().h(px(us * 24.0)).px(px(us * 5.0)).flex().items_center()
            .when(active, |d| d.border_2()).when(!active, |d| d.border_1()).rounded(px(2.0)).bg(c.toolbar).border_color(if active { c.primary } else { c.control_border })
            .text_size(px(us * 11.0)).text_color(if empty && !active { c.text3 } else { c.text }).overflow_hidden().whitespace_nowrap().cursor_text()
            .child(SharedString::from(if empty && !active { hint.to_string() } else { text }))
            .on_click(cx.listener(move |t, _, _, cx| {
                t.find_field = which;
                t.find_focus = true;
                cx.notify()
            }))
    }

    /// The body of the search tab
    pub(crate) fn lp_find_body(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let (c, us) = (look.c, look.us);
        let term = self.find_ed.text().to_string();
        let text = self.ed.text().to_string();
        let all = if term.is_empty() { Vec::new() } else { crate::search::find_all(&text, &term, self.find_case, self.find_whole) };
        let sel = self.ed.selection();
        let now = all.iter().position(|(s, e)| *s == sel.start && *e == sel.end);
        // Euro-Office's rows: the table cells are padded 8 px (small) or 14 px (large) below
        let mut b = div().flex().flex_col().px(px(us * 15.0)).pt(px(us * 10.0));
        b = b.child(div().pb(px(us * 8.0)).child(self.lp_field(cx, look, 0, ui::t!("lp_find"))));
        b = b.child(div().pb(px(us * 14.0)).child(self.lp_field(cx, look, 1, ui::t!("lp_replace_with"))));
        let label = if all.is_empty() {
            // After Replace All the panel says how many items were replaced, as Euro-Office's
            match &self.find_replaced {
                Some((t, n)) if *t == term => ui::tf!("lp_replaced", n).to_string(),
                _ => ui::t!("lp_no_results").to_string(),
            }
        } else {
            ui::tf!("lp_results", now.map(|i| i + 1).unwrap_or(0), all.len()).to_string()
        };
        let nav = |id: &'static str, glyph: ui::glyph::Glyph, tip: &'static str, cx: &mut Context<Self>| {
            div().id(id).w(px(us * 22.0)).h(px(us * 22.0)).flex().items_center().justify_center().rounded(px(us * 3.0)).cursor_pointer()
                .hover(move |s| s.bg(c.hover)).child(ui::glyph::glyph(glyph, us * 16.0, c.text2))
                .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(tip.into(), us)).into())
                .on_click(cx.listener(move |t, _, _, cx| {
                    if id == "lp-prev" { t.find_prev() } else { t.find_next() }
                    cx.notify()
                }))
        };
        b = b.child(div().pb(px(us * 14.0)).flex().flex_row().items_center().justify_between()
            .child(div().flex_1().min_w(px(0.0)).text_size(px(us * 11.0)).text_color(c.text2).child(SharedString::from(label)))
            .child(div().flex().flex_row().flex_none().child(nav("lp-prev", ui::glyph::Glyph::ChevronUp, ui::t!("lp_prev"), cx)).child(nav("lp-next", ui::glyph::Glyph::ChevronDown, ui::t!("lp_next"), cx))));
        // Both buttons are dimmed while there is nothing to replace, as in Euro-Office
        let can = !all.is_empty();
        let btn = |id: &'static str, label: &str, cx: &mut Context<Self>| {
            let b = div().id(id).h(px(us * 22.0)).px(px(us * 10.0)).flex().items_center().justify_center().border_1().border_color(c.control_border)
                .rounded(px(2.0)).text_size(px(us * 11.0)).child(SharedString::from(label.to_string()));
            if can {
                b.text_color(c.text).cursor_pointer().hover(move |s| s.bg(c.hover)).on_click(cx.listener(move |t, _, _, cx| {
                    if id == "lp-replace" { t.replace_current() } else { t.replace_all() }
                    cx.notify()
                }))
            } else {
                b.text_color(c.text3).opacity(c.disabled_opacity)
            }
        };
        b = b.child(div().pb(px(us * 14.0)).flex().flex_row().gap(px(us * 4.0))
            .child(btn("lp-replace", ui::t!("rp_replace_one"), cx))
            .child(btn("lp-replace-all", ui::t!("lp_replace_all"), cx)));
        let check = |id: &'static str, label: &str, on: bool, cx: &mut Context<Self>| {
            div().id(id).flex().flex_row().items_center().gap(px(us * 6.0)).cursor_pointer()
                .child(div().flex_none().w(px(us * 14.0)).h(px(us * 14.0)).rounded(px(2.0)).border_1()
                    .border_color(if on { c.primary } else { c.control_border }).bg(if on { c.primary } else { c.toolbar })
                    .flex().items_center().justify_center().text_size(px(us * 10.0)).text_color(gpui::white())
                    .child(if on { "\u{2713}" } else { "" }))
                .child(div().text_size(px(us * 11.0)).text_color(c.text).child(SharedString::from(label.to_string())))
                .on_click(cx.listener(move |t, _, _, cx| {
                    if id == "lp-case" { t.find_case = !t.find_case } else { t.find_whole = !t.find_whole }
                    cx.notify()
                }))
        };
        b = b.child(div().pb(px(us * 8.0)).child(check("lp-case", ui::t!("lp_case"), self.find_case, cx)));
        b = b.child(div().pb(px(us * 14.0)).child(check("lp-whole", ui::t!("lp_whole"), self.find_whole, cx)));
        // Ours: where to search (this document, this file, a folder). One row, so that it
        // fits the 216 px of the panel: the label and a drop-down list
        let scope_now = if self.find_file { ui::t!("file_2") } else { ui::t!("document_5") };
        let scope_item = |id: &'static str, label: &str, on: bool, cx: &mut Context<Self>| {
            div().id(id).h(px(us * 22.0)).px(px(us * 6.0)).flex().items_center().text_size(px(us * 11.0)).text_color(c.text)
                .bg(if on { c.pressed } else { c.toolbar }).cursor_pointer().hover(move |s| s.bg(c.hover))
                .child(SharedString::from(label.to_string()))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
                    cx.stop_propagation();
                    match id {
                        "lp-s-doc" => t.find_file = false,
                        "lp-s-file" => t.find_file = true,
                        _ => {
                            // The whole folder is searched from the page of the file
                            t.tab = 0;
                            t.file_view = 2;
                        }
                    }
                    t.find_scope_menu = false;
                    cx.notify()
                }))
        };
        let mut scope_box = div().relative().flex_1().min_w(px(0.0)).child(ui::controls::combo(
            "lp-scope", scope_now.to_string(), self.find_scope_menu, true, &c, us, cx,
            |t: &mut Writer, _| t.find_scope_menu = !t.find_scope_menu));
        if self.find_scope_menu {
            scope_box = scope_box.child(gpui::deferred(div().absolute().left(px(0.0)).top(px(us * 24.0)).w_full().bg(c.toolbar)
                .border_1().border_color(c.control_border).rounded(px(2.0)).occlude()
                .child(scope_item("lp-s-doc", ui::t!("document_5"), !self.find_file, cx))
                .child(scope_item("lp-s-file", ui::t!("file_2"), self.find_file, cx))
                .child(scope_item("lp-s-dir", ui::t!("folder_3"), false, cx))).with_priority(2));
        }
        b = b.child(div().pb(px(us * 14.0)).flex().flex_row().items_center().gap(px(us * 6.0))
            .child(div().flex_none().text_size(px(us * 11.0)).text_color(c.text).child(ui::t!("search")))
            .child(scope_box));
        // The places found, as lines of the text; a press goes there
        // A thin divider above the list; the rows run to the edges of the panel as in Euro-Office
        let mut list = div().flex().flex_col().border_t_1().border_color(c.divider);
        for (i, (s, e)) in all.iter().take(60).enumerate() {
            let b0 = *s;
            let s0 = text[..b0].rfind('\n').map(|x| x + 1).unwrap_or(0);
            let e0 = text[b0..].find('\n').map(|x| b0 + x).unwrap_or(text.len());
            // The found text is bold and italic in the line, as in Euro-Office's results. A long
            // paragraph is cut to about 100 characters around the match, and the line wraps
            let para = &text[s0..e0];
            let lead: usize = para[..(*s - s0)].chars().count().saturating_sub(40);
            let from = para.char_indices().nth(lead).map(|(i, _)| i).unwrap_or(0);
            let shown: String = para[from..].chars().take(100).collect();
            let m0 = (*s - s0 - from).min(shown.len());
            let m1 = (*e - s0 - from).min(shown.len());
            let hl = if shown.is_char_boundary(m0) && shown.is_char_boundary(m1) && m0 < m1 {
                vec![(m0..m1, gpui::HighlightStyle {
                    font_weight: Some(gpui::FontWeight::BOLD),
                    font_style: Some(gpui::FontStyle::Italic),
                    ..Default::default()
                })]
            } else {
                Vec::new()
            };
            list = list.child(div().id(SharedString::from(format!("navf-{i}"))).w_full().px(px(us * 15.0)).py(px(us * 5.25))
                .text_size(px(us * 11.0)).text_color(c.text).cursor_pointer()
                .bg(if now == Some(i) { c.pressed } else { gpui::transparent_black().into() })
                .hover(move |s| s.bg(c.hover))
                .child(gpui::StyledText::new(shown).with_highlights(hl))
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.switch_target(Target::Body);
                    t.ed.move_to(b0, false);
                    t.follow_caret();
                    cx.notify()
                })));
        }
        div().flex().flex_col().child(b).child(list)
    }
}

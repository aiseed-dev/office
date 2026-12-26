//! The comment card and the panels at the left and the right

use crate::*;

impl Writer {
    /// The comments of the paragraph with the caret, and the box to write one
    pub(crate) fn cmt_panel(&self, dk: bool, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.cmt_edit {
            // The comments of the paragraph the caret is in; a press on one edits it
            let cur = self.ed.cursor();
            let mut at = 0usize;
            let mut found: Option<(usize, Vec<(String, String, String)>)> = None;
            if self.show_comments {
                for (pi, p) in self.note_paragraphs(self.target).enumerate() {
                    let len = p.text_len();
                    if at <= cur && cur <= at + len && !p.comments.is_empty() {
                        found = Some((pi, p.comments.iter()
                            .map(|c| (c.author.clone(), c.text.clone(), ui::comment_date(c.date.as_deref().unwrap_or(""))))
                            .collect()));
                        break;
                    }
                    at += len + 1;
                }
            }
            // The colours of the chrome, so that the card is dark in the dark theme
            let c = self.rp_look(dk).c;
            found.map(|(pi, cs)| {
                let mut d = div().absolute().occlude().left(px(us * 16.0)).bottom(px(us * 16.0)).w(px(us * 300.0))
                    .p_3().rounded_md().bg(c.pane)
                    .border_1().border_color(c.border).shadow_md()
                    .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(c.text)
                        .child(ui::t!("comments_paragraph_edit_via")));
                for (k, (author, text, date)) in cs.into_iter().enumerate() {
                    // The name and the date, or only the date when there is no name
                    let who = match (author.is_empty(), date.is_empty()) {
                        (false, false) => format!("{author} \u{b7} {date}: "),
                        (false, true) => format!("{author}: "),
                        (true, false) => format!("{date}: "),
                        (true, true) => String::new(),
                    };
                    d = d.child(div().id(("cmt-item", k)).mt_1p5().px_1().rounded_sm().text_size(px(us * 11.5)).text_color(c.text2)
                        .cursor_pointer().hover(move |s| s.bg(c.hover))
                        .child(SharedString::from(format!("{who}{text}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.view_only {
                                this.cmt_open(pi, Some(k));
                            }
                            cx.notify()
                        })));
                }
                d
            })
        } else {
            // The comment card: the colours of the chrome (light and dark), the author with the
            // round initial as in Euro-Office's card, the box with the hint while it is empty
            let c = self.rp_look(dk).c;
            let empty = self.cmt_ed.text().is_empty();
            let mut t = self.cmt_ed.text().to_string();
            let cur = self.cmt_ed.cursor().min(t.len());
            t.insert(cur, '|');
            let mut field = div().flex_1().px_2().py_1().rounded_sm()
                .border_1().border_color(c.primary).bg(c.toolbar)
                .text_size(px(us * 12.0)).text_color(c.text).flex().flex_col().min_h(px(us * 48.0));
            if empty {
                // The hint stands on the line of the caret, as in Euro-Office's box
                field = field.child(div().relative().child("|")
                    .child(div().absolute().left(px(us * 3.0)).top(px(0.0)).text_color(c.text3).child(ui::t!("cmt_enter_hint"))));
            } else {
                for ln in t.split('\n') {
                    field = field.child(div().whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(ln.to_string())));
                }
            }
            // The head row has the initial, the name and, under the name, the date and time
            // (Euro-Office's card). A new comment shows the time the card was opened. An unset
            // name is shown as "Anonymous", as the File page shows it; the comment is stored
            // with no author then
            let date = self.cmt_orig.get(self.cmt_at)
                .and_then(|c| c.date.clone())
                .unwrap_or_else(|| self.cmt_opened.clone());
            let date = ui::comment_date(&date);
            let author = ui::comment_author();
            let initial: String = author.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_else(|| "?".into());
            let shown = if author.is_empty() { ui::t!("anonymous").to_string() } else { author };
            // The card stands beside the text as in Euro-Office's popup: at the right of the page, a
            // little above the line of the caret, and inside the document area
            let card_w = us * 264.0;
            let card_h = us * 150.0;
            let pb = self.page_box();
            let (_, cy, _) = self.caret_xy();
            let (_, _, area_w, area_h) = self.pane_box.get();
            let mut left = pb.left + self.paper_w_mm() * pb.pxmm + us * 8.0;
            let mut top = pb.px_y(cy) - us * 36.0;
            if area_w > 0.0 {
                left = left.min(area_w - card_w - us * 8.0).max(us * 8.0);
                top = top.min(area_h - card_h - us * 8.0).max(us * 8.0);
            } else {
                left = us * 16.0;
                top = us * 16.0;
            }
            let add_on = !empty;
            let mut btns = div().flex().flex_row().gap(px(us * 8.0))
                .child({
                    let b = div().id("cmt-close").h(px(us * 22.0)).w(px(us * 80.0)).flex().items_center().justify_center().rounded(px(2.0))
                        .bg(c.primary).text_color(gpui::white()).text_size(px(us * 11.0))
                        .child(ui::t!("add"));
                    // Add is dimmed while the box is empty, as Euro-Office's
                    if add_on {
                        b.cursor_pointer().hover(move |s| s.bg(c.primary_hover)).on_click(cx.listener(|this, _, _, cx| {
                            this.cmt_add();
                            this.status = "".into();
                            cx.notify()
                        }))
                    } else {
                        b.opacity(c.disabled_opacity)
                    }
                });
            btns = btns.child(div().id("cmt-cancel").h(px(us * 22.0)).w(px(us * 80.0)).flex().items_center().justify_center().rounded(px(2.0))
                .border_1().border_color(c.control_border).text_color(c.text).text_size(px(us * 11.0)).cursor_pointer()
                .hover(move |s| s.bg(c.hover))
                .child(ui::t!("cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.cmt_cancel();
                    cx.notify()
                })));
            let mut card = div().absolute().occlude().left(px(left)).top(px(top)).w(px(card_w))
                .p(px(us * 12.0)).rounded_md().bg(c.pane)
                .border_1().border_color(c.border).shadow_md()
                .flex().flex_col().gap_2();
            card = card.child(div().flex().flex_row().items_center().gap(px(us * 8.0))
                .child(div().w(px(us * 24.0)).h(px(us * 24.0)).rounded_full().bg(c.primary)
                    .flex().items_center().justify_center().text_size(px(us * 11.0)).text_color(gpui::white())
                    .child(SharedString::from(initial)))
                .child(div().flex().flex_col()
                    .child(div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text)
                        .child(SharedString::from(shown)))
                    .children((!date.is_empty()).then(|| div().text_size(px(us * 10.0)).text_color(c.text3)
                        .child(SharedString::from(date))))));
            Some(card.child(field).child(btns))
        }
    }

    /// The left panel: headings, comments, search
    pub(crate) fn nav_panel(&self, dk: bool, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.nav_open {
            Some(self.lp_frame(cx, &self.rp_look(dk), None))
        } else {
            let look_lp = self.rp_look(dk);
            let mut d = div()
                .flex_1().min_w(px(us * 0.0)).overflow_hidden()
                .flex().flex_col().gap_1();
            // **面の切り替えは外側の柱へ移した**(発注者 2026-08-15
            // 「左右のパネルの外側にアイコンをおいて操作を変更できるように」)。
            // 前は上に文字のタブが4つ並んでいて、その分だけ中身が狭かった。
            // The left panel is picked by `nav_tab`: headings, comments, find.
            match self.nav_tab {
                // Headings: Beginning of document, then the headings (src/leftpanel.rs)
                0 => {
                    d = d.child(self.lp_nav_body(cx, &look_lp));
                }
                // コメント(押すとその段落へ飛ぶ)
                1 => {
                    let mut items: Vec<(usize, String, String, usize, String, String)> = Vec::new();
                    let mut at = 0usize;
                    for (pi, p) in self.doc.paragraphs().enumerate() {
                        let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                        // The commented text, as Euro-Office quotes it: here the start of the paragraph
                        let quote: String = p.runs.iter().flat_map(|r| r.text.chars()).take(24).collect();
                        for c in &p.comments {
                            items.push((pi, c.author.clone(), c.text.clone(), at, quote.clone(),
                                ui::comment_date(c.date.as_deref().unwrap_or(""))));
                        }
                        at += len + 1;
                    }
                    let c = look_lp.c;
                    // Euro-Office's "Add comment to document" button heads the list
                    d = d.child(div().id("lp-add-comment").h(px(us * 22.0)).px(px(us * 10.0)).flex().items_center().justify_center()
                        .border_1().border_color(c.control_border).rounded(px(2.0)).text_size(px(us * 11.0)).text_color(c.text)
                        .cursor_pointer().hover(move |s| s.bg(c.hover)).child(ui::t!("lp_add_comment_doc"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.run_cmd("comment", cx);
                            cx.notify()
                        })));
                    if items.is_empty() {
                        d = d.child(div().mt(px(us * 6.0)).text_size(px(us * 11.0)).text_color(c.text2)
                            .child(ui::t!("lp_no_comments")));
                    }
                    for (i, (_, who, text, byte, quote, date)) in items.into_iter().take(30).enumerate() {
                        let b = byte;
                        // A comment is a card as Euro-Office draws it: the round initial and the
                        // author, the quoted text with a bar, then the comment
                        let initial: String = who.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                        let mut head = div().flex().flex_row().items_center().gap(px(us * 8.0));
                        if !who.is_empty() {
                            head = head
                                .child(div().w(px(us * 28.0)).h(px(us * 28.0)).flex_none().rounded_full().bg(rgb(0xA07FE3))
                                    .flex().items_center().justify_center().text_size(px(us * 13.0)).font_weight(gpui::FontWeight::BOLD)
                                    .text_color(gpui::white()).child(SharedString::from(initial)))
                                .child(div().flex().flex_col()
                                    .child(div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text)
                                        .child(SharedString::from(who)))
                                    .children((!date.is_empty()).then(|| div().text_size(px(us * 10.0)).text_color(c.text3)
                                        .child(SharedString::from(date.clone())))));
                        } else if !date.is_empty() {
                            head = head.child(div().text_size(px(us * 10.0)).text_color(c.text3)
                                .child(SharedString::from(date)));
                        }
                        d = d.child(div()
                            .id(SharedString::from(format!("navc-{i}")))
                            .mt(px(us * 6.0)).px(px(us * 8.0)).py(px(us * 8.0)).rounded(px(us * 4.0)).cursor_pointer()
                            .hover(move |st| st.bg(c.hover))
                            .flex().flex_col().gap(px(us * 6.0))
                            .child(head)
                            .child(div().pl(px(us * 6.0)).border_l_1().border_color(c.control_border).text_size(px(us * 12.0))
                                .italic().text_color(c.text2).child(SharedString::from(quote)))
                            .child(div().text_size(px(us * 12.0)).text_color(c.text)
                                .child(SharedString::from(text)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.switch_target(Target::Body);
                                this.ed.move_to(b.min(this.ed.text().len()), false);
                                this.follow_caret();
                                cx.notify()
                            })));
                    }
                }
                // Find and replace, as Euro-Office's search panel (src/leftpanel.rs)
                _ => {
                    d = d.child(self.lp_find_body(cx, &look_lp));
                }
            }
            let title = match self.nav_tab {
                0 => ui::t!("lp_headings"),
                1 => ui::t!("lp_comments"),
                _ => ui::t!("lp_find_replace"),
            };
            Some(self.lp_frame(cx, &look_lp, Some((title, d.into_any_element()))))
        }
    }

    /// The right panel: the settings of what holds the caret
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rp_panel(&mut self, dk: bool, th_btn: gpui::Rgba, th_btn_hover: gpui::Rgba, th_cmd_border: gpui::Rgba, th_status: gpui::Rgba, th_top_fg: gpui::Rgba, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let us = self.ui_scale;
        if !self.rp_open {
            None
        } else {
            let (pi, _) = self.cursor_para();
            let para = self.doc.paragraphs().nth(pi).cloned();
            let head = |t: &'static str| {
                div().text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83)).mt_1().child(t)
            };
            // 小さなボタン(押すと run_cmd。入っていれば色が付く)
            // 見出しは**訳したもの**を受ける。訳をこの中でやらないのは、鍵の走査が
            // ソースを字句で読むから — `ui::t!(…)` は呼ぶ側に残す(calc と同じ作法)。
            // 註の書き方にも同じ罠がある: 括弧の中を**引用符つきで**書くと走査は
            // ここも鍵と数える(それで「…」が対訳表に紛れ込んだ 2026-08-10)
            let btn = |this: &Writer, id: &'static str, label: SharedString| {
                let on = this.toggled(id);
                div().id(SharedString::from(format!("rp-{id}")))
                    .px_2().py_0p5().rounded_sm().cursor_pointer()
                    .border_1()
                    .border_color(if on { th_btn } else { th_cmd_border })
                    .bg(if on { th_btn_hover } else { gpui::transparent_black().into() })
                    .text_size(px(us * 11.5))
                    .text_color(if on { th_btn } else { th_top_fg })
                    .hover(move |st| st.bg(th_btn_hover))
                    .child(label)
            };
            let row = || div().flex().flex_row().flex_wrap().gap_1();
            // 左と同じく**場所を取る**(重ねない)。巻けるようにもする —
            // 表の面が足された分、230px の幅では下が切れる
            let face = self.rp_tab;
            // **どの枝が組んだか**を控える(値を読んだだけでは分からない)
            self.rp_drawn.set(9);
            let return_rp;
            let mut d = div().id("rp-panel")
                .flex_1().min_w(px(us * 0.0)).h_full().overflow_y_scroll()
                .p_2()
                .flex().flex_col().gap_1()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(match face {
                        2 => ui::t!("styles_edit_template"),
                        3 => ui::t!("files_what_folder"),
                        _ => ui::t!("settings_adjust_where_cursor"),
                    }));
            if face == 2 {
                self.rp_drawn.set(2);
            // **スタイルの面**(2026-08-16。ネイティブ文書だけ)。
            // いまの段落が着ているスタイルと、テンプレートの一覧を出す。
            // 押すと着替え、直すとテンプレートが変わって**同じスタイルの所が
            // 一度に変わる** — ライブ合成の効き目がここに出る
                // **The format in use** is the first row: it is the one place that says
                // which format the look of this document comes from, and it changes it
                let look_fmt = self.rp_look(dk);
                d = d.child(self.fmt_row(cx, &look_fmt, true));
                let wearing = para
                    .as_ref()
                    .and_then(|p| {
                        p.style_id.clone().or_else(|| {
                            typeset::theme::Theme::role_name(p.style).map(|s| s.to_string())
                        })
                    })
                    .unwrap_or_else(|| ui::t!("body").to_string());
                d = d.child(div().text_size(px(us * 11.0)).text_color(th_status).child(
                    SharedString::from(ui::tf!("paragraph", wearing.clone())),
                ));
                // 役割のスタイル(段落そのものの意味)は先に、名前つきは後に
                let mut names: Vec<String> =
                    // **テンプレートのスタイル名。** 文書の形式の値なので日本語のまま
                    // です(engine の role_name() と揃えます)
                    ["本文", "表題", "見出し1", "見出し2", "見出し3", "見出し4", "見出し5", "引用"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                for s in &self.tmpl.styles {
                    if !names.contains(&s.name) {
                        names.push(s.name.clone());
                    }
                }
                let mut r = row();
                // **外す道**(2026-08-17)。見た目のボタンは一覧へ案内するので、
                // ここに「なし」が無いと外せません
                r = r.child(
                    div()
                        .id("rp-st-none")
                        .px_2().py_0p5().rounded_sm().cursor_pointer()
                        .border_1().border_color(th_cmd_border)
                        .text_size(px(us * 11.5)).text_color(th_status)
                        .hover(move |st| st.bg(th_btn_hover))
                        .child(SharedString::from(ui::t!("none").to_string()))
                        .on_click(cx.listener(|t, _, _, cx| {
                            t.strip_style();
                            cx.notify()
                        })),
                );
                for name in names {
                    let on = name == wearing;
                    let n2 = name.clone();
                    r = r.child(
                        div()
                            .id(SharedString::from(format!("rp-st-{name}")))
                            .px_2().py_0p5().rounded_sm().cursor_pointer()
                            .border_1()
                            .border_color(if on { th_btn } else { th_cmd_border })
                            .bg(if on { th_btn_hover } else { gpui::transparent_black().into() })
                            .text_size(px(us * 11.5))
                            .text_color(if on { th_btn } else { th_top_fg })
                            .hover(move |st| st.bg(th_btn_hover))
                            .child(SharedString::from(name.clone()))
                            .on_click(cx.listener(move |t, _, _, cx| {
                                t.wear_style(&n2);
                                cx.notify()
                            })),
                    );
                }
                d = d.child(r);
                // 字を選んでいれば、その字が着ている文字スタイルも出す
                if let Some(cs) = self.selected_char_style() {
                    d = d.child(div().text_size(px(us * 11.0)).text_color(th_status).child(
                        SharedString::from(ui::tf!("selected_text_style", cs)),
                    ));
                }
                // **新しく作る・名前を変える**(2026-09-02)。作った物は
                // テンプレートに入り、名前を変えると本文の名指しも変わる
                d = d.child(row()
                    .child(btn(self, "st-new", ui::t!("new_style").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.style_new_start(); cx.notify() })))
                    .child(btn(self, "st-rename", ui::t!("rename").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.style_rename_start(); cx.notify() }))));
                // いま着ているスタイルの中身(テンプレートが持っている値)。
                // **直すとテンプレートに書かれる**(2026-09-02 発注者「書く処理を
                // 実装する」)。定義がまだ無いスタイルも、直せば節ができる
                let def = self.tmpl.style(&wearing).cloned().unwrap_or_default();
                let mut w: Vec<String> = Vec::new();
                if let Some(s) = def.size_pt {
                    w.push(ui::tf!("size_pt_2", s.to_string()).to_string());
                }
                if let Some(f) = &def.font {
                    w.push(ui::tf!("typeface", f.clone()).to_string());
                }
                if def.bold {
                    w.push(ui::t!("bold").to_string());
                }
                if def.italic {
                    w.push(ui::t!("italic").to_string());
                }
                if def.underline {
                    w.push(ui::t!("underline").to_string());
                }
                if let Some(c) = &def.color {
                    w.push(ui::tf!("colour", c.clone()).to_string());
                }
                if let Some(a) = def.align {
                    w.push(match a {
                        typeset::Align::Left => ui::t!("left"),
                        typeset::Align::Center => ui::t!("centered"),
                        typeset::Align::Right => ui::t!("right"),
                        _ => ui::t!("justify"),
                    }.to_string());
                }
                if let Some(l) = def.line_spacing {
                    w.push(format!("{} {l}", ui::t!("line_spacing")));
                }
                if def.space_after_pt != 0.0 {
                    w.push(format!("{} {}pt", ui::t!("space_after"), def.space_after_pt));
                }
                d = d.child(head(ui::t!("what_style_holds")));
                d = d.child(div().text_size(px(us * 11.0)).text_color(th_status).child(
                    SharedString::from(if w.is_empty() {
                        ui::t!("document_default").to_string()
                    } else {
                        w.join("・")
                    }),
                ));
                d = d.child(row()
                    .child(btn(self, "st-bigger", ui::t!("larger_text").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style(1); cx.notify() })))
                    .child(btn(self, "st-smaller", ui::t!("smaller_text").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style(-1); cx.notify() }))));
                let flag = |id: &'static str, label: SharedString, on: bool| {
                    div().id(SharedString::from(format!("rp-{id}")))
                        .px_2().py_0p5().rounded_sm().cursor_pointer()
                        .border_1()
                        .border_color(if on { th_btn } else { th_cmd_border })
                        .bg(if on { th_btn_hover } else { gpui::transparent_black().into() })
                        .text_size(px(us * 11.5))
                        .text_color(if on { th_btn } else { th_top_fg })
                        .hover(move |st| st.bg(th_btn_hover))
                        .child(label)
                };
                d = d.child(row()
                    .child(flag("st-bold", ui::t!("bold").into(), def.bold).on_click(
                        cx.listener(|t, _, _, cx| { t.toggle_style_flag("bold"); cx.notify() })))
                    .child(flag("st-italic", ui::t!("italic").into(), def.italic).on_click(
                        cx.listener(|t, _, _, cx| { t.toggle_style_flag("italic"); cx.notify() })))
                    .child(flag("st-underline", ui::t!("underline").into(), def.underline).on_click(
                        cx.listener(|t, _, _, cx| { t.toggle_style_flag("underline"); cx.notify() }))));
                d = d.child(head(ui::t!("alignment")));
                d = d.child(row()
                    .child(flag("st-left", ui::t!("left").into(), def.align == Some(typeset::Align::Left)).on_click(
                        cx.listener(|t, _, _, cx| { t.set_style_align(typeset::Align::Left); cx.notify() })))
                    .child(flag("st-center", ui::t!("centered").into(), def.align == Some(typeset::Align::Center)).on_click(
                        cx.listener(|t, _, _, cx| { t.set_style_align(typeset::Align::Center); cx.notify() })))
                    .child(flag("st-right", ui::t!("right").into(), def.align == Some(typeset::Align::Right)).on_click(
                        cx.listener(|t, _, _, cx| { t.set_style_align(typeset::Align::Right); cx.notify() })))
                    .child(flag("st-justify", ui::t!("justify").into(), def.align == Some(typeset::Align::Justify)).on_click(
                        cx.listener(|t, _, _, cx| { t.set_style_align(typeset::Align::Justify); cx.notify() }))));
                d = d.child(row()
                    .child(btn(self, "st-ls-wider", ui::t!("line_spacing_wider").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style_line_spacing(1); cx.notify() })))
                    .child(btn(self, "st-ls-narrower", ui::t!("line_spacing_narrower").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style_line_spacing(-1); cx.notify() })))
                    .child(btn(self, "st-sa-more", ui::t!("space_after_more").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style_space_after(1); cx.notify() })))
                    .child(btn(self, "st-sa-less", ui::t!("space_after_less").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style_space_after(-1); cx.notify() }))));
                d = d.child(div().text_size(px(us * 11.0)).text_color(th_status)
                    .child(ui::t!("editing_changes_template_every")));
                let look_rp = self.rp_look(dk);
                let rail_div = self.rp_rail(cx, &look_rp, None);
                return_rp = Some(self.rp_frame(&look_rp, d.into_any_element(), rail_div, false));
            } else if face == 3 {
                // **フォルダの中身**(2026-08-19 発注者)。選ぶと開きます。
                // 種類はファイルの名前で決まります(二重の拡張子)
                self.rp_drawn.set(3);
                // **一覧は ui::filelist の1本**(統合の段7)。表の画面と同じ姿。
                // 押したときの行き先だけがアプリの物
                let look = ui::filelist::Look {
                    fg: th_top_fg, dim: th_status, hover: th_btn_hover, scale: us,
                };
                let dir = self.folder();
                d = d.child(ui::filelist::header(&look, dir.as_deref()));
                if let Some(dir) = dir.as_deref() {
                    // **上のフォルダへ戻れます**(2026-08-26)。
                    // 中へ入れても戻れないと、一方通行です
                    if let Some(top) = ui::filelist::up_row(&look, dir) {
                        let parent = dir.parent().map(|p| p.to_path_buf());
                        d = d.child(top.on_click(cx.listener(move |t, _, _, cx| {
                            if let Some(parent) = parent.clone() {
                                t.show_folder(parent);
                            }
                            cx.notify()
                        })));
                    }
                    // **作る道**(2026-08-26 発注者「ファイルマネージャと
                    // 同じ機能をもっていないといけない」)
                    d = d.child(
                        div().flex().flex_row().gap_1().pb_1()
                            .child(ui::filelist::make_button(&look, "folder",
                                ui::t!("folder").into())
                                .on_click(cx.listener(|t, _, _, cx| {
                                    t.fl_start(crate::FlJob::NewFolder);
                                    cx.notify()
                                })))
                            .child(ui::filelist::make_button(&look, "doc",
                                ui::t!("document").into())
                                .on_click(cx.listener(|t, _, _, cx| {
                                    t.fl_start(crate::FlJob::NewDoc);
                                    cx.notify()
                                })))
                            .children(self.embedded.then(|| {
                                let to = dir.to_path_buf();
                                ui::filelist::server_button(&look).on_click(cx.listener(move |t, _, _, cx| {
                                    t.server_ask = Some(ui::serverdlg::Ask::Get(to.clone()));
                                    cx.notify()
                                }))
                            })),
                    );
                    // **木の根を、いま見ているフォルダに同期**(2026-08-31
                    // 発注者「IDE にあるものと同じでいい」)。フォルダを
                    // 替えたら展開は根ごと捨てる
                    if self.fl_tree.root() != dir {
                        self.fl_tree.set_root(dir);
                    }
                    let (rows, rest) =
                        self.fl_tree.rows_capped(ui::filelist::LIST_CAP);
                    if rows.is_empty() {
                        d = d.child(ui::filelist::empty(&look));
                    }
                    for (i, r) in rows.into_iter().enumerate() {
                        let e = r.entry.clone();
                        let can_open = e.kind.can_open();
                        let is_a_table = e.kind.is_sheet();
                        let path = e.path.clone();
                        // **フォルダはその場で開閉**(IDE の木)。中へ入る
                        // のではなく、字下げして下に出す。改名と削除の絵は
                        // ファイルと同じに付ける
                        if e.kind == ui::folder::Kind::Folder {
                            let on = self.fl_tree.selected.as_deref() == Some(e.path.as_path());
                            let line = ui::filelist::tree_row(&look, i, &r, on)
                                .on_click(cx.listener(move |t, _, _, cx| {
                                    t.fl_focus = true; // 行を押したら焦点はパネル
                                    t.fl_tree.toggle(&path);
                                    t.fl_tree.selected = Some(path.clone());
                                    cx.notify()
                                }));
                            let path2 = e.path.clone();
                            let path3 = e.path.clone();
                            let line = if self.embedded {
                                ui::filelist::on_right(line, e.path.clone(), cx, |t: &mut Writer, a| t.server_ask = Some(a))
                            } else {
                                line
                            };
                            d = d.child(
                                div().flex().flex_row().items_center().gap_1()
                                    .child(div().flex_1().min_w(px(0.0)).child(line))
                                    .child(ui::filelist::row_button(&look, i, "ren",
                                        ui::t!("rename").into())
                                        .on_click(cx.listener(move |t, _, _, cx| {
                                            t.fl_start(crate::FlJob::Rename(path2.clone()));
                                            cx.notify()
                                        })))
                                    .child(ui::filelist::row_button(&look, i, "del",
                                        ui::t!("erase").into())
                                        .on_click(cx.listener(move |t, _, _, cx| {
                                            t.fl_start(crate::FlJob::Delete(path3.clone()));
                                            cx.notify()
                                        }))),
                            );
                            continue;
                        }
                        let current = self.path.as_deref() == Some(e.path.as_path())
                            || self.fl_tree.selected.as_deref() == Some(e.path.as_path());
                        let mut line = ui::filelist::tree_row(&look, i, &r, current);
                        line = line.on_click(cx.listener(move |t, _, _, cx| {
                            t.fl_focus = true; // 行を押したら焦点はパネル
                            t.fl_tree.selected = Some(path.clone());
                            t.remember_folder();
                            if !can_open {
                                // A kind this app cannot open: only known harmless kinds (see
                                // ui::outside_kind_allowed) go to the OS association; anything
                                // else opens the folder that holds the file. Not `open_for_edit`,
                                // which falls through to the writer next to the app.
                                t.status = ui::open_listed_file(&path).into();
                                cx.notify();
                                return;
                            }
                            // **埋め込みなら種類を問わず aiseed-office に頼む**(段1)
                            if t.embedded || is_a_table {
                                t.open_request = Some(path.clone());
                            } else {
                                t.open_in_tab(path.clone());
                            }
                            cx.notify()
                        }));
                        let path2 = e.path.clone();
                        let path3 = e.path.clone();
                        let line = if self.embedded {
                            ui::filelist::on_right(line, e.path.clone(), cx, |t: &mut Writer, a| t.server_ask = Some(a))
                        } else {
                            line
                        };
                        d = d.child(
                            div().flex().flex_row().items_center().gap_1()
                                .child(div().flex_1().min_w(px(0.0)).child(line))
                                .child(ui::filelist::row_button(&look, i, "ren",
                                    // **名前を変える釦**。リボンの「名前」
                                    // (defname)とは別の意味です
                                    ui::t!("rename").into())
                                    .on_click(cx.listener(move |t, _, _, cx| {
                                        t.fl_start(crate::FlJob::Rename(path2.clone()));
                                        cx.notify()
                                    })))
                                .child(ui::filelist::row_button(&look, i, "del",
                                    ui::t!("erase").into())
                                    .on_click(cx.listener(move |t, _, _, cx| {
                                        t.fl_start(crate::FlJob::Delete(path3.clone()));
                                        cx.notify()
                                    }))),
                        );
                    }
                    // **切った分は言います**(2026-08-26)。黙って落とすと、
                    // あるはずのファイルが無いように見えます
                    if let Some(note_div) = ui::filelist::rest_note(&look, rest) {
                        d = d.child(note_div);
                    }
                }
                let look_rp = self.rp_look(dk);
                let rail_div = self.rp_rail(cx, &look_rp, None);
                return_rp = Some(self.rp_frame(&look_rp, d.into_any_element(), rail_div, self.fl_focus));
            } else {
                return_rp = Some(self.rp_selection_panel(dk, cx));
            }
            return_rp
        }
    }
}

//! A Markdown document shows only what Markdown can write: the right panel is the Markdown
//! panel (the kind of paragraph, the marks of the text, the other blocks), the ribbon buttons
//! that Markdown cannot write are grey, and the keys of those buttons do nothing but say why
//! (DESIGN.adoc, "Markdown の文書では、Markdown に書けるものだけを出す").
//!
//! What Markdown writes is `engine/src/md_doc.rs`: headings, quotes, code blocks, bullets,
//! numbers, task items, rules, pipe tables (the alignment of a column), pictures (a file), links,
//! bold, italic, strike-through, inline code and footnotes. The panel offers these and nothing else.

use crate::rpanel::Look;
use crate::*;

/// The buttons and keys of the ribbon that a Markdown document keeps. The other buttons that the
/// writer knows (`Writer::HANDLED`) are grey there, because Markdown has no way to hold what they
/// make: the look of characters and paragraphs, headers and footers, page setup, shapes, drawn
/// lines, comments, tracked changes, form fields and the like.
pub(crate) const MD_OK: &[&str] = &[
    "open", "save", "undo", "redo", "selectall", "pdf", "copy", "cut", "paste", "replace", "spell",
    "wordcount", "bold", "italic", "strikeout", "clearstyle", "footnote", "inshyperlink", "markers",
    "numbering", "incoffset", "decoffset", "instable", "insimage", "insshape", "inssymbol", "changecase",
    "parastyle", "text-from-file", "add-text", "macros", "macros-record", "macros-pause",
    // The view
    "nav", "fit-page", "fit-width", "zoom100", "zoom-in", "zoom-out", "multipage", "printview",
    "show-toolbar", "show-statusbar", "show-left", "show-right", "terminal", "hidenchars", "ruler",
    "darkmode", "ui-bigger", "ui-smaller", "line-numbers", "code-view",
];

/// The buttons and keys of the ribbon that an HTML document keeps: what an HTML page holds with
/// the tags of meaning (the same as Markdown, with underline, superscript and subscript, and
/// without footnotes and shapes). The look of characters and paragraphs (font, size, colour) is
/// the page's CSS, so it is grey.
pub(crate) const HTML_OK: &[&str] = &[
    "open", "save", "undo", "redo", "selectall", "pdf", "copy", "cut", "paste", "replace", "spell",
    "wordcount", "bold", "italic", "underline", "strikeout", "superscript", "subscript", "clearstyle",
    "inshyperlink", "markers", "numbering", "incoffset", "decoffset", "instable", "insimage", "inssymbol",
    "changecase", "parastyle", "text-from-file", "add-text", "macros", "macros-record", "macros-pause",
    // The view
    "nav", "fit-page", "fit-width", "zoom100", "zoom-in", "zoom-out", "multipage", "printview",
    "show-toolbar", "show-statusbar", "show-left", "show-right", "terminal", "hidenchars", "ruler",
    "darkmode", "ui-bigger", "ui-smaller", "line-numbers", "code-view",
];

/// The icons the Markdown panel takes from the ribbon, with the label the ribbon gives them
const FROM_RIBBON: [&str; 13] = [
    "bold", "italic", "strikeout", "inshyperlink", "markers", "numbering", "instable", "insimage", "insshape", "footnote",
    "underline", "superscript", "subscript",
];

/// The kind of paragraph the Markdown panel chooses
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MdKind {
    Normal,
    Heading(u8),
    Quote,
    Code,
}

impl MdKind {
    pub(crate) fn id(self) -> &'static str {
        match self {
            MdKind::Normal => "mdp-normal",
            MdKind::Heading(1) => "mdp-h1",
            MdKind::Heading(2) => "mdp-h2",
            MdKind::Heading(3) => "mdp-h3",
            MdKind::Heading(4) => "mdp-h4",
            MdKind::Heading(5) => "mdp-h5",
            MdKind::Heading(_) => "mdp-h6",
            MdKind::Quote => "mdp-quote",
            MdKind::Code => "mdp-code-block",
        }
    }

    fn from_id(id: &str) -> Option<MdKind> {
        Some(match id {
            "mdp-normal" => MdKind::Normal,
            "mdp-h1" => MdKind::Heading(1),
            "mdp-h2" => MdKind::Heading(2),
            "mdp-h3" => MdKind::Heading(3),
            "mdp-h4" => MdKind::Heading(4),
            "mdp-h5" => MdKind::Heading(5),
            "mdp-h6" => MdKind::Heading(6),
            "mdp-quote" => MdKind::Quote,
            "mdp-code-block" => MdKind::Code,
            _ => return None,
        })
    }
}

/// The style name that the readers give the lines of a code block
const CODE_STYLE: &str = "コードブロック";
/// The style name of a task item
const TASK_STYLE: &str = "チェック";
/// The style name of inline code
const MONO_STYLE: &str = "等幅";

/// Whether the panel leaves the paragraph as it is: a line kept as source (a rule, the fence of
/// a code block) and a paragraph that holds a picture have no kind to change
fn kept_as_is(p: &typeset::Paragraph) -> bool {
    (p.raw_adoc.is_some() && p.style_id.as_deref() != Some(TASK_STYLE)) || !p.images.is_empty() || !p.images_new.is_empty()
}

/// The kind of paragraph `p` is, as far as the panel tells them apart
fn kind_of(p: &typeset::Paragraph) -> MdKind {
    match (&p.style, p.style_id.as_deref()) {
        (typeset::ParaStyle::Heading(n), _) => MdKind::Heading((*n).clamp(1, 6)),
        (typeset::ParaStyle::Quote, _) => MdKind::Quote,
        (_, Some(s)) if typeset::adoc::is_mono_block(s) => MdKind::Code,
        _ => MdKind::Normal,
    }
}

impl Writer {
    /// Whether the open document is a Markdown one (a `.md` file, or a new Markdown document)
    pub(crate) fn is_md_doc(&self) -> bool {
        self.fmt_is_md()
    }

    /// Whether the open document is an HTML page edited as a document (`typeset::html_doc`)
    pub(crate) fn is_html_doc(&self) -> bool {
        self.doc.html_keep.is_some()
    }

    /// Whether the document is one that shows only what its text format can write (Markdown, HTML)
    pub(crate) fn is_marked_doc(&self) -> bool {
        self.is_md_doc() || self.is_html_doc()
    }

    /// What the status line says when a button or key is refused in this document
    pub(crate) fn not_here_text(&self) -> &'static str {
        if self.is_html_doc() {
            ui::t!("html_not_here")
        } else {
            ui::t!("md_not_here")
        }
    }

    /// Whether the button or key `id` is kept in a Markdown or HTML document. A press on a table
    /// column's alignment is kept in Markdown, because Markdown writes the alignment of a column
    pub(crate) fn md_allows(&self, id: &str) -> bool {
        if self.is_html_doc() {
            return HTML_OK.contains(&id);
        }
        MD_OK.contains(&id)
            || (matches!(id, "align-left" | "align-center" | "align-right") && self.cursor_table().is_some())
    }

    /// Whether `id` is a button of the writer that a Markdown or an HTML document refuses
    pub(crate) fn md_refuses(&self, id: &str) -> bool {
        self.is_marked_doc() && Self::HANDLED.contains(&id) && !self.md_allows(id)
    }

    /// The fields of the table and image panels that Markdown cannot write are grey
    pub(crate) fn md_off_id(&self, id: &str) -> bool {
        // A shape is saved as an SVG file with its definition: its size, fill and line stay
        if self.is_md_doc() && self.draw_sel.is_none() && self.shape_sel.is_some() && (id.starts_with("sh-") || matches!(id, "i-w" | "i-h")) {
            return false;
        }
        if id.starts_with("adv-") || id.starts_with("i-") || id.starts_with("sh-") {
            return true;
        }
        id.starts_with("t-") && !(id.starts_with("t-row-") || id.starts_with("t-col-") || id.starts_with("t-del-") || id == "t-edit")
    }

    /// The id of the kind the cursor's paragraph is (the style gallery of the ribbon marks it)
    pub(crate) fn md_kind_id_now(&self) -> &'static str {
        self.md_kind_now().id()
    }

    /// A kind of the ribbon's style gallery was chosen in a Markdown or HTML document
    pub(crate) fn press_md_kind(&mut self, id: &str) {
        if let Some(k) = MdKind::from_id(id) {
            self.md_set_kind(k);
        }
    }

    /// What the cursor's paragraph is, for the buttons of the panel
    fn md_kind_now(&self) -> MdKind {
        self.rp_para().map(|p| kind_of(&p)).unwrap_or(MdKind::Normal)
    }

    /// Changes the paragraphs of the selection (the one of the cursor when nothing is selected)
    /// in the document and puts the text of the editor back as the document has it
    fn md_edit_paras(&mut self, f: impl Fn(&typeset::Document, &mut typeset::Paragraph)) {
        self.checkpoint(false);
        let cur = self.ed.cursor();
        self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        let range = self.doc.para_range(self.ed.selection());
        for pi in range {
            let Some(mut p) = self.doc.paragraphs().nth(pi).cloned() else { continue };
            f(&self.doc, &mut p);
            if let Some(q) = self.doc.paragraphs_mut().nth(pi) {
                *q = p;
            }
        }
        self.ed = Editor::new(&self.doc.body_text());
        let len = self.ed.text().len();
        self.ed.move_to(cur.min(len), false);
        self.dirty = true;
        self.relayout();
    }

    /// Makes the paragraphs of the selection a paragraph of this kind
    pub(crate) fn md_set_kind(&mut self, kind: MdKind) {
        if self.target != Target::Body {
            self.status = self.not_here_text().into();
            return;
        }
        self.md_edit_paras(move |doc, p| {
            if kept_as_is(p) {
                return;
            }
            typeset::md::set_task(doc, p, false);
            match kind {
                MdKind::Normal => {
                    p.style = typeset::ParaStyle::Body;
                    p.style_id = None;
                }
                MdKind::Heading(n) => {
                    p.style = typeset::ParaStyle::Heading(n);
                    p.style_id = None;
                }
                MdKind::Quote => {
                    p.style = typeset::ParaStyle::Quote;
                    p.style_id = None;
                }
                MdKind::Code => {
                    p.style = typeset::ParaStyle::Body;
                    p.style_id = Some(CODE_STYLE.to_string());
                }
            }
            // A heading, a quote and a code block are not list items in Markdown
            if kind != MdKind::Normal {
                p.list = ListKind::None;
                p.indent = 0;
            }
        });
        self.status = ui::t!("md_kind_set").into();
    }

    /// The checklist button: a plain paragraph becomes a task item, a task item a plain paragraph
    fn md_toggle_checklist(&mut self) {
        if self.target != Target::Body {
            self.status = self.not_here_text().into();
            return;
        }
        let on = self.rp_para().is_some_and(|p| p.style_id.as_deref() != Some(TASK_STYLE));
        self.md_edit_paras(move |doc, p| {
            if kept_as_is(p) {
                return;
            }
            if on {
                p.style = typeset::ParaStyle::Body;
                p.list = ListKind::None;
                p.indent = 0;
            }
            typeset::md::set_task(doc, p, on);
        });
        self.status = ui::t!("md_kind_set").into();
    }

    /// The button of inline code: the style the readers give the characters of a code span
    fn md_toggle_code_span(&mut self) {
        let on = self.doc.char_format_at(self.ed.selection()).style_id.as_deref() != Some(MONO_STYLE);
        self.toggle(move |f| f.style_id = on.then(|| MONO_STYLE.to_string()));
    }

    /// Puts a horizontal rule under the paragraph of the cursor (and a paragraph after it when
    /// nothing follows), with the cursor in the paragraph after the rule
    fn md_insert_rule(&mut self) {
        self.md_insert_block(typeset::Block::Para(typeset::md::rule_paragraph()), ui::t!("md_rule_put"));
    }

    /// Puts `block` under the paragraph of the cursor (and a paragraph after it when nothing
    /// follows), with the cursor in the paragraph after it
    fn md_insert_block(&mut self, block: typeset::Block, said: &'static str) {
        if self.target != Target::Body {
            self.status = ui::t!("md_not_here").into();
            return;
        }
        self.checkpoint(false);
        self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        let (pi, _) = self.cursor_para();
        let at_blocks: Vec<usize> = self
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
            .map(|(i, _)| i)
            .collect();
        let Some(&bi) = at_blocks.get(pi) else { return };
        self.doc.insert_block(bi + 1, block);
        if !matches!(self.doc.blocks.get(bi + 2), Some(typeset::Block::Para(_))) {
            self.doc.insert_block(bi + 2, typeset::Block::Para(Default::default()));
        }
        // The start of the paragraph after the block
        let at: usize = self.doc.blocks[..bi + 2]
            .iter()
            .filter_map(|b| match b {
                typeset::Block::Para(p) => Some(p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1),
                _ => None,
            })
            .sum();
        self.ed = Editor::new(&self.doc.body_text());
        let len = self.ed.text().len();
        self.ed.move_to(at.min(len), false);
        self.dirty = true;
        self.relayout();
        self.follow_caret();
        self.status = said.into();
    }

    /// The embed button of the HTML panel: the selected text, or the text on the clipboard, is the
    /// address of a video or a map. The page is not loaded here; the placeholder shows the
    /// service and the address
    fn html_embed(&mut self, cx: &mut Context<Self>) {
        let sel = self.ed.selection();
        let typed = if sel.start < sel.end { self.ed.text()[sel].to_string() } else { String::new() };
        let from_clip = || cx.read_from_clipboard().and_then(|i| i.text()).unwrap_or_default();
        let url = typeset::html_doc::embed_address(&typed).or_else(|| typeset::html_doc::embed_address(&from_clip()));
        match url {
            Some(u) => self.md_insert_block(typeset::Block::Para(typeset::html_doc::embed_paragraph(&u)), ui::t!("html_embed_put")),
            None => self.status = ui::t!("html_embed_address").into(),
        }
    }

    /// A press on a button of the Markdown panel that is not a ribbon button
    pub(crate) fn md_press(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.is_marked_doc() {
            self.status = ui::t!("md_only_in_markdown").into();
            return;
        }
        if let Some(kind) = MdKind::from_id(id) {
            self.md_set_kind(kind);
            return;
        }
        match id {
            "mdp-code" => self.md_toggle_code_span(),
            // HTML has no checklist (a form's check box is a form)
            "mdp-checklist" if self.is_html_doc() => self.status = self.not_here_text().into(),
            "mdp-checklist" => self.md_toggle_checklist(),
            "mdp-rule" => self.md_insert_rule(),
            "mdp-embed" | "mdp-cols2" | "mdp-cols3" | "mdp-gallery" if !self.is_html_doc() => self.status = ui::t!("md_not_here").into(),
            "mdp-embed" => self.html_embed(cx),
            "mdp-cols2" => self.md_insert_block(typeset::html_doc::columns_block(2, "columns columns-2"), ui::t!("html_columns_put")),
            "mdp-cols3" => self.md_insert_block(typeset::html_doc::columns_block(3, "columns columns-3"), ui::t!("html_columns_put")),
            "mdp-gallery" => self.md_insert_block(typeset::html_doc::columns_block(3, "gallery"), ui::t!("html_columns_put")),
            _ => {}
        }
    }

    /// Whether the panel of the paragraph is the Markdown panel now
    #[cfg(test)]
    pub(crate) fn rp_is_markdown(&mut self) -> bool {
        self.rp_kind_shown() == crate::rpanel::RpKind::Paragraph && self.is_marked_doc()
    }

    /// The label and the icon the ribbon gives the button `id`
    fn md_ribbon_item(id: &str) -> Option<(&'static str, &'static str)> {
        ribbon::writer_tabs().iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == id).map(|c| (c.label, c.icon))
    }

    /// One row of the Markdown panel: the icon of the ribbon (when the button has one) and the
    /// label; `on` draws it pressed. The press runs the command `id`
    fn md_row(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, icon: Option<&'static str>, label: String, on: bool, w: Option<f32>) -> gpui::Stateful<gpui::Div> {
        let indent = w.is_none();
        let c = look.c;
        let us = look.us;
        let dark = c.toolbar.r + c.toolbar.g + c.toolbar.b < 1.5;
        let mut d = div().id(SharedString::from(format!("mdp-{id}"))).h(px(us * 24.0)).px(px(us * 4.0)).flex().flex_row().items_center().gap(px(us * 6.0))
            .rounded(px(us * 2.0)).text_size(px(us * 11.0)).text_color(c.text).cursor_pointer()
            .bg(if on { c.pressed } else { gpui::transparent_black().into() })
            .hover(move |s| s.bg(c.hover));
        d = match w {
            Some(w) => d.w(px(us * w)),
            None => d.w_full(),
        };
        // A row without an icon stands in line with the rows that have one
        if icon.is_none() && indent {
            d = d.child(div().flex_none().w(px(us * 20.0)));
        }
        if let Some(icon) = icon {
            let pic = if ui::icon_has_colour(icon) {
                gpui::img(SharedString::from(format!("icons/{}/{icon}.svg", if dark { "cd" } else { "cl" }))).size(px(us * 20.0)).flex_none().into_any_element()
            } else {
                gpui::svg().path(SharedString::from(format!("icons/{icon}.svg"))).size(px(us * 20.0)).flex_none().text_color(c.icon).into_any_element()
            };
            d = d.child(pic);
        }
        d.child(div().flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().child(SharedString::from(label)))
            .on_click(cx.listener(move |t, _, _, cx| {
                // A button of the ribbon runs as the ribbon does; the rest are ours
                t.run_cmd(id, cx);
                cx.notify()
            }))
    }

    /// The row of a button that the ribbon has too: its label and icon
    fn md_ribbon_row(&self, cx: &mut Context<Self>, look: &Look, id: &'static str, on: bool) -> gpui::Stateful<gpui::Div> {
        debug_assert!(FROM_RIBBON.contains(&id));
        let (label, icon) = Self::md_ribbon_item(id).unwrap_or((id, id));
        self.md_row(cx, look, id, Some(icon), label.to_string(), on, None)
    }

    /// The panel of a Markdown document, in the place of the paragraph panel: the kind of the
    /// paragraph, the marks of the text, and the other blocks
    pub(crate) fn rp_markdown(&self, cx: &mut Context<Self>, look: &Look) -> gpui::Div {
        let us = look.us;
        let now = self.md_kind_now();
        let para = self.rp_para();
        let task = para.as_ref().is_some_and(|p| p.style_id.as_deref() == Some(TASK_STYLE));
        let list = para.as_ref().map(|p| if task { ListKind::None } else { p.list }).unwrap_or(ListKind::None);
        let fmt = self.doc.char_format_at(self.ed.selection());
        let html = self.is_html_doc();
        let mut d = div().flex().flex_col().gap(px(us * 2.0));
        // The kind of the paragraph, two to a row
        d = d.child(look.header(ui::t!("md_kind")).mb(px(us * 2.0)));
        let kinds: [(MdKind, String); 9] = [
            (MdKind::Normal, ui::t!("normal").to_string()),
            (MdKind::Quote, ui::t!("md_quote").to_string()),
            (MdKind::Heading(1), ui::t!("md_h1").to_string()),
            (MdKind::Heading(2), ui::t!("md_h2").to_string()),
            (MdKind::Heading(3), ui::t!("md_h3").to_string()),
            (MdKind::Heading(4), ui::t!("md_h4").to_string()),
            (MdKind::Heading(5), ui::t!("md_h5").to_string()),
            (MdKind::Heading(6), ui::t!("md_h6").to_string()),
            (MdKind::Code, ui::t!("md_code_block").to_string()),
        ];
        let mut row = div().flex().flex_row().flex_wrap().gap(px(us * 2.0));
        for (k, label) in kinds {
            let wide = k == MdKind::Code;
            let mut r = self.md_row(cx, look, k.id(), None, label, !task && now == k, if wide { Some(178.0) } else { Some(88.0) });
            // A heading shows the Markdown mark (`#` to `######`) as its tooltip
            if let MdKind::Heading(n) = k {
                let tip = "#".repeat(n as usize);
                r = r.tooltip(move |_, cx| cx.new(|_| crate::view::Tip(tip.clone().into(), us)).into());
            }
            row = row.child(r);
        }
        d = d.child(row);
        d = d.child(look.sep());
        // The marks of the text
        d = d.child(look.header(ui::t!("md_text")).mb(px(us * 2.0)));
        d = d.child(self.md_ribbon_row(cx, look, "bold", fmt.bold));
        d = d.child(self.md_ribbon_row(cx, look, "italic", fmt.italic));
        if html {
            d = d.child(self.md_ribbon_row(cx, look, "underline", fmt.underline));
        }
        d = d.child(self.md_ribbon_row(cx, look, "strikeout", fmt.strike));
        d = d.child(self.md_row(cx, look, "mdp-code", None, ui::t!("md_code").to_string(), fmt.style_id.as_deref() == Some(MONO_STYLE), None));
        d = d.child(self.md_ribbon_row(cx, look, "inshyperlink", fmt.link.is_some()));
        d = d.child(look.sep());
        // The other blocks
        d = d.child(look.header(ui::t!("md_other")).mb(px(us * 2.0)));
        d = d.child(self.md_ribbon_row(cx, look, "markers", list == ListKind::Bullet));
        d = d.child(self.md_ribbon_row(cx, look, "numbering", list == ListKind::Number));
        if !html {
            d = d.child(self.md_row(cx, look, "mdp-checklist", None, ui::t!("md_checklist").to_string(), task, None));
        }
        d = d.child(self.md_ribbon_row(cx, look, "instable", false));
        d = d.child(self.md_ribbon_row(cx, look, "insimage", false));
        if !html {
            d = d.child(self.md_ribbon_row(cx, look, "insshape", false));
        }
        d = d.child(self.md_row(cx, look, "mdp-rule", None, ui::t!("md_rule").to_string(), false, None));
        if !html {
            d = d.child(self.md_ribbon_row(cx, look, "footnote", false));
        }
        // What a web page holds besides text: an embedded video or map, columns and a gallery
        if html {
            d = d.child(look.sep());
            d = d.child(look.header(ui::t!("html_layout")).mb(px(us * 2.0)));
            d = d.child(self.md_row(cx, look, "mdp-embed", None, ui::t!("html_embed").to_string(), false, None));
            d = d.child(self.md_row(cx, look, "mdp-cols2", None, ui::t!("html_cols2").to_string(), false, None));
            d = d.child(self.md_row(cx, look, "mdp-cols3", None, ui::t!("html_cols3").to_string(), false, None));
            d = d.child(self.md_row(cx, look, "mdp-gallery", None, ui::t!("html_gallery").to_string(), false, None));
        }
        d
    }

    /// `body` drawn faint and out of reach: a field of the table or image panel that Markdown
    /// cannot write
    pub(crate) fn rp_off(&self, look: &Look, body: impl IntoElement) -> gpui::Div {
        div().relative().opacity(look.c.disabled_opacity).child(body)
            .child(div().absolute().top(px(0.0)).left(px(0.0)).size_full().occlude())
    }
}

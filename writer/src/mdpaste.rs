//! Pasting Markdown text (the "Copy" button of an AI chat) as headings, lists, tables and code
//! (`typeset::md_paste`). Ctrl+Shift+V pastes the characters as they are

use super::*;

/// The HTML beside the text of the clipboard. Tests give their own: they must not read the
/// clipboard of the screen they run on
pub(crate) fn clip_html(text: &str) -> Option<String> {
    #[cfg(test)]
    {
        let _ = text;
        TEST_HTML.with(|h| h.borrow().clone())
    }
    #[cfg(not(test))]
    ui::cliphtml::read(text)
}
#[cfg(test)]
thread_local! {
    pub(crate) static TEST_HTML: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

impl Writer {
    /// Ctrl+Shift+V: the characters of the clipboard, with no look and no conversion
    pub(crate) fn paste_plain(&mut self, _: &ui::PasteValues, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_with(true, cx);
    }

    /// Pastes `text` as the blocks its Markdown means. False when it is not clearly Markdown, or
    /// when the caret is where only characters go: the source view of an .adoc, a plain text file,
    /// a box of the window, a header, a code block, a form field, a document that is locked
    pub(crate) fn paste_markdown(&mut self, text: &str) -> bool {
        if !self.takes_markdown() {
            return false;
        }
        let Some(pasted) = typeset::md_paste::read(text) else { return false };
        let done = self.paste_made(pasted.blocks_for(&self.doc, !self.native));
        if done {
            self.status = ui::t!("pasted_markdown").into();
        }
        done
    }

    /// Pastes the HTML that a browser, Word or another program put beside `text`. False when it
    /// says no more than the text, or where only characters go (as for Markdown)
    pub(crate) fn paste_html(&mut self, html: &str, text: &str) -> bool {
        if !self.takes_markdown() {
            return false;
        }
        typeset::html_paste::read(html, text, &self.doc, !self.native).is_some_and(|blocks| self.paste_made(blocks))
    }

    /// Whether a paste here can become blocks at all
    pub(crate) fn takes_blocks(&self) -> bool {
        self.takes_markdown()
    }

    /// Blocks made from the text of another program
    fn paste_made(&mut self, mut blocks: Vec<typeset::Block>) -> bool {
        if blocks.is_empty() {
            return false;
        }
        if self.target == Target::Body {
            let one = matches!(blocks.as_slice(), [typeset::Block::Para(p)] if is_plain(p) && !has_break(p));
            if one && self.extent.is_none() {
                self.paste_paras(blocks)
            } else {
                self.dress_for_docx(&mut blocks);
                self.paste_md_blocks(blocks)
            }
        } else {
            // A cell takes paragraphs; a table or a code block in a cell stays text
            blocks.iter().all(|b| matches!(b, typeset::Block::Para(p) if p.raw_adoc.is_none() && !has_break(p))) && {
                self.dress_for_docx(&mut blocks);
                self.paste_paras(blocks)
            }
        }
    }

    fn takes_markdown(&self) -> bool {
        let plain_file = self.path.as_deref().and_then(|p| p.extension()).and_then(|e| e.to_str()).is_some_and(crate::doc::is_plain_ext);
        if self.code.is_some() || plain_file || self.prot_mode().is_some() || !std::ptr::eq::<Editor>(self.editor_ref(), &self.ed) {
            return false;
        }
        if self.target != Target::Body {
            return self.extent.is_none() && !self.in_external_table();
        }
        if self.extent.is_some() {
            return true;
        }
        let (pi, _) = self.cursor_para();
        let in_code = self.doc.paragraphs().nth(pi).and_then(|p| p.style_id.as_deref()).is_some_and(typeset::adoc::is_mono_block);
        !in_code && !self.raw_para_at_cursor() && self.field_at_edit(self.ed.selection().start).is_none()
    }

    /// The styles of the document for the headings, the quotes and the lists, as the buttons of
    /// the ribbon give them, and the width of the tables
    fn dress_for_docx(&mut self, blocks: &mut [typeset::Block]) {
        if self.native {
            return;
        }
        let by_id = self.styles_by_id();
        let list_par = self.list_paragraph_id();
        let (pi, _) = self.cursor_para();
        let width = self.section_page_of(pi).measure_mm();
        for b in blocks {
            // The look the dialog of a link gives, and cells without the space that the style of
            // the text may have after a paragraph (the standard format of Word has 10 pt)
            let linked = |p: &mut typeset::Paragraph| {
                for f in p.runs.iter_mut().map(|r| &mut r.fmt).filter(|f| f.link.is_some() && f.color.is_none()) {
                    (f.underline, f.color) = (true, Some("0563C1".into()));
                }
            };
            match b {
                typeset::Block::Para(p) => linked(p),
                typeset::Block::Table(t) => {
                    for p in t.rows.iter_mut().flatten().flat_map(|c| &mut c.paragraphs) {
                        linked(p);
                        (p.before_explicit, p.after_explicit) = (true, true);
                    }
                }
            }
            match b {
                typeset::Block::Para(p) if by_id => {
                    if p.style != typeset::ParaStyle::Body {
                        p.style_id = self.role_style_id(p.style);
                    } else if p.list != ListKind::None {
                        p.style_id = list_par.clone();
                    }
                }
                typeset::Block::Para(_) => {}
                typeset::Block::Table(t) => {
                    let n = t.rows.first().map_or(1, |r| r.iter().map(|c| c.col_span.max(1) as usize).sum()).max(1);
                    t.col_mm = vec![width / n as f32; n];
                }
            }
        }
    }

    /// Paragraphs typed at the caret with their looks: a sentence goes into the sentence it is
    /// pasted in, and a cell takes its paragraphs
    fn paste_paras(&mut self, blocks: Vec<typeset::Block>) -> bool {
        let paras: Vec<typeset::Paragraph> = blocks.into_iter().filter_map(|b| match b { typeset::Block::Para(p) => Some(p), _ => None }).collect();
        let frag = typeset::Fragment { paras, starts_at_head: true, ends_at_tail: true };
        let (at, into_empty) = self.paste_spot();
        handler::replace(self, None, &frag.text());
        self.flush_target();
        self.put_fragment(at, &frag, into_empty);
        true
    }

    /// Whole blocks in the body: around them the paragraph of the caret is split, and an empty
    /// one is replaced. The caret goes to the end of what was pasted
    fn paste_md_blocks(&mut self, blocks: Vec<typeset::Block>) -> bool {
        if self.extent.is_some() {
            let all = self.all_selected();
            self.extent_remove();
            self.plain_after_all(all);
        }
        if self.ed.has_selection() {
            self.ed.insert("");
            self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        }
        let (_, into_empty) = self.paste_spot();
        let ends_in_text = matches!(blocks.last(), Some(typeset::Block::Para(_)));
        if !self.paste_blocks(&blocks) {
            return false;
        }
        // Where the paragraph after the pasted blocks starts, and that paragraph
        let caret = self.ed.cursor();
        let (pi, start) = self.cursor_para();
        let mut to = caret;
        if into_empty && ends_in_text {
            let bi = self.doc.blocks.iter().enumerate().filter(|(_, b)| matches!(b, typeset::Block::Para(_))).nth(pi).map(|(i, _)| i);
            let bare = |p: &typeset::Paragraph| {
                p.text_len() == 0 && p.sect.is_none() && p.anchors.is_empty() && p.images.is_empty() && p.images_new.is_empty()
                    && p.bookmarks.is_empty() && p.comments.is_empty() && p.fields.is_empty() && p.nested.is_none()
            };
            if let Some(bi) = bi.filter(|i| matches!(&self.doc.blocks[*i], typeset::Block::Para(p) if bare(p))) {
                self.doc.remove_block(bi);
                self.retarget_fresh(Target::Body);
                to = caret.saturating_sub(1);
            }
        } else if ends_in_text && start == caret && caret > 0 && caret < self.ed.text().len() {
            to = caret - 1;
        } else if !ends_in_text && matches!(self.doc.blocks.last(), Some(typeset::Block::Table(_))) {
            // A paragraph after a table at the end, to go on writing in
            let end = self.doc.blocks.len();
            self.doc.insert_block(end, typeset::Block::Para(Default::default()));
            self.retarget_fresh(Target::Body);
            to = self.ed.text().len();
        }
        self.ed.move_to(to.min(self.ed.text().len()), false);
        self.relayout_keep();
        self.follow_caret();
        true
    }
}

/// A paragraph that is no heading, list item, code or picture
fn is_plain(p: &typeset::Paragraph) -> bool {
    p.style == typeset::ParaStyle::Body
        && p.list == ListKind::None
        && p.style_id.is_none()
        && p.raw_adoc.is_none()
        && p.shade.is_none()
        && !p.border.bottom
        && p.images_new.is_empty()
}

/// A line break inside the paragraph: the editor would take it for the end of the paragraph
fn has_break(p: &typeset::Paragraph) -> bool {
    p.runs.iter().any(|r| r.text.contains('\n'))
}

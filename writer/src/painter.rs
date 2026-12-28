//! The format painter: the button copies the character format at the caret and the format of its
//! paragraph, and the next selection made with the mouse or the keyboard takes it. A single click
//! in the text gives it to the word there and to the paragraph, as in Euro-Office. Pressing the button twice quickly keeps the painter on for
//! several uses. Esc or pressing the button again drops it.

use crate::*;

/// What the painter carries
#[derive(Clone, Debug)]
pub(crate) struct Painter {
    fmt: typeset::CharFormat,
    size: Option<f32>,
    font: Option<String>,
    /// The paragraph the format was copied from
    para: Option<typeset::Paragraph>,
    /// Where the copy was taken: that selection itself is not a target
    from: std::ops::Range<usize>,
    /// Kept on for several uses (the button pressed twice quickly)
    sticky: bool,
    at: std::time::Instant,
}

impl Writer {
    /// The format painter button: copy the format at the caret, or drop the copy
    pub(crate) fn painter_toggle(&mut self) {
        if let Some(p) = self.painter.as_mut() {
            // A second press within the double click time keeps the painter on
            if !p.sticky && p.at.elapsed() < std::time::Duration::from_millis(400) {
                p.sticky = true;
                return;
            }
            self.painter = None;
            self.status = ui::t!("back_text_editing").into();
            return;
        }
        let sel = self.ed.selection();
        let text = self.ed.text();
        let _ = text;
        // The paragraph's format goes along always (sdkjs `Document_Format_Copy` takes both)
        let para = self.rp_para();
        let mut fmt = self.doc.char_format_at(sel.clone());
        // What belongs to the place and not to the look stays where it is
        fmt.field = None;
        fmt.merge = None;
        fmt.ruby = None;
        fmt.footnote = None;
        fmt.sdt = None;
        fmt.sdt_raw = None;
        fmt.link = None;
        self.painter = Some(Painter {
            fmt,
            size: self.doc.size_at(sel.clone()),
            font: self.doc.font_at(sel.clone()),
            para,
            from: sel,
            sticky: false,
            at: std::time::Instant::now(),
        });
    }

    /// Gives the copied format to the selection and puts the painter away
    pub(crate) fn painter_apply(&mut self) {
        if self.target != Target::Body {
            return;
        }
        let Some(p) = self.painter.clone() else { return };
        // The selection the copy was taken from is not a target
        if self.ed.selection() == p.from {
            return;
        }
        // A click without a selection takes the word at the caret and its paragraph
        let sel = if self.ed.has_selection() {
            self.ed.selection()
        } else {
            let at = self.ed.selection().start;
            crate::fmtscope::eo_word(&self.ed.text(), at).unwrap_or(at..at)
        };
        if !p.sticky {
            self.painter = None;
        }
        self.acted = false;
        self.checkpoint(false);
        self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        if !sel.is_empty() {
            let fmt = p.fmt.clone();
            self.doc.apply_char_format(sel.clone(), move |f| {
                let mut n = fmt.clone();
                n.field = f.field.take();
                n.merge = f.merge.take();
                n.ruby = f.ruby.take();
                n.footnote = f.footnote.take();
                n.sdt = f.sdt.take();
                n.sdt_raw = f.sdt_raw.take();
                n.link = f.link.take();
                *f = n;
            });
            match p.size {
                Some(pt) => self.doc.apply_size(sel.clone(), move |_| pt),
                None => self.doc.set_size(sel.clone(), None),
            }
            if let Some(font) = p.font {
                self.doc.apply_font(sel.clone(), Some(font));
            }
        }
        if let Some(src) = p.para {
            self.doc.apply_para(sel, move |q| {
                q.align = src.align;
                q.align_explicit = src.align_explicit;
                q.indent = src.indent;
                q.left_twips = src.left_twips;
                q.right_twips = src.right_twips;
                q.first_line_chars = src.first_line_chars;
                q.first_line_twips = src.first_line_twips;
                q.indent_explicit = src.indent_explicit;
                q.ind_chars = src.ind_chars.clone();
                q.line_spacing = src.line_spacing;
                q.line_explicit = src.line_explicit;
                q.line_pt = src.line_pt;
                q.space_before_pt = src.space_before_pt;
                q.space_after_pt = src.space_after_pt;
                q.before_explicit = src.before_explicit;
                q.after_explicit = src.after_explicit;
                q.auto_before = src.auto_before;
                q.auto_after = src.auto_after;
                q.tab_stops = src.tab_stops.clone();
                q.tabs_explicit = src.tabs_explicit;
                q.keep_next = src.keep_next;
                q.keep_lines = src.keep_lines;
                q.shade = src.shade.clone();
                q.border = src.border;
                q.border_explicit = src.border_explicit;
                q.boxed = src.boxed;
                q.style = src.style;
                q.style_id = src.style_id.clone();
            });
        }
        self.dirty = true;
        self.relayout_keep();
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[gpui::test]
    fn the_painter_copies_the_format_at_the_caret_to_the_next_selection(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.ed = Editor::new("abcdef");
            this.relayout();
            // "abc" bold
            this.ed.move_to(0, false);
            this.ed.move_to(3, true);
            this.run_cmd("bold", cx);
            // copy from inside the bold text
            this.ed.move_to(1, false);
            this.run_cmd("copystyle", cx);
            assert!(this.painter.is_some());
            // select "ef" and let go of the mouse
            this.ed.move_to(4, false);
            this.ed.move_to(6, true);
            this.painter_apply();
            assert!(this.painter.is_none(), "the painter is used once");
            assert!(this.doc.char_format_at(4..6).bold, "ef took the bold");
            assert!(!this.doc.char_format_at(3..4).bold, "d was not touched");
            // Esc drops a copy
            this.ed.move_to(1, false);
            this.run_cmd("copystyle", cx);
            this.cancel_now(cx);
            assert!(this.painter.is_none());
        });
    }

    /// A whole paragraph as the source brings its paragraph format too; the second press
    /// keeps the painter on; a selection made with the keyboard is a target as well
    #[gpui::test]
    fn the_painter_copies_paragraph_format_and_can_stay_on(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.ed = Editor::new("one\ntwo\nthree");
            this.relayout();
            // the first paragraph: centred
            this.ed.move_to(0, false);
            this.run_cmd("align-center", cx);
            // select the whole paragraph and copy
            this.ed.move_to(0, false);
            this.ed.move_to(3, true);
            this.run_cmd("copystyle", cx);
            assert!(this.painter.as_ref().unwrap().para.is_some());
            // a quick second press keeps it on
            this.run_cmd("copystyle", cx);
            assert!(this.painter.as_ref().unwrap().sticky);
            // two uses
            for (a, b) in [(4, 7), (8, 13)] {
                this.ed.move_to(a, false);
                this.ed.move_to(b, true);
                this.painter_apply();
                assert!(this.painter.is_some(), "stays on");
            }
            assert_eq!(this.doc.paragraphs().nth(1).unwrap().align, typeset::Align::Center);
            assert_eq!(this.doc.paragraphs().nth(2).unwrap().align, typeset::Align::Center);
        });
    }

    /// The paragraph format goes along from any caret, and one click on a word gives the format to
    /// that word and its paragraph
    #[gpui::test]
    fn one_click_applies_the_copied_character_and_paragraph_format(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.native = false;
            this.ed = Editor::new("one two\nthree four");
            this.relayout();
            // the first paragraph: centred, the word "two" bold
            this.ed.move_to(5, false);
            this.run_cmd("align-center", cx);
            this.ed.move_to(4, false);
            this.ed.move_to(7, true);
            this.run_cmd("bold", cx);
            // copy with the caret inside "two" only
            this.ed.move_to(5, false);
            this.run_cmd("copystyle", cx);
            assert!(this.painter.as_ref().unwrap().para.is_some(), "the paragraph format is copied without a selection");
            // one click on "four": no selection
            this.ed.move_to(15, false);
            this.painter_apply();
            assert!(this.painter.is_none());
            assert!(this.doc.char_format_at(14..18).bold, "the word took the bold");
            assert!(!this.doc.char_format_at(8..13).bold, "the rest of the paragraph did not");
            assert_eq!(this.doc.paragraphs().nth(1).unwrap().align, typeset::Align::Center, "the paragraph took the alignment");
        });
    }
}

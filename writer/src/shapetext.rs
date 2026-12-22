//! Text typed into a shape (Euro-Office: double click on a shape, Enter, or just typing while
//! it is selected; Esc or a click outside leaves). The text is the shape's own (`look.text`), so
//! it is drawn at once, saved as `wps:txbx` and is one run of typing in Undo.

use crate::*;

impl Writer {
    /// Starts typing in shape `i`. The caret goes to the end of its text
    pub(crate) fn shape_text_begin(&mut self, i: usize) -> bool {
        if self.view_only || i >= self.doc.shapes.len() || self.code.is_some() {
            return false;
        }
        let text = self.doc.shapes[i].look.text.clone().unwrap_or_default();
        self.shape_ed = Editor::new(&text);
        let end = self.shape_ed.text().len();
        self.shape_ed.move_to(end, false);
        self.shape_text = Some(i);
        self.box_text = false;
        self.shape_drag = None;
        true
    }

    /// Starts typing in the text box of the drawing `i` (a text box that a docx has, picked on
    /// the page); the caret goes to the end of its text. Paragraph and run formats, tables and the
    /// copy for older readers stay as the file has them (`typeset::edited_text_box`)
    pub(crate) fn box_text_begin(&mut self, i: usize) -> bool {
        if self.view_only || self.code.is_some() || !self.draw_grp.is_empty() {
            return false;
        }
        let Some(a) = self.doc.drawing_anchors().get(i).cloned() else { return false };
        if a.contains("<wpg:wgp") {
            return false;
        }
        let Some(lines) = typeset::text_box_lines(&a) else { return false };
        self.shape_ed = Editor::new(&lines.join("\n"));
        let end = self.shape_ed.text().len();
        self.shape_ed.move_to(end, false);
        self.shape_text = Some(i);
        self.box_text = true;
        self.draw_drag = None;
        true
    }

    /// Leaves the text of the shape; the shape stays selected
    pub(crate) fn shape_text_end(&mut self) -> bool {
        self.shape_text.take().is_some()
    }

    /// The typed text goes into the shape and the page is drawn again
    pub(crate) fn shape_text_edited(&mut self, i: usize) {
        if self.box_text {
            let t = self.shape_ed.text().to_string();
            self.doc.edit_drawing(i, &typeset::DrawingEdit { text: Some(t), ..Default::default() });
            self.dirty = true;
            self.relayout_keep();
            return;
        }
        let Some(sp) = self.doc.shapes.get_mut(i) else {
            self.shape_text = None;
            return;
        };
        let t = self.shape_ed.text().to_string();
        sp.look.text = if t.is_empty() { None } else { Some(t) };
        self.dirty = true;
        self.relayout_keep();
    }
}

impl Writer {
    /// The caret stands behind a field (text, combo, drop-down, date …) of the body: arms the
    /// look the next typed text takes, which is the look of the field without the field, so
    /// what is typed stands outside it. True when the caret is at the end of the field and it
    /// was not armed before. A check box or a radio button needs nothing: typing next to it is
    /// always outside (the engine does that)
    pub(crate) fn sdt_step_out(&mut self) -> bool {
        if self.target != Target::Body || self.ed.has_selection() || self.view_only {
            return false;
        }
        let pos = self.ed.cursor();
        if self.pending_here().is_some_and(|p| p.tpl.fmt.sdt.is_none()) {
            return false;
        }
        let Some(range) = self.doc.sdt_range_at(pos).filter(|r| r.end == pos && r.start < r.end) else {
            return false;
        };
        let Some(mut tpl) = self.doc.run_at_pos(pos).cloned() else { return false };
        if !tpl.fmt.sdt.as_deref().is_some_and(|s| {
            !matches!(s.kind, typeset::SdtKind::Checkbox | typeset::SdtKind::Radio)
        }) {
            return false;
        }
        let _ = range;
        tpl.text.clear();
        tpl.fmt.sdt = None;
        tpl.fmt.sdt_raw = None;
        self.pending_fmt = Some(fmtscope::PendingFmt { target: self.target, pos, len0: self.ed.text().len(), tpl });
        true
    }
}

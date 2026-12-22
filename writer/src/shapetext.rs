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
        self.shape_drag = None;
        true
    }

    /// Leaves the text of the shape; the shape stays selected
    pub(crate) fn shape_text_end(&mut self) -> bool {
        self.shape_text.take().is_some()
    }

    /// The typed text goes into the shape and the page is drawn again
    pub(crate) fn shape_text_edited(&mut self, i: usize) {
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

//! Text typed into a shape or text box on the sheet, as Euro-Office does it: with a shape
//! selected, typing (also through an input method) starts the text in the shape at once, and
//! a double click or Enter puts the caret in it. Esc or a click outside leaves it, and
//! everything typed is one step of Undo. While it is edited the text lives in the editor of
//! the `shape-text` prompt (no window is shown for it), so the caret, the selection and the
//! keys of any other field work in it.

use crate::*;

/// The text in a shape, one line for each paragraph (`a:p`, ECMA-376 21.1.2.2.6)
pub(crate) const KIND: &str = "shape-text";

impl Calc {
    /// The shape that takes text: the selected shape made in the app
    pub(crate) fn text_shape(&self) -> Option<usize> {
        let i = self.shape_sel?;
        let sp = self.sheet().shapes_new.get(i)?;
        // A line or a freehand stroke has no inside
        (sp.points.is_empty() && !matches!(sp.kind.as_str(), "ink" | "marker" | "spark" | "line")).then_some(i)
    }

    /// The text of a shape is being edited
    pub(crate) fn shape_text_active(&self) -> bool {
        matches!(&self.prompt, Some((k, _)) if *k == KIND)
    }

    /// Starts the text of the selected shape, with the caret at the end. False when there is
    /// no such shape or something else has the keys.
    pub(crate) fn begin_shape_text(&mut self) -> bool {
        if self.shape_text_active() {
            return true;
        }
        if self.prompt.is_some() || self.form.is_some() || self.part_ro() || self.sheet().protected {
            return false;
        }
        let Some(i) = self.text_shape() else { return false };
        let cur = self.sheet().shapes_new[i].text.clone().unwrap_or_default();
        self.prompt = Some((KIND, Editor::new(&cur)));
        if let Some((_, ed)) = &mut self.prompt {
            ed.move_to(cur.len(), false);
        }
        self.status = ui::t!("text_set_shape_goes").into();
        true
    }

    /// Typing reaches a selected shape: its text starts, unless another field has the keys
    pub(crate) fn shape_takes_typing(&mut self) -> bool {
        if self.shape_text_active() {
            return true;
        }
        if self.file_page_field() || self.name_edit.is_some() || self.fn_dlg.is_some() || self.fn_args.is_some()
            || self.pick_filter.is_some() || self.dv_dlg.is_some() || self.macro_dlg.is_some() || self.sp_focus
            || self.filter_panel.is_some() || self.key_hint.is_some()
        {
            return false;
        }
        self.begin_shape_text()
    }

    /// Leaves the text: what was typed is written to the shape in one step of Undo
    pub(crate) fn finish_shape_text(&mut self) {
        let Some((KIND, ed)) = self.prompt.take() else { return };
        let Some(i) = self.shape_sel else { return };
        if self.sheet().shapes_new.len() <= i {
            return;
        }
        let text = ed.text().to_string();
        let new = (!text.is_empty()).then_some(text);
        if self.sheet().shapes_new[i].text == new {
            return;
        }
        self.checkpoint();
        self.sheet_mut().shapes_new[i].text = new;
        self.dirty = true;
    }

    /// Enter in the text of a shape starts a new line
    pub(crate) fn shape_text_newline(&mut self) {
        if let Some((_, ed)) = &mut self.prompt {
            ed.insert("\n");
        }
    }

    /// The start and the end of the line the caret is in (byte positions)
    fn line_span(t: &str, at: usize) -> (usize, usize) {
        let s = t[..at].rfind('\n').map_or(0, |p| p + 1);
        let e = t[at..].find('\n').map_or(t.len(), |p| at + p);
        (s, e)
    }

    /// Home and End in the text of a shape go to the start and the end of the line
    pub(crate) fn shape_text_home_end(&mut self, end: bool, extend: bool) {
        if let Some((_, ed)) = &mut self.prompt {
            let (s, e) = Self::line_span(ed.text(), ed.cursor());
            ed.move_to(if end { e } else { s }, extend);
        }
    }

    /// Up and Down in the text of a shape keep the column of the caret
    pub(crate) fn shape_text_updown(&mut self, down: bool, extend: bool) {
        if let Some((_, ed)) = &mut self.prompt {
            let t = ed.text().to_string();
            let at = ed.cursor().min(t.len());
            let (s, e) = Self::line_span(&t, at);
            let col = t[s..at].chars().count();
            let to = if down {
                if e >= t.len() {
                    t.len()
                } else {
                    let (s2, e2) = Self::line_span(&t, e + 1);
                    s2 + t[s2..e2].chars().take(col).map(char::len_utf8).sum::<usize>()
                }
            } else if s == 0 {
                0
            } else {
                let (s2, e2) = Self::line_span(&t, s - 1);
                s2 + t[s2..e2].chars().take(col).map(char::len_utf8).sum::<usize>()
            };
            ed.move_to(to, extend);
        }
    }

    /// The look a shape of the gallery has in Euro-Office: filled with accent 1, an outline
    /// of its darker shade, the text in the light colour, centred both ways
    pub(crate) fn default_shape_look(sp: &mut book::SheetShape) {
        sp.fill = Some("4472C4".into());
        sp.line = Some("2F528F".into());
        sp.text_fmt.color = Some("FFFFFF".into());
        sp.text_fmt.align = book::HAlign::Center;
        sp.text_fmt.anchor = book::TextAnchor::Middle;
    }

    /// The buttons of the Home tab act on the text of the selected shape: bold, size, font,
    /// colour, alignment and strikethrough. Returns whether a shape took the change.
    pub(crate) fn shape_fmt(&mut self, f: &dyn Fn(&mut CellFormat)) -> bool {
        let Some(i) = self.text_shape() else { return false };
        let before = Self::shape_look(&self.sheet().shapes_new[i]);
        let mut after = before.clone();
        f(&mut after);
        if before == after {
            return true;
        }
        self.checkpoint();
        let tf = &mut self.sheet_mut().shapes_new[i].text_fmt;
        tf.bold = after.bold;
        tf.size_pt = after.size_c.map(|c| c as f32 / 100.0);
        tf.color = after.color.clone();
        tf.font = after.font.clone();
        tf.strike = after.strike;
        tf.align = after.align;
        tf.anchor = match after.valign {
            book::VAlign::Top => book::TextAnchor::Top,
            book::VAlign::Middle => book::TextAnchor::Middle,
            _ => book::TextAnchor::Bottom,
        };
        self.dirty = true;
        true
    }

    /// The text format of a shape as the cell format the buttons read and change
    pub(crate) fn shape_look(sp: &book::SheetShape) -> CellFormat {
        let tf = &sp.text_fmt;
        CellFormat {
            bold: tf.bold,
            size_c: tf.size_pt.map(|p| (p * 100.0).round() as u32),
            color: tf.color.clone(),
            font: tf.font.clone(),
            strike: tf.strike,
            align: tf.align,
            valign: match tf.anchor {
                book::TextAnchor::Top => book::VAlign::Top,
                book::TextAnchor::Middle => book::VAlign::Middle,
                book::TextAnchor::Bottom => book::VAlign::Bottom,
            },
            ..Default::default()
        }
    }
}

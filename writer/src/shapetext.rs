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
    /// The look of the text being typed in a shape as a run, for the character buttons (a shape
    /// has one look for all its text). A text box of a file has no such look here
    pub(crate) fn shape_run(&self) -> Option<typeset::Run> {
        if self.box_text {
            return None;
        }
        let tf = &self.doc.shapes.get(self.shape_text?)?.look.text_fmt;
        let mut r = typeset::Run { text: String::new(), size_pt: tf.size_pt, font: tf.font.clone(), fmt: Default::default() };
        r.fmt.bold = tf.bold;
        r.fmt.strike = tf.strike;
        r.fmt.color = tf.color.clone();
        Some(r)
    }

    /// A character button pressed while text is typed in a shape: the look of the whole text of
    /// the shape changes, in one step of Undo
    pub(crate) fn shape_fmt_apply(&mut self, f: &dyn Fn(&mut typeset::Run)) {
        let (Some(i), Some(mut r)) = (self.shape_text, self.shape_run()) else { return };
        self.checkpoint(false);
        f(&mut r);
        let tf = &mut self.doc.shapes[i].look.text_fmt;
        tf.size_pt = r.size_pt;
        tf.font = r.font;
        tf.bold = r.fmt.bold;
        tf.strike = r.fmt.strike;
        tf.color = r.fmt.color;
        self.dirty = true;
        self.relayout_keep();
    }

    pub(crate) fn shape_align(&self) -> Option<Align> {
        if self.box_text {
            return None;
        }
        Some(match self.doc.shapes.get(self.shape_text?)?.look.text_fmt.align {
            book::HAlign::Center => Align::Center,
            book::HAlign::Right => Align::Right,
            _ => Align::Left,
        })
    }

    pub(crate) fn shape_set_align(&mut self, a: Align) {
        let (Some(i), false) = (self.shape_text, self.box_text) else { return };
        self.checkpoint(false);
        self.doc.shapes[i].look.text_fmt.align = match a {
            Align::Center => book::HAlign::Center,
            Align::Right => book::HAlign::Right,
            _ => book::HAlign::Left,
        };
        self.dirty = true;
        self.relayout_keep();
    }
}

/// Where the text typed into a shape stands on the roll: the box of the shape (mm, as
/// `drawing_rect`) and the lines the paper sets the text in
pub(crate) struct ShapeTextGeom {
    pub(crate) rect: [f32; 4],
    pub(crate) lay: paper::grid::ShapeTextLayout,
}

impl Writer {
    /// The place and the lines of the text being typed (`shape_ed`), the same lines the paper
    /// draws (`paper::grid::shape_text_layout`)
    pub(crate) fn shape_text_geom(&self) -> Option<ShapeTextGeom> {
        let i = self.shape_text?;
        let text = self.shape_ed.text();
        if !self.box_text {
            let sp = self.doc.shapes.get(i)?;
            let oy = self.page_offsets.get(sp.page).copied().unwrap_or(sp.page as f32 * self.pg.h_mm);
            let lay = paper::grid::shape_text_layout(&sp.look, text, sp.w_mm, sp.h_mm, 1.0);
            return Some(ShapeTextGeom { rect: [sp.x_mm, sp.y_mm + oy, sp.w_mm, sp.h_mm], lay });
        }
        let b = self.box_of((paper::BoxKind::Anchor, i))?;
        let rect = self.drawing_rect(b);
        // The look the paper gives the text of this box: the drawing that stands on its place
        let look = self
            .yosomono
            .iter()
            .find(|d| {
                d.page == b.page && (d.x_mm - b.x_mm).abs() < 1.0 && (d.y_mm - b.y_mm).abs() < 1.0 && (d.w_mm - b.w_mm).abs() < 1.0
            })
            .map(|d| d.look.clone())
            .unwrap_or_default();
        let lay = paper::grid::shape_text_layout(&look, text, b.w_mm, b.h_mm, 1.0);
        Some(ShapeTextGeom { rect, lay })
    }

    /// The look the text being typed is drawn with (a shape's own, or that of the text box's drawing)
    fn shape_look(&self) -> Option<book::SheetShape> {
        let i = self.shape_text?;
        if !self.box_text {
            return Some(self.doc.shapes.get(i)?.look.clone());
        }
        let b = self.box_of((paper::BoxKind::Anchor, i))?;
        self.yosomono
            .iter()
            .find(|d| d.page == b.page && (d.x_mm - b.x_mm).abs() < 1.0 && (d.y_mm - b.y_mm).abs() < 1.0 && (d.w_mm - b.w_mm).abs() < 1.0)
            .map(|d| d.look.clone())
    }

    /// The width of a letter as the paper draws it: the advance of the face of the page, and the
    /// width the layout counts with when the face has no glyph for it
    fn shape_adv<'a>(&'a self, lay: &paper::grid::ShapeTextLayout) -> Box<dyn Fn(&book::RunLook, char) -> f32 + 'a> {
        let _ = lay;
        let faces = self.pic_faces.as_ref();
        let src = self.page_src.as_ref();
        let text = self.shape_ed.text().to_string();
        let memo = std::cell::RefCell::new(std::collections::HashMap::<(Option<String>, bool, bool), usize>::new());
        Box::new(move |l: &book::RunLook, c: char| {
            let face = *memo
                .borrow_mut()
                .entry((l.font.clone(), l.bold, l.italic))
                .or_insert_with(|| src.map_or(0, |s| s.shape_face(l.font.as_deref(), l.bold, l.italic, &text)));
            let em = faces.and_then(|f| f.advance_em(face, c)).unwrap_or(if c.is_ascii() { 0.55 } else { 1.0 });
            em * l.size_pt * 25.4 / 72.0
        })
    }

    /// The colour (RRGGBB) of the caret in a shape: the colour of the letter it stands in, or
    /// black or white by the fill behind it when the text names none
    pub(crate) fn shape_caret_rgb(&self) -> Option<u32> {
        let look = self.shape_look()?;
        let g = self.shape_text_geom()?;
        let at = self.shape_ed.cursor();
        let (k, _) = g.lay.caret(at, &*self.shape_adv(&g.lay))?;
        let l = &g.lay.lines[k];
        let named = l
            .segs
            .iter()
            .find(|s| at > s.byte0 && at <= s.byte0 + s.text.len())
            .or(l.segs.first())
            .and_then(|s| s.look.color.clone())
            .or(look.text_fmt.color.clone());
        if let Some(c) = named.and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok()) {
            return Some(c);
        }
        let fill = look.fill.as_deref().and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok());
        Some(match fill {
            Some(f) => {
                let lum = 0.299 * ((f >> 16) & 255) as f32 + 0.587 * ((f >> 8) & 255) as f32 + 0.114 * (f & 255) as f32;
                if lum < 140.0 { 0xFFFFFF } else { 0x000000 }
            }
            None => 0x000000,
        })
    }

    /// The caret of the text typed in a shape: x, the baseline (mm on the roll) and the size of
    /// the letters (pt)
    pub(crate) fn shape_caret_xy(&self) -> Option<(f32, f32, f32)> {
        let g = self.shape_text_geom()?;
        let (k, x) = g.lay.caret(self.shape_ed.cursor(), &*self.shape_adv(&g.lay))?;
        let l = &g.lay.lines[k];
        let at = self.shape_ed.cursor();
        let pt = l.segs.iter().find(|s| at > s.byte0 && at <= s.byte0 + s.text.len()).or(l.segs.first()).map_or(g.lay.pt, |s| s.look.size_pt);
        Some((g.rect[0] + x, g.rect[1] + l.base_mm, pt))
    }

    /// The rectangles (mm on the roll) of the selected part of the text of a shape, one for each line
    pub(crate) fn shape_sel_rects(&self) -> Vec<[f32; 4]> {
        self.shape_range_rects(self.shape_ed.selection())
    }

    /// The same for the text being composed with an input method (drawn underlined)
    pub(crate) fn shape_marked_rects(&self) -> Vec<[f32; 4]> {
        self.shape_ed.marked_range().map(|r| self.shape_range_rects(r)).unwrap_or_default()
    }

    fn shape_range_rects(&self, sel: std::ops::Range<usize>) -> Vec<[f32; 4]> {
        let Some(g) = self.shape_text_geom().filter(|_| !sel.is_empty()) else { return Vec::new() };
        g.lay
            .range_rects(sel.start, sel.end, &*self.shape_adv(&g.lay))
            .into_iter()
            .map(|[x, y, w, h]| [g.rect[0] + x, g.rect[1] + y, w, h])
            .collect()
    }

    /// The byte of the typed text at a point of the roll (mm); `None` when the point is not
    /// over the shape
    fn shape_byte_at(&self, x_mm: f32, y_mm: f32) -> Option<usize> {
        let g = self.shape_text_geom()?;
        let k = g.lay.line_at(y_mm - g.rect[1]);
        Some(g.lay.byte_at(k, x_mm - g.rect[0], &*self.shape_adv(&g.lay)))
    }

    /// A press (or a drag with `extend`) at a point of the roll while text is typed in a shape:
    /// the caret goes there. True when the point is over the shape
    pub(crate) fn shape_text_point(&mut self, x_mm: f32, y_mm: f32, extend: bool, strict: bool) -> bool {
        let Some(g) = self.shape_text_geom() else { return false };
        let [x, y, w, h] = g.rect;
        if strict && !(x_mm >= x && x_mm <= x + w && y_mm >= y && y_mm <= y + h) {
            return false;
        }
        let Some(b) = self.shape_byte_at(x_mm, y_mm) else { return false };
        self.shape_ed.move_to(b, extend);
        true
    }

    /// Up and Down in the text of a shape: the line above or below, at the same place across
    pub(crate) fn shape_line_move(&mut self, down: bool, extend: bool) {
        let Some(g) = self.shape_text_geom() else { return };
        let at = self.shape_ed.cursor();
        let Some((k, x)) = g.lay.caret(at, &*self.shape_adv(&g.lay)) else { return };
        let to = if down { k + 1 } else { k.wrapping_sub(1) };
        let n = if to < g.lay.lines.len() {
            g.lay.byte_at(to, x, &*self.shape_adv(&g.lay))
        } else if down {
            self.shape_ed.text().len()
        } else {
            0
        };
        self.shape_ed.move_to(n, extend);
    }

    /// Home and End in the text of a shape: the start or the end of the line the caret is on
    pub(crate) fn shape_line_edge(&mut self, end: bool, extend: bool) {
        let Some(g) = self.shape_text_geom() else { return };
        let Some((k, _)) = g.lay.caret(self.shape_ed.cursor(), &*self.shape_adv(&g.lay)) else { return };
        let l = &g.lay.lines[k];
        let n = if end { g.lay.byte_at(k, f32::MAX, &*self.shape_adv(&g.lay)) } else { l.byte0 };
        self.shape_ed.move_to(n, extend);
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

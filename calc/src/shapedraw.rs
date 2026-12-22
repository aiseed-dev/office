//! The text of a shape on the screen. The lines come from `paper::grid::shape_text_layout`, the
//! same routine the paper uses, so the screen and the print break and place the text alike; the
//! caret, the selection and the pointer of the editor read the same lines. The widths of the
//! letters are those of the screen's face (measured at drawing time and kept for the pointer).

use crate::*;
use crate::view::AUTO_CELL_TEXT;
use gpui::{div, px, IntoElement, SharedString};
use paper::grid::ShapeTextLayout;
use std::collections::HashMap;

/// (letter, bold, italic, size in hundredths of a point) → width in mm
type Adv = HashMap<(char, bool, bool, u32), f32>;

/// Where the text of the shape being edited stood in the last frame
#[derive(Debug, Clone)]
pub(crate) struct ShapeHit {
    /// Top left of the shape in the grid's pixels
    pub x0: f32,
    pub y0: f32,
    pub layout: ShapeTextLayout,
    pub adv: Adv,
}

const MM_PX: f32 = 96.0 / 25.4;

fn adv_key(l: &book::RunLook, c: char) -> (char, bool, bool, u32) {
    (c, l.bold, l.italic, (l.size_pt * 100.0).round() as u32)
}

impl ShapeHit {
    /// The width of a letter in mm: measured when it was drawn, else counted as the paper does
    pub(crate) fn width(&self) -> impl Fn(&book::RunLook, char) -> f32 + '_ {
        move |l: &book::RunLook, c: char| {
            self.adv.get(&adv_key(l, c)).copied().unwrap_or_else(|| (if c.is_ascii() { 0.55 } else { 1.0 }) * l.size_pt * 25.4 / 72.0)
        }
    }

    /// The byte of the text at a point of the grid
    pub(crate) fn byte_at(&self, x: f32, y: f32) -> usize {
        let k = self.layout.line_at((y - self.y0) / MM_PX);
        self.layout.byte_at(k, (x - self.x0) / MM_PX, &self.width())
    }

    /// The caret: (x, top, height) in the grid's pixels
    pub(crate) fn caret(&self, at: usize) -> Option<(f32, f32, f32)> {
        let (k, x) = self.layout.caret(at, &self.width())?;
        let l = &self.layout.lines[k];
        Some((self.x0 + x * MM_PX, self.y0 + l.top_mm * MM_PX, l.h_mm * MM_PX))
    }
}

impl Calc {
    /// The shape with the text and the paragraphs of the editor, while its text is being edited
    pub(crate) fn live_shape(&self, target: crate::shapetext::ShapeRef) -> Option<book::SheetShape> {
        let mut sp = self.shape_by(target)?.clone();
        if let (Some(edit), Some((_, ed))) = (&self.shape_edit, &self.prompt) {
            if edit.target == target && self.shape_text_active() {
                let mut e = edit.clone();
                let base = Self::shape_look(&sp);
                e.sync(ed.text(), ed.cursor(), &base);
                sp.set_paras(e.to_paras());
                // set_paras drops the text of an empty list; the editor's text is what is shown
                sp.text = Some(ed.text().to_string());
            }
        }
        Some(sp)
    }

    /// Draws the text of a shape (not vertical text): `sp` is the shape as the file holds it, `x`
    /// and `y` its top left and `w`, `h` its size in pixels at the zoom. While it is edited the
    /// selection, the marked text and the caret are drawn too.
    pub(crate) fn shape_text_screen(
        &self,
        window: &Window,
        sp: &book::SheetShape,
        (x, y, w, h): (f32, f32, f32, f32),
        editing: Option<(std::ops::Range<usize>, Option<std::ops::Range<usize>>, usize)>,
    ) -> Vec<gpui::AnyElement> {
        let Some(text) = sp.text.as_deref() else { return Vec::new() };
        let z = self.zoom;
        // The insets are in mm of the page: at the zoom they grow with it
        let mut lsp = sp.clone();
        let (a, b, c, d) = lsp.text_fmt.ins_mm;
        lsp.text_fmt.ins_mm = (a * z, b * z, c * z, d * z);
        let lay = paper::grid::shape_text_layout(&lsp, text, w / MM_PX, h / MM_PX, z);
        // Measure the letters in the face they are shown in
        let mut adv: Adv = HashMap::new();
        let mut look_fmt = |l: &book::RunLook| book::CellFormat {
            size_c: Some((l.size_pt * 100.0).round() as u32),
            bold: l.bold,
            italic: l.italic,
            font: l.font.clone(),
            ..Default::default()
        };
        for line in &lay.lines {
            for sg in &line.segs {
                let f = look_fmt(&sg.look);
                for ch in sg.text.chars() {
                    adv.entry(adv_key(&sg.look, ch))
                        .or_insert_with(|| self.text_width(window, &f, &ch.to_string()) / MM_PX);
                }
            }
        }
        let hit = ShapeHit { x0: x, y0: y, layout: lay, adv };
        let wf = hit.width();
        let ink_default = AUTO_CELL_TEXT;
        let mut out: Vec<gpui::AnyElement> = Vec::new();
        let chrome = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        let _ = chrome;
        if let Some((sel, marked, caret)) = &editing {
            for r in hit.layout.range_rects(sel.start, sel.end, &wf) {
                out.push(
                    div()
                        .absolute()
                        .left(px(x + r[0] * MM_PX))
                        .top(px(y + r[1] * MM_PX))
                        .w(px(r[2] * MM_PX))
                        .h(px(r[3] * MM_PX))
                        .bg(crate::celledit::SELECTION)
                        .into_any_element(),
                );
            }
            let _ = (marked, caret);
        }
        for (k, line) in hit.layout.lines.iter().enumerate() {
            // The bullet of a paragraph stands in front of its first line
            let first = line.byte0 == 0 || text.as_bytes().get(line.byte0 - 1) == Some(&b'\n');
            if first {
                let n = text[..line.byte0].matches('\n').count();
                let paras = sp.paras_or_plain();
                if let Some(p) = paras.get(n) {
                    if let (_, Some(num)) = sp.para_look(p) {
                        let look = line.segs.first().map(|s| s.look.clone()).unwrap_or_else(|| book::RunLook::of(&sp.text_fmt, &Default::default()));
                        let mark = if num { format!("{}.", n + 1) } else { "・".to_string() };
                        let size = look.size_pt * 96.0 / 72.0 * z;
                        out.push(
                            div()
                                .absolute()
                                .left(px(x + (line.x_mm - 1.3 * look.size_pt * z * 25.4 / 72.0) * MM_PX))
                                .top(px(y + line.top_mm * MM_PX))
                                .h(px(line.h_mm * MM_PX))
                                .line_height(px(line.h_mm * MM_PX))
                                .text_size(px(size))
                                .text_color(crate::util::shape_text_color(look.color.as_deref(), ink_default))
                                .child(SharedString::from(mark))
                                .into_any_element(),
                        );
                    }
                }
            }
            let _ = k;
            for sg in &line.segs {
                let l = &sg.look;
                let family = l
                    .font
                    .as_deref()
                    .and_then(|n| self.screen_family(n))
                    .unwrap_or_else(|| self.font_name.clone());
                let mut d = div()
                    .absolute()
                    .left(px(x + sg.x_mm * MM_PX))
                    .top(px(y + line.top_mm * MM_PX))
                    .h(px(line.h_mm * MM_PX))
                    .line_height(px(line.h_mm * MM_PX))
                    .whitespace_nowrap()
                    .text_size(px(l.size_pt * 96.0 / 72.0 * z))
                    .font_family(family)
                    .text_color(crate::util::shape_text_color(l.color.as_deref(), ink_default));
                if l.bold {
                    d = d.font_weight(gpui::FontWeight::BOLD);
                }
                if l.italic {
                    d = d.italic();
                }
                if l.underline {
                    d = d.underline();
                }
                if l.strike {
                    d = d.line_through();
                }
                out.push(d.child(SharedString::from(sg.text.trim_end_matches('\n').to_string())).into_any_element());
            }
        }
        if let Some((_, marked, caret)) = editing {
            if let Some(m) = marked {
                for r in hit.layout.range_rects(m.start, m.end, &wf) {
                    out.push(
                        div()
                            .absolute()
                            .left(px(x + r[0] * MM_PX))
                            .top(px(y + (r[1] + r[3]) * MM_PX - 1.5))
                            .w(px(r[2] * MM_PX))
                            .h(px(1.0))
                            .bg(crate::util::shape_text_color(sp.text_fmt.color.as_deref(), ink_default))
                            .into_any_element(),
                    );
                }
            }
            if self.caret_on {
                if let Some((cx_, top, hh)) = hit.caret(caret) {
                    // The caret takes the colour of the letter it stands at
                    let at = hit
                        .layout
                        .caret(caret, &wf)
                        .and_then(|(k, _)| hit.layout.lines[k].segs.iter().rfind(|s| s.byte0 <= caret).map(|s| s.look.color.clone()))
                        .flatten();
                    out.push(
                        div()
                            .absolute()
                            .left(px(cx_))
                            .top(px(top + 1.0))
                            .w(px(1.0))
                            .h(px(hh - 2.0))
                            .bg(crate::util::shape_text_color(at.as_deref().or(sp.text_fmt.color.as_deref()), ink_default))
                            .into_any_element(),
                    );
                }
            }
            drop(wf);
            *self.shape_hit.borrow_mut() = Some(hit);
        } else {
            drop(wf);
        }
        out
    }
}

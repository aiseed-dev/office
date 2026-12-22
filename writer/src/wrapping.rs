//! The wrapping style of a picture, a shape or a text box: the Layout tab's Wrapping button and
//! its list, as Euro-Office has them (Toolbar.js `btnImgWrapping`: in line with text, square,
//! tight, through, top and bottom, in front of text, behind text). A drawing that stands on the
//! page (`wp:anchor`) takes the five floating styles; the choice is written into the anchor
//! (`wp:wrapSquare` and the others, `behindDoc`; ECMA-376 20.4.2.3, 20.4.2.15-20.4.2.19) and the
//! page follows.

use crate::*;
use typeset::WrapKind;

/// The keys of the list, in Euro-Office's order
const KEYS: [&str; 7] = ["inline", "square", "tight", "through", "topbottom", "infront", "behind"];

fn key_of(k: WrapKind) -> &'static str {
    match k {
        WrapKind::Square => "square",
        WrapKind::Tight => "tight",
        WrapKind::Through => "through",
        WrapKind::TopAndBottom => "topbottom",
        WrapKind::InFront => "infront",
        WrapKind::Behind => "behind",
    }
}

fn kind_of(key: &str) -> Option<WrapKind> {
    Some(match key {
        "square" => WrapKind::Square,
        "tight" => WrapKind::Tight,
        "through" => WrapKind::Through,
        "topbottom" => WrapKind::TopAndBottom,
        "infront" => WrapKind::InFront,
        "behind" => WrapKind::Behind,
        _ => return None,
    })
}

impl Writer {
    /// The drawing that the wrapping button works on: one that stands on a page or in a line
    fn wrap_target(&self) -> Option<(paper::BoxKind, usize)> {
        self.draw_sel.filter(|(k, _)| matches!(k, paper::BoxKind::Anchor | paper::BoxKind::Inline))
    }

    /// Whether the wrapping button can be pressed: a drawing is selected
    pub(crate) fn wrap_available(&self) -> bool {
        self.wrap_target().is_some()
    }

    /// The key of the wrapping style of the selected drawing (`inline` for one in the line)
    pub(crate) fn wrap_now(&self) -> Option<&'static str> {
        match self.wrap_target()? {
            (paper::BoxKind::Anchor, i) => self.doc.drawings().get(i).map(|d| key_of(d.wrap)),
            _ => Some("inline"),
        }
    }

    /// The list: the key and the label of each style
    pub(crate) fn wrap_items(&self) -> Vec<(String, String)> {
        KEYS.iter()
            .map(|k| {
                let label = match *k {
                    "inline" => ui::t!("wrap_inline"),
                    "square" => ui::t!("wrap_square"),
                    "tight" => ui::t!("wrap_tight"),
                    "through" => ui::t!("wrap_through"),
                    "topbottom" => ui::t!("wrap_topbottom"),
                    "infront" => ui::t!("wrap_infront"),
                    _ => ui::t!("wrap_behind"),
                };
                (k.to_string(), label.to_string())
            })
            .collect()
    }

    /// The button: opens the list, or says what to select
    pub(crate) fn wrap_open(&mut self) {
        if !self.wrap_available() {
            self.status = ui::tf!("select_more_shapes_first", 1).into();
            return;
        }
        let opens = self.open_list != Some("img-wrapping");
        self.open_list = opens.then_some("img-wrapping");
        self.pick_sel = KEYS.iter().position(|k| Some(*k) == self.wrap_now()).unwrap_or(0);
    }

    /// A style is chosen
    pub(crate) fn wrap_choose(&mut self, key: &str) {
        let Some((kind, index)) = self.wrap_target() else { return };
        if self.view_only {
            self.status = self.protection_message().into();
            return;
        }
        let Some(want) = kind_of(key) else {
            // In line with text: a drawing that stands on the page goes into the line, at the
            // place in the text it is anchored to (Euro-Office: `wp:anchor` to `wp:inline`)
            if kind == paper::BoxKind::Anchor {
                self.drawing_checkpoint();
                match self.doc.anchor_to_inline(index) {
                    Some(n) => {
                        self.draw_sel = Some((paper::BoxKind::Inline, n));
                        self.dirty = true;
                        self.lay();
                    }
                    None => {
                        self.undo_stack.pop();
                        self.status = ui::t!("wrap_not_here").into();
                    }
                }
            }
            return;
        };
        if kind == paper::BoxKind::Inline {
            self.wrap_leave_line(index, want);
            return;
        }
        if self.doc.drawings().get(index).map(|d| d.wrap) == Some(want) {
            return;
        }
        self.drawing_checkpoint();
        let e = typeset::DrawingEdit { wrap: Some(want), ..Default::default() };
        if self.doc.edit_drawing(index, &e) {
            self.dirty = true;
            self.lay();
        } else {
            self.undo_stack.pop();
        }
    }

    /// A drawing in the line takes a floating style: it stays where it is on the page (Euro-Office
    /// counts its place from the column and the paragraph), and the text goes round it
    fn wrap_leave_line(&mut self, index: usize, want: WrapKind) {
        let Some(b) = self.box_of((paper::BoxKind::Inline, index)).cloned() else {
            self.status = ui::t!("wrap_not_here").into();
            return;
        };
        let rect = self.drawing_rect(&b);
        self.drawing_checkpoint();
        let Some(n) = self.doc.inline_to_anchor(index, want) else {
            self.undo_stack.pop();
            self.status = ui::t!("wrap_not_here").into();
            return;
        };
        self.lay();
        if let Some(nb) = self.box_of((paper::BoxKind::Anchor, n)).cloned() {
            let oy = self.page_offsets.get(nb.page).copied().unwrap_or(nb.page as f32 * self.pg.h_mm);
            // (a picture on the first line stands at the paragraph's top: Euro-Office writes 0 there,
            // and the layout's own rounding of the line's top is under half a millimetre)
            let y = rect[1] - (nb.origin_y_mm + oy);
            let e = typeset::DrawingEdit { x_mm: Some(rect[0] - nb.origin_x_mm), y_mm: Some(if y.abs() < 0.4 { 0.0 } else { y }), ..Default::default() };
            self.doc.edit_drawing(n, &e);
        }
        self.draw_sel = Some((paper::BoxKind::Anchor, n));
        self.dirty = true;
        self.lay();
    }
}

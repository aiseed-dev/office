//! **The horizontal ruler as Euro-Office works it.** A press on an indent marker, a tab stop or a
//! margin edge starts a drag that moves it; a press on the empty band adds a tab stop of the
//! type the corner box shows and drags it; a tab stop dragged off the ruler is removed; the
//! corner box cycles the tab type; a double click opens the paragraph dialog. A drag is one undo
//! step: the document is saved once at the press and the moves change it without saving again.

use crate::*;
use ui::ruler::{Hit, Marker};

const TWIP_MM: f32 = 25.4 / 1440.0;

/// What a drag moves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Drag {
    /// The first line marker
    First,
    /// The hanging marker: the left indent moves, the first line keeps its place
    Hanging { first_abs_tw: i32 },
    /// The left indent box: the left indent and the first line move together
    Left { first_tw: i32 },
    Right,
    MarginLeft,
    MarginRight,
    /// A tab stop (its type and leader) and the other tab stops of the paragraph
    Tab { stop: typeset::TabStop, rest: Vec<typeset::TabStop> },
}

fn from_ui_kind(k: ui::ruler::TabKind) -> typeset::TabKind {
    match k {
        ui::ruler::TabKind::Left => typeset::TabKind::Left,
        ui::ruler::TabKind::Center => typeset::TabKind::Center,
        ui::ruler::TabKind::Right => typeset::TabKind::Right,
        ui::ruler::TabKind::Decimal => typeset::TabKind::Decimal,
    }
}

impl Writer {
    /// What the horizontal ruler shows now: the page the caret is on, the paragraph under the
    /// caret and the drawing options.
    pub(crate) fn ruler_h(&self, caret_y_mm: f32) -> (ui::ruler::Page, Option<ui::ruler::Paragraph>, ui::ruler::Options) {
        let us = self.ui_scale;
        let o = ui::ruler::Options::new(self.ruler_unit, self.zoom / us, us);
        let (_, paper) = self.ruler_page(caret_y_mm);
        let mut page = ui::ruler::Page {
            start: self.page_box().left,
            length_mm: paper.width_mm,
            margin_a_mm: self.left_at(caret_y_mm),
            margin_b_mm: self.pg.right_mm,
        };
        // Typing in a text box: the ruler is the box's text area, as in Euro-Office
        if let Some((x, w, l, r)) = self.box_ruler() {
            page = ui::ruler::Page { start: self.page_box().px_x(x), length_mm: w, margin_a_mm: l, margin_b_mm: r };
        }
        (page, self.ruler_paragraph(), o)
    }

    /// A press on the horizontal ruler at the window position (`wx`, `wy`).
    pub(crate) fn ruler_down(&mut self, wx: f32, wy: f32, clicks: usize) {
        // The ruler shows the text box being typed in; its markers do not change the body
        if self.box_text && self.shape_text.is_some() {
            return;
        }
        let (_, cy, _) = self.caret_xy();
        let (page, para, o) = self.ruler_h(cy);
        let (ox, oy) = self.ruler_org.get();
        let (x, y) = (wx - ox, wy - oy);
        let hit = ui::ruler::hit(&page, para.as_ref(), &o, x, y);
        if clicks >= 2 && matches!(hit, Hit::Marker(_) | Hit::Tab(_) | Hit::Band) {
            self.ruler_drag = None;
            self.dlg_open_para();
            if let Some(d) = self.dlg.as_mut() {
                d.tab = if matches!(hit, Hit::Marker(_)) { 0 } else { 4 };
            }
            return;
        }
        let Some(p) = self.rp_para() else { return };
        let drag = match hit {
            Hit::Marker(Marker::FirstLine) => Drag::First,
            Hit::Marker(Marker::Hanging) => {
                Drag::Hanging { first_abs_tw: {
                    let (left, _, first) = self.rp_indent_eff(&p);
                    (left + first) as i32
                } }
            }
            Hit::Marker(Marker::Left) => Drag::Left { first_tw: self.rp_indent_eff(&p).2 as i32 },
            Hit::Marker(Marker::Right) => Drag::Right,
            Hit::MarginLeft => Drag::MarginLeft,
            Hit::MarginRight => Drag::MarginRight,
            Hit::Tab(i) => {
                let Some(stop) = p.tab_stops.get(i).cloned() else { return };
                let mut rest = p.tab_stops.clone();
                rest.remove(i);
                Drag::Tab { stop, rest }
            }
            Hit::Band => Drag::Tab {
                stop: typeset::TabStop { twips: 0, kind: from_ui_kind(self.ruler_tab), leader: None },
                rest: p.tab_stops.clone(),
            },
            Hit::Nothing => return,
        };
        // One undo step for the whole drag: save now, and tell the moves not to save again
        self.acted = false;
        self.checkpoint(false);
        self.ruler_drag = Some(drag);
        self.ruler_move(wx, wy);
    }

    /// The pointer moved while a drag is on.
    pub(crate) fn ruler_move(&mut self, wx: f32, wy: f32) {
        let Some(drag) = self.ruler_drag.clone() else { return };
        let (_, cy, _) = self.caret_xy();
        let (page, para, o) = self.ruler_h(cy);
        let (ox, oy) = self.ruler_org.get();
        let (x, y) = (wx - ox, wy - oy);
        let k = o.px_per_mm;
        let from_margin_tw = |x: f32| (((x - (page.start + page.margin_a_mm * k)) / k) / TWIP_MM).round() as i32;
        let Some(p) = self.rp_para() else { return };
        match drag {
            Drag::First => {
                let left = self.rp_indent_eff(&p).0 as i32;
                let first = (from_margin_tw(x) - left).max(-left);
                self.para(move |p| {
                    p.first_line_twips = first;
                    p.first_line_chars = None;
                    p.state_indent(&[2]);
                });
            }
            Drag::Hanging { first_abs_tw } => {
                let left = from_margin_tw(x).max(0);
                self.para(move |p| {
                    p.left_twips = left;
                    p.first_line_twips = (first_abs_tw - left).max(-left);
                    p.first_line_chars = None;
                    p.state_indent(&[0, 2]);
                    if p.list == ListKind::None {
                        p.indent = 0;
                    }
                });
            }
            Drag::Left { first_tw } => {
                let left = from_margin_tw(x).max(0);
                self.para(move |p| {
                    p.left_twips = left;
                    p.first_line_twips = first_tw.max(-left);
                    p.first_line_chars = None;
                    p.state_indent(&[0, 2]);
                    if p.list == ListKind::None {
                        p.indent = 0;
                    }
                });
            }
            Drag::Right => {
                let right = (((page.start + (page.length_mm - page.margin_b_mm) * k - x) / k) / TWIP_MM).round().max(0.0) as i32;
                self.para(move |p| {
                    p.right_twips = right;
                    p.state_indent(&[1]);
                });
            }
            Drag::MarginLeft => {
                let mm = ((x - page.start) / k).clamp(0.0, (page.length_mm - self.pg.right_mm - 20.0).max(0.0));
                let mm = (mm * 10.0).round() / 10.0;
                self.set_page(move |pg| pg.left_mm = mm);
            }
            Drag::MarginRight => {
                let mm = ((page.start + page.length_mm * k - x) / k).clamp(0.0, (page.length_mm - page.margin_a_mm - 20.0).max(0.0));
                let mm = (mm * 10.0).round() / 10.0;
                self.set_page(move |pg| pg.right_mm = mm);
            }
            Drag::Tab { stop, rest } => {
                // Off the ruler (above or well below it) the stop is gone
                let s = o.scale;
                let off = y < -6.0 * s || y > ui::ruler::STRIP * s + 10.0 * s;
                let mut list = rest;
                if !off {
                    list.push(typeset::TabStop { twips: from_margin_tw(x).max(0), ..stop });
                    list.sort_by_key(|t| t.twips);
                }
                self.para(move |p| {
                    p.tab_stops = list.clone();
                    p.tabs_explicit = true;
                });
            }
        }
        let _ = para;
    }

    /// The button is up: the drag is over.
    pub(crate) fn ruler_up(&mut self) {
        if self.ruler_drag.take().is_some() {
            self.acted = false;
        }
    }

    /// A press on the corner box: the next tab type.
    pub(crate) fn ruler_corner(&mut self) {
        self.ruler_tab = ui::ruler::next_tab_kind(self.ruler_tab);
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn open(cx: &mut gpui::TestAppContext) -> gpui::Entity<Writer> {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.ed = Editor::new("abc def");
            this.pane_box.set((0.0, 0.0, 1400.0, 700.0));
            this.relayout();
        });
        w
    }

    /// A drag on the left indent box moves the indent, and one undo brings the paragraph back
    #[gpui::test]
    fn dragging_the_left_indent_is_one_undo_step(cx: &mut gpui::TestAppContext) {
        let w = open(cx);
        w.update(cx, |this, _| {
            let (_, cy, _) = this.caret_xy();
            let (page, para, o) = this.ruler_h(cy);
            let m = para.as_ref().unwrap().markers(&page, o.px_per_mm);
            let depth = this.undo_stack.len();
            // press on the box (y 21), then drag 3 cm to the right in three moves
            this.ruler_down(m[2].1, 21.0, 1);
            assert!(this.ruler_drag.is_some());
            for step in 1..=3 {
                this.ruler_move(m[2].1 + step as f32 * 10.0 * o.px_per_mm, 21.0);
            }
            this.ruler_up();
            let p = this.rp_para().unwrap();
            assert!((p.left_twips as f32 - 3.0 * 567.0).abs() < 8.0, "{}", p.left_twips);
            assert_eq!(this.undo_stack.len(), depth + 1);
            assert!(this.ruler_drag.is_none());
        });
    }

    /// A press on the empty band adds a tab stop of the corner's type; dragging it off the
    /// ruler removes it
    #[gpui::test]
    fn a_click_adds_a_tab_stop_and_dragging_it_off_removes_it(cx: &mut gpui::TestAppContext) {
        let w = open(cx);
        w.update(cx, |this, _| {
            this.ruler_corner();
            this.ruler_corner();
            let (_, cy, _) = this.caret_xy();
            let (page, _, o) = this.ruler_h(cy);
            let x = page.start + (page.margin_a_mm + 50.0) * o.px_per_mm;
            this.ruler_down(x, 12.0, 1);
            this.ruler_up();
            let p = this.rp_para().unwrap();
            assert_eq!(p.tab_stops.len(), 1);
            assert_eq!(p.tab_stops[0].kind, typeset::TabKind::Right);
            assert!((p.tab_stops[0].twips as f32 - 50.0 / (25.4 / 1440.0)).abs() < 12.0);
            // take the stop and pull it up out of the ruler
            this.ruler_down(x, 12.0, 1);
            this.ruler_move(x, -40.0);
            this.ruler_up();
            assert!(this.rp_para().unwrap().tab_stops.is_empty());
        });
    }

    /// A drag of the left margin edge sets the page's left margin
    #[gpui::test]
    fn dragging_the_margin_edge_sets_the_margin(cx: &mut gpui::TestAppContext) {
        let w = open(cx);
        w.update(cx, |this, _| {
            let (_, cy, _) = this.caret_xy();
            let (page, _, o) = this.ruler_h(cy);
            let edge = page.start + page.margin_a_mm * o.px_per_mm;
            // (above the indent boxes, which stand on the margin edge)
            let y = 10.0 * o.scale;
            this.ruler_down(edge, y, 1);
            this.ruler_move(page.start + 40.0 * o.px_per_mm, y);
            this.ruler_up();
            assert!((this.left_at(cy) - 40.0).abs() < 0.2 || (this.pg.left_mm - 40.0).abs() < 0.2, "{} {}", this.left_at(cy), this.pg.left_mm);
        });
    }
}

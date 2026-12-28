//! **Where the page stands in the document area.**
//!
//! Every place that draws on the page or turns a pointer position into a
//! place in the text goes through [`PageBox`], so the page can be centred and
//! scrolled sideways without any of them knowing the numbers. All values are
//! in px of the document area (the pane the pages are drawn in), which does
//! not include the rulers or the scroll bars.

use crate::*;

/// The gap between the page and the left and right edge of the area when
/// the page is wider than the area (px at 100%, not scaled with the zoom)
pub(crate) const SIDE_GAP: f32 = 28.0;
/// The gap above the first page
pub(crate) const TOP_GAP: f32 = 14.0;

/// The page's origin in the area, for the window width, zoom and scroll of
/// one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PageBox {
    /// The page's left edge in the area
    pub left: f32,
    /// Where roll position 0 would be in the area (the first page's top edge
    /// when scrolled to the head); scrolling is already taken off
    pub top: f32,
    pub pxmm: f32,
}

impl PageBox {
    /// Area x of a paper x in mm (the page's own left edge is 0)
    pub(crate) fn px_x(&self, mm: f32) -> f32 {
        self.left + mm * self.pxmm
    }
    /// Area y of a roll y in mm
    pub(crate) fn px_y(&self, mm: f32) -> f32 {
        self.top + mm * self.pxmm
    }
    /// Paper x in mm of an area x
    pub(crate) fn mm_x(&self, px: f32) -> f32 {
        (px - self.left) / self.pxmm
    }
    /// Roll y in mm of an area y
    pub(crate) fn mm_y(&self, px: f32) -> f32 {
        (px - self.top) / self.pxmm
    }
}

impl Writer {
    /// The width of the document area. It is what the last frame measured;
    /// before the first frame, and in tests, it is unknown (0).
    pub(crate) fn area_w_px(&self) -> f32 {
        self.pane_box.get().2
    }

    /// Whether the page is centred in the area. The text of an .adoc and
    /// the fluid (web) layout fill the area themselves.
    fn page_centred(&self) -> bool {
        self.code.is_none() && !(self.native && self.tmpl.setting.fluid) && self.area_w_px() > 0.0
    }

    /// The width of the scrollable content: the pages and the gap at both sides
    pub(crate) fn content_w_px(&self) -> f32 {
        self.paper_w_mm() * PX_PER_MM * self.zoom + 2.0 * SIDE_GAP
    }

    /// The largest horizontal scroll (0 while the page fits the area)
    pub(crate) fn max_scroll_x_px(&self) -> f32 {
        if !self.page_centred() {
            return 0.0;
        }
        (self.content_w_px() - self.area_w_px()).max(0.0)
    }

    /// The page's origin for the current window width, zoom and scroll.
    pub(crate) fn page_box(&self) -> PageBox {
        let pxmm = PX_PER_MM * self.zoom;
        let left = if self.page_centred() {
            let paper = self.paper_w_mm() * pxmm;
            let area = self.area_w_px();
            if paper + 2.0 * SIDE_GAP <= area {
                ((area - paper) / 2.0).round()
            } else {
                SIDE_GAP - self.scroll_x_px.clamp(0.0, self.max_scroll_x_px())
            }
        } else {
            SIDE_GAP
        };
        PageBox { left, top: TOP_GAP - self.scroll_mm * pxmm, pxmm }
    }
}

const TWIP_MM: f32 = 25.4 / 1440.0;

impl Writer {
    /// The horizontal scroll by `dx` px; it does nothing while the page fits.
    pub(crate) fn scroll_x(&mut self, dx: f32) {
        self.scroll_x_px = (self.scroll_x_px + dx).clamp(0.0, self.max_scroll_x_px());
    }

    /// Sets the vertical scroll from the offset of the scroll bar (px from the
    /// top of the section that is shown)
    pub(crate) fn set_scroll_offset_px(&mut self, off: f32) {
        let (above, below) = self.sect_span_mm();
        let pxmm = PX_PER_MM * self.zoom;
        let view_mm = (self.view_h_px / pxmm).max(20.0);
        self.scroll_mm = (above + off / pxmm).clamp(above, (below + 20.0 - view_mm).max(above));
    }

    /// The scroll bar's numbers for the vertical scroll, in px
    pub(crate) fn vscroll_metrics(&self) -> ui::scrollbar::Metrics {
        let pxmm = PX_PER_MM * self.zoom;
        let (above, below) = self.sect_span_mm();
        ui::scrollbar::Metrics {
            content: (below + 20.0 - above) * pxmm,
            view: self.view_h_px,
            offset: (self.scroll_mm - above) * pxmm,
            step: 40.0,
        }
    }

    /// The page the caret stands on, for the rulers: its top in mm of the
    /// roll, its paper and the right margin
    pub(crate) fn ruler_page(&self, cy_mm: f32) -> (f32, paper::Paper) {
        // The caret's page, or the page in the middle of the view when the caret is out of it
        let pxmm = PX_PER_MM * self.zoom;
        let view_mm = self.view_h_px / pxmm;
        let seen = cy_mm >= self.scroll_mm && cy_mm <= self.scroll_mm + view_mm;
        let (k, _) = self.page_of_roll(if seen { cy_mm } else { self.scroll_mm + view_mm / 2.0 });
        let top = if self.sheets() && self.page_tops.len() == self.page_offsets.len() {
            self.page_tops.get(k).copied()
        } else {
            self.page_offsets.get(k).copied()
        }
        .unwrap_or(0.0);
        let paper = self.page_papers.get(k).copied().unwrap_or(paper::Paper::from_page(&self.pg));
        (top, paper)
    }

    /// The rulers' description of the paragraph under the caret
    pub(crate) fn ruler_paragraph(&self) -> Option<ui::ruler::Paragraph> {
        let p = self.rp_para()?;
        let tabs = p
            .tab_stops
            .iter()
            .map(|t| {
                let kind = match t.kind {
                    typeset::TabKind::Left => ui::ruler::TabKind::Left,
                    typeset::TabKind::Center => ui::ruler::TabKind::Center,
                    typeset::TabKind::Right => ui::ruler::TabKind::Right,
                    typeset::TabKind::Decimal => ui::ruler::TabKind::Decimal,
                };
                (t.twips as f32 * TWIP_MM, kind)
            })
            .collect();
        let (left, right, first) = self.rp_indent_eff(&p);
        Some(ui::ruler::Paragraph {
            left_mm: left * TWIP_MM,
            first_line_mm: first * TWIP_MM,
            right_mm: right * TWIP_MM,
            tabs,
        })
    }

    /// **The document area**: the pane the pages are drawn in with the rulers
    /// above and at the left and the scroll bars at the right and below, as
    /// Euro-Office has them. The pane's own size is measured by the next
    /// frame (`pane_box`), so the bars are decided from the last frame's.
    pub(crate) fn doc_area(
        &mut self,
        viewport: gpui::Div,
        caret_mm: (f32, f32),
        c: &ui::theme::Chrome,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let us = self.ui_scale;
        let part = self.part.is_some();
        let bar_w = ui::scrollbar::THICKNESS * us;
        // What the last frame laid out, then what this frame will
        let (was_v, was_h) = self.bars_on.get();
        let (_, _, pw, ph) = self.pane_box.get();
        let known = pw > 0.0 && ph > 0.0 && !part && self.code.is_none();
        let (total_w, total_h) = (pw + if was_v { bar_w } else { 0.0 }, ph + if was_h { bar_w } else { 0.0 });
        let (mut show_v, mut show_h) = (false, false);
        if known {
            self.view_h_px = (total_h - if was_h { bar_w } else { 0.0 }).max(100.0);
            let pxmm = PX_PER_MM * self.zoom;
            let (above, below) = self.sect_span_mm();
            show_v = (below + 20.0 - above) * pxmm > total_h + 0.5;
            let w_room = total_w - if show_v { bar_w } else { 0.0 };
            show_h = self.page_centred() && self.content_w_px() > w_room + 0.5;
            let view_h = total_h - if show_h { bar_w } else { 0.0 };
            if show_v != ((below + 20.0 - above) * pxmm > view_h + 0.5) {
                show_v = !show_v;
            }
            self.view_h_px = view_h.max(100.0);
        }
        self.bars_on.set((show_v, show_h));
        self.scroll_x_px = self.scroll_x_px.clamp(0.0, self.max_scroll_x_px());

        let pb = self.page_box();
        let mut col = div().flex_1().min_w(px(0.0)).flex().flex_col().overflow_hidden();
        let rulers = self.ruler && !part && self.code.is_none();
        if rulers {
            let (hpage, para, o) = self.ruler_h(caret_mm.1);
            let (ptop, paper) = self.ruler_page(caret_mm.1);
            let vpage = ui::ruler::Page {
                start: pb.px_y(ptop),
                length_mm: paper.height_mm,
                margin_a_mm: paper.top_mm,
                margin_b_mm: paper.bottom_mm,
            };
            let org = self.ruler_org.clone();
            let corner = div()
                .id("ruler-corner")
                .flex_none()
                .cursor_pointer()
                .child(ui::ruler::corner(self.ruler_tab, &o, c))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.ruler_corner();
                    cx.notify();
                }));
            let hr = div()
                .id("ruler-h")
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(ui::ruler::hruler(&hpage, para.as_ref(), &o, c, org))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    this.ruler_down(f32::from(e.position.x), f32::from(e.position.y), e.click_count);
                    cx.notify();
                }));
            col = col.child(
                div().flex_none().flex().flex_row().w_full()
                    .child(corner)
                    .child(hr)
                    .children(show_v.then(|| div().flex_none().w(px(bar_w)).h(px(us * ui::ruler::STRIP)).bg(c.canvas))),
            );
            // While a drag is on, the pointer is followed anywhere in the window
            if self.ruler_drag.is_some() {
                let ent = cx.entity();
                col = col.child(gpui::canvas(|_, _, _| {}, move |_, _, window, _| {
                    let e1 = ent.clone();
                    window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, window, cx| {
                        if phase != gpui::DispatchPhase::Capture {
                            return;
                        }
                        let (x, y) = (f32::from(e.position.x), f32::from(e.position.y));
                        let down = e.pressed_button == Some(gpui::MouseButton::Left);
                        e1.update(cx, |v, cx| {
                            if down {
                                v.ruler_move(x, y);
                            } else {
                                v.ruler_up();
                            }
                            cx.notify();
                        });
                        window.refresh();
                    });
                    let e2 = ent.clone();
                    window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Capture {
                            e2.update(cx, |v, cx| {
                                v.ruler_up();
                                cx.notify();
                            });
                            window.refresh();
                        }
                    });
                }).absolute().size_full());
            }
            let vr = ui::ruler::vruler(&vpage, &o, c);
            col = col.child(self.doc_row(Some(vr), viewport, show_v, bar_w, c, cx));
        } else {
            col = col.child(self.doc_row(None, viewport, show_v, bar_w, c, cx));
        }
        if show_h {
            let m = ui::scrollbar::Metrics {
                content: self.content_w_px(),
                view: self.area_w_px(),
                offset: self.scroll_x_px,
                step: 40.0,
            };
            let st = self.hbar_state.clone();
            let strip = us * ui::ruler::STRIP;
            col = col.child(
                div().flex_none().h(px(bar_w)).w_full().flex().flex_row()
                    .children(rulers.then(|| div().flex_none().w(px(strip)).h_full().bg(c.canvas)))
                    .child(div().flex_1().min_w(px(0.0)).child(ui::scrollbar::hbar("doc-hbar", &st, m, c, us, cx, |v: &mut Writer, off, cx| {
                        v.scroll_x_px = off.clamp(0.0, v.max_scroll_x_px());
                        cx.notify();
                    })))
                    .children(show_v.then(|| div().flex_none().w(px(bar_w)).h_full().bg(c.canvas))),
            );
        }
        col
    }

    fn doc_row(
        &mut self,
        vruler: Option<gpui::Div>,
        viewport: gpui::Div,
        show_v: bool,
        bar_w: f32,
        c: &ui::theme::Chrome,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let us = self.ui_scale;
        let mut row = div().flex_1().min_h(px(0.0)).w_full().flex().flex_row().relative();
        if let Some(v) = vruler {
            // Placed by its edges: a flex item's own height does not reach the ruler's canvas
            row = row.child(div().flex_none().w(px(us * ui::ruler::STRIP)).h(px(0.0)));
            row = row.child(v.absolute().top(px(0.0)).bottom(px(0.0)).left(px(0.0)).h_auto());
        }
        row = row.child(viewport);
        if show_v {
            let st = self.vbar_state.clone();
            let m = self.vscroll_metrics();
            row = row.child(div().flex_none().w(px(bar_w)).h_full().child(ui::scrollbar::vbar(
                "doc-vbar",
                &st,
                m,
                c,
                us,
                cx,
                |v: &mut Writer, off, cx| {
                    v.set_scroll_offset_px(off);
                    cx.notify();
                },
            )));
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::SIDE_GAP;
    use crate::*;

    fn at(this: &mut Writer, w: f32, zoom: f32, scroll_x: f32) {
        this.pane_box.set((0.0, 0.0, w, 700.0));
        this.zoom = zoom;
        this.scroll_x_px = scroll_x;
        this.relayout();
    }

    /// A click on the caret's own place puts the caret back on that character, whatever the
    /// width, zoom and sideways scroll the page is drawn with.
    #[gpui::test]
    fn a_click_hits_the_same_character_at_every_width_and_zoom(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.ed = Editor::new("abcdefghij klmnop");
            for width in [600.0f32, 900.0, 1100.0, 1600.0] {
                for zoom in [0.5f32, 1.0, 2.0] {
                    for scroll_x in [0.0f32, 80.0] {
                        at(this, width, zoom, scroll_x);
                        for byte in [0usize, 3, 8, 14] {
                            this.ed.move_to(byte, false);
                            let (x, y, _) = this.caret_xy();
                            let pb = this.page_box();
                            let (rx, ry) = (pb.px_x(x), pb.px_y(y) + 3.0 * pb.pxmm);
                            this.click_at(rx, ry, false);
                            assert_eq!(this.ed.cursor(), byte, "width {width} zoom {zoom} scroll {scroll_x}");
                        }
                    }
                }
            }
        });
    }

    /// The page is centred while it fits, and keeps its gap at the left when scrolled
    #[gpui::test]
    fn the_page_is_centred_while_it_fits(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _cx| {
            this.ed = Editor::new("x");
            at(this, 1600.0, 1.0, 0.0);
            let paper = this.paper_w_mm() * PX_PER_MM;
            let pb = this.page_box();
            assert!((pb.left * 2.0 + paper - 1600.0).abs() <= 1.0);
            // 200% does not fit in 900 px: the page starts at the gap and scrolls
            at(this, 900.0, 2.0, 0.0);
            assert_eq!(this.page_box().left, SIDE_GAP);
            assert!(this.max_scroll_x_px() > 0.0);
            this.scroll_x(50.0);
            assert_eq!(this.page_box().left, SIDE_GAP - 50.0);
            this.scroll_x(1.0e6);
            assert_eq!(this.scroll_x_px, this.max_scroll_x_px());
            // Unknown width (before the first frame, and in other tests): the old origin
            this.pane_box.set((0.0, 0.0, 0.0, 0.0));
            this.scroll_x_px = 0.0;
            assert_eq!((this.page_box().left, this.page_box().top), (28.0, 14.0 - this.scroll_mm * PX_PER_MM * this.zoom));
        });
    }
}

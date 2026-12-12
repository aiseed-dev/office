//! The thin scroll bar of Euro-Office's lists (the `ps-scrollbar-y` rail of
//! common/main/resources/less/scroller.less): 9 px wide at the right edge of the list, no arrow
//! buttons, a 1 px bordered thumb with grip lines, always visible when the list scrolls.
//! The list is a `div` with `track_scroll(&bar.handle)`; the parent of [`ThinBar::element`]
//! must be `relative`.

use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, Bounds, DispatchPhase, ElementId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollHandle,
};
use std::cell::Cell;
use std::rc::Rc;
use ui::theme::Chrome;

const WIDTH: f32 = 9.0;
const MIN_THUMB: f32 = 20.0;

pub(crate) struct ThinBar {
    pub(crate) handle: ScrollHandle,
    /// Where the pointer is inside the thumb while it is held (px from the thumb's top).
    grab: Cell<Option<f32>>,
    /// The sizes of the last drawing: a change asks for another drawing.
    seen: Cell<(f32, f32)>,
    /// The row that was last brought into view
    last: Cell<Option<(usize, u64)>>,
}

impl ThinBar {
    pub(crate) fn new() -> Rc<ThinBar> {
        Rc::new(ThinBar { handle: ScrollHandle::new(), grab: Cell::new(None), seen: Cell::new((0.0, 0.0)), last: Cell::new(None) })
    }

    /// Back to the top (a list that opens again starts at its top).
    pub(crate) fn reset(&self) {
        self.last.set(None);
        self.handle.set_offset(point(px(0.0), px(0.0)));
    }

    /// Scrolls the list so that row `ix` is in view, once per change of the selected row or of `tag` (the list's contents).
    pub(crate) fn keep_in_view(&self, ix: usize, tag: u64) {
        if self.last.get() != Some((ix, tag)) {
            self.last.set(Some((ix, tag)));
            self.handle.scroll_to_item(ix);
        }
    }

    /// (view height, largest offset, offset down)
    fn metrics(&self) -> (f32, f32, f32) {
        let view = f32::from(self.handle.bounds().size.height);
        let max = f32::from(self.handle.max_offset().y).max(0.0);
        let off = (-f32::from(self.handle.offset().y)).clamp(0.0, max.max(0.0));
        (view, max, off)
    }

    fn thumb(&self, us: f32) -> (f32, f32, f32) {
        let (view, max, off) = self.metrics();
        let track = (view - 2.0 * us).max(0.0);
        let len = (track * view / (view + max)).max(MIN_THUMB * us).min(track);
        let start = if max > 0.0 { off / max * (track - len) } else { 0.0 };
        (track, len, start)
    }

    pub(crate) fn element(self: &Rc<Self>, id: &str, c: &Chrome, us: f32) -> AnyElement {
        let (view, max, _) = self.metrics();
        let me = self.clone();
        let me2 = self.clone();
        // Asks for another drawing when the list's size is known or changed, and follows the
        // pointer while the thumb is held
        let probe = canvas(
            move |_: Bounds<gpui::Pixels>, window, _| {
                let now = (f32::from(me.handle.bounds().size.height), f32::from(me.handle.max_offset().y));
                if (now.0 - me.seen.get().0).abs() > 0.5 || (now.1 - me.seen.get().1).abs() > 0.5 {
                    me.seen.set(now);
                    window.on_next_frame(|w, _| w.refresh());
                }
            },
            move |_, _, window, _| {
                if me2.grab.get().is_none() {
                    return;
                }
                let m3 = me2.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, _| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let Some(grab) = m3.grab.get() else { return };
                    if e.pressed_button != Some(MouseButton::Left) {
                        m3.grab.set(None);
                        window.refresh();
                        return;
                    }
                    let (track, len, _) = m3.thumb(us);
                    let (_, max, _) = m3.metrics();
                    let top = f32::from(m3.handle.bounds().origin.y) + us;
                    let at = (f32::from(e.position.y) - top - grab).clamp(0.0, (track - len).max(0.0));
                    let off = if track > len { at / (track - len) * max } else { 0.0 };
                    m3.handle.set_offset(point(px(0.0), px(-off)));
                    window.refresh();
                });
                let m4 = me2.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, _| {
                    if phase == DispatchPhase::Capture && m4.grab.take().is_some() {
                        window.refresh();
                    }
                });
            },
        )
        .absolute()
        .size_full();

        let mut root = div().absolute().top_0().left_0().size_full().child(probe);
        if max <= 0.5 || view <= 0.0 {
            return root.into_any_element();
        }
        let (track, len, start) = self.thumb(us);
        let held = self.grab.get().is_some();
        let (b, bd, g) = if held {
            (c.scroll_thumb_pressed, c.scroll_border_pressed, c.scroll_target_pressed)
        } else {
            (c.scroll_thumb, c.scroll_border, c.scroll_target)
        };
        let (bh, bdh) = (c.scroll_thumb_hover, c.scroll_border_hover);
        let mut thumb = div()
            .id(ElementId::Name(format!("{id}-thumb").into()))
            .absolute().top(px(start)).left_0().w_full().h(px(len))
            .bg(b).border_1().border_color(bd).rounded(px(2.0))
            .flex().flex_col().items_center().justify_center().gap(px(us))
            .when(!held, |d| d.hover(move |x| x.bg(bh).border_color(bdh)));
        if len >= 24.0 * us {
            for _ in 0..7 {
                thumb = thumb.child(div().w(px(us * 5.0)).h(px(us)).bg(g));
            }
        }
        let m5 = self.clone();
        thumb = thumb.on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
            let (_, _, start) = m5.thumb(us);
            let top = f32::from(m5.handle.bounds().origin.y) + us;
            m5.grab.set(Some(f32::from(e.position.y) - top - start));
            cx.stop_propagation();
            window.refresh();
        });
        // A press on the rail beside the thumb moves a page toward the pointer
        let m6 = self.clone();
        let rail = div()
            .id(ElementId::Name(format!("{id}-rail").into()))
            .absolute().right_0().top(px(us)).bottom(px(us)).w(px(us * WIDTH))
            .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                let (_, len, start) = m6.thumb(us);
                let (view, max, off) = m6.metrics();
                let pos = f32::from(e.position.y) - f32::from(m6.handle.bounds().origin.y) - us;
                let page = view - 20.0;
                let to = if pos < start { off - page } else if pos > start + len { off + page } else { return };
                m6.handle.set_offset(point(px(0.0), px(-to.clamp(0.0, max))));
                cx.stop_propagation();
                window.refresh();
            })
            .child(thumb);
        let _ = track;
        root = root.child(rail);
        root.into_any_element()
    }
}

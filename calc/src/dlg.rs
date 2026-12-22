//! Euro-Office's dialog window, drawn in one place for the dialogs of the sheet.
//!
//! The shape is the one of `vendor/web-apps` (common/main/lib/component/Window.js and
//! the dialogs' less): a header with the title centred and a close mark at the right, a
//! thin line under it, a body with 15 px around it, and a footer with the primary button
//! (OK) and the plain one (Cancel) side by side. The colours come from `ui::theme`.
use crate::Calc;
use gpui::prelude::*;
use gpui::{div, px, Div, SharedString, Stateful};
use ui::theme::Chrome;

/// Height of the title row: Euro-Office's is 33 px from the top border to the divider, and the
/// 1 px frame border of ours stands above this row.
pub(crate) const HEAD: f32 = 34.0;

/// The window with its header. Add the body, then [`footer`].
pub(crate) fn frame(ch: &Chrome, us: f32, width: f32, title: impl Into<SharedString>, close: Stateful<Div>) -> Div {
    div().w(px(us * width)).flex().flex_col()
        .bg(ch.toolbar).border_1().border_color(ch.border).rounded(px(8.0)).shadow_lg()
        .text_color(ch.text)
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().h(px(us * HEAD)).px(px(us * 15.0)).flex().flex_row().items_center()
            .border_b_1().border_color(ch.divider)
            .child(div().w(px(us * 20.0)))
            .child(div().flex_1().flex().justify_center()
                .text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                .whitespace_nowrap().overflow_hidden()
                .child(title.into()))
            .child(close
                .w(px(us * 20.0)).h(px(us * 20.0)).flex().items_center().justify_center()
                .rounded(px(3.0)).cursor_pointer()
                .hover(move |s| s.bg(ch.hover))
                // Euro-Office's thin cross, drawn in the icon colour blended with the window
                .child(ui::glyph::glyph(ui::glyph::Glyph::CrossThin, us * 20.0, gpui::Rgba {
                    r: ch.icon.r * 0.7 + ch.toolbar.r * 0.3,
                    g: ch.icon.g * 0.7 + ch.toolbar.g * 0.3,
                    b: ch.icon.b * 0.7 + ch.toolbar.b * 0.3,
                    a: 1.0,
                }))))
}

/// The body: 15 px of room on every side and a gap between the lines.
pub(crate) fn body(us: f32) -> Div {
    div().p(px(us * 15.0)).flex().flex_col().gap(px(us * 8.0))
}

/// A field with a thin border; `focus` gives it the focus colour (a blue ring).
pub(crate) fn field(ch: &Chrome, us: f32, focus: bool) -> Div {
    div().h(px(us * 22.0)).px(px(us * 6.0)).flex().items_center()
        .bg(ch.toolbar).border_1()
        .border_color(if focus { ch.primary } else { ch.control_border })
        .rounded(px(2.0)).text_size(px(us * 12.0)).text_color(ch.text)
        .whitespace_nowrap().overflow_hidden()
}

/// The primary button: filled with the primary colour, white bold text.
pub(crate) fn primary(ch: &Chrome, us: f32, id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    let hov = ch.primary_hover;
    primary_look(ch, us, id, label).cursor_pointer().hover(move |s| s.bg(hov))
}

/// The look of the primary button without its hover and cursor: a disabled one takes this and
/// adds its own (a second `hover` on one element stops a debug build).
pub(crate) fn primary_look(ch: &Chrome, us: f32, id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    div().id(id).h(px(us * 24.0)).min_w(px(us * 86.0)).px(px(us * 12.0))
        .flex().items_center().justify_center().rounded(px(3.0))
        .bg(ch.primary).text_color(gpui::white()).text_size(px(us * 12.0))
        .font_weight(gpui::FontWeight::BOLD)
        .child(label.into())
}

/// The plain button of the footer (Cancel and the like).
pub(crate) fn plain(ch: &Chrome, us: f32, id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    let hover = ch.hover;
    div().id(id).h(px(us * 24.0)).min_w(px(us * 86.0)).px(px(us * 12.0))
        .flex().items_center().justify_center().rounded(px(3.0))
        .bg(ch.toolbar).border_1().border_color(ch.control_border)
        .text_color(ch.text).text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
        .cursor_pointer().hover(move |s| s.bg(hover))
        .child(label.into())
}

/// The footer: the primary button, then the plain one, in the middle.
pub(crate) fn footer(us: f32, ok: Stateful<Div>, cancel: Stateful<Div>) -> Div {
    div().pb(px(us * 15.0)).px(px(us * 15.0)).flex().flex_row().justify_center().gap(px(us * 8.0))
        .child(ok).child(cancel)
}

/// [`footer`] under a thin line, as the footer of Euro-Office's advanced settings windows:
/// 15 px above and below the buttons.
pub(crate) fn footer_separated(ch: &Chrome, us: f32, ok: Stateful<Div>, cancel: Stateful<Div>) -> Div {
    div().py(px(us * 15.0)).px(px(us * 15.0)).flex().flex_row().justify_center().gap(px(us * 8.0))
        .border_t_1().border_color(ch.divider)
        .child(ok).child(cancel)
}

thread_local! {
    /// How far the centre of the dialog layer must move to be the centre of the window
    /// (set at the start of every render of the sheet, read by the free dialog functions).
    static SHIFT: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
}

/// The layer a dialog stands in. Euro-Office centres its windows in the whole editor window
/// (`Common.UI.Window`: left = (width - window width) / 2, top = (height - window height) / 2),
/// not in the area under the ribbon; the layer is the pane, so it is padded on the side that
/// makes the centre of the dialog the centre of the window.
pub(crate) fn overlay() -> gpui::Div {
    let (dx, dy) = SHIFT.with(|s| s.get());
    let d = gpui::div().absolute().inset_0().flex().items_center().justify_center();
    // A padding of 2 * shift moves the centre of the content by the shift
    let d = if dy >= 0.0 { d.pt(gpui::px(2.0 * dy)) } else { d.pb(gpui::px(-2.0 * dy)) };
    if dx >= 0.0 { d.pl(gpui::px(2.0 * dx)) } else { d.pr(gpui::px(-2.0 * dx)) }
}

impl Calc {
    /// Call at the start of the render: the dialogs of this frame are centred in the window.
    pub(crate) fn set_dialog_shift(&self) {
        let (px0, py0, pw, ph) = self.pane_box.get();
        // A part with a ribbon: the layer is the grid's pane and the control is the window,
        // so the dialog stands in the middle of the pane
        let shift = if self.part_ribbon() {
            (0.0, 0.0)
        } else if pw > 0.0 && ph > 0.0 && self.view_w_px > 0.0 && self.view_h_px > 0.0 {
            (self.view_w_px / 2.0 - (px0 + pw / 2.0), self.view_h_px / 2.0 - (py0 + ph / 2.0))
        } else {
            (0.0, 0.0)
        };
        SHIFT.with(|s| s.set(shift));
    }

    pub(crate) fn dialog_overlay(&self) -> gpui::Div {
        overlay()
    }
}

//! **The layer a modal dialog is drawn in** (docs/design/flet-client.ja.adoc,
//! "段 5 の状態 その 3"; step 5 of the Flet client).
//!
//! Flutter's `showDialog` puts a barrier (a colour over the whole window that
//! takes every press) and the dialog in the middle of the window, inside the
//! `insetPadding` (`Dialog`, `dialog.dart`). A press on the barrier dismisses
//! the dialog unless it is `modal` (`barrierDismissible: !modal`). This file
//! builds that layer from the dialog's content; the DatePicker uses it now, and
//! an AlertDialog can use it later.
//!
//! The dialog's own keys (Escape, Tab, the arrows) are not handled here: the
//! window's key handler calls the dialog that is open (`dialog_key`).

use super::*;

/// What a dialog says about its layer
pub(super) struct Layer {
    /// The colour of the barrier: the dialog's `barrier_color`, or black at 54%
    pub barrier: gpui::Rgba,
    /// The room kept free around the dialog: top, right, bottom, left
    pub inset: [f32; 4],
    /// Whether a press on the barrier dismisses the dialog (not `modal`)
    pub dismissible: bool,
    /// The control the dialog belongs to (`dismiss` goes to it)
    pub id: ControlId,
}

/// Black at 54%, the default barrier (`Colors.black54`)
pub(super) fn default_barrier() -> gpui::Rgba {
    gpui::rgba(0x0000008A)
}

impl FletView {
    /// The barrier with the dialog in its middle. `content` is the dialog (it has
    /// its own size); a press on it never reaches the barrier or the page.
    pub(super) fn dialog_layer(&self, layer: Layer, content: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let id = layer.id;
        let dismissible = layer.dismissible;
        let [top, right, bottom, left] = layer.inset;
        div()
            .id(name("modal", id))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .pt(px(top))
            .pr(px(right))
            .pb(px(bottom))
            .pl(px(left))
            .bg(layer.barrier)
            // The barrier takes every press and hover, so that the page below sees none
            .occlude()
            // The window's own handler would take the keyboard away from the dialog
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()))
            .on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                if dismissible {
                    this.dialog_dismiss(id, cx);
                }
            }))
            .child(
                div()
                    .id(name("modalbox", id))
                    .flex_shrink_0()
                    .occlude()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()))
                    .on_click(cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()))
                    .child(content),
            )
            .into_any_element()
    }
}

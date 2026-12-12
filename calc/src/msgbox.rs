//! Euro-Office's warning window: a title, a yellow triangle with the sentence beside it, and an
//! OK button (`Common.UI.Window` with the `warn` icon).

use crate::Calc;
use gpui::prelude::*;
use gpui::{div, px, Context, SharedString};

/// The yellow triangle with an exclamation mark, as Euro-Office draws it.
const WARN_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><path d="M16 2.5 31 29.5H1Z" fill="#FFC20E" stroke="#FFC20E" stroke-width="2" stroke-linejoin="round"/><rect x="14.6" y="11" width="2.8" height="10" rx="1.2" fill="#1b1b1b"/><circle cx="16" cy="24.6" r="1.7" fill="#1b1b1b"/></svg>"##;

impl Calc {
    /// Shows the warning window with this text (a new line starts a new line of the sentence).
    pub(crate) fn warn(&mut self, text: impl Into<String>) {
        self.msg_box = Some(text.into());
    }

    /// The warning window, when one is open.
    pub(crate) fn msg_panel(&self, chrome: &ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let text = self.msg_box.as_ref()?;
        let icon = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg, WARN_SVG.as_bytes().to_vec()));
        let close_x = div().id("msg-x").on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.msg_box = None;
            cx.notify();
        }));
        let ok = crate::dlg::primary(chrome, us, "msg-ok", ui::t!("ok"))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.msg_box = None;
                cx.notify();
            }));
        let mut lines = div().flex().flex_col().gap(px(us * 2.0)).text_size(px(us * 12.0)).text_color(chrome.text);
        for l in text.lines() {
            lines = lines.child(SharedString::from(l.to_string()));
        }
        Some(self.dialog_overlay().child(
            crate::dlg::frame(chrome, us, 445.0, ui::t!("warning"), close_x)
                .child(div().px(px(us * 24.0)).pt(px(us * 24.0)).pb(px(us * 20.0)).flex().flex_row().items_center().gap(px(us * 14.0))
                    .child(gpui::img(icon).w(px(us * 32.0)).h(px(us * 32.0)).flex_shrink_0())
                    .child(lines))
                .child(div().pb(px(us * 15.0)).flex().flex_row().justify_center().child(ok)),
        ))
    }
}

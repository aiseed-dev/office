//! Euro-Office's warning window for the document: a title, a yellow triangle with the sentence
//! beside it, and the buttons Yes and No (`buttons: ['yes', 'no']` of `Common.UI.Window`). It is a
//! close copy of `calc/src/msgbox.rs`, so that both apps look the same.
//!
//! No is the primary button: Enter answers No, as do Esc and the close mark. Yes is reached by the
//! mouse (or `press` with `msg-yes`).

use super::*;
use gpui::{div, px, Context, SharedString};

/// The yellow triangle with an exclamation mark, as Euro-Office draws it.
const WARN_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><path d="M16 2.5 31 29.5H1Z" fill="#FFC20E" stroke="#FFC20E" stroke-width="2" stroke-linejoin="round"/><rect x="14.6" y="11" width="2.8" height="10" rx="1.2" fill="#1b1b1b"/><circle cx="16" cy="24.6" r="1.7" fill="#1b1b1b"/></svg>"##;

/// What Yes does
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MsgYes {
    /// Sign this file with this PC's key, over the signature beside it
    SignOver(PathBuf),
    /// Open this copy of the version history, throwing away what was typed since the last save
    OpenVersion(PathBuf),
    /// Save to this file in UTF-8, because Shift_JIS does not have all of its characters
    SaveUtf8(PathBuf),
    /// Save to this file over what another program put there since it was read
    SaveOver(PathBuf),
}

impl Writer {
    /// Shows the warning window with a question: Yes does `yes`, No does nothing. A new line in
    /// the text starts a new line of the sentence.
    pub(crate) fn ask(&mut self, text: impl Into<String>, yes: MsgYes) {
        self.msg_box = Some(text.into());
        self.msg_yes = Some(yes);
    }

    /// Closes the warning window without doing anything (Enter, Esc, the close mark, No).
    /// Returns whether one was open.
    pub(crate) fn close_msg(&mut self) -> bool {
        self.msg_yes = None;
        self.msg_box.take().is_some()
    }

    /// Answers the question of the window. Yes does what was asked; No only closes it.
    pub(crate) fn answer_msg(&mut self, yes: bool) {
        let Some(act) = self.msg_yes.take() else { return };
        self.msg_box = None;
        if yes {
            match act {
                MsgYes::SignOver(p) => self.sign_file(&p),
                MsgYes::OpenVersion(p) => self.open_version_now(&p),
                MsgYes::SaveUtf8(p) => self.save_as_utf8(p),
                MsgYes::SaveOver(p) => {
                    self.allow_overwrite(&p);
                    self.save_to(p);
                }
            }
        }
    }

    /// Signs `p` with this PC's key (over a signature that is there) and tells the result
    pub(crate) fn sign_file(&mut self, p: &std::path::Path) {
        self.status = match ops::sign(p) {
            // **The product name is not interpolated.** The Turkish possessive changes the
            // ending (Word'ün / Excel'in), so calc has a sentence of its own and each language
            // swaps the product name there
            Ok(name) => ui::tf!("signed_written_next_file", name),
            Err(ops::SignErr::Read(e)) => ui::tf!("cant_read", e),
            Err(ops::SignErr::Write(e)) => ui::tf!("cant_write_signature", e),
            Err(ops::SignErr::Key(e)) => ui::tf!("cant_sign", crate::io::key_err_msg(e)),
        }
        .into();
    }

    /// The warning window, when one is open.
    pub(crate) fn msg_panel(&self, dk: bool, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let text = self.msg_box.as_ref()?;
        let look = self.rp_look(dk);
        let (c, us) = (look.c, look.us);
        let icon = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg, WARN_SVG.as_bytes().to_vec()));
        let button = |id: &'static str, label: &str, primary: bool| {
            let b = div().id(id).h(px(us * 24.0)).min_w(px(us * 86.0)).px(px(us * 12.0))
                .flex().items_center().justify_center().rounded(px(3.0))
                .text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).cursor_pointer();
            let b = if primary {
                b.bg(c.primary).text_color(gpui::white()).hover(move |s| s.bg(c.primary_hover))
            } else {
                b.bg(c.toolbar).border_1().border_color(c.control_border).text_color(c.text).hover(move |s| s.bg(c.hover))
            };
            b.child(SharedString::from(label.to_string()))
        };
        let close_x = div().id("msg-x").on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.close_msg();
            cx.notify();
        }));
        let answer = |yes: bool| {
            cx.listener(move |this: &mut Writer, _: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.answer_msg(yes);
                cx.notify();
            })
        };
        // The question has Yes and No; No is the primary one (the default answer). A window
        // that only tells has OK
        let buttons = if self.msg_yes.is_some() {
            div().flex().flex_row().gap(px(us * 8.0))
                .child(button("msg-yes", ui::t!("yes"), false).on_mouse_down(gpui::MouseButton::Left, answer(true)))
                .child(button("msg-no", ui::t!("no"), true).on_mouse_down(gpui::MouseButton::Left, answer(false)))
        } else {
            div().flex().flex_row().child(button("msg-ok", ui::t!("ok"), true).on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this: &mut Writer, _: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.close_msg();
                    cx.notify();
                }),
            ))
        };
        // The sentences take the width that the icon leaves and wrap inside the window
        let mut lines = div().flex_1().min_w(px(0.0)).flex().flex_col().gap(px(us * 2.0)).text_size(px(us * 12.0)).text_color(c.text);
        for l in text.lines() {
            lines = lines.child(div().w_full().child(SharedString::from(l.to_string())));
        }
        let head = div().h(px(us * 34.0)).px(px(us * 15.0)).flex().flex_row().items_center()
            .border_b_1().border_color(c.divider)
            .child(div().w(px(us * 20.0)))
            .child(div().flex_1().flex().justify_center()
                .text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                .whitespace_nowrap().overflow_hidden()
                .child(ui::t!("warning")))
            .child(close_x.w(px(us * 20.0)).h(px(us * 20.0)).flex().items_center().justify_center()
                .rounded(px(3.0)).cursor_pointer().hover(move |s| s.bg(c.hover))
                .child(ui::glyph::glyph(ui::glyph::Glyph::CrossThin, us * 20.0, gpui::Rgba {
                    r: c.icon.r * 0.7 + c.toolbar.r * 0.3,
                    g: c.icon.g * 0.7 + c.toolbar.g * 0.3,
                    b: c.icon.b * 0.7 + c.toolbar.b * 0.3,
                    a: 1.0,
                })));
        Some(
            div().absolute().inset_0().flex().items_center().justify_center()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div().w(px(us * 445.0)).flex().flex_col()
                        .bg(c.toolbar).border_1().border_color(c.border).rounded(px(8.0)).shadow_lg()
                        .text_color(c.text)
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(head)
                        .child(div().px(px(us * 24.0)).pt(px(us * 24.0)).pb(px(us * 20.0)).flex().flex_row().items_center().gap(px(us * 14.0))
                            .child(gpui::img(icon).w(px(us * 32.0)).h(px(us * 32.0)).flex_shrink_0())
                            .child(lines))
                        .child(div().pb(px(us * 15.0)).flex().flex_row().justify_center().child(buttons)),
                ),
        )
    }
}

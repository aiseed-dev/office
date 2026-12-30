//! Euro-Office's warning window: a title, a yellow triangle with the sentence beside it, and an
//! OK button (`Common.UI.Window` with the `warn` icon). With a question (`ask`) it has the
//! buttons Yes and No instead, in that order as `buttons: ['yes', 'no']` of Euro-Office. No is
//! the primary button: Enter answers No, as do Esc and the close mark. Yes is reached by the
//! mouse (or `press` with `msg-yes`).

use crate::Calc;
use book::Pos;
use gpui::prelude::*;
use gpui::{div, px, Context, SharedString};
use std::path::PathBuf;

/// What Yes does in a warning window that asks a question
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MsgYes {
    /// Sign this file with this PC's key, over the signature beside it
    SignOver(PathBuf),
    /// Merge the selected cells (`kind` as `merge_selection` takes it) although values are lost.
    /// Yes is the primary button of this question, as in Euro-Office (Enter answers Yes)
    Merge(String),
    /// Split the text of the selected cells at this separator although cells to the right hold
    /// data (Text to Columns replaces them after the question)
    Split(String),
    /// The same for the window of Text to Columns, for the first column of this range
    SplitFields(Pos, Pos),
    /// Save to this file over what another program put there since it was read
    SaveOver(PathBuf),
    /// Open this copy of the version history, throwing away what was typed since the last save
    OpenVersion(PathBuf),
}

/// The blue circle with an "i" of the information window
const INFO_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><circle cx="16" cy="16" r="14" fill="#1d6fe0"/><circle cx="16" cy="9.6" r="2" fill="#fff"/><rect x="14.6" y="13.2" width="2.8" height="10.4" rx="1.2" fill="#fff"/></svg>"##;

/// The yellow triangle with an exclamation mark, as Euro-Office draws it.
const WARN_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><path d="M16 2.5 31 29.5H1Z" fill="#FFC20E" stroke="#FFC20E" stroke-width="2" stroke-linejoin="round"/><rect x="14.6" y="11" width="2.8" height="10" rx="1.2" fill="#1b1b1b"/><circle cx="16" cy="24.6" r="1.7" fill="#1b1b1b"/></svg>"##;

impl Calc {
    /// Shows the warning window with this text (a new line starts a new line of the sentence).
    pub(crate) fn warn(&mut self, text: impl Into<String>) {
        self.msg_box = Some(text.into());
        self.msg_yes = None;
        self.msg_info = false;
    }

    /// Shows Euro-Office's information window (Remove Duplicates tells its counts in one)
    pub(crate) fn info(&mut self, text: impl Into<String>) {
        self.msg_box = Some(text.into());
        self.msg_yes = None;
        self.msg_info = true;
    }

    /// Shows the warning window with a question: Yes does `yes`, No does nothing.
    pub(crate) fn ask(&mut self, text: impl Into<String>, yes: MsgYes) {
        self.msg_box = Some(text.into());
        self.msg_yes = Some(yes);
        self.msg_info = false;
    }

    /// Closes the warning window without doing anything (Enter, Esc, the close mark, No).
    /// Returns whether one was open.
    pub(crate) fn close_msg(&mut self) -> bool {
        self.msg_yes = None;
        self.msg_box.take().is_some()
    }

    /// Answers the question of the window. Yes does what was asked; No only closes it.
    /// Does nothing when the window has no question.
    pub(crate) fn answer_msg(&mut self, yes: bool) {
        let Some(act) = self.msg_yes.take() else { return };
        self.msg_box = None;
        if yes {
            match act {
                MsgYes::SignOver(p) => self.sign_file(&p),
                MsgYes::Split(delim) => self.split_text_do(&delim),
                MsgYes::OpenVersion(p) => self.open_version_now(&p),
                MsgYes::SaveOver(p) => {
                    self.allow_file_now(&p);
                    self.save_to(p);
                }
                MsgYes::SplitFields(a, b) => self.split_fields_do(&a, &b),
                MsgYes::Merge(kind) => {
                    let (a, b) = self.sel_rect();
                    self.merge_do(a, b, &kind);
                    self.warned_values_lost(a, b);
                }
            }
        }
    }

    /// Enter in the warning window: Yes when the question has Yes as its primary button, else
    /// the window only closes. False when no window is open.
    pub(crate) fn enter_msg(&mut self) -> bool {
        if matches!(self.msg_yes, Some(MsgYes::Merge(_) | MsgYes::Split(_) | MsgYes::SplitFields(..))) {
            self.answer_msg(true);
            return true;
        }
        self.close_msg()
    }

    /// Signs `p` with this PC's key (over a signature that is there) and tells the result
    pub(crate) fn sign_file(&mut self, p: &std::path::Path) {
        self.status = match ops::sign(p) {
            // A sentence of its own, apart from the writer's (the reason is in writer/src/cmds.rs)
            Ok(name) => ui::tf!("signed_written_next_file_own", name),
            Err(ops::SignErr::Read(e)) => ui::tf!("cant_read", e),
            Err(ops::SignErr::Write(e)) => ui::tf!("cant_write_signature", e),
            Err(ops::SignErr::Key(e)) => ui::tf!("cant_sign", crate::io::key_err_msg(e)),
        }
        .into();
    }

    /// The warning window, when one is open.
    pub(crate) fn msg_panel(&self, chrome: &ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let text = self.msg_box.as_ref()?;
        let svg = if self.msg_info { INFO_SVG } else { WARN_SVG };
        let icon = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg, svg.as_bytes().to_vec()));
        let close_x = div().id("msg-x").on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.close_msg();
            cx.notify();
        }));
        let asking = self.msg_yes.is_some();
        // The question has Yes and No; No is the primary one (the default answer)
        let buttons = if asking {
            let yes_primary = matches!(self.msg_yes, Some(MsgYes::Merge(_) | MsgYes::Split(_) | MsgYes::SplitFields(..)));
            let yes = if yes_primary { crate::dlg::primary(chrome, us, "msg-yes", ui::t!("yes")) } else { crate::dlg::plain(chrome, us, "msg-yes", ui::t!("yes")) }
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.answer_msg(true);
                    cx.notify();
                }));
            let no = if yes_primary { crate::dlg::plain(chrome, us, "msg-no", ui::t!("no")) } else { crate::dlg::primary(chrome, us, "msg-no", ui::t!("no")) }
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.answer_msg(false);
                    cx.notify();
                }));
            div().flex().flex_row().gap(px(us * 8.0)).child(yes).child(no)
        } else {
            let ok = crate::dlg::primary(chrome, us, "msg-ok", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_msg();
                    cx.notify();
                }));
            div().flex().flex_row().child(ok)
        };
        // The sentences take the width that the icon leaves and wrap inside the window
        let mut lines = div().flex_1().min_w(px(0.0)).flex().flex_col().gap(px(us * 2.0)).text_size(px(us * 12.0)).text_color(chrome.text);
        for l in text.lines() {
            lines = lines.child(div().w_full().child(SharedString::from(l.to_string())));
        }
        Some(self.dialog_overlay().child(
            crate::dlg::frame(chrome, us, 445.0, if self.msg_info { ui::t!("information") } else { ui::t!("warning") }, close_x)
                .child(div().px(px(us * 24.0)).pt(px(us * 24.0)).pb(px(us * 20.0)).flex().flex_row().items_center().gap(px(us * 14.0))
                    .child(gpui::img(icon).w(px(us * 32.0)).h(px(us * 32.0)).flex_shrink_0())
                    .child(lines))
                .child(div().pb(px(us * 15.0)).flex().flex_row().justify_center().child(buttons)),
        ))
    }
}

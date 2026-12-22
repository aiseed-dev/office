//! The notice card shared by calc and writer, drawn after the notice box of
//! Euro-Office (`SynchronizeTip` with `showButton` and `closable`, style
//! `.colored`): the text, a bordered button below it (padding 3px 12px, 12px
//! above), and a close mark at the top right. The caller places it.

use crate::theme::Chrome;
use gpui::{div, prelude::*, px, App, ClickEvent, ElementId, MouseButton, SharedString, Window};

/// The element ids of the two controls (the `press` ids of the app API use the
/// same names).
pub const TRUST_ID: &str = "folder-notice-trust";
pub const CLOSE_ID: &str = "folder-notice-close";

/// A card 300 wide (times `us`, less where its parent is narrower) with `text`, a button labelled `button` whose
/// width follows its label, and a close mark. A mouse-down on the card does not
/// reach what is under it. What is returned is a row as wide as its parent with
/// the card at its right end; put it in a column that has a width.
pub fn notice_card(
    us: f32,
    chrome: &Chrome,
    text: SharedString,
    button: SharedString,
    on_button: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover = chrome.hover;
    let pressed = chrome.pressed;
    // The card grows to 300 and no further, and is narrower where the place is
    // narrower (the code pane of a document). The width comes from the row
    // around it and not from a percentage: with `max_w_full` the height of
    // the column was taken before the text wrapped, and the button was cut off.
    let card = div()
        .relative()
        .occlude()
        .flex_grow(1.0)
        .flex_shrink(1.0)
        .flex_basis(px(0.0))
        .min_w(px(0.0))
        .max_w(px(us * 300.0))
        .pl(px(us * 15.0))
        .pr(px(us * 25.0))
        .py(px(us * 14.0))
        .rounded(px(us * 6.0))
        .bg(chrome.toolbar)
        .border_1()
        .border_color(chrome.border)
        .shadow_md()
        .flex()
        .flex_col()
        .items_start()
        .text_size(px(us * 12.0))
        .text_color(chrome.text)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().child(text))
        .child(
            div()
                .id(ElementId::from(TRUST_ID))
                .mt(px(us * 12.0))
                .px(px(us * 12.0))
                .py(px(us * 3.0))
                .rounded(px(us * 3.0))
                .border_1()
                .border_color(chrome.control_border)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .active(move |s| s.bg(pressed))
                .child(button)
                .on_click(on_button),
        )
        .child(
            div()
                .id(ElementId::from(CLOSE_ID))
                .absolute()
                .right(px(us * 6.0))
                .top(px(us * 6.0))
                .w(px(us * 18.0))
                .h(px(us * 18.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .text_size(px(us * 15.0))
                .hover(move |s| s.bg(hover))
                .child("×")
                .on_click(on_close),
        );
    div().flex().flex_row().justify_end().child(card)
}

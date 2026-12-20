//! The fields of the dialogs and the panels, as Euro-Office draws them (`input.less`,
//! `combobox.less`, `spinner.less`): 22 px tall, the normal background, a 1 px line and 4 px
//! corners; the line turns blue with a 1 px ring while the field has the focus. A combo box
//! ends with a 16 px drop-down button with a small triangle; a spinner ends with two 10 px
//! half-height buttons with a small chevron. All three are drawn here from the text the view
//! passes, so the dialogs share one look.
//!
//! The widgets keep no state: the view owns the text, the focus and what a press does.
//!
//! ```text
//! ui::controls::combo("cb", "Arial", focused, enabled, &chrome, scale, cx, |v, cx| v.open_fonts(cx))
//! ui::controls::spinner("sp", "1.15", focused, &chrome, scale, cx,
//!     |v, up, cx| v.nudge(up, cx))
//! ui::controls::field("name", "text", focused, enabled, &chrome, scale)
//! ```

use crate::glyph::{glyph, Glyph};
use crate::theme::{size, Chrome};
use gpui::{div, prelude::*, px, Context, Div, ElementId, MouseButton, SharedString};

/// The 1 px ring outside a focused field.
pub fn focus_ring(colour: gpui::Rgba) -> gpui::BoxShadow {
    gpui::BoxShadow { color: colour.into(), offset: gpui::point(px(0.0), px(0.0)), blur_radius: px(0.0), spread_radius: px(1.0), inset: false }
}

/// The frame of a field: `focused` gives the blue line and ring.
pub fn frame(focused: bool, enabled: bool, c: &Chrome, scale: f32) -> Div {
    let d = div()
        .h(px(scale * size::CONTROL_H))
        .flex()
        .flex_row()
        .items_center()
        .rounded(px(4.0))
        .bg(c.toolbar)
        .border_1()
        .border_color(if focused { c.input_focus } else { c.control_border })
        .text_size(px(scale * 11.0))
        .text_color(c.text)
        .overflow_hidden();
    // The ring of a focused field is a 1 px line outside the border, as Euro-Office's
    // `--shadow-fill-input` (0 0 0 1px) makes it
    let d = if focused { d.shadow(vec![focus_ring(c.input_focus)]) } else { d };
    if enabled { d } else { d.opacity(c.disabled_opacity) }
}

/// A text field showing `text` (the view draws the caret where it keeps the input).
pub fn field(text: impl Into<SharedString>, focused: bool, enabled: bool, c: &Chrome, scale: f32) -> Div {
    frame(focused, enabled, c, scale).px(px(scale * 3.0)).child(div().flex_1().min_w(px(0.0)).whitespace_nowrap().overflow_hidden().child(text.into()))
}

/// A combo box: the text and the drop-down button. A press anywhere on it calls `on_open`.
#[allow(clippy::too_many_arguments)]
pub fn combo<V: 'static>(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    focused: bool,
    enabled: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_open: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> gpui::Stateful<Div> {
    combo_inner(id, text, focused, enabled, false, c, scale, cx, on_open)
}

/// `combo` of a font name or size box while the user types into it: the text is plain (not
/// selected), the field has the focus border, the arrow points up and `text` has its caret in it.
#[allow(clippy::too_many_arguments)]
pub fn combo_typing<V: 'static>(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    enabled: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_open: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> gpui::Stateful<Div> {
    combo_inner(id, text, true, enabled, true, c, scale, cx, on_open)
}

#[allow(clippy::too_many_arguments)]
fn combo_inner<V: 'static>(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    focused: bool,
    enabled: bool,
    typing: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_open: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> gpui::Stateful<Div> {
    let (c, s) = (*c, scale);
    let id: SharedString = id.into();
    let hover = c.hover;
    // The font name and size boxes are edit boxes in Euro-Office: while the list is open the
    // field has the focus border and its text is selected, and the arrow points up. The
    // ribbon says which drop-down is open through `ribbonw::set_open_menu`
    let editable = id.contains("fontname") || id.contains("fontsize");
    let editing = editable && enabled && (focused || crate::ribbonw::is_open_menu(id.strip_suffix("-combo").unwrap_or(&id)));
    // Any ribbon combo box (the number format box too) turns its arrow up while its list is open
    let list_open = enabled && crate::ribbonw::is_open_menu(id.strip_suffix("-combo").unwrap_or(&id));
    let focused = focused || editing;
    let text: SharedString = text.into();
    let shown = if typing {
        div().min_w(px(0.0)).child(text)
    } else if editing {
        div().flex_none().max_w_full().overflow_hidden().whitespace_nowrap().bg(gpui::rgb(0x3494fb)).text_color(gpui::rgb(0xffffff)).child(text)
    } else {
        div().min_w(px(0.0)).child(text)
    };
    frame(focused, enabled, &c, s)
        .id(ElementId::Name(id))
        .pl(px(s * 3.0))
        .when(enabled, |d| d.cursor_pointer())
        .child(div().flex_1().min_w(px(0.0)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(shown))
        .child(
            div()
                .w(px(s * 16.0))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(enabled, |d| d.hover(move |x| x.bg(hover)))
                .child(glyph(if editing || list_open { Glyph::ChevronUp } else { Glyph::ChevronDown }, s * 10.0, c.icon)),
        )
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
            if enabled {
                cx.stop_propagation();
                on_open(v, cx);
                cx.notify();
            }
        }))
}

/// A spinner: the value as text and the two small buttons. `on_step(v, true)` is up.
pub fn spinner<V: 'static>(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    focused: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_step: impl Fn(&mut V, bool, &mut Context<V>) + Clone + 'static,
) -> Div {
    let (c, s) = (*c, scale);
    let id: SharedString = id.into();
    let half = s * (size::CONTROL_H / 2.0 - 1.0);
    let button = |up: bool, cx: &mut Context<V>| {
        let on = on_step.clone();
        let hover = c.hover;
        div()
            .id(ElementId::Name(format!("{id}-{}", if up { "up" } else { "down" }).into()))
            .w(px(s * 16.0))
            .h(px(half))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |x| x.bg(hover))
            .child(glyph(if up { Glyph::ChevronUp } else { Glyph::ChevronDown }, s * 10.0, c.icon))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                on(v, up, cx);
                cx.notify();
            }))
    };
    frame(focused, true, &c, s)
        .pl(px(s * 3.0))
        .child(div().flex_1().min_w(px(0.0)).whitespace_nowrap().overflow_hidden().child(text.into()))
        .child(div().flex_none().flex().flex_col().justify_center().pr(px(s)).child(button(true, cx)).child(button(false, cx)))
}

/// A link as Euro-Office draws it (`label.link` in `common.less`): the text in the normal text
/// colour with a dotted line under it in the secondary text colour, in the light and the night
/// theme alike. The caller sets the size and adds the press. gpui has no dotted line, so the
/// line is dashed.
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>, c: &Chrome) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .text_color(c.text)
        .cursor_pointer()
        .child(div().border_b_1().border_dashed().border_color(c.text2).child(label.into()))
}

/// A check box as Euro-Office draws it (`checkbox.less`, `--chb-*` of the white and night
/// themes): 14 px, 4 px corners, a 1 px line (#7f7f7f, #969696 at night) on the normal
/// background, and a dark check mark when checked. The label is the caller's.
pub fn check_box(checked: bool, enabled: bool, c: &Chrome, scale: f32) -> Div {
    let s = scale;
    let d = div()
        .w(px(s * 14.0))
        .h(px(s * 14.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .border_1()
        .border_color(if c.dark { gpui::rgb(0x969696) } else { gpui::rgb(0x7f7f7f) })
        .bg(c.toolbar)
        .when(checked, |d| d.child(glyph(Glyph::Check, s * 12.0, c.text)));
    if enabled { d } else { d.opacity(c.disabled_opacity) }
}

/// A radio button as Euro-Office draws it (`radiobox.less`, white theme): a 14 px circle on the
/// normal background with a 1 px line, and a 6 px dark dot in it when it is on. The label is
/// the caller's.
pub fn radio(checked: bool, enabled: bool, c: &Chrome, scale: f32) -> Div {
    let s = scale;
    let d = div()
        .w(px(s * 14.0))
        .h(px(s * 14.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(s * 7.0))
        .border_1()
        // `--rb-border-normal`: dark grey in both themes, not the pale line of the other fields
        .border_color(gpui::rgb(if c.dark { 0x969696 } else { 0x7f7f7f }))
        .bg(c.toolbar)
        .when(checked, |d| d.child(div().w(px(s * 6.0)).h(px(s * 6.0)).rounded(px(s * 3.0)).bg(c.icon)));
    if enabled { d } else { d.opacity(c.disabled_opacity) }
}

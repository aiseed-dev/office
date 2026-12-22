//! Ribbon widgets in Euro-Office's measures, for the editors to call instead of their hand-built
//! buttons (the ribbon's own table stays in `face`; this is only how things are drawn):
//!
//! * [`large_button`]: icon 28 px over a caption that wraps onto two lines at a fixed width;
//! * [`small_button`]: 24 px high, icon and an optional caption, the 12 px text;
//! * [`check_box`]: a 16 px box with the label (the View tab's check boxes);
//! * [`gallery`]: the styles gallery (writer paragraph styles, calc cell styles) with the
//!   expand arrow and the drop panel;
//! * [`card`]: the row of groups that collapses into the "more" button and its drop panel when
//!   the window is too narrow, so that no group is clipped (Mixtbar.js `resizeToolbar`);
//! * [`group_gap`]: the thin line between groups with Euro-Office's spacing;
//! * the widths of the combo boxes: [`FONT_NAME_W`], [`FONT_SIZE_W`], [`NUMBER_FORMAT_W`],
//!   [`ZOOM_W`] for `ui::controls::combo`.
//!
//! Hover and pressed are two shades everywhere (`Chrome::hover`, `Chrome::pressed`). Nothing
//! here keeps state; the view owns what is on, what is open and what a press does.

use crate::glyph::{glyph, Glyph};
use crate::theme::Chrome;
use gpui::{div, prelude::*, px, AnyElement, Context, Div, ElementId, MouseButton, Rgba, SharedString, Stateful};
use std::rc::Rc;

/// The ribbon's text size (px at 100%).
pub const TEXT: f32 = 12.0;
/// Euro-Office's combo box widths in the ribbon (measured at 1600 px).
pub const FONT_NAME_W: f32 = 128.0;
pub const FONT_SIZE_W: f32 = 44.0;
pub const NUMBER_FORMAT_W: f32 = 154.0;
pub const ZOOM_W: f32 = 64.0;
/// Height of a small button, the gap between two rows of them, and the height of a group
/// (`--x-small-btn-size`, `--toolbar-small-btn-margin-top`, `--toolbar-group-height`).
pub const SMALL_H: f32 = 24.0;
/// The arrow cell of a button with a drop-down
pub const ARROW_W: f32 = 16.0;
/// The size of an icon in a small button: Euro-Office's v2 icons are drawn on a 24 px grid.
pub const ICON: f32 = 24.0;
pub const ROW_GAP: f32 = 12.0;
pub const GROUP_H: f32 = SMALL_H * 2.0 + ROW_GAP;
/// Space left of a group and at each side of a group line (`.group`, `.separator`).
pub const GROUP_PAD: f32 = 10.0;
/// The same for a group of large buttons only (`.group` pads 6 px; `.group.small` pads 10 px)
pub const GROUP_PAD_LARGE: f32 = 6.0;
/// The line after the last group of a row, which Euro-Office does not draw (13 px: the line and
/// 6 px at each side), so a row that is this much over the room still fits
pub const TRAIL_W: f32 = 13.0;
/// The gap between two large buttons of a row (Euro-Office's large buttons nearly touch; the
/// centres of two 35 px buttons stand 36 px apart)
pub const LARGE_GAP: f32 = 1.0;
/// The gap between two buttons of a row. Euro-Office's buttons stand 28 px apart (24 px and a
/// 4 px margin), measured on a live window; groups are 10 px from their divider.
pub const BTN_GAP: f32 = 4.0;

/// A rough width of `text` at the ribbon's size: a full-width character is one em, any other
/// 0.55 em.
pub fn text_width(text: &str, size: f32) -> f32 {
    text.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f32>() * size
}

/// The width of a large button for `label`: the caption stays on one line, between 35 and
/// 160 px (`.x-huge .caption { max-width: 160px; white-space: pre }`, `min-width: 35px`).
pub fn large_width(label: &str, scale: f32) -> f32 {
    if compact_next() {
        return scale * COMPACT_W;
    }
    scale * (text_width(label, TEXT) + 8.0).clamp(35.0, 160.0)
}

/// The width of a large button without its caption (`.x-huge { min-width: 35px }`).
pub const COMPACT_W: f32 = 35.0;

thread_local! {
    /// (first compact large button, large buttons asked for so far, the next one is compact)
    static COMPACT: std::cell::Cell<(usize, usize, bool)> = const { std::cell::Cell::new((usize::MAX, 0, false)) };
}

/// Starts a pass over the ribbon's large buttons: those from the `from`-th on (counted by the
/// calls of [`large_width`]) lose their captions, as Euro-Office's `compactwidth` class does.
pub fn compact_begin(from: usize) {
    COMPACT.with(|c| c.set((from, 0, false)));
}

/// Ends the pass: every large button has its caption again.
pub fn compact_end() {
    compact_begin(usize::MAX);
}

/// Starts counting the large buttons again from the first one, keeping `from`.
pub fn compact_restart() {
    COMPACT.with(|c| c.set((c.get().0, 0, false)));
}

/// How many large buttons the pass has seen.
pub fn compact_count() -> usize {
    COMPACT.with(|c| c.get().1)
}

/// Counts one large button; tells whether it is compact (and remembers that for the
/// [`large_button`] that follows).
fn compact_next() -> bool {
    COMPACT.with(|c| {
        let (from, n, _) = c.get();
        let compact = n >= from;
        c.set((from, n + 1, compact));
        compact
    })
}

/// Whether the large button being built right now is compact.
fn compact_take() -> bool {
    COMPACT.with(|c| {
        let (from, n, on) = c.get();
        c.set((from, n, false));
        on
    })
}

/// What has a width in the row of a card: a [`Group`] or an [`Entry`]
pub trait Wide {
    fn wide(&self) -> f32;
}

impl Wide for Group {
    fn wide(&self) -> f32 {
        self.width
    }
}

impl Parts {
    /// The width of the group in the row: each part's width counts the space after it, which the
    /// last part does not have, and the gap after the group is added
    pub fn width(&self) -> f32 {
        let sum: f32 = self.parts.iter().map(|x| x.width).sum();
        (sum - if self.parts.is_empty() { 0.0 } else { self.spacing }).max(0.0) + self.gap_w
    }
}

impl Wide for Entry {
    fn wide(&self) -> f32 {
        match self {
            Entry::Whole(g) => g.width,
            Entry::Split(p) => p.width(),
        }
    }
}

/// Builds the groups of a ribbon tab as Euro-Office lays them out when the window is narrow:
/// first with every caption; if they are wider than `available`, the large buttons lose their
/// captions one by one from the right until the row fits (or all of them have), and only then
/// does [`card`] move groups to the more panel. `build` makes the groups and must call
/// [`large_width`] for each large button it creates, in the same order every time.
pub fn build_fitting<G: Wide>(available: f32, mut build: impl FnMut() -> Vec<G>) -> Vec<G> {
    compact_begin(usize::MAX);
    let mut groups = build();
    let n = compact_count();
    let wide = |g: &[G]| g.iter().map(|g| g.wide()).sum::<f32>() > available + 0.5;
    let mut k = n;
    while wide(&groups) && k > 0 {
        k -= 1;
        compact_begin(k);
        groups = build();
    }
    compact_end();
    groups
}

/// The width of a small button as [`small_button`] lays it out: a 24 px square for an icon
/// alone, 4 px padding around icon and arrow when it only has a drop-down arrow, the icon cell,
/// 3 px and the caption when it has both (2 px after the caption), and 6 px padding around a
/// caption alone. The caption's
/// width is [`text_width`]'s estimate; everything else is exact.
pub fn small_width(icon: bool, label: Option<&str>, menu: bool, scale: f32) -> f32 {
    let arrow = if menu { 8.0 } else { 0.0 };
    let w = match label {
        Some(l) if icon => ICON + 3.0 + text_width(l, TEXT) + if menu { arrow + 4.0 + 4.0 } else { 2.0 },
        Some(l) => 12.0 + text_width(l, TEXT) + if menu { arrow + 4.0 } else { 0.0 },
        // Euro-Office: the icon cell (24 px) and the arrow cell (16 px)
        None if menu && icon => SMALL_H + ARROW_W,
        None if menu => 8.0 + arrow,
        None => SMALL_H,
    };
    scale * w
}

/// How a button looks: pressed while the thing is on, dimmed when it cannot be used.
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    pub on: bool,
    pub disabled: bool,
}

/// Euro-Office's drop-down caret (a thin chevron in an 8 px cell, buttons.less `.caret`):
/// it points down, and up while the menu is open.
fn caret(open: bool, s: f32, color: Rgba) -> Div {
    div().w(px(s * 8.0)).h(px(s * 8.0)).flex_none().flex().items_center().justify_center().child(glyph(
        if open { Glyph::ChevronUp } else { Glyph::ChevronDown },
        s * 10.0,
        color,
    ))
}

static OPEN_MENU: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Tells the ribbon which button's drop-down is open (the button's id), so that its caret
/// points up as Euro-Office's does. A screen sets this each frame before it builds the ribbon.
pub fn set_open_menu(id: Option<String>) {
    *OPEN_MENU.lock().unwrap() = id;
}

pub fn is_open_menu(id: &str) -> bool {
    menu_open(id)
}

fn menu_open(id: &str) -> bool {
    OPEN_MENU.lock().unwrap().as_deref() == Some(id)
}

type OnPress<V> = Rc<dyn Fn(&mut V, &mut Context<V>)>;

fn shade(d: Stateful<Div>, st: State, c: &Chrome) -> Stateful<Div> {
    let (h, p, ph) = (c.hover, c.pressed, c.pressed_hover);
    if st.disabled {
        return d.opacity(c.disabled_opacity);
    }
    let d = d.cursor_pointer().hover(move |x| x.bg(if st.on { ph } else { h })).active(move |x| x.bg(p));
    if st.on { d.bg(c.pressed) } else { d }
}

/// A large button: `icon` (name in the icon set) 28 px over the caption. The caption wraps onto
/// two lines at `width` px, centred; `menu` adds the drop-down arrow after it. A compact button
/// (see [`compact_begin`]) shows no caption, only the icon and the arrow. `width` is in
/// logical px already scaled; [`large_width`] gives a good one.
#[allow(clippy::too_many_arguments)]
pub fn large_button<V: 'static>(
    id: impl Into<SharedString>,
    icon: &str,
    label: &str,
    menu: bool,
    st: State,
    width: f32,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_press: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let (c, s) = (*c, scale);
    let compact = compact_take();
    let on: OnPress<V> = Rc::new(on_press);
    let id: SharedString = id.into();
    let open = menu_open(&id);
    let d = div()
        .id(ElementId::Name(id))
        .w(px(width))
        .h(px(s * GROUP_H))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(s * 4.0))
        .rounded(px(3.0))
        .text_size(px(s * TEXT))
        .line_height(px(s * 14.0))
        .text_color(c.text)
        .child(crate::icon(icon, s * 28.0, &c))
        .child(
            div()
                // The caption sits 3 px closer to the icon than the 4 px gap and the arrow
                // 3 px lower, as measured in Euro-Office's 28 px buttons
                .mt(px(s * 1.0))
                .w_full()
                .px(px(s * 2.0))
                .flex()
                .flex_col()
                .items_center()
                .text_center()
                .when(!compact, |d| d.child(SharedString::from(label.to_string())))
                .when(menu, |d| d.child(div().mt(px(s * 3.0)).child(caret(open, s, c.icon)))),
        );
    let d = shade(d, st, &c);
    if st.disabled {
        d
    } else {
        d.on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
            on(v, cx);
            cx.notify();
        }))
    }
}

/// A small button, 24 px high: a 24 px square when it has only an icon, wider when it has a
/// caption (icon 16 px, then the 12 px text).
#[allow(clippy::too_many_arguments)]
pub fn small_button<V: 'static>(
    id: impl Into<SharedString>,
    icon: Option<&str>,
    label: Option<&str>,
    menu: bool,
    st: State,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_press: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let (c, s) = (*c, scale);
    let on: OnPress<V> = Rc::new(on_press);
    let id: SharedString = id.into();
    let open = menu_open(&id);
    let mut d = div()
        .id(ElementId::Name(id))
        .h(px(s * SMALL_H))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(s * 4.0))
        .rounded(px(3.0))
        .text_size(px(s * TEXT))
        .text_color(c.text);
    let cells = menu && label.is_none() && icon.is_some();
    // An icon with a caption: the 24 px icon cell, 3 px, the caption and 2 px (a 96 px caption
    // makes a 125 px button in Euro-Office); a caption alone pads 6 px at each side
    d = if label.is_some() && icon.is_some() {
        d.pl(px(0.0)).pr(px(s * if menu { 4.0 } else { 2.0 })).gap(px(s * 3.0))
    } else if label.is_some() {
        d.px(px(s * 6.0))
    } else if cells { d.w(px(s * (SMALL_H + ARROW_W))).gap(px(0.0)) } else if menu { d.px(px(s * 4.0)) } else { d.w(px(s * SMALL_H)) };
    if let Some(i) = icon {
        d = d.child(if cells {
            div().w(px(s * SMALL_H)).flex().items_center().justify_center().child(crate::icon(i, s * ICON, &c))
        } else {
            div().child(crate::icon(i, s * ICON, &c))
        });
    }
    if let Some(l) = label {
        d = d.child(div().whitespace_nowrap().child(SharedString::from(l.to_string())));
    }
    if menu {
        d = d.child(if cells {
            div().w(px(s * ARROW_W)).flex().items_center().justify_center().child(caret(open, s, c.icon))
        } else {
            div().child(caret(open, s, c.icon))
        });
    }
    let d = shade(d, st, &c);
    if st.disabled {
        d
    } else {
        d.on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
            on(v, cx);
            cx.notify();
        }))
    }
}

/// A split button, 24 px high: the icon (24 px wide) does the main action, the arrow (16 px
/// wide) opens the drop-down. Each part is shaded on its own.
#[allow(clippy::too_many_arguments)]
pub fn split_button<V: 'static>(
    id: impl Into<SharedString>,
    icon: &str,
    st: State,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_main: impl Fn(&mut V, &mut Context<V>) + 'static,
    on_arrow: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    split_button_bar(id, icon, None, st, c, scale, cx, on_main, on_arrow)
}

/// The width of a [`split_button_caption`] for `label`: the main part (icon cell, 3 px, caption,
/// 4 px) and the 16 px arrow part.
pub fn split_caption_width(label: &str, scale: f32) -> f32 {
    scale * (ICON + 3.0 + text_width(label, TEXT) + 4.0 + ARROW_W)
}

/// A split button with a caption, 24 px high: the main part is the icon and the caption (Euro-Office
/// measures 91 px for a 60 px caption), the arrow (16 px wide) opens the drop-down. Each part is
/// shaded on its own.
#[allow(clippy::too_many_arguments)]
pub fn split_button_caption<V: 'static>(
    id: impl Into<SharedString>,
    icon: &str,
    label: &str,
    st: State,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_main: impl Fn(&mut V, &mut Context<V>) + 'static,
    on_arrow: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let (c, s) = (*c, scale);
    let id: SharedString = id.into();
    let open = menu_open(&id);
    let (main, arrow): (OnPress<V>, OnPress<V>) = (Rc::new(on_main), Rc::new(on_arrow));
    let part = |suffix: &str| {
        div()
            .id(ElementId::Name(format!("{id}-{suffix}").into()))
            .h(px(s * SMALL_H))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.0))
            .text_size(px(s * TEXT))
            .text_color(c.text)
    };
    let m = shade(
        part("main")
            .gap(px(s * 3.0))
            .pr(px(s * 4.0))
            .child(div().w(px(s * SMALL_H)).flex().items_center().justify_center().child(crate::icon(icon, s * ICON, &c)))
            .child(div().whitespace_nowrap().child(SharedString::from(label.to_string()))),
        st,
        &c,
    );
    let a = shade(part("arrow").w(px(s * ARROW_W)).child(caret(open, s, c.icon)), State { on: false, ..st }, &c);
    let (m, a) = if st.disabled {
        (m, a)
    } else {
        (
            m.on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                main(v, cx);
                cx.notify();
            })),
            a.on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                arrow(v, cx);
                cx.notify();
            })),
        )
    };
    div().id(ElementId::Name(id.clone())).flex().flex_row().flex_none().child(m).child(a)
}

/// A split button with a bar of the current colour under the icon (Euro-Office's font colour
/// and fill colour buttons: a 20 x 3 px bar on the lower edge of the icon cell).
#[allow(clippy::too_many_arguments)]
pub fn split_button_bar<V: 'static>(
    id: impl Into<SharedString>,
    icon: &str,
    bar: Option<gpui::Rgba>,
    st: State,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_main: impl Fn(&mut V, &mut Context<V>) + 'static,
    on_arrow: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let (c, s) = (*c, scale);
    let id: SharedString = id.into();
    let open = menu_open(&id);
    let (main, arrow): (OnPress<V>, OnPress<V>) = (Rc::new(on_main), Rc::new(on_arrow));
    let part = |suffix: &str, w: f32| {
        div()
            .id(ElementId::Name(format!("{id}-{suffix}").into()))
            .w(px(s * w))
            .h(px(s * SMALL_H))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.0))
    };
    let m = shade(
        part("main", SMALL_H)
            .relative()
            .child(crate::icon(icon, s * ICON, &c))
            .children(bar.map(|b| div().absolute().left(px(s * 2.0)).bottom(px(s * 1.0)).w(px(s * 20.0)).h(px(s * 3.0)).bg(b))),
        st,
        &c,
    );
    let a = shade(part("arrow", ARROW_W).child(caret(open, s, c.icon)), State { on: false, ..st }, &c);
    let (m, a) = if st.disabled {
        (m, a)
    } else {
        (
            m.on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                main(v, cx);
                cx.notify();
            })),
            a.on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                arrow(v, cx);
                cx.notify();
            })),
        )
    };
    div().id(ElementId::Name(id.clone())).flex().flex_row().flex_none().child(m).child(a)
}

/// A check box with its label: a 16 px box with a 1 px line and 2 px corners, filled with the
/// primary colour and a white check mark when on.
#[allow(clippy::too_many_arguments)]
pub fn check_box<V: 'static>(
    id: impl Into<SharedString>,
    label: &str,
    checked: bool,
    disabled: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_toggle: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let (c, s) = (*c, scale);
    // The box is the shared one drawn as Euro-Office's white theme
    let bx = crate::controls::check_box(checked, true, &c, s);
    let d = div()
        .id(ElementId::Name(id.into()))
        .h(px(s * SMALL_H))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(s * 8.0))
        .text_size(px(s * TEXT))
        .text_color(c.text)
        .child(bx)
        .child(div().whitespace_nowrap().child(SharedString::from(label.to_string())));
    if disabled {
        d.opacity(c.disabled_opacity)
    } else {
        d.cursor_pointer().on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
            on_toggle(v, !checked, cx);
            cx.notify();
        }))
    }
}

/// A check box for a dialog whose label wraps onto more lines when it is wider than `max_w`
/// (Euro-Office wraps a long check box label inside the width of its column, and the row grows
/// with the text). `max_w` is the width of the whole control, box and gap included.
#[allow(clippy::too_many_arguments)]
pub fn check_box_wrap<V: 'static>(
    id: impl Into<SharedString>,
    label: &str,
    checked: bool,
    disabled: bool,
    max_w: f32,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_toggle: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let (c, s) = (*c, scale);
    let bx = crate::controls::check_box(checked, true, &c, s);
    let d = div()
        .id(ElementId::Name(id.into()))
        .min_h(px(s * SMALL_H))
        .max_w(px(s * max_w))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(s * 8.0))
        .text_size(px(s * TEXT))
        .text_color(c.text)
        // The box lines up with the first line of the label
        .child(div().h(px(s * SMALL_H)).flex_none().flex().items_center().child(bx))
        .child(div().min_w(px(0.0)).flex_1().py(px(s * 4.0)).line_height(px(s * 16.0)).child(SharedString::from(label.to_string())));
    if disabled {
        d.opacity(c.disabled_opacity)
    } else {
        d.cursor_pointer().on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
            on_toggle(v, !checked, cx);
            cx.notify();
        }))
    }
}

/// The thin line between two groups: 1 px, `GROUP_PAD` px at each side, as tall as a group.
pub fn group_gap(c: &Chrome, scale: f32) -> Div {
    group_gap_pad(c, scale, GROUP_PAD)
}

/// The line between two groups with `pad` px at each side ([`GROUP_PAD`] or [`GROUP_PAD_LARGE`]).
pub fn group_gap_pad(c: &Chrome, scale: f32, pad: f32) -> Div {
    div().w(px(1.0)).h(px(scale * GROUP_H)).mx(px(scale * pad)).flex_none().bg(c.divider)
}

/// One entry of the styles gallery. `bg`, `fg`, `size` and `bold` draw the sample of the style
/// (the cell's fill and text colour for the sheet, the paragraph's text for the document).
#[derive(Clone, Debug)]
pub struct Sample {
    pub id: SharedString,
    pub label: SharedString,
    pub bg: Option<Rgba>,
    pub fg: Rgba,
    pub size: f32,
    pub bold: bool,
    pub border: Option<Rgba>,
}

/// The parts of a sample that [`Sample`] does not carry: the style's own font, italic and
/// underline, so that a paragraph style's thumbnail looks like the style.
#[derive(Clone, Debug, Default)]
pub struct SampleLook {
    pub italic: bool,
    pub underline: bool,
    pub font: Option<SharedString>,
}

/// The gallery's measures: `cols` x `rows` samples in the row, each `item_w` x `item_h` px,
/// 2 px apart, and the expand arrow at the right (Euro-Office: 3 x 2 samples of 105 x 22 for the
/// cell styles, 3 x 1 of 84 x 48 for the paragraph styles).
#[derive(Clone, Copy, Debug)]
pub struct GalleryShape {
    pub cols: usize,
    pub rows: usize,
    pub item_w: f32,
    pub item_h: f32,
    /// Columns of the drop panel
    pub panel_cols: usize,
    /// Draw a sample as the style's thumbnail (Euro-Office's `_drawStyle`): the text at the
    /// style's size, left aligned 13 px from the tile's edge, baseline at 33 px from its top
    pub thumb: bool,
}

impl GalleryShape {
    pub const CELL_STYLES: GalleryShape = GalleryShape { cols: 3, rows: 2, item_w: 105.0, item_h: 22.0, panel_cols: 6, thumb: false };
    pub const PARAGRAPH_STYLES: GalleryShape = GalleryShape { cols: 3, rows: 1, item_w: 108.0, item_h: 46.0, panel_cols: 3, thumb: true };
}

/// The lines of a sample's own edges, as (colour, width in px): top, bottom, left, right. The cell
/// styles draw the lines of the style (a heading has a line under it)
pub type Edges = [Option<(Rgba, f32)>; 4];

fn sample_el<V: 'static>(
    id: &SharedString,
    it: &Sample,
    look: &SampleLook,
    edges: Option<&Edges>,
    selected: bool,
    shape: &GalleryShape,
    c: &Chrome,
    s: f32,
    cx: &mut Context<V>,
    on: Rc<dyn Fn(&mut V, &str, &mut Context<V>)>,
) -> Stateful<Div> {
    let c = *c;
    let pick = it.id.clone();
    let hover_border = c.control_border;
    let label = if shape.thumb {
        // The thumbnail: the text keeps the style's own size, so a big style is cut by the tile
        let line = s * it.size * 1.25;
        div()
            .absolute()
            .left(px(s * 13.0))
            .top(px(s * 33.0 - line * 0.78))
            .h(px(line))
            .line_height(px(line))
            .whitespace_nowrap()
            .child(it.label.clone())
    } else {
        div().whitespace_nowrap().overflow_hidden().child(it.label.clone())
    };
    div()
        .id(ElementId::Name(format!("{id}-{}", it.id).into()))
        .w(px(s * shape.item_w))
        .h(px(s * shape.item_h))
        .flex_none()
        .flex()
        .items_center()
        .relative()
        .when(!shape.thumb, |d| d.px(px(s * 6.0)))
        .overflow_hidden()
        .bg(it.bg.unwrap_or(c.toolbar))
        .text_color(it.fg)
        .text_size(px(s * it.size))
        .when(it.bold, |d| d.font_weight(gpui::FontWeight::BOLD))
        .when(look.italic, |d| d.italic())
        .when(look.underline, |d| d.underline())
        .when_some(look.font.clone(), |d, f| d.font_family(f))
        .border_1()
        .border_color(if selected { c.primary } else { it.border.unwrap_or(c.control_border) })
        .when(selected, |d| d.border_2())
        .cursor_pointer()
        .hover(move |x| x.border_color(hover_border))
        .child(label)
        .children(edges.map(|e| {
            let line = |k: usize| {
                e[k].map(|(col, w)| {
                    let d = div().absolute().bg(col);
                    match k {
                        0 => d.top(px(0.0)).left(px(0.0)).right(px(0.0)).h(px(s * w)),
                        1 => d.bottom(px(0.0)).left(px(0.0)).right(px(0.0)).h(px(s * w)),
                        2 => d.left(px(0.0)).top(px(0.0)).bottom(px(0.0)).w(px(s * w)),
                        _ => d.right(px(0.0)).top(px(0.0)).bottom(px(0.0)).w(px(s * w)),
                    }
                })
            };
            (0..4).filter_map(line).collect::<Vec<_>>()
        }).into_iter().flatten())
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            on(v, &pick, cx);
            cx.notify();
        }))
}

/// The gallery: the first `cols * rows` samples in a grid, the expand arrow at the right, and,
/// when `expanded`, a drop panel under it with all samples. `on_pick` gets the sample's id;
/// `on_expand` is told whether the panel should be open.
#[allow(clippy::too_many_arguments)]
pub fn gallery<V: 'static>(
    id: impl Into<SharedString>,
    items: &[Sample],
    selected: Option<&str>,
    shape: GalleryShape,
    expanded: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut Context<V>) + 'static,
    on_expand: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Div {
    gallery_looks(id, items, &[], selected, shape, expanded, c, scale, cx, on_pick, on_expand)
}

/// [`gallery`] with the font, italic and underline of each sample (`looks[i]` belongs to
/// `items[i]`; a missing one means the plain look).
#[allow(clippy::too_many_arguments)]
pub fn gallery_looks<V: 'static>(
    id: impl Into<SharedString>,
    items: &[Sample],
    looks: &[SampleLook],
    selected: Option<&str>,
    shape: GalleryShape,
    expanded: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut Context<V>) + 'static,
    on_expand: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Div {
    gallery_grouped(id, items, looks, &[], &[], selected, shape, expanded, c, scale, cx, on_pick, on_expand)
}

/// [`gallery_looks`] with the lines of the edges of each sample (`edges[i]` belongs to
/// `items[i]`) and the groups of the drop panel: `groups` is the caption of each group and how
/// many samples it has, in the order of `items` (Euro-Office's cell styles: Good, Bad and
/// Neutral; Data and Model; and so on). Without groups the panel is one block.
#[allow(clippy::too_many_arguments)]
pub fn gallery_grouped<V: 'static>(
    id: impl Into<SharedString>,
    items: &[Sample],
    looks: &[SampleLook],
    edges: &[Edges],
    groups: &[(SharedString, usize)],
    selected: Option<&str>,
    shape: GalleryShape,
    expanded: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut Context<V>) + 'static,
    on_expand: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Div {
    let plain = SampleLook::default();
    let (c, s) = (*c, scale);
    let id: SharedString = id.into();
    let on: Rc<dyn Fn(&mut V, &str, &mut Context<V>)> = Rc::new(on_pick);
    let shown = shape.cols * shape.rows;
    // A one-row gallery (the paragraph styles) scrolls so that the selected sample is the last one
    // in view when it is not among the first ones, as Euro-Office's does
    let start = match (shape.rows, selected.and_then(|sel| items.iter().position(|it| it.id.as_ref() == sel))) {
        (1, Some(i)) if i >= shape.cols => i + 1 - shape.cols,
        _ => 0,
    };
    let mut grid = div().flex().flex_col().gap(px(s * 2.0));
    for r in 0..shape.rows {
        let mut row = div().flex().flex_row().gap(px(s * 2.0));
        for (k, it) in items.iter().enumerate().skip(start + r * shape.cols).take(shape.cols) {
            row = row.child(sample_el(&id, it, looks.get(k).unwrap_or(&plain), edges.get(k), selected == Some(it.id.as_ref()), &shape, &c, s, cx, on.clone()));
        }
        grid = grid.child(row);
    }
    let _ = shown;
    let h = s * (shape.item_h * shape.rows as f32 + 2.0 * (shape.rows as f32 - 1.0));
    let arrow = div()
        .id(ElementId::Name(format!("{id}-more").into()))
        .w(px(s * 16.0))
        .h(px(h))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(c.control_border)
        .cursor_pointer()
        .hover(move |x| x.bg(c.hover))
        .active(move |x| x.bg(c.pressed))
        .child(glyph(if expanded { Glyph::ChevronUp } else { Glyph::ChevronDown }, s * 10.0, c.icon))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
            cx.stop_propagation();
            on_expand(v, !expanded, cx);
            cx.notify();
        }));
    let mut out = div().relative().flex().flex_row().gap(px(s * 2.0)).child(grid).child(arrow);
    if expanded {
        let mut panel = div()
            .p(px(s * 6.0))
            .flex()
            .flex_col()
            .gap(px(s * 2.0))
            .rounded(px(s * 8.0))
            .bg(c.toolbar)
            .border_1()
            .border_color(c.control_border)
            .shadow_md()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let cols = shape.panel_cols.max(1);
        // The blocks of the panel: (caption, first sample, number of samples)
        let blocks: Vec<(Option<SharedString>, usize, usize)> = if groups.is_empty() {
            vec![(None, 0, items.len())]
        } else {
            let mut at = 0;
            groups.iter().map(|(cap, n)| {
                let b = (Some(cap.clone()), at, (*n).min(items.len().saturating_sub(at)));
                at += n;
                b
            }).collect()
        };
        for (cap, first, n) in blocks {
            if let Some(cap) = cap {
                panel = panel.child(
                    div().h(px(s * 22.0)).flex().items_center().text_size(px(s * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(cap),
                );
            }
            for (ci, chunk) in items[first..first + n].chunks(cols).enumerate() {
                let mut row = div().flex().flex_row().gap(px(s * 2.0));
                for (j, it) in chunk.iter().enumerate() {
                    let k = first + ci * cols + j;
                    row = row.child(sample_el(&id, it, looks.get(k).unwrap_or(&plain), edges.get(k), selected == Some(it.id.as_ref()), &shape, &c, s, cx, on.clone()));
                }
                panel = panel.child(row);
            }
        }
        // Right-aligned to the arrow as Euro-Office does, and kept inside the window
        let held = gpui::anchored()
            .anchor(gpui::Anchor::TopRight)
            .snap_to_window_with_margin(px(4.0))
            .child(panel);
        let at = div().absolute().right(px(0.0)).top(px(h + s * 4.0)).w(px(0.0)).h(px(0.0)).child(held);
        out = out.child(gpui::deferred(at).with_priority(2));
    }
    out
}

/// Which groups stay in the card and which go to the more panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Split {
    /// The first `visible` groups stay in the row
    pub visible: usize,
    /// Whether the more button is needed
    pub more: bool,
}

/// The width of the more button with its padding (`.more-box`: 12 px and 6 px, a 28 px icon).
pub const MORE_W: f32 = 46.0;

/// How many of the groups (with the widths in `widths`, each including its gap) fit in
/// `available` px. When they all fit there is no more button; otherwise the button's width is
/// kept free and the groups that do not fit go to the panel.
pub fn split(widths: &[f32], available: f32) -> Split {
    let total: f32 = widths.iter().sum();
    if total <= available {
        return Split { visible: widths.len(), more: false };
    }
    let room = available - MORE_W;
    let (mut used, mut n) = (0.0, 0);
    for w in widths {
        if used + w > room {
            break;
        }
        used += w;
        n += 1;
    }
    Split { visible: n, more: true }
}

/// A group for [`card`]: the finished element and its width in px (buttons plus the gap before
/// the next group).
pub struct Group {
    pub el: AnyElement,
    pub width: f32,
}

/// One button (or stack of buttons) of a group that Euro-Office's toolbar can move on its own.
pub struct Part {
    pub el: AnyElement,
    /// Its width in px, with the gap after it
    pub width: f32,
    /// A stack of small buttons or the styles gallery: when one of these has to move, the whole
    /// group moves (Euro-Office: an `elset` child)
    pub fixed: bool,
}

/// A group made of parts that can move one at a time to the more panel.
pub struct Parts {
    pub parts: Vec<Part>,
    /// The gap (divider) drawn after the group in the row, and its width; none for the last group
    pub gap: Option<AnyElement>,
    pub gap_w: f32,
    /// The space between two parts, px
    pub spacing: f32,
}

/// What [`card_entries`] takes: a group that moves as a whole ([`Group`]) or one whose parts can
/// move one by one ([`Parts`]).
pub enum Entry {
    Whole(Group),
    Split(Parts),
}

/// What happens to one group when the row is too narrow.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fate {
    /// Stays in the row
    Keep,
    /// Goes to the more panel as a whole
    Panel,
    /// The first n parts stay in the row and the others go to the panel
    Partial(usize),
}

/// The shape of a group for [`plan`]: its width and its parts as (width, cannot move alone);
/// no parts when it moves as a whole.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub width: f32,
    pub parts: Vec<(f32, bool)>,
    /// The width of the gap after the group, which the row loses when the group is cut
    pub gap_w: f32,
}

/// Which groups stay, which go to the panel and which are cut, in the order of Euro-Office's
/// `Mixtbar.resizeToolbar`: the groups in `low` (what Euro-Office does not have) go first, last
/// of them first; then from the last group on, a group whose left edge is past the room (or that
/// is one part, or holds a part that cannot move alone) goes whole, and the first group that
/// only reaches past the room gives its last parts one by one while they reach past it; the
/// walk stops there. Returns the fates and whether the more button is needed.
/// [`plan`] for a ribbon drawn at `scale`: `available` is the room plus the line after the last
/// group ([`TRAIL_W`]), which only a row without the more button may overhang. With the button the
/// kept groups keep their closing line, so the button (`scale * MORE_W`) and that line must fit in
/// the room itself, or the button runs over the edge of the card.
pub fn plan_scaled(shapes: &[Shape], low: &[usize], available: f32, scale: f32) -> (Vec<Fate>, bool) {
    let total: f32 = shapes.iter().map(|g| g.width).sum();
    let eff = if total <= available { available } else { available - (scale * (MORE_W + TRAIL_W) - MORE_W) };
    plan(shapes, low, eff)
}

pub fn plan(shapes: &[Shape], low: &[usize], available: f32) -> (Vec<Fate>, bool) {
    let n = shapes.len();
    let mut fate = vec![Fate::Keep; n];
    let total: f32 = shapes.iter().map(|g| g.width).sum();
    if total <= available {
        return (fate, false);
    }
    let room = available - MORE_W;
    let mut used = total;
    for &i in low.iter().rev() {
        if used <= room {
            break;
        }
        if i < n && fate[i] == Fate::Keep {
            fate[i] = Fate::Panel;
            used -= shapes[i].width;
        }
    }
    for i in (0..n).rev() {
        if used <= room {
            break;
        }
        if fate[i] != Fate::Keep {
            continue;
        }
        let g = &shapes[i];
        let left: f32 = (0..i).filter(|&k| fate[k] == Fate::Keep).map(|k| shapes[k].width).sum();
        if left >= room || g.parts.len() <= 1 {
            fate[i] = Fate::Panel;
            used -= g.width;
            continue;
        }
        // The parts whose right edge is past the room go, from the last; a part that cannot move
        // alone takes the whole group with it
        let mut kept = g.parts.len();
        let mut edge = left + g.parts.iter().map(|p| p.0).sum::<f32>();
        let mut whole = false;
        while kept > 0 && edge > room {
            kept -= 1;
            whole |= g.parts[kept].1;
            edge -= g.parts[kept].0;
        }
        if kept == 0 || whole {
            fate[i] = Fate::Panel;
            used -= g.width;
            continue;
        }
        fate[i] = Fate::Partial(kept);
        break;
    }
    (fate, true)
}

/// The ribbon card's content: the groups in a row, and, when they are wider than `available`
/// px, the more button at the right end with the rest of the groups in a drop panel under the
/// card while `more_open`. Every group is either in the row or in the panel, never clipped.
/// The panel wraps its groups onto several rows if they are wider than the window.
pub fn card<V: 'static>(
    id: impl Into<SharedString>,
    groups: Vec<Group>,
    available: f32,
    more_open: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_more: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Div {
    card_with_low(id, groups, &[], available, more_open, c, scale, cx, on_more)
}

/// [`card`] where the groups at the indexes `low` give way first: when the row is too wide they
/// go to the panel (last of them first) before any other group does, so that the group Euro-Office
/// keeps longest (the styles gallery) stays in the row.
#[allow(clippy::too_many_arguments)]
pub fn card_with_low<V: 'static>(
    id: impl Into<SharedString>,
    groups: Vec<Group>,
    low: &[usize],
    available: f32,
    more_open: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_more: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Div {
    card_entries(id, groups.into_iter().map(Entry::Whole).collect(), low, available, more_open, c, scale, cx, on_more)
}

/// [`card_with_low`] where a group may be made of parts ([`Entry::Split`]): when the row is too
/// narrow, the last group that only reaches past the room gives its last buttons to the panel one
/// by one, as Euro-Office's toolbar does, instead of moving whole (see [`plan`]).
#[allow(clippy::too_many_arguments)]
pub fn card_entries<V: 'static>(
    id: impl Into<SharedString>,
    entries: Vec<Entry>,
    low: &[usize],
    available: f32,
    more_open: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_more: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Div {
    let (c, s) = (*c, scale);
    let id: SharedString = id.into();
    let shapes: Vec<Shape> = entries
        .iter()
        .map(|e| match e {
            Entry::Whole(g) => Shape { width: g.width, parts: Vec::new(), gap_w: 0.0 },
            Entry::Split(p) => Shape {
                width: p.width(),
                parts: p.parts.iter().map(|x| (x.width, x.fixed)).collect(),
                gap_w: p.gap_w,
            },
        })
        .collect();
    let (fate, more) = plan_scaled(&shapes, low, available, s);
    let mut row = div().relative().flex().flex_row().items_center().h(px(s * GROUP_H)).w_full();
    let mut rest: Vec<AnyElement> = Vec::new();
    for (e, f) in entries.into_iter().zip(fate) {
        match (e, f) {
            (Entry::Whole(g), Fate::Keep) => row = row.child(g.el),
            (Entry::Whole(g), _) => rest.push(g.el),
            (Entry::Split(p), Fate::Keep) => {
                let mut r = div().flex().flex_row().items_center().flex_none().child(
                    div().flex().flex_row().items_center().gap(px(p.spacing)).children(p.parts.into_iter().map(|x| x.el)),
                );
                if let Some(g) = p.gap {
                    r = r.child(g);
                }
                row = row.child(r);
            }
            (Entry::Split(p), Fate::Partial(k)) => {
                let mut stay = Vec::new();
                let mut go = Vec::new();
                for (j, x) in p.parts.into_iter().enumerate() {
                    if j < k { stay.push(x.el) } else { go.push(x.el) }
                }
                row = row.child(div().flex().flex_row().items_center().flex_none().gap(px(p.spacing)).children(stay));
                rest.push(div().flex().flex_row().items_center().flex_none().gap(px(p.spacing)).children(go).into_any_element());
            }
            (Entry::Split(p), Fate::Panel) => {
                rest.push(div().flex().flex_row().items_center().flex_none().gap(px(p.spacing)).children(p.parts.into_iter().map(|x| x.el)).into_any_element())
            }
        }
    }
    if more {
        row = row.child(div().flex_1());
        row = row.child(
            div()
                .id(ElementId::Name(format!("{id}-more").into()))
                .w(px(s * MORE_W))
                .h(px(s * GROUP_H))
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(s * 4.0))
                .text_size(px(s * TEXT))
                .line_height(px(s * 14.0))
                .text_color(c.text)
                .rounded(px(3.0))
                .cursor_pointer()
                .when(more_open, |d| d.bg(c.pressed))
                .hover(move |x| x.bg(c.hover))
                .active(move |x| x.bg(c.pressed))
                .child(
                    // Euro-Office's "more" icon: three dots in the 28 px icon cell, caption below
                    div().h(px(s * 28.0)).flex().flex_row().items_center().gap(px(s * 3.0)).children((0..3).map(|_| div().w(px(s * 3.0)).h(px(s * 3.0)).rounded_full().bg(c.icon))),
                )
                .child(div().mt(px(s * 4.0)).child(SharedString::from(crate::t!("ribbon_more"))))
                .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    on_more(v, !more_open, cx);
                    cx.notify();
                })),
        );
        if more_open {
            row = row.child(gpui::deferred(
                div()
                    .absolute()
                    .top(px(s * (GROUP_H + 12.0)))
                    .right(px(0.0))
                    .max_w(px(available.max(200.0)))
                    .p(px(s * 8.0))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(s * 8.0))
                    .rounded(px(s * 8.0))
                    .bg(c.toolbar)
                    .border_1()
                    .border_color(c.control_border)
                    .shadow_md()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rest),
            ).with_priority(2));
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_buttons_are_counted_and_lose_their_caption_width() {
        compact_begin(1);
        assert!(large_width("Paste special", 1.0) > COMPACT_W);
        assert_eq!(large_width("Paste special", 1.0), COMPACT_W);
        assert_eq!(compact_count(), 2);
        compact_end();
        assert!(large_width("Paste special", 1.0) > COMPACT_W);
    }

    #[test]
    fn everything_fits_without_the_more_button() {
        assert_eq!(split(&[100.0, 120.0, 80.0], 400.0), Split { visible: 3, more: false });
    }

    #[test]
    fn groups_that_do_not_fit_go_to_the_more_panel_and_the_button_keeps_its_room() {
        let w = [100.0, 120.0, 80.0, 90.0];
        let sp = split(&w, 330.0);
        assert!(sp.more);
        let used: f32 = w[..sp.visible].iter().sum();
        assert!(used + MORE_W <= 330.0, "the visible groups and the button fit");
        assert_eq!(sp.visible, 2);
    }

    #[test]
    fn a_group_wider_than_the_card_is_not_clipped_it_moves_to_the_panel() {
        let sp = split(&[500.0, 100.0], 300.0);
        assert_eq!(sp, Split { visible: 0, more: true });
    }

    #[test]
    fn large_captions_stay_on_one_line_between_35_and_160() {
        assert_eq!(large_width("Cut", 1.0), 35.0);
        let w = large_width("データの入力規則", 1.0);
        assert!((100.0..=160.0).contains(&w));
        assert!(large_width("Paste special options and more of it", 2.0) <= 320.0);
    }

    fn shape(parts: &[(f32, bool)], gap: f32) -> Shape {
        Shape { width: parts.iter().map(|p| p.0).sum::<f32>() + gap, parts: parts.to_vec(), gap_w: gap }
    }

    #[test]
    fn a_group_that_reaches_past_the_room_gives_its_last_buttons_one_by_one() {
        // a group of 80 then a group of four 60 px buttons; room is 400 - 46
        let shapes = vec![shape(&[(80.0, false)], 10.0), shape(&[(60.0, false); 4], 10.0)];
        // the room is 300 - 46 = 254: the buttons end at 150, 210, 270, 330
        let (fate, more) = plan(&shapes, &[], 300.0);
        assert!(more);
        assert_eq!(fate[0], Fate::Keep);
        assert_eq!(fate[1], Fate::Partial(2), "two buttons stay: 90 + 120 = 210 <= 254");
    }

    #[test]
    fn a_stack_of_small_buttons_moves_with_its_group() {
        let shapes = vec![shape(&[(60.0, false), (120.0, true), (60.0, false)], 10.0)];
        let (fate, more) = plan(&shapes, &[], 200.0);
        assert!(more);
        assert_eq!(fate[0], Fate::Panel);
    }

    #[test]
    fn a_group_past_the_room_or_of_one_part_goes_whole() {
        let shapes = vec![shape(&[(200.0, false)], 10.0), shape(&[(100.0, false), (100.0, false)], 10.0), shape(&[(90.0, false)], 10.0)];
        let (fate, _) = plan(&shapes, &[], 320.0);
        assert_eq!(fate[2], Fate::Panel, "one part: whole");
        assert_eq!(fate[1], Fate::Panel, "even its first button ends past the room (310 > 274)");
        assert_eq!(fate[0], Fate::Keep);
    }

    #[test]
    fn the_groups_euro_office_does_not_have_go_first() {
        let shapes = vec![shape(&[(100.0, false)], 0.0), shape(&[(100.0, false)], 0.0), shape(&[(100.0, false)], 0.0)];
        let (fate, more) = plan(&shapes, &[0], 280.0);
        assert!(more);
        assert_eq!(fate, vec![Fate::Panel, Fate::Keep, Fate::Keep]);
    }

    #[test]
    fn the_more_button_and_the_closing_line_stay_inside_the_card() {
        // At 90 %: groups of 30 px, 10 px of which is the closing line; the room is 400 and the
        // row may overhang by TRAIL_W without the button
        let shapes: Vec<Shape> = (0..20).map(|_| shape(&[(20.0, false)], 10.0)).collect();
        let (s, room) = (0.9, 400.0 + TRAIL_W * 0.9);
        let (fate, more) = plan_scaled(&shapes, &[], room, s);
        assert!(more);
        let kept: f32 = shapes.iter().zip(&fate).filter(|(_, f)| **f == Fate::Keep).map(|(g, _)| g.width).sum();
        assert!(kept + s * MORE_W <= room - s * TRAIL_W + 0.01, "kept {kept} + button over the card of {}", room - s * TRAIL_W);
    }
}

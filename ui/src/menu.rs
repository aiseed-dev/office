//! The context menu and the drop-down menu, as Euro-Office draws them (web-apps
//! `dropdown-menu.less`, `dropdown-submenu.less`): a panel of the normal background with a 1 px
//! line and 8 px corners, 5 px above and below the items; an item is 26 px tall (5 px above and
//! below a 16 px line) with 20 px at both sides and the normal 11 px text; the hover colour is
//! `--highlight-button-hover`; a menu with icons or check marks shifts every item right by the
//! icon column (24 px + 8 px) and puts the icon or the mark in it; a submenu row ends with a
//! small triangle; a divider is a 1 px line with 4 px above and below; a disabled item is drawn
//! at 40% opacity and presses nothing.
//!
//! The widget keeps no state. The view owns where the menu is, which submenu is open and what
//! a press does:
//!
//! ```text
//! // in the view's render, when the menu is open at (x, y)
//! let items = vec![
//!     ui::menu::Item::new("cut", "Cut").icon("cut").shortcut("Ctrl+X"),
//!     ui::menu::Item::new("paste", "Paste").disabled(),
//!     ui::menu::Item::separator(),
//!     ui::menu::Item::new("bold", "Bold").checked(self.bold),
//!     ui::menu::Item::new("more", "More").submenu(vec![ui::menu::Item::new("a", "A")]),
//! ];
//! div().absolute().left(px(x)).top(px(y)).child(ui::menu::menu(
//!     "ctx", &items, self.sub.as_deref(), &chrome, scale, cx,
//!     |v, id, window, cx| v.run(id, window, cx),       // a press on an item
//!     |v, sub, cx| v.sub = sub,                         // a submenu row was hovered or pressed
//! ))
//! ```
//!
//! [`height`] and [`width`] give the size the menu will have, so the view can keep it inside the
//! window before drawing.

use crate::glyph::{glyph, Glyph};
use crate::theme::Chrome;
use gpui::{div, prelude::*, px, Context, Div, ElementId, MouseButton, SharedString, Window};
use std::rc::Rc;

/// One row of a menu.
#[derive(Clone, Debug, Default)]
pub struct Item {
    /// What the view gets back when the row is pressed
    pub id: SharedString,
    pub label: SharedString,
    /// Icon name in the icon set (`icons/<name>.svg`)
    pub icon: Option<SharedString>,
    /// Shown at the right in the secondary colour
    pub shortcut: Option<SharedString>,
    pub checked: bool,
    pub enabled: bool,
    /// The rows of the submenu, if there is one
    pub sub: Vec<Item>,
    pub divider: bool,
    /// A group heading: bold text that is not pressed, not highlighted and not reachable by
    /// the arrow keys (Euro-Office's `.menu-header`)
    pub heading: bool,
    /// A gallery instead of a row: groups of samples that are pressed one by one (the data
    /// bars, colour scales and icon sets of a Conditional Formatting menu)
    pub gallery: Vec<GalleryGroup>,
    /// A colour grid as the submenu of the row (`ui::palette`). A press gives the view the id
    /// `<row id>:top` (the first row), `<row id>:RRGGBB`, `<row id>:more` or `<row id>:x:<key>`.
    pub palette: Option<PaletteSub>,
    /// A row that shows a drawn line instead of a label (the line style submenu of the Borders
    /// menu): the name of the picture, see [`line_picture`]
    pub line: Option<&'static str>,
    /// The submenu opens level with the top of the menu instead of its row (a tall submenu of
    /// a row near the bottom of the window)
    pub sub_from_top: bool,
}

/// What the colour grid of a row shows (the owned form of `palette::Spec`).
#[derive(Clone, Debug)]
pub struct PaletteSub {
    pub top: Option<(SharedString, Option<String>)>,
    pub theme: Vec<String>,
    pub recent: Vec<String>,
    pub selected: Option<String>,
    pub extra: Vec<(SharedString, SharedString)>,
    pub labels: crate::palette::Labels,
}

/// A group of samples of a gallery item: an optional caption and the cells in rows of `cols`.
#[derive(Clone, Debug, Default)]
pub struct GalleryGroup {
    pub caption: Option<SharedString>,
    pub cols: usize,
    /// The size of a cell in px at 100%
    pub cell: (f32, f32),
    pub cells: Vec<GalleryCell>,
}

/// One sample of a gallery; `id` is what the view gets back when it is pressed.
#[derive(Clone, Debug)]
pub struct GalleryCell {
    pub id: SharedString,
    pub sample: Sample,
}

/// What a gallery cell shows.
#[derive(Clone, Debug)]
pub enum Sample {
    /// A data bar: its colour (RRGGBB), fading to white unless solid
    Bar { rgb: u32, solid: bool },
    /// A colour scale: two or three colours from left to right
    Scale(Vec<u32>),
    /// Icons side by side: the glyph and its colour
    Glyphs(Vec<(SharedString, u32)>),
}

impl Item {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Item {
        Item { id: id.into(), label: label.into(), enabled: true, ..Default::default() }
    }
    pub fn gallery(id: impl Into<SharedString>, groups: Vec<GalleryGroup>) -> Item {
        Item { id: id.into(), enabled: true, gallery: groups, ..Default::default() }
    }
    /// A row that shows the line picture `name` (see [`line_picture`]) and no text
    pub fn line(id: impl Into<SharedString>, name: &'static str) -> Item {
        Item { id: id.into(), enabled: true, line: Some(name), ..Default::default() }
    }
    pub fn heading(label: impl Into<SharedString>) -> Item {
        Item { label: label.into(), heading: true, enabled: false, ..Default::default() }
    }
    pub fn separator() -> Item {
        Item { divider: true, enabled: false, ..Default::default() }
    }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Item {
        self.icon = Some(name.into());
        self
    }
    pub fn shortcut(mut self, s: impl Into<SharedString>) -> Item {
        self.shortcut = Some(s.into());
        self
    }
    pub fn checked(mut self, on: bool) -> Item {
        self.checked = on;
        self
    }
    pub fn disabled(mut self) -> Item {
        self.enabled = false;
        self
    }
    pub fn enabled(mut self, on: bool) -> Item {
        self.enabled = on;
        self
    }
    pub fn palette(mut self, p: PaletteSub) -> Item {
        self.palette = Some(p);
        self
    }
    pub fn sub_from_top(mut self) -> Item {
        self.sub_from_top = true;
        self
    }
    pub fn submenu(mut self, items: Vec<Item>) -> Item {
        self.sub = items;
        self
    }
}

/// Sizes in px at 100%.
pub mod size {
    pub const ITEM_H: f32 = 26.0;
    pub const PAD_X: f32 = 20.0;
    pub const PAD_Y: f32 = 5.0;
    pub const MIN_W: f32 = 160.0;
    /// The icon column that every item of a menu with icons or marks shifts by (24 + 8)
    pub const ICON_COL: f32 = 32.0;
    pub const ICON: f32 = 16.0;
    pub const DIVIDER_GAP: f32 = 4.0;
    pub const RADIUS: f32 = 8.0;
    /// Euro-Office draws drop-down entries at 12 px (measured on its font size list and menus)
    pub const TEXT: f32 = 12.0;
}

fn shifted(items: &[Item]) -> bool {
    items.iter().any(|i| i.icon.is_some() || i.checked || i.line.is_some())
}

/// Euro-Office's pictures of the border line styles (`BorderSize.svg`): name, width of the
/// picture, height in px, and the runs `[from, to)` that are drawn. They are shown 60 px wide
/// in a 3 px tall box, centred; a picture is never scaled. `double` is the one picture the
/// file does not have (Euro-Office offers no double line): two 1 px lines with 1 px between.
const LINE_PICTURES: &[(&str, u32, u32, &[(u32, u32)])] = &[
    ("solid-s", 60, 1, &[(0, 60)]),
    ("dots-s", 59, 1, &[(0, 1), (2, 3), (4, 5), (6, 7), (8, 9), (10, 11), (12, 13), (14, 15), (16, 17), (18, 19), (20, 21), (22, 23), (24, 25), (26, 27), (28, 29), (30, 31), (32, 33), (34, 35), (36, 37), (38, 39), (40, 41), (42, 43), (44, 45), (46, 47), (48, 49), (50, 51), (52, 53), (54, 55), (56, 57), (58, 59)]),
    ("dashes-s", 58, 1, &[(0, 2), (4, 6), (8, 10), (12, 14), (16, 18), (20, 22), (24, 26), (28, 30), (32, 34), (36, 38), (40, 42), (44, 46), (48, 50), (52, 54), (56, 58)]),
    ("dashes-m", 59, 1, &[(0, 3), (4, 7), (8, 11), (12, 15), (16, 19), (20, 23), (24, 27), (28, 31), (32, 35), (36, 39), (40, 43), (44, 47), (48, 51), (52, 55), (56, 59)]),
    ("dash-dot-s", 60, 1, &[(0, 9), (12, 15), (18, 27), (30, 33), (36, 45), (48, 51), (54, 60)]),
    ("dash-dot-dot-s", 57, 1, &[(0, 9), (12, 15), (18, 21), (24, 33), (36, 39), (42, 45), (48, 57)]),
    ("solid-m", 60, 2, &[(0, 60)]),
    ("dashes-l", 57, 2, &[(0, 9), (12, 21), (24, 33), (36, 45), (48, 57)]),
    ("dash-dot-m", 60, 2, &[(0, 9), (12, 15), (18, 27), (30, 33), (36, 45), (48, 51), (54, 60)]),
    ("dash-dot-dot-m", 57, 2, &[(0, 9), (12, 15), (18, 21), (24, 33), (36, 39), (42, 45), (48, 57)]),
    ("solid-l", 60, 3, &[(0, 60)]),
];

/// The width of a line picture row's drawing box, px at 100%
const LINE_BOX_W: f32 = 60.0;
/// The height of the box the picture is centred in, px at 100%
const LINE_BOX_H: f32 = 3.0;

/// The rectangles `(x, y, w, h)` in px at 100% of the line picture `name`, relative to the
/// top left of the 60 x 3 px box. Empty for a name without a picture.
pub fn line_picture(name: &str) -> Vec<(f32, f32, f32, f32)> {
    if name == "double" {
        return vec![(0.0, 0.0, LINE_BOX_W, 1.0), (0.0, 2.0, LINE_BOX_W, 1.0)];
    }
    let Some((_, w, h, runs)) = LINE_PICTURES.iter().find(|p| p.0 == name) else { return Vec::new() };
    // The picture is centred in the box, as `xMidYMid meet` places it
    let (dx, dy) = (((LINE_BOX_W - *w as f32) / 2.0).floor(), ((LINE_BOX_H - *h as f32) / 2.0).floor());
    runs.iter().map(|(a, b)| (dx + *a as f32, dy, (*b - *a) as f32, *h as f32)).collect()
}

/// The drawn line of a line picture row.
fn line_view(name: &str, c: &Chrome, s: f32) -> Div {
    let mut d = div().relative().flex_none().w(px(s * LINE_BOX_W)).h(px(s * LINE_BOX_H));
    for (x, y, w, h) in line_picture(name) {
        d = d.child(div().absolute().left(px(s * x)).top(px(s * y)).w(px(s * w)).h(px(s * h)).bg(c.text));
    }
    d
}

/// The height of a menu with these items, px.
pub fn height(items: &[Item], scale: f32) -> f32 {
    let rows: f32 = items
        .iter()
        .map(|i| {
            if i.divider {
                2.0 * size::DIVIDER_GAP + 1.0
            } else if !i.gallery.is_empty() {
                gallery_height(&i.gallery)
            } else {
                size::ITEM_H
            }
        })
        .sum();
    scale * (rows + 2.0 * size::PAD_Y) + 2.0
}

/// The width of a menu with these items, px: the widest label plus the paddings, at least 160.
/// The width of text is estimated from the characters (a full-width character counts twice).
pub fn width(items: &[Item], scale: f32) -> f32 {
    let em = |s: &str| -> f32 { s.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f32>() * size::TEXT };
    let left = if shifted(items) { size::ICON_COL } else { size::PAD_X };
    let w = items
        .iter()
        .filter(|i| !i.divider)
        .map(|i| {
            if !i.gallery.is_empty() {
                return gallery_width(&i.gallery);
            }
            if i.line.is_some() {
                return left + LINE_BOX_W + size::PAD_X;
            }
            let sc = i.shortcut.as_ref().map_or(0.0, |s| em(s) + 24.0);
            let sub = if i.sub.is_empty() { 0.0 } else { 20.0 };
            left + em(&i.label) + sc + sub + size::PAD_X
        })
        .fold(0.0, f32::max);
    // A menu of line pictures is as narrow as Euro-Office's (min-width 100 px)
    let min = if items.iter().filter(|i| !i.divider).all(|i| i.line.is_some()) { 100.0 } else { size::MIN_W };
    scale * w.max(min) + 2.0
}

/// Space around a gallery's cells, px at 100%
const GALLERY_PAD: f32 = 8.0;
const GALLERY_CAPTION_H: f32 = 22.0;

fn gallery_width(groups: &[GalleryGroup]) -> f32 {
    groups.iter().map(|g| g.cols.max(1) as f32 * g.cell.0 + 2.0 * GALLERY_PAD).fold(0.0, f32::max)
}

fn gallery_height(groups: &[GalleryGroup]) -> f32 {
    groups
        .iter()
        .map(|g| {
            let rows = g.cells.len().div_ceil(g.cols.max(1)) as f32;
            g.caption.as_ref().map_or(0.0, |_| GALLERY_CAPTION_H) + rows * g.cell.1 + GALLERY_PAD
        })
        .sum::<f32>()
        + GALLERY_PAD
}

/// What a cell of a gallery looks like.
fn sample_view(sm: &Sample, w: f32, h: f32, s: f32) -> Div {
    let rgb = |v: u32| gpui::rgb(v);
    let white = gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    let fade = |from: gpui::Rgba, to: gpui::Rgba| {
        gpui::linear_gradient(90.0, gpui::linear_color_stop(from, 0.0), gpui::linear_color_stop(to, 1.0))
    };
    let frame = div().w(px(s * w)).h(px(s * h)).flex().items_center().justify_center();
    match sm {
        // The samples are 20 px tiles with a grey frame and four rows, as Euro-Office's
        // gallery pictures are
        Sample::Bar { rgb: c, solid } => {
            let mut tile = sample_tile(s);
            for (i, share) in [0.7_f32, 0.2, 0.5, 1.0].into_iter().enumerate() {
                let bar = div().h_full().w(gpui::relative(share)).bg(if *solid { gpui::Fill::from(rgb(*c)) } else { fade(rgb(*c), white).into() });
                tile = tile.child(sample_row(bar, i == 3));
            }
            frame.child(tile)
        }
        Sample::Scale(cols) => {
            // Four stripes from the first colour to the last
            let lerp = |a: u32, b: u32, t: f32| {
                let ch = |sh: u32| ((((a >> sh) & 255) as f32) * (1.0 - t) + (((b >> sh) & 255) as f32) * t).round() as u32;
                (ch(16) << 16) | (ch(8) << 8) | ch(0)
            };
            let mut tile = sample_tile(s);
            for i in 0..4 {
                let t = i as f32 / 3.0 * (cols.len() - 1) as f32;
                let k = (t.floor() as usize).min(cols.len() - 2);
                let v = lerp(cols[k], cols[k + 1], t - k as f32);
                tile = tile.child(sample_row(div().h_full().w_full().bg(rgb(v)), i == 3));
            }
            frame.child(tile)
        }
        Sample::Glyphs(gl) => {
            // 16 px icons with 2 px around them, as the pictures of Euro-Office's gallery
            let mut row = frame.justify_start().pl(px(s * 2.0));
            for (g, c) in gl {
                row = row.child(div().m(px(s * 2.0)).child(icon_poly(g, *c, s * 16.0)));
            }
            row
        }
    }
}

/// The frame of a gallery tile.
fn sample_tile(s: f32) -> Div {
    div().w(px(s * 20.0)).h(px(s * 20.0)).flex().flex_col().border_1().border_color(gpui::rgb(0x808080)).bg(gpui::rgb(0xFFFFFF))
}

/// One of the four rows of a gallery tile: its content on the left, a line below all but the last.
fn sample_row(content: Div, last: bool) -> Div {
    div().flex_1().w_full().when(!last, |d| d.border_b_1()).border_color(gpui::rgb(0x808080)).child(content)
}

/// The picture of an icon of an icon set (`typeset::look::icon_polys`) in a square of `size` px,
/// painted in the colour `rgb` (RRGGBB).
pub fn icon_poly(glyph: &str, rgb: u32, size: f32) -> Div {
    let glyph: SharedString = glyph.to_string().into();
    div().w(px(size)).h(px(size)).flex_none().child(
        gpui::canvas(
            |_, _, _| {},
            move |b: gpui::Bounds<gpui::Pixels>, _, window, _| {
                for poly in typeset::look::icon_polys(&glyph) {
                    let mut p = gpui::PathBuilder::fill();
                    for (i, (x, y)) in poly.iter().enumerate() {
                        let pt = gpui::point(b.origin.x + b.size.width * *x, b.origin.y + b.size.height * *y);
                        if i == 0 { p.move_to(pt); } else { p.line_to(pt); }
                    }
                    p.close();
                    if let Ok(path) = p.build() {
                        window.paint_path(path, gpui::rgb(rgb));
                    }
                }
            },
        )
        .size_full(),
    )
}

type OnPick<V> = Rc<dyn Fn(&mut V, &str, &mut Window, &mut Context<V>)>;
type OnSub<V> = Rc<dyn Fn(&mut V, Option<SharedString>, &mut Context<V>)>;

/// The menu. `open_sub` is the id of the row whose submenu is open. `on_pick` runs when an
/// enabled item without a submenu is pressed; `on_sub` is told which submenu row was hovered or
/// pressed (`Some(id)`), or that a plain row was hovered (`None`, so that the submenu closes).
/// `id` must be unique in the window.
pub fn menu<V: 'static>(
    id: impl Into<SharedString>,
    items: &[Item],
    open_sub: Option<&str>,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    on_sub: impl Fn(&mut V, Option<SharedString>, &mut Context<V>) + 'static,
) -> Div {
    rows(&id.into(), items, open_sub, c, scale, cx, Rc::new(on_pick), Rc::new(on_sub), None)
}

/// [`menu`] for a menu that stands at `x` px from the left of a window `window_w` px wide: a
/// submenu that does not fit at the right of its row opens at the left of it.
#[allow(clippy::too_many_arguments)]
pub fn menu_in<V: 'static>(
    id: impl Into<SharedString>,
    items: &[Item],
    open_sub: Option<&str>,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, &str, &mut Window, &mut Context<V>) + 'static,
    on_sub: impl Fn(&mut V, Option<SharedString>, &mut Context<V>) + 'static,
    x: f32,
    window_w: f32,
) -> Div {
    rows(&id.into(), items, open_sub, c, scale, cx, Rc::new(on_pick), Rc::new(on_sub), Some((x, window_w)))
}

#[allow(clippy::too_many_arguments)]
fn rows<V: 'static>(
    id: &SharedString,
    items: &[Item],
    open_sub: Option<&str>,
    c: &Chrome,
    s: f32,
    cx: &mut Context<V>,
    on_pick: OnPick<V>,
    on_sub: OnSub<V>,
    at: Option<(f32, f32)>,
) -> Div {
    let c = *c;
    let shift = shifted(items);
    let w = width(items, s);
    let mut col = div()
        .flex()
        .flex_col()
        .w(px(w))
        .py(px(s * size::PAD_Y))
        .rounded(px(s * size::RADIUS))
        .bg(c.toolbar)
        .border_1()
        .border_color(c.control_border)
        .shadow_md()
        // A press inside the menu does not reach what is behind it
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    for (n, it) in items.iter().enumerate() {
        if it.divider {
            col = col.child(div().h(px(1.0)).my(px(s * size::DIVIDER_GAP)).bg(c.divider));
            continue;
        }
        if !it.gallery.is_empty() {
            let mut block = div().flex().flex_col().px(px(s * GALLERY_PAD)).pt(px(s * GALLERY_PAD));
            for (gi, g) in it.gallery.iter().enumerate() {
                if let Some(cap) = &g.caption {
                    block = block.child(div().h(px(s * GALLERY_CAPTION_H)).flex().items_center().text_size(px(s * size::TEXT)).text_color(c.text2).child(cap.clone()));
                }
                let mut wrap = div().flex().flex_row().flex_wrap().w(px(s * g.cols.max(1) as f32 * g.cell.0)).mb(px(s * GALLERY_PAD));
                for (ci, cell) in g.cells.iter().enumerate() {
                    let pid = cell.id.clone();
                    let pick = on_pick.clone();
                    wrap = wrap.child(
                        div()
                            .id(ElementId::Name(format!("{id}-{n}-{gi}-{ci}").into()))
                            .cursor_pointer()
                            .rounded(px(2.0))
                            .hover(move |x| x.bg(c.hover))
                            .child(sample_view(&cell.sample, g.cell.0, g.cell.1, s))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |v, _, window, cx| {
                                    cx.stop_propagation();
                                    pick(v, &pid, window, cx);
                                    cx.notify();
                                }),
                            ),
                    );
                }
                block = block.child(wrap);
            }
            col = col.child(block);
            continue;
        }
        if it.heading {
            // Same 26 px row and 20 px side padding as an item, in bold, with no hover
            col = col.child(
                div()
                    .h(px(s * size::ITEM_H))
                    .w_full()
                    .flex_none()
                    .pl(px(s * if shift { size::ICON_COL } else { size::PAD_X }))
                    .pr(px(s * size::PAD_X))
                    .flex()
                    .flex_row()
                    .items_center()
                    .text_size(px(s * size::TEXT))
                    .text_color(c.text)
                    .font_weight(gpui::FontWeight::BOLD)
                    .whitespace_nowrap()
                    .child(it.label.clone()),
            );
            continue;
        }
        let (enabled, has_sub) = (it.enabled, !it.sub.is_empty() || it.palette.is_some());
        let rid = it.id.clone();
        let mut row = div()
            .id(ElementId::Name(format!("{id}-{n}").into()))
            .h(px(s * size::ITEM_H))
            .w_full()
            .flex_none()
            .pl(px(s * if shift { size::ICON_COL } else { size::PAD_X }))
            .pr(px(s * size::PAD_X))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .text_size(px(s * size::TEXT))
            .text_color(c.text);
        if enabled {
            row = row.cursor_pointer().hover(move |x| x.bg(c.hover));
            if open_sub == Some(it.id.as_ref()) && has_sub {
                row = row.bg(c.hover);
            }
        } else {
            row = row.opacity(c.disabled_opacity);
        }
        // The icon column: the icon, or the check mark of an item that is on
        if shift {
            let col_w = s * 24.0;
            let mut cell = div().absolute().left(px(s * 4.0)).top(px(s * 1.0)).w(px(col_w)).h(px(col_w)).flex().items_center().justify_center();
            if it.checked {
                cell = cell.child(glyph(Glyph::Check, s * size::ICON, c.icon));
            } else if let Some(ic) = &it.icon {
                cell = cell.child(crate::icon(ic, s * 24.0, &c));
            }
            row = row.child(cell);
        }
        if let Some(name) = it.line {
            row = row.child(div().flex_1().min_w(px(0.0)).child(line_view(name, &c, s)));
        } else {
            row = row.child(div().flex_1().min_w(px(0.0)).whitespace_nowrap().overflow_hidden().child(it.label.clone()));
        }
        if let Some(sc) = &it.shortcut {
            row = row.child(div().ml(px(s * 24.0)).text_color(c.text3).whitespace_nowrap().child(sc.clone()));
        }
        if has_sub {
            row = row.child(div().ml(px(s * 8.0)).child(glyph(Glyph::Right, s * 12.0, c.icon)));
        }
        let (pick, sub) = (on_pick.clone(), on_sub.clone());
        let (pid, sid) = (rid.clone(), rid.clone());
        row = row
            .on_hover(cx.listener({
                let sub = sub.clone();
                move |v, over: &bool, _, cx| {
                    if *over && enabled {
                        sub(v, if has_sub { Some(sid.clone()) } else { None }, cx);
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, _, window, cx| {
                    cx.stop_propagation();
                    if !enabled {
                        return;
                    }
                    if has_sub {
                        sub(v, Some(pid.clone()), cx);
                    } else {
                        pick(v, &pid, window, cx);
                    }
                    cx.notify();
                }),
            );
        // A submenu opens beside its row, 1 px into it
        if let (Some(ps), true) = (&it.palette, open_sub == Some(it.id.as_ref())) {
            let spec = crate::palette::Spec {
                top: ps.top.clone(),
                theme: &ps.theme,
                recent: &ps.recent,
                selected: ps.selected.as_deref(),
                extra: &ps.extra,
                labels: ps.labels.clone(),
            };
            let sw = s * crate::palette::WIDTH;
            let left = at.is_some_and(|(x, win)| x + w + sw > win && x >= sw);
            let rid = it.id.clone();
            let pick = on_pick.clone();
            let pal = crate::palette::palette_w(&format!("{id}-{n}p"), &spec, &c, s, cx, move |v, p, window, cx| {
                let key = match p {
                    crate::palette::Pick::Top => "top".to_string(),
                    crate::palette::Pick::Color(h) => h,
                    crate::palette::Pick::More => "more".to_string(),
                    crate::palette::Pick::Extra(k) => format!("x:{k}"),
                };
                pick(v, &format!("{rid}:{key}"), window, cx);
            });
            let off = if left { -sw + 1.0 } else { w - 1.0 };
            row = row.child(gpui::deferred(div().absolute().left(px(off)).top(px(-s * (size::PAD_Y + 1.0))).child(pal)).with_priority(2));
        } else if has_sub && open_sub == Some(it.id.as_ref()) {
            let sw = width(&it.sub, s);
            // At the left of the row when the window has no room at the right and there is at the left
            let left = at.is_some_and(|(x, win)| x + w + sw > win && x >= sw);
            let sub_x = at.map(|(x, _)| if left { x - sw + 1.0 } else { x + w - 1.0 });
            // The rows of a submenu are told nothing about hovering: the pointer on one of them
            // must not close the submenu it stands in (it left the parent row to get there)
            let keep: OnSub<V> = Rc::new(|_, _, _| {});
            let inner = rows(&SharedString::from(format!("{id}-{n}s")), &it.sub, None, &c, s, cx, on_pick.clone(), keep, sub_x.zip(at.map(|a| a.1)));
            let off = if left { -sw + 1.0 } else { w - 1.0 };
            // Level with the top of the menu: the height of the rows before this one is taken back
            let above: f32 = if it.sub_from_top { height(&items[..n], 1.0) - 2.0 - 2.0 * size::PAD_Y } else { 0.0 };
            row = row.child(gpui::deferred(div().absolute().left(px(off)).top(px(-s * (size::PAD_Y + 1.0 + above))).child(inner)).with_priority(2));
        }
        col = col.child(row);
    }
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_counts_items_dividers_and_padding() {
        let items = vec![Item::new("a", "A"), Item::separator(), Item::new("b", "B")];
        // 2 items of 26, a divider of 1 + 2 x 4, 2 x 5 padding, 2 px of line
        assert_eq!(height(&items, 1.0), 26.0 * 2.0 + 9.0 + 10.0 + 2.0);
        assert_eq!(height(&items, 2.0), 2.0 * (26.0 * 2.0 + 9.0 + 10.0) + 2.0);
    }

    #[test]
    fn width_is_at_least_160_and_grows_with_the_longest_row() {
        let short = vec![Item::new("a", "Cut")];
        assert_eq!(width(&short, 1.0), 162.0);
        let long = vec![Item::new("a", "A very long menu item label that needs room").shortcut("Ctrl+Shift+Alt+X")];
        assert!(width(&long, 1.0) > 162.0);
    }

    #[test]
    fn icons_and_marks_shift_the_items() {
        assert!(!shifted(&[Item::new("a", "A")]));
        assert!(shifted(&[Item::new("a", "A").icon("cut")]));
        assert!(shifted(&[Item::new("a", "A"), Item::new("b", "B").checked(true)]));
    }

    #[test]
    fn line_pictures_follow_euro_office() {
        // Thin: one 60 x 1 run, centred in the 3 px box
        assert_eq!(line_picture("solid-s"), vec![(0.0, 1.0, 60.0, 1.0)]);
        // Thick fills the box
        assert_eq!(line_picture("solid-l"), vec![(0.0, 0.0, 60.0, 3.0)]);
        // Hair: 30 dots of 1 px, the picture is 59 wide so it moves 0 px
        assert_eq!(line_picture("dots-s").len(), 30);
        assert_eq!(line_picture("double").len(), 2);
        assert!(line_picture("nothing").is_empty());
        let rows = vec![Item::line("a", "solid-s"), Item::line("b", "solid-m").checked(true)];
        assert_eq!(width(&rows, 1.0), 32.0 + 60.0 + 20.0 + 2.0);
    }

    #[test]
    fn a_separator_presses_nothing_and_a_disabled_item_stays_disabled() {
        let s = Item::separator();
        assert!(s.divider && !s.enabled);
        assert!(!Item::new("a", "A").disabled().enabled);
        assert!(Item::new("a", "A").disabled().enabled(true).enabled);
    }
}

//! The colour palette as Euro-Office draws it (web-apps `ThemeColorPalette.js`,
//! `theme-colorpalette.less`): a panel with an optional first row ("Automatic" or "No fill"), a
//! divider, the caption "Theme colors" with the ten colours of the theme and five rows of
//! tints below them, the caption "Standard colors" with ten fixed colours, the "Recent colors"
//! when there are some, a divider and the row "More colors". A swatch is 12 px, the pitch is
//! 14 px (a 1 px frame that turns dark on hover and on the selected one).
//!
//! The tints come from sdkjs (`g_oThemeColorsDefaultModsSpreadsheet`): the five rows depend on
//! the lightness of the theme colour (white, light, middle, dark, black).
//!
//! The widget keeps no state. The view owns the colours and what a press does:
//!
//! ```text
//! div().absolute().left(px(x)).top(px(y)).child(ui::palette::palette(
//!     "pal", &ui::palette::Spec { top: Some(("Automatic".into(), Some("000000".into()))), theme: &theme,
//!         recent: &recent, selected: None, extra: &[], labels: labels },
//!     &chrome, scale, cx, |v, pick, cx| v.picked(pick, cx)))
//! ```

use crate::menu::size;
use crate::theme::Chrome;
use gpui::{div, prelude::*, px, Context, Div, ElementId, MouseButton, Rgba, SharedString, Window};
use std::rc::Rc;

/// The standard colours of Euro-Office (sdkjs `g_oStandartColors`).
pub const STANDARD: [&str; 10] = [
    "C00000", "FF0000", "FFC000", "FFFF00", "92D050", "00B050", "00B0F0", "0070C0", "002060",
    "7030A0",
];

/// The width of the panel, px (12 px at both sides and ten swatches of 14 px).
pub const WIDTH: f32 = 164.0;

/// What a press on the palette means.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// The first row ("Automatic" or "No fill")
    Top,
    /// A colour, `RRGGBB`
    Color(String),
    /// "More colors"
    More,
    /// A row of the view's own after "More colors" (the key it gave)
    Extra(String),
}

/// The words of the palette (the view takes them from its translations).
#[derive(Clone, Debug)]
pub struct Labels {
    pub theme: SharedString,
    pub standard: SharedString,
    pub recent: SharedString,
    pub more: SharedString,
}

/// What the palette shows.
pub struct Spec<'a> {
    /// The first row: its label and the colour of its square (`None` = an empty square)
    pub top: Option<(SharedString, Option<String>)>,
    /// The colours of the theme in Euro-Office's order: background 1, text 1, background 2,
    /// text 2, accent 1 to 6. Fewer than ten are completed from the Office theme.
    pub theme: &'a [String],
    /// Colours chosen with "More colors", newest first (at most ten are shown)
    pub recent: &'a [String],
    /// The colour that is on now, drawn with the dark frame
    pub selected: Option<&'a str>,
    /// Rows after "More colors": key and label
    pub extra: &'a [(SharedString, SharedString)],
    pub labels: Labels,
}

fn parse(s: &str) -> (f32, f32, f32) {
    let g = |i: usize| {
        u8::from_str_radix(s.get(i * 2..i * 2 + 2).unwrap_or("00"), 16).unwrap_or(0) as f32 / 255.0
    };
    (g(0), g(1), g(2))
}

fn colour(s: &str) -> Rgba {
    let (r, g, b) = parse(s);
    Rgba { r, g, b, a: 1.0 }
}

fn to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s.abs() < 1e-6 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| -> f32 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

thread_local! {
    /// The theme colour of the swatch that was pressed last: (number in the theme, tint x 1000);
    /// `None` for a standard or recent colour. A caller that keeps theme colours as such (the
    /// sheet's font, fill, border and tab colours, ECMA-376 18.8.3) takes it with
    /// [`take_theme`] when it gets `Pick::Color`.
    static LAST_THEME: std::cell::Cell<Option<(u8, i32)>> = const { std::cell::Cell::new(None) };
}

/// The theme colour of the swatch pressed last, once (see `LAST_THEME`)
pub fn take_theme() -> Option<(u8, i32)> {
    LAST_THEME.with(|t| t.take())
}

/// The tint rows of sdkjs: index 0 white, 1 light, 2 middle, 3 dark, 4 black.
const MODS: [[f32; 5]; 5] = [
    [-4.9989318521683403E-2, -0.14999847407452621, -0.249977111117893, -0.34998626667073579, -0.499984740745262],
    [-9.9978637043366805E-2, -0.249977111117893, -0.499984740745262, -0.749992370372631, -0.89999084444715716],
    [0.79998168889431442, 0.59999389629810485, 0.39997558519241921, -0.249977111117893, -0.499984740745262],
    [0.89999084444715716, 0.749992370372631, 0.499984740745262, 0.249977111117893, 9.9978637043366805E-2],
    [0.499984740745262, 0.34998626667073579, 0.249977111117893, 0.14999847407452621, 4.9989318521683403E-2],
];

/// The class of tints of a theme colour by its lightness (the row of `MODS`)
fn class_of(l: f32) -> usize {
    if l >= 0.9999 {
        0
    } else if l >= 0.8 {
        1
    } else if l >= 0.2 {
        2
    } else if l > 0.0 {
        3
    } else {
        4
    }
}

/// The five tint values (ECMA-376 18.8.19 `tint`) of the rows below a theme colour
pub fn tint_values(base: &str) -> [f32; 5] {
    let (r, g, b) = parse(base);
    MODS[class_of(to_hsl(r, g, b).2)]
}

/// The five tints below a theme colour, as Euro-Office computes them.
pub fn tints(base: &str) -> [String; 5] {
    let (r, g, b) = parse(base);
    let (h, s, l) = to_hsl(r, g, b);
    let class = class_of(l);
    let mut out: [String; 5] = Default::default();
    for (i, t) in MODS[class].iter().enumerate() {
        let l2 = if *t < 0.0 { l * (1.0 + t) } else { l * (1.0 - t) + t };
        let (r2, g2, b2) = from_hsl(h, s, l2.clamp(0.0, 1.0));
        out[i] = format!(
            "{:02X}{:02X}{:02X}",
            (r2 * 255.0) as u8,
            (g2 * 255.0) as u8,
            (b2 * 255.0) as u8
        );
    }
    out
}

/// The height of the panel for this spec, px at scale 1.
pub fn height(spec: &Spec) -> f32 {
    let mut h = 2.0 + 2.0 * size::PAD_Y;
    if spec.top.is_some() {
        h += size::ITEM_H + 2.0 * size::DIVIDER_GAP + 1.0;
    }
    // caption 18, a row 14, a spacer 8, five rows, a spacer, caption, a row, a bottom space
    h += 4.0 + 18.0 + 14.0 + 8.0 + 70.0 + 8.0 + 18.0 + 14.0 + 4.0;
    if !spec.recent.is_empty() {
        h += 8.0 + 18.0 + 14.0;
    }
    h += 2.0 * size::DIVIDER_GAP + 1.0 + size::ITEM_H;
    h += spec.extra.len() as f32 * size::ITEM_H;
    h
}

type OnPick<V> = Rc<dyn Fn(&mut V, Pick, &mut Window, &mut Context<V>)>;

#[allow(clippy::too_many_arguments)]
fn swatch<V: 'static>(
    id: String,
    hex: &str,
    theme: Option<(u8, i32)>,
    selected: bool,
    c: &Chrome,
    s: f32,
    cx: &mut Context<V>,
    on_pick: &OnPick<V>,
) -> gpui::Stateful<Div> {
    let c = *c;
    let on_pick = on_pick.clone();
    let value = hex.to_string();
    let shade = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.15 };
    div()
        .id(ElementId::Name(id.into()))
        .w(px(s * 14.0))
        .h(px(s * 14.0))
        .flex_none()
        .border_1()
        .border_color(if selected { c.icon } else { c.toolbar })
        .cursor_pointer()
        .hover(move |x| x.border_color(c.icon))
        .child(div().size_full().border_1().border_color(shade).bg(colour(hex)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, _, window, cx| {
                cx.stop_propagation();
                LAST_THEME.with(|t| t.set(theme));
                on_pick(v, Pick::Color(value.clone()), window, cx);
                cx.notify();
            }),
        )
}

/// The palette. `id` must be unique in the window.
pub fn palette<V: 'static>(
    id: &str,
    spec: &Spec,
    c: &Chrome,
    s: f32,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, Pick, &mut Context<V>) + 'static,
) -> Div {
    palette_w(id, spec, c, s, cx, move |v, p, _, cx| on_pick(v, p, cx))
}

/// [`palette`] whose callback also gets the window.
pub fn palette_w<V: 'static>(
    id: &str,
    spec: &Spec,
    c: &Chrome,
    s: f32,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, Pick, &mut Window, &mut Context<V>) + 'static,
) -> Div {
    let on_pick: OnPick<V> = Rc::new(on_pick);
    let c = *c;
    let mut theme: Vec<String> = spec.theme.iter().take(10).cloned().collect();
    const OFFICE: [&str; 10] = [
        "FFFFFF", "000000", "E8E8E8", "0E2841", "156082", "E97132", "196B24", "0F9ED5", "A02B93",
        "4EA72E",
    ];
    while theme.len() < 10 {
        theme.push(OFFICE[theme.len()].to_string());
    }
    let sel = spec.selected.map(|x| x.trim_start_matches('#').to_uppercase());
    let is_sel = |h: &str| sel.as_deref() == Some(h);
    let mut col = div()
        .flex()
        .flex_col()
        .w(px(s * WIDTH))
        .py(px(s * size::PAD_Y))
        .rounded(px(s * size::RADIUS))
        .bg(c.toolbar)
        .border_1()
        .border_color(c.control_border)
        .shadow_md()
        .text_size(px(s * size::TEXT))
        .text_color(c.text)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

    let row_of = |kind: Pick, key: String, label: SharedString, icon: Option<Option<String>>,
                  cx: &mut Context<V>| {
        let on_pick = on_pick.clone();
        let mut row = div()
            .id(ElementId::Name(key.into()))
            .h(px(s * size::ITEM_H))
            .w_full()
            .flex_none()
            .pl(px(s * size::ICON_COL))
            .pr(px(s * size::PAD_X))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .cursor_pointer()
            .hover(move |x| x.bg(c.hover));
        if let Some(fill) = icon {
            let sq = div()
                .w(px(s * 16.0))
                .h(px(s * 16.0))
                .border_1()
                .border_color(Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.3 })
                .bg(match &fill {
                    Some(h) => colour(h),
                    None => Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 },
                });
            row = row.child(
                div()
                    .absolute()
                    .left(px(s * 8.0))
                    .top(px(s * 5.0))
                    .child(sq),
            );
        }
        row.child(label).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, _, window, cx| {
                cx.stop_propagation();
                on_pick(v, kind.clone(), window, cx);
                cx.notify();
            }),
        )
    };

    if let Some((label, fill)) = &spec.top {
        col = col.child(row_of(Pick::Top, format!("{id}-top"), label.clone(), Some(fill.clone()), cx));
        col = col.child(div().h(px(1.0)).my(px(s * size::DIVIDER_GAP)).bg(c.divider));
    }

    let caption = |t: &SharedString| {
        div().h(px(s * 18.0)).flex().items_center().child(t.clone())
    };
    let mut block = div().flex().flex_col().pl(px(s * 12.0)).pt(px(s * 4.0)).pb(px(s * 4.0));
    block = block.child(caption(&spec.labels.theme));
    let mut r = div().flex().flex_row();
    for (i, h) in theme.iter().enumerate() {
        r = r.child(swatch(format!("{id}-t{i}"), h, Some((i as u8, 0)), is_sel(h), &c, s, cx, &on_pick));
    }
    block = block.child(r).child(div().h(px(s * 8.0)));
    let rows: Vec<[String; 5]> = theme.iter().map(|h| tints(h)).collect();
    let values: Vec<[f32; 5]> = theme.iter().map(|h| tint_values(h)).collect();
    for k in 0..5 {
        let mut r = div().flex().flex_row();
        for (i, t) in rows.iter().enumerate() {
            let th = Some((i as u8, (values[i][k] * 1000.0).round() as i32));
            r = r.child(swatch(format!("{id}-e{k}-{i}"), &t[k], th, is_sel(&t[k]), &c, s, cx, &on_pick));
        }
        block = block.child(r);
    }
    block = block.child(div().h(px(s * 8.0))).child(caption(&spec.labels.standard));
    let mut r = div().flex().flex_row();
    for (i, h) in STANDARD.iter().enumerate() {
        r = r.child(swatch(format!("{id}-s{i}"), h, None, is_sel(h), &c, s, cx, &on_pick));
    }
    block = block.child(r);
    if !spec.recent.is_empty() {
        block = block.child(div().h(px(s * 8.0))).child(caption(&spec.labels.recent));
        let mut r = div().flex().flex_row();
        for (i, h) in spec.recent.iter().take(10).enumerate() {
            r = r.child(swatch(format!("{id}-r{i}"), h, None, is_sel(h), &c, s, cx, &on_pick));
        }
        block = block.child(r);
    }
    col = col.child(block);
    col = col.child(div().h(px(1.0)).my(px(s * size::DIVIDER_GAP)).bg(c.divider));
    col = col.child(row_of(Pick::More, format!("{id}-more"), spec.labels.more.clone(), None, cx));
    for (k, l) in spec.extra {
        col = col.child(row_of(
            Pick::Extra(k.to_string()),
            format!("{id}-x-{k}"),
            l.clone(),
            None,
            cx,
        ));
    }
    col
}

#[cfg(test)]
mod tests {
    use super::tints;

    #[test]
    fn tints_follow_euro_office() {
        // Values read from Euro-Office 9.3.8 (the fractions are cut, not rounded)
        assert_eq!(tints("FFFFFF"), ["F2F2F2", "D8D8D8", "BFBFBF", "A5A5A5", "7F7F7F"]);
        assert_eq!(tints("000000"), ["7F7F7F", "595959", "3F3F3F", "262626", "0C0C0C"]);
        // The dark rows of a coloured theme colour differ by 1 in a channel from Euro-Office
        // (366092 against 376091)
        assert_eq!(tints("4F81BD")[..3], ["DBE5F1", "B8CCE4", "95B3D7"]);
        assert_eq!(tints("EEECE1")[0], "DDD9C3");
    }
}

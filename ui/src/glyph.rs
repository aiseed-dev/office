//! Small drawn glyphs that the chrome needs and that are not in the icon set: the check mark of
//! a menu, the arrows of a submenu and a combo box, the window buttons, plus and minus, the
//! little file icons on the document tabs. They are drawn with paths so that they take the
//! colour and the interface scale of the place they stand in.

use gpui::{canvas, div, point, prelude::*, px, Bounds, Div, Pixels, Rgba, Window};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    /// A check mark
    Check,
    /// A small filled triangle: `Right` is the submenu arrow, `Down` the combo box arrow
    Right,
    Down,
    Up,
    /// A cross (close)
    Cross,
    /// Window buttons: minimize, maximize and restore
    Minimize,
    Maximize,
    Restore,
    Plus,
    Minus,
    /// A thin chevron as Euro-Office's `.caret` and the spin box buttons draw it: a 4 px box with
    /// a 1 px line on two sides, turned by 45 degrees (about 5.7 px across and 2.8 px deep)
    ChevronDown,
    ChevronUp,
    /// The arrows of the print preview (`.btn-prev-page i.arrow`): a 10 px box with a 1 px line on
    /// two sides turned by 45 degrees, about 7 px deep and 14 px high, in a 20 px box
    ChevronLeft,
    ChevronRight,
    /// The close mark of a dialog (`.close` in window.less): two 1 px diagonal lines of about
    /// 10 px in a 20 px box. Draw it at 70% opacity as Euro-Office does
    CrossThin,
}

/// A glyph of `size` px (logical, already scaled) in the given colour.
pub fn glyph(g: Glyph, size: f32, color: Rgba) -> Div {
    div().w(px(size)).h(px(size)).flex_none().child(
        canvas(|_, _, _| {}, move |b, _, window, _| paint(window, b, g, color)).size_full(),
    )
}

fn pt(b: &Bounds<Pixels>, x: f32, y: f32) -> gpui::Point<Pixels> {
    point(b.origin.x + px(x), b.origin.y + px(y))
}

fn stroke(window: &mut Window, b: &Bounds<Pixels>, w: f32, pts: &[(f32, f32)], close: bool, color: Rgba) {
    let mut p = gpui::PathBuilder::stroke(px(w));
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 {
            p.move_to(pt(b, *x, *y));
        } else {
            p.line_to(pt(b, *x, *y));
        }
    }
    if close {
        p.close();
    }
    if let Ok(path) = p.build() {
        window.paint_path(path, color);
    }
}

fn paint(window: &mut Window, b: Bounds<Pixels>, g: Glyph, color: Rgba) {
    let s = f32::from(b.size.width);
    let m = s / 2.0;
    let line = (s / 14.0).max(1.0);
    match g {
        Glyph::Check => stroke(window, &b, line * 1.2, &[(s * 0.2, m), (s * 0.42, s * 0.72), (s * 0.82, s * 0.28)], false, color),
        Glyph::Right | Glyph::Down | Glyph::Up => {
            // Euro-Office's border triangles: 6 px across, 3 px deep
            let (a, d) = (s * 0.25, s * 0.19);
            let pts: [(f32, f32); 3] = match g {
                Glyph::Right => [(m - d, m - a), (m + d, m), (m - d, m + a)],
                Glyph::Down => [(m - a, m - d), (m + a, m - d), (m, m + d)],
                _ => [(m - a, m + d), (m + a, m + d), (m, m - d)],
            };
            let mut p = gpui::PathBuilder::fill();
            p.move_to(pt(&b, pts[0].0, pts[0].1));
            p.line_to(pt(&b, pts[1].0, pts[1].1));
            p.line_to(pt(&b, pts[2].0, pts[2].1));
            p.close();
            if let Ok(path) = p.build() {
                window.paint_path(path, color);
            }
        }
        Glyph::ChevronDown | Glyph::ChevronUp => {
            // `size` is 10 px at scale 1; the strokes are 1 px
            let u = s / 10.0;
            let (hw, hh) = (2.83 * u, 1.41 * u);
            let pts = if g == Glyph::ChevronDown {
                [(m - hw, m - hh), (m, m + hh), (m + hw, m - hh)]
            } else {
                [(m - hw, m + hh), (m, m - hh), (m + hw, m + hh)]
            };
            stroke(window, &b, u.max(1.0), &pts, false, color);
        }
        Glyph::ChevronLeft | Glyph::ChevronRight => {
            let u = s / 20.0;
            let (hw, hh) = (3.5 * u, 7.07 * u);
            let pts = if g == Glyph::ChevronLeft {
                [(m + hw, m - hh), (m - hw, m), (m + hw, m + hh)]
            } else {
                [(m - hw, m - hh), (m + hw, m), (m - hw, m + hh)]
            };
            stroke(window, &b, u.max(1.0), &pts, false, color);
        }
        Glyph::CrossThin => {
            let u = s / 20.0;
            let (a, z) = (s * 0.23, s * 0.77);
            stroke(window, &b, u.max(1.0), &[(a, a), (z, z)], false, color);
            stroke(window, &b, u.max(1.0), &[(z, a), (a, z)], false, color);
        }
        Glyph::Cross => {
            let (a, z) = (s * 0.28, s * 0.72);
            stroke(window, &b, line, &[(a, a), (z, z)], false, color);
            stroke(window, &b, line, &[(z, a), (a, z)], false, color);
        }
        Glyph::Minimize | Glyph::Minus => {
            let (a, z) = (s * 0.25, s * 0.75);
            stroke(window, &b, line, &[(a, m), (z, m)], false, color);
        }
        Glyph::Plus => {
            let (a, z) = (s * 0.25, s * 0.75);
            stroke(window, &b, line, &[(a, m), (z, m)], false, color);
            stroke(window, &b, line, &[(m, a), (m, z)], false, color);
        }
        Glyph::Maximize => {
            let (a, z) = (s * 0.28, s * 0.72);
            stroke(window, &b, line, &[(a, a), (z, a), (z, z), (a, z)], true, color);
        }
        Glyph::Restore => {
            let (a, z, o) = (s * 0.26, s * 0.68, s * 0.12);
            stroke(window, &b, line, &[(a, a + o), (z - o, a + o), (z - o, z), (a, z)], true, color);
            stroke(window, &b, line, &[(a + o, a + o), (a + o, a - 0.0), (z, a - 0.0), (z, z - o), (z - o, z - o)], false, color);
        }
    }
}

/// The little icon on a document tab: the document's blue page or the spreadsheet's green
/// grid on a rounded square, or the home tab's white page outline.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabIcon {
    Home,
    Doc,
    Sheet,
}

pub fn tab_icon(kind: TabIcon, size: f32, fill: Rgba, ink: Rgba) -> Div {
    div().w(px(size)).h(px(size)).flex_none().child(
        canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let s = f32::from(b.size.width);
                let line = (s / 16.0).max(1.0);
                match kind {
                    TabIcon::Home => {
                        // A page with a folded corner and three lines, outlined
                        let (x0, x1, y0, y1) = (s * 0.18, s * 0.82, s * 0.06, s * 0.94);
                        let f = s * 0.24;
                        stroke(window, &b, line * 1.3, &[(x0, y0), (x1 - f, y0), (x1, y0 + f), (x1, y1), (x0, y1)], true, ink);
                        for k in 0..2 {
                            let y = s * (0.52 + 0.17 * k as f32);
                            stroke(window, &b, line * 1.3, &[(s * 0.34, y), (s * 0.66, y)], false, ink);
                        }
                    }
                    TabIcon::Doc | TabIcon::Sheet => {
                        let r = Bounds { origin: pt(&b, s * 0.06, s * 0.06), size: gpui::size(px(s * 0.88), px(s * 0.88)) };
                        window.paint_quad(gpui::quad(r, px(s * 0.1), fill, 0.0, gpui::transparent_black(), gpui::BorderStyle::default()));
                        if kind == TabIcon::Doc {
                            for k in 0..3 {
                                let y = s * (0.34 + 0.16 * k as f32);
                                stroke(window, &b, line * 1.3, &[(s * 0.26, y), (s * 0.74, y)], false, ink);
                            }
                        } else {
                            stroke(window, &b, line, &[(s * 0.26, s * 0.26), (s * 0.74, s * 0.26), (s * 0.74, s * 0.74), (s * 0.26, s * 0.74)], true, ink);
                            stroke(window, &b, line, &[(s * 0.5, s * 0.26), (s * 0.5, s * 0.74)], false, ink);
                            stroke(window, &b, line, &[(s * 0.26, s * 0.5), (s * 0.74, s * 0.5)], false, ink);
                        }
                    }
                }
            },
        )
        .size_full(),
    )
}

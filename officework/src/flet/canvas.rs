//! **Canvas** (`flet.canvas.Canvas`; `canvas.dart` in the Dart client): the
//! shapes of a program drawn with gpui's paint calls.
//!
//! A Canvas holds its shapes as child controls of the property `shapes`. The
//! shapes are read into plain values when the window is drawn, and a paint
//! closure draws them. Drawn: Rect (with its corner radii), Line, Oval,
//! Circle, Arc, Path (move, line, quadratic, cubic, close, rect, oval, arc),
//! Text, Image and Fill.
//!
//! A `Paint` is read for `color`, `style` (fill or stroke), `stroke_width` and
//! `stroke_dash_pattern`. Not drawn: gradients, blend modes, blur, stroke caps
//! and joins, the clip of a path, the rotation of a Text (it is drawn
//! straight), and the sub-paths and arc-to elements of a Path.
//!
//! A Text is placed by its `alignment` point (top left by default, which is
//! what the Form's pages use): its top is at `y`. The font is the family named
//! in the style when the page registered it in `page.fonts` (see
//! `FletView::sync_fonts`), the page font otherwise.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use super::boxes::corner_radii;
use super::*;
use fletview::Prop;
use gpui::{point, Bounds, Pixels, Point};

/// Family names of the fonts a page registered: the name Python gave
/// (`page.fonts`) and the name gpui knows the font by
pub(super) type FontNames = Rc<RefCell<HashMap<String, String>>>;
/// Decoded pictures, by a hash of their bytes
pub(super) type Pictures = Rc<RefCell<HashMap<u64, Option<Arc<gpui::RenderImage>>>>>;

#[derive(Clone)]
struct Ink {
    color: gpui::Rgba,
    stroke: bool,
    width: f32,
    dash: Vec<f32>,
}

#[derive(Clone)]
enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
    /// A rectangle, an oval or an arc as a sub-path
    Rect(f32, f32, f32, f32, f32),
    Oval(f32, f32, f32, f32),
    Arc(f32, f32, f32, f32, f32, f32),
}

enum Shape {
    Rect { x: f32, y: f32, w: f32, h: f32, radius: f32, ink: Ink },
    Line { x1: f32, y1: f32, x2: f32, y2: f32, ink: Ink },
    Oval { x: f32, y: f32, w: f32, h: f32, ink: Ink },
    Arc { x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32, center: bool, ink: Ink },
    Path { segs: Vec<Seg>, ink: Ink },
    Text(Box<Label>),
    Image { x: f32, y: f32, w: Option<f32>, h: Option<f32>, bytes: Vec<u8> },
    Fill { color: gpui::Rgba },
}

struct Label {
    x: f32,
    y: f32,
    text: String,
    size: f32,
    color: gpui::Rgba,
    weight: FontWeight,
    italic: bool,
    family: Option<String>,
    spacing: f32,
    /// The alignment point of the text box, -1..1 on each axis
    align: (f32, f32),
}

fn pt(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn n(c: &Control, key: &str) -> f32 {
    c.get_f64(key).unwrap_or(0.0) as f32
}

/// The `Paint` of a shape
fn ink_of(c: &Control, k: &Scheme, force_stroke: bool) -> Ink {
    let p = c.get("paint");
    let g = |key: &str| p.and_then(|p| p.get(key));
    let color = g("color").and_then(Prop::as_value).and_then(Value::as_str).and_then(|s| color(s, k)).unwrap_or(gpui::rgb(0x000000));
    let stroke = force_stroke || g("style").and_then(Prop::as_value).and_then(Value::as_str) == Some("stroke");
    let width = g("stroke_width").and_then(Prop::as_value).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let dash = match g("stroke_dash_pattern") {
        Some(Prop::List(l)) => l.iter().filter_map(|v| v.as_value().and_then(Value::as_f64)).map(|v| v as f32).collect(),
        _ => Vec::new(),
    };
    Ink { color, stroke, width, dash }
}

fn segs_of(p: Option<&Prop>) -> Vec<Seg> {
    let Some(Prop::List(items)) = p else { return Vec::new() };
    let mut out = Vec::new();
    for e in items {
        let v = |key: &str| e.get(key).and_then(Prop::as_value).and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let kind = e.get("_type").and_then(Prop::as_value).and_then(Value::as_str).unwrap_or("");
        match kind {
            "MoveTo" => out.push(Seg::Move(v("x"), v("y"))),
            "LineTo" => out.push(Seg::Line(v("x"), v("y"))),
            "QuadraticTo" => out.push(Seg::Quad(v("cp1x"), v("cp1y"), v("x"), v("y"))),
            "CubicTo" => out.push(Seg::Cubic(v("cp1x"), v("cp1y"), v("cp2x"), v("cp2y"), v("x"), v("y"))),
            "Close" => out.push(Seg::Close),
            "Rect" => out.push(Seg::Rect(v("x"), v("y"), v("width"), v("height"), e.get("border_radius").map_or(0.0, |r| corner_radii(r)[0]))),
            "Oval" => out.push(Seg::Oval(v("x"), v("y"), v("width"), v("height"))),
            "Arc" => out.push(Seg::Arc(v("x"), v("y"), v("width"), v("height"), v("start_angle"), v("sweep_angle"))),
            _ => {}
        }
    }
    out
}

impl FletView {
    /// The shapes of a Canvas, read from the tree
    fn shapes_of(&self, canvas: &Control, fonts: &FontNames) -> Vec<Shape> {
        let k = self.scheme();
        let mut out = Vec::new();
        for id in self.tree.children(canvas.id, "shapes") {
            let Some(c) = self.tree.get(id) else { continue };
            match c.ctype.as_str() {
                "Rect" => {
                    let radius = c.get("border_radius").map_or(0.0, |r| corner_radii(r)[0]);
                    out.push(Shape::Rect { x: n(c, "x"), y: n(c, "y"), w: n(c, "width"), h: n(c, "height"), radius, ink: ink_of(c, k, false) })
                }
                "Line" => out.push(Shape::Line { x1: n(c, "x1"), y1: n(c, "y1"), x2: n(c, "x2"), y2: n(c, "y2"), ink: ink_of(c, k, true) }),
                "Oval" => out.push(Shape::Oval { x: n(c, "x"), y: n(c, "y"), w: n(c, "width"), h: n(c, "height"), ink: ink_of(c, k, false) }),
                "Circle" => {
                    let r = n(c, "radius");
                    out.push(Shape::Oval { x: n(c, "x") - r, y: n(c, "y") - r, w: 2.0 * r, h: 2.0 * r, ink: ink_of(c, k, false) })
                }
                "Arc" => out.push(Shape::Arc {
                    x: n(c, "x"),
                    y: n(c, "y"),
                    w: n(c, "width"),
                    h: n(c, "height"),
                    start: n(c, "start_angle"),
                    sweep: n(c, "sweep_angle"),
                    center: c.get_bool("use_center") == Some(true),
                    ink: ink_of(c, k, false),
                }),
                "Path" => out.push(Shape::Path { segs: segs_of(c.get("elements")), ink: ink_of(c, k, false) }),
                "Fill" => out.push(Shape::Fill { color: ink_of(c, k, false).color }),
                "Image" => {
                    let bytes = match c.get_value("src") {
                        Some(Value::Bin(b)) => b.clone(),
                        Some(Value::Str(s)) => decode_base64(s).or_else(|| std::fs::read(s).ok()).unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    out.push(Shape::Image { x: n(c, "x"), y: n(c, "y"), w: c.get_f64("width").map(|v| v as f32), h: c.get_f64("height").map(|v| v as f32), bytes })
                }
                "Text" => {
                    let style = c.get("style");
                    let s = |key: &str| style.and_then(|s| s.get(key)).and_then(Prop::as_value).filter(|v| !v.is_nil());
                    let family = s("font_family").and_then(Value::as_str).and_then(|f| fonts.borrow().get(f).cloned());
                    let color = s("color").and_then(Value::as_str).and_then(|c| color(c, k)).unwrap_or(gpui::rgb(k.on_surface));
                    let align = c.get("alignment").map_or((-1.0, -1.0), |a| {
                        let g = |key: &str| a.get(key).and_then(Prop::as_value).and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        (g("x"), g("y"))
                    });
                    out.push(Shape::Text(Box::new(Label {
                        x: n(c, "x"),
                        y: n(c, "y"),
                        text: c.get_str("value").unwrap_or("").to_string(),
                        size: s("size").and_then(Value::as_f64).map_or(14.0, |v| v as f32),
                        color,
                        weight: s("weight").and_then(Value::as_str).map_or(FontWeight::NORMAL, weight),
                        italic: s("italic").and_then(Value::as_bool) == Some(true),
                        family,
                        spacing: s("letter_spacing").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                        align,
                    })));
                }
                _ => {}
            }
        }
        out
    }

    /// Canvas (`canvas.dart`): the shapes in the room of the control, with an
    /// optional `content` over them
    pub(super) fn canvas(&self, c: &Control, parent: Parent, cx: &mut Context<Self>) -> AnyElement {
        let shapes = self.shapes_of(c, &self.font_names);
        let pictures = self.pictures.clone();
        let draw = gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                for s in &shapes {
                    paint_shape(s, (f32::from(bounds.origin.x), f32::from(bounds.origin.y)), &pictures, window, cx);
                }
            },
        )
        .absolute()
        .size_full();
        let mut d = div().relative().size_full().child(draw);
        if let Some(content) = self.tree.child(c.id, "content") {
            d = d.child(self.element(content, Parent::Box(parent.bounds_width(), parent.bounds_height()), cx));
        }
        d.into_any_element()
    }
}

fn decode_base64(s: &str) -> Option<Vec<u8>> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if s.len() < 16 || !s.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for b in s.bytes() {
        if b == b'=' {
            break;
        }
        let v = T.iter().position(|t| *t == b)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The picture of some PNG or JPEG bytes, decoded once
fn picture(bytes: &[u8], cache: &Pictures) -> Option<Arc<gpui::RenderImage>> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    let key = h.finish();
    if let Some(p) = cache.borrow().get(&key) {
        return p.clone();
    }
    let decoded = image::load_from_memory(bytes).ok().map(|img| {
        let mut rgba = img.to_rgba8();
        // gpui takes the pixels as BGRA
        for p in rgba.pixels_mut() {
            p.0.swap(0, 2);
        }
        Arc::new(gpui::RenderImage::new(vec![image::Frame::new(rgba)]))
    });
    cache.borrow_mut().insert(key, decoded.clone());
    decoded
}

fn hsla(c: gpui::Rgba) -> gpui::Hsla {
    c.into()
}

/// The arc of an oval as a cubic curve per quarter turn
fn arc_curves(x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> Vec<[(f32, f32); 3]> {
    let (cx, cy, rx, ry) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
    let parts = (sweep.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = sweep / parts as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |a: f32| (cx + rx * a.cos(), cy + ry * a.sin());
    let d = |a: f32| (-rx * a.sin(), ry * a.cos());
    (0..parts)
        .map(|i| {
            let a0 = start + step * i as f32;
            let a1 = a0 + step;
            let (p0, p1) = (at(a0), at(a1));
            let (d0, d1) = (d(a0), d(a1));
            [(p0.0 + k * d0.0, p0.1 + k * d0.1), (p1.0 - k * d1.0, p1.1 - k * d1.1), p1]
        })
        .collect()
}

/// A path builder of the style of `ink`
fn builder(ink: &Ink) -> gpui::PathBuilder {
    if ink.stroke {
        // A line is never thinner than one pixel (Flutter's width 0 is a hairline)
        let b = gpui::PathBuilder::stroke(px(ink.width.max(1.0)));
        if ink.dash.is_empty() {
            b
        } else {
            let d: Vec<Pixels> = ink.dash.iter().map(|v| px(v.max(0.1))).collect();
            b.dash_array(&d)
        }
    } else {
        gpui::PathBuilder::fill()
    }
}

fn add_oval(b: &mut gpui::PathBuilder, o: (f32, f32), x: f32, y: f32, w: f32, h: f32) {
    let p = |x: f32, y: f32| pt(o.0 + x, o.1 + y);
    let start = p(x + w, y + h / 2.0);
    b.move_to(start);
    for [c1, c2, to] in arc_curves(x, y, w, h, 0.0, std::f32::consts::TAU) {
        b.cubic_bezier_to(p(to.0, to.1), p(c1.0, c1.1), p(c2.0, c2.1));
    }
    b.close();
}

fn add_round_rect(b: &mut gpui::PathBuilder, o: (f32, f32), x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let p = |x: f32, y: f32| pt(o.0 + x, o.1 + y);
    if r <= 0.0 {
        b.add_polygon(&[p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h)], true);
        return;
    }
    b.move_to(p(x + r, y));
    b.line_to(p(x + w - r, y));
    let corner = |b: &mut gpui::PathBuilder, cx: f32, cy: f32, start: f32| {
        for [c1, c2, to] in arc_curves(cx - r, cy - r, 2.0 * r, 2.0 * r, start, std::f32::consts::FRAC_PI_2) {
            b.cubic_bezier_to(p(to.0, to.1), p(c1.0, c1.1), p(c2.0, c2.1));
        }
    };
    use std::f32::consts::{FRAC_PI_2, PI};
    corner(b, x + w - r, y + r, -FRAC_PI_2);
    b.line_to(p(x + w, y + h - r));
    corner(b, x + w - r, y + h - r, 0.0);
    b.line_to(p(x + r, y + h));
    corner(b, x + r, y + h - r, FRAC_PI_2);
    b.line_to(p(x, y + r));
    corner(b, x + r, y + r, PI);
    b.close();
}

fn finish(b: gpui::PathBuilder, ink: &Ink, window: &mut Window) {
    if let Ok(path) = b.build() {
        window.paint_path(path, ink.color);
    }
}

fn paint_shape(s: &Shape, o: (f32, f32), cache: &Pictures, window: &mut Window, cx: &mut App) {
    match s {
        Shape::Fill { color } => {
            // The room the canvas has is not known here: a Fill covers the window's
            // content mask, which is the canvas's clip
            let m = window.content_mask().bounds;
            window.paint_quad(gpui::fill(m, *color));
        }
        Shape::Rect { x, y, w, h, radius, ink } => {
            if !ink.stroke {
                let b = Bounds { origin: pt(o.0 + x, o.1 + y), size: size(px(*w), px(*h)) };
                window.paint_quad(gpui::quad(b, px(*radius), ink.color, 0.0, gpui::transparent_black(), gpui::BorderStyle::default()));
            } else {
                let mut b = builder(ink);
                add_round_rect(&mut b, o, *x, *y, *w, *h, *radius);
                finish(b, ink, window);
            }
        }
        Shape::Line { x1, y1, x2, y2, ink } => {
            let width = ink.width.max(1.0);
            // A straight horizontal or vertical solid line is a thin rectangle: crisp, and cheap
            if ink.dash.is_empty() && (y1 == y2 || x1 == x2) {
                let (b0, b1) = ((x1.min(*x2), y1.min(*y2)), (x1.max(*x2), y1.max(*y2)));
                let rect = if y1 == y2 {
                    Bounds { origin: pt(o.0 + b0.0, o.1 + b0.1 - width / 2.0), size: size(px(b1.0 - b0.0), px(width)) }
                } else {
                    Bounds { origin: pt(o.0 + b0.0 - width / 2.0, o.1 + b0.1), size: size(px(width), px(b1.1 - b0.1)) }
                };
                window.paint_quad(gpui::fill(rect, ink.color));
            } else {
                let mut b = builder(ink);
                b.move_to(pt(o.0 + x1, o.1 + y1));
                b.line_to(pt(o.0 + x2, o.1 + y2));
                finish(b, ink, window);
            }
        }
        Shape::Oval { x, y, w, h, ink } => {
            let mut b = builder(ink);
            add_oval(&mut b, o, *x, *y, *w, *h);
            finish(b, ink, window);
        }
        Shape::Arc { x, y, w, h, start, sweep, center, ink } => {
            let mut b = builder(ink);
            let (cx0, cy0) = (x + w / 2.0, y + h / 2.0);
            let p = |x: f32, y: f32| pt(o.0 + x, o.1 + y);
            let first = (cx0 + w / 2.0 * start.cos(), cy0 + h / 2.0 * start.sin());
            if *center {
                b.move_to(p(cx0, cy0));
                b.line_to(p(first.0, first.1));
            } else {
                b.move_to(p(first.0, first.1));
            }
            for [c1, c2, to] in arc_curves(*x, *y, *w, *h, *start, *sweep) {
                b.cubic_bezier_to(p(to.0, to.1), p(c1.0, c1.1), p(c2.0, c2.1));
            }
            if *center {
                b.close();
            }
            finish(b, ink, window);
        }
        Shape::Path { segs, ink } => {
            let mut b = builder(ink);
            let p = |x: f32, y: f32| pt(o.0 + x, o.1 + y);
            for seg in segs {
                match *seg {
                    Seg::Move(x, y) => b.move_to(p(x, y)),
                    Seg::Line(x, y) => b.line_to(p(x, y)),
                    Seg::Quad(cx, cy, x, y) => b.curve_to(p(x, y), p(cx, cy)),
                    Seg::Cubic(c1x, c1y, c2x, c2y, x, y) => b.cubic_bezier_to(p(x, y), p(c1x, c1y), p(c2x, c2y)),
                    Seg::Close => b.close(),
                    Seg::Rect(x, y, w, h, r) => add_round_rect(&mut b, o, x, y, w, h, r),
                    Seg::Oval(x, y, w, h) => add_oval(&mut b, o, x, y, w, h),
                    Seg::Arc(x, y, w, h, start, sweep) => {
                        let first = (x + w / 2.0 + w / 2.0 * start.cos(), y + h / 2.0 + h / 2.0 * start.sin());
                        b.move_to(p(first.0, first.1));
                        for [c1, c2, to] in arc_curves(x, y, w, h, start, sweep) {
                            b.cubic_bezier_to(p(to.0, to.1), p(c1.0, c1.1), p(c2.0, c2.1));
                        }
                    }
                }
            }
            finish(b, ink, window);
        }
        Shape::Image { x, y, w, h, bytes } => {
            let Some(img) = picture(bytes, cache) else { return };
            let natural = img.size(0);
            let (iw, ih) = (w.unwrap_or(natural.width.0 as f32), h.unwrap_or(natural.height.0 as f32));
            let b = Bounds { origin: pt(o.0 + x, o.1 + y), size: size(px(iw), px(ih)) };
            let _ = window.paint_image(b, b, gpui::Corners::default(), img, 0, false);
        }
        Shape::Text(t) => paint_text(t, o, window, cx),
    }
}

fn paint_text(t: &Label, o: (f32, f32), window: &mut Window, cx: &mut App) {
    if t.text.is_empty() {
        return;
    }
    let style = if t.italic { gpui::FontStyle::Italic } else { gpui::FontStyle::Normal };
    let font = match &t.family {
        Some(f) => gpui::Font { family: f.clone().into(), features: gpui::FontFeatures::default(), fallbacks: None, weight: t.weight, style },
        None => {
            let mut f = page_font_cached().unwrap_or_else(|| gpui::Font {
                family: ".SystemUIFont".into(),
                features: gpui::FontFeatures::default(),
                fallbacks: None,
                weight: FontWeight::NORMAL,
                style: gpui::FontStyle::Normal,
            });
            f.weight = t.weight;
            f.style = style;
            f
        }
    };
    let system = window.text_system().clone();
    let size_px = px(t.size);
    let id = system.resolve_font(&font);
    let line_h = system.ascent(id, size_px) + system.descent(id, size_px).abs();
    let run = |len: usize| gpui::TextRun { len, font: font.clone(), color: hsla(t.color), background_color: None, underline: None, strikethrough: None };
    // One shaped line per piece: the whole text, or each character when the style spaces the letters
    let pieces: Vec<String> = if t.spacing != 0.0 { t.text.chars().map(|c| c.to_string()).collect() } else { vec![t.text.clone()] };
    let lines: Vec<_> = pieces.iter().map(|s| system.shape_line(SharedString::from(s.clone()), size_px, &[run(s.len())], None)).collect();
    let width: f32 = lines.iter().map(|l| f32::from(l.width)).sum::<f32>() + t.spacing * pieces.len().saturating_sub(1) as f32;
    let (ax, ay) = t.align;
    let mut at = pt(o.0 + t.x - width * (1.0 + ax) / 2.0, o.1 + t.y - f32::from(line_h) * (1.0 + ay) / 2.0);
    for l in &lines {
        let _ = l.paint(at, line_h, gpui::TextAlign::Left, None, window, cx);
        at.x += px(f32::from(l.width) + t.spacing);
    }
}

impl FletView {
    /// Registers the fonts the page lists in `fonts` (a family name for Flet and
    /// the path of a font file) with gpui. The name gpui knows a font by is the
    /// one in the file, so it is read from the file and kept next to Flet's name.
    pub(super) fn sync_fonts(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.tree.root.and_then(|r| self.tree.get(r)) else { return };
        let Some(Prop::Map(list)) = page.get("fonts") else { return };
        let wanted: Vec<(String, String)> =
            list.iter().filter_map(|(k, v)| v.as_value().and_then(Value::as_str).map(|p| (k.clone(), p.to_string()))).collect();
        for (alias, path) in wanted {
            if self.font_loaded.get(&alias) == Some(&path) {
                continue;
            }
            self.font_loaded.insert(alias.clone(), path.clone());
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let Some(family) = family_of_font(&bytes) else { continue };
            if cx.text_system().add_fonts(vec![std::borrow::Cow::Owned(bytes)]).is_ok() {
                self.font_names.borrow_mut().insert(alias, family);
            }
        }
    }
}

/// The family name of a font file (name id 1, else 16), from its `name` table
fn family_of_font(data: &[u8]) -> Option<String> {
    let face = ttf_parser::Face::parse(data, 0).ok()?;
    let names = face.names();
    let find = |id: u16| (0..names.len()).filter_map(|i| names.get(i)).filter(|n| n.name_id == id).find_map(|n| n.to_string());
    find(1).or_else(|| find(16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turns_make_a_circle() {
        let c = arc_curves(0.0, 0.0, 10.0, 10.0, 0.0, std::f32::consts::TAU);
        assert_eq!(c.len(), 4);
        let end = c[3][2];
        assert!((end.0 - 10.0).abs() < 1e-3 && (end.1 - 5.0).abs() < 1e-3);
        // The middle of the first quarter lies on the circle (centre 5,5 radius 5)
        let first = c[0];
        assert!((first[2].0 - 5.0).abs() < 1e-3 && (first[2].1 - 10.0).abs() < 1e-3);
    }

    #[test]
    fn base64_is_decoded() {
        assert_eq!(decode_base64("aGVsbG8gd29ybGQgIQ==").unwrap(), b"hello world !");
        assert!(decode_base64("not base64!").is_none());
    }
}

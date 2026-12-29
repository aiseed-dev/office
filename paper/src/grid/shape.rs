//! A drawn shape on paper: its shadow, fill, picture, outline and text

use super::letters::{shape_letters, turn_pieces};
use super::*;

type Pt = (f32, f32);
type Rgb = (f32, f32, f32);

/// The shape whose anchor cell is at (x, y_top), in mm from the bottom left of the page
pub(super) fn draw_shape(ink: &mut Ink, sp: &book::SheetShape, x: f32, y_top: f32, scale: f32, fonts: (&[String], bool)) {
    let mm = 25.4 / 96.0;
    let at = Frame {
        x: x + sp.dx_px * mm * scale,
        y_top: y_top - sp.dy_px * mm * scale,
        w: sp.width_px * mm * scale,
        h: sp.height_px * mm * scale,
    };
    // A shape that states no line has none
    let pen = sp.line.as_deref().and_then(hex_rgb);
    let pen_w = sp.line_w.max(0.1) * scale * 25.4 / 72.0;
    if matches!(sp.kind.as_str(), "spark-col" | "spark-wl") {
        spark_columns(ink, sp, &at, pen, pen_w);
        return;
    }
    // The dashes are multiples of the line's own width (ECMA-376 20.1.10.49 ST_PresetLineDashVal)
    let dash: Option<Vec<f32>> = sp.dash.as_deref().and_then(book::dash_units).map(|u| {
        let w = pen_w.max(0.01);
        u.iter().map(|x| x * w).collect()
    });
    let mut subs = outlines(sp, &at, scale);
    let mut fade = sp.fill_grad.as_ref().and_then(|g| Fade::of(g, &at));
    // The outline before it is turned: the picture that fills it turns with it
    let within = sp.photo.as_ref().map(|_| within(&subs, &at));

    // The turn and the flips, as on the screen (`SheetShape::to_svg`): sparklines and ink have
    // none, a free form has
    let rot = sp.rot.rem_euclid(360.0);
    let turns = !matches!(sp.kind.as_str(), "spark" | "ink" | "marker");
    if (rot != 0.0 || sp.flip_h || sp.flip_v) && turns {
        let turn = at.turn(rot, sp.flip_h, sp.flip_v);
        subs.iter_mut().flat_map(|p| p.pts.iter_mut()).chain(fade.iter_mut().flat_map(Fade::points)).for_each(turn);
    }

    let mut body = Body { ink, sp, at: &at, scale, subs, pen, pen_w, dash, alpha: sp.alpha.clamp(0.0, 1.0) };
    if sp.shadow {
        body.shadow();
    }
    if fade.is_none() {
        body.fill_joined();
    }
    if let (Some(photo), Some(within)) = (&sp.photo, within.filter(|o| !o.outline.is_empty())) {
        body.photo(photo, within, rot);
    }
    for i in 0..body.subs.len() {
        body.fill(i, fade.as_ref());
        body.stroke(i);
    }
    // The text turns with the shape, about its middle (`a:xfrm@rot`, ECMA-376 20.1.7.6)
    let from = ink.leaf.pieces.len();
    shape_letters(ink, sp, (at.x, at.y_top), (at.w, at.h), scale, fonts);
    if rot.abs() > 0.01 && turns {
        turn_pieces(ink, from, at.centre(), rot);
    }
}

/// The box of the shape on the page (mm), not turned
struct Frame {
    x: f32,
    y_top: f32,
    w: f32,
    h: f32,
}

impl Frame {
    fn centre(&self) -> Pt {
        (self.x + self.w / 2.0, self.y_top - self.h / 2.0)
    }

    /// The point at a share of the box from its top left corner, y down
    fn share(&self, p: Pt) -> Pt {
        (self.x + p.0 * self.w, self.y_top - p.1 * self.h)
    }

    /// What turns a point clockwise by `rot` degrees about the centre, after the flips. The
    /// paper's y runs up, so the offsets are taken downwards first
    fn turn(&self, rot: f32, flip_h: bool, flip_v: bool) -> impl Fn(&mut Pt) {
        let (cx, cy) = self.centre();
        let (s, c) = (rot.to_radians().sin(), rot.to_radians().cos());
        move |p| {
            let mut dx = p.0 - cx;
            let mut dy = cy - p.1;
            if flip_h {
                dx = -dx;
            }
            if flip_v {
                dy = -dy;
            }
            let (rx, ry) = (dx * c - dy * s, dx * s + dy * c);
            *p = (cx + rx, cy - ry);
        }
    }
}

/// The columns of a sparkline (also of a win/loss one): the outline of each
fn spark_columns(ink: &mut Ink, sp: &book::SheetShape, at: &Frame, pen: Option<Rgb>, pen_w: f32) {
    let Some(pen) = pen else { return };
    let n = sp.points.len().max(1) as f32;
    let bw = (at.w / n * 0.7).max(0.5);
    let base_y = at.y_top - sp.base * at.h;
    for p in &sp.points {
        let (cx, ty) = p.at;
        let (l, r) = (at.x + cx * at.w - bw / 2.0, at.x + cx * at.w + bw / 2.0);
        let t = at.y_top - ty * at.h;
        for (x1, y1, x2, y2) in [(l, t, r, t), (r, t, r, base_y), (r, base_y, l, base_y), (l, base_y, l, t)] {
            ink.line(x1, y1, x2, y2, pen_w, pen);
        }
    }
}

// ---- the outlines ----------------------------------------------------------

/// The outlines of the shape, not turned. The kinds this file does not draw itself come from the
/// table the screen uses too (`book::preset_pts_adj`); a name that is not there is a rectangle
/// (the report on opening counts it)
fn outlines(sp: &book::SheetShape, at: &Frame, scale: f32) -> Vec<book::Poly> {
    let &Frame { x, y_top, w, h } = at;
    let one = |pts: Vec<Pt>, closed: bool| {
        vec![book::Poly { pts, closed, fill: closed, shade: 0.0, stroke: true, joined: false }]
    };
    match sp.kind.as_str() {
        "roundRect" => one(round_rect(sp, at, scale), true),
        "ellipse" => {
            let pts = (0..=96).map(|i| {
                let t = i as f32 / 96.0 * std::f32::consts::TAU;
                (x + w / 2.0 + w / 2.0 * t.cos(), y_top - h / 2.0 + h / 2.0 * t.sin())
            });
            one(pts.collect(), true)
        }
        "rightArrow" => {
            let (ty, by, bx, my) = (h * 0.25, h * 0.75, w - (w * 0.35).min(h), h / 2.0);
            let pts = vec![
                (x, y_top - ty),
                (x + bx, y_top - ty),
                (x + bx, y_top),
                (x + w, y_top - my),
                (x + bx, y_top - h),
                (x + bx, y_top - by),
                (x, y_top - by),
            ];
            one(pts, true)
        }
        "diamond" => {
            let pts = vec![(x + w / 2.0, y_top), (x + w, y_top - h / 2.0), (x + w / 2.0, y_top - h), (x, y_top - h / 2.0)];
            one(pts, true)
        }
        "line" => one(vec![(x, y_top), (x + w, y_top - h)], false),
        // A free form is closed only when it is filled: closing one that is not would draw a
        // line from its end to its start
        "path" => free_form(sp, at, sp.fill.is_some() || sp.photo.is_some()),
        "spark" | "ink" | "marker" => free_form(sp, at, false),
        _ => match book::preset_pts_adj(&sp.kind, 0.0, 0.0, w, h, &sp.adj) {
            Some(mut polys) => {
                for pt in polys.iter_mut().flat_map(|p| p.pts.iter_mut()) {
                    *pt = (x + pt.0, y_top - pt.1);
                }
                polys
            }
            None => one(vec![(x, y_top), (x + w, y_top), (x + w, y_top - h), (x, y_top - h)], true),
        },
    }
}

/// The corners are quarters of circles in 6 sides. Their radius is the adjust value `adj`, in
/// 100,000ths of the shorter side (ECMA-376 20.1.9.18); without one 15% of it, as on the screen
fn round_rect(sp: &book::SheetShape, at: &Frame, scale: f32) -> Vec<Pt> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let px = 25.4 / 96.0 * scale;
    let shorter = at.w.min(at.h);
    let r = match sp.adj.iter().find(|(n, _)| n == "adj") {
        Some((_, v)) => (shorter * (v / 100_000.0)).clamp(0.0, shorter / 2.0),
        None => (shorter * 0.15).max(4.0 * px).min(shorter / 2.0),
    };
    let corner = |cx: f32, cy: f32, from: f32| {
        (0..=6).map(move |i| {
            let t = from + i as f32 / 6.0 * FRAC_PI_2;
            (cx + r * t.cos(), cy + r * t.sin())
        })
    };
    let (left, right, top, bottom) = (at.x, at.x + at.w, at.y_top, at.y_top - at.h);
    corner(right - r, top - r, 0.0)
        .chain(corner(left + r, top - r, FRAC_PI_2))
        .chain(corner(left + r, bottom + r, PI))
        .chain(corner(right - r, bottom + r, PI * 1.5))
        .collect()
}

/// The outlines of a shape that has its own points. A curve is drawn in 12 straight parts
fn free_form(sp: &book::SheetShape, at: &Frame, closed: bool) -> Vec<book::Poly> {
    let new = |joined: bool| book::Poly { pts: Vec::new(), closed, fill: closed, shade: 0.0, stroke: true, joined };
    let mut subs = vec![new(false)];
    for (i, p) in sp.points.iter().enumerate() {
        // An outline that begins here is not joined to the one before it by a line
        if i > 0 && p.start {
            subs.push(new(true));
        }
        let pts = &mut subs.last_mut().expect("it begins with one").pts;
        let prev = match i {
            0 => None,
            _ => Some(&sp.points[i - 1]).filter(|q| !p.start && (q.c_out.is_some() || p.c_in.is_some())),
        };
        match prev {
            None => pts.push(at.share(p.at)),
            Some(q) => {
                let ends = [q.at, q.c_out.unwrap_or(q.at), p.c_in.unwrap_or(p.at), p.at].map(|p| at.share(p));
                pts.extend((1..=12).map(|k| on_curve(&ends, k as f32 / 12.0)));
            }
        }
    }
    subs
}

/// The point at `t` (0 to 1) of a Bézier curve
fn on_curve([p0, c1, c2, p3]: &[Pt; 4], t: f32) -> Pt {
    let u = 1.0 - t;
    let mix = |a: f32, b: f32, c: f32, d: f32| {
        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
    };
    (mix(p0.0, c1.0, c2.0, p3.0), mix(p0.1, c1.1, c2.1, p3.1))
}

/// The closed path of one outline
fn closed_path(pts: &[Pt]) -> impl Iterator<Item = pdfw::PathStep> + '_ {
    std::iter::once(pdfw::PathStep::MoveTo(pts[0].0, pts[0].1))
        .chain(pts[1..].iter().map(|q| pdfw::PathStep::LineTo(q.0, q.1)))
        .chain(std::iter::once(pdfw::PathStep::Close))
}

/// What a picture that fills the shape is cut to
fn within(subs: &[book::Poly], at: &Frame) -> pdfw::Within {
    let filled = subs.iter().filter(|p| p.fill && p.pts.len() >= 3);
    pdfw::Within { outline: filled.flat_map(|p| closed_path(&p.pts)).collect(), centre: at.centre() }
}

// ---- the gradient ----------------------------------------------------------

/// The gradient of the fill, on the page
struct Fade {
    stops: Vec<(f32, Rgb)>,
    /// How opaque each stop is; empty when all are opaque
    alphas: Vec<f32>,
    way: Way,
}

enum Way {
    /// Along the line between two points
    Line([Pt; 2]),
    /// Out from a point: the point, and the points 1 mm to the right of it and 1 mm above it,
    /// which turn with the shape
    Out(PathKind, [Pt; 3]),
}

impl Fade {
    /// `None` when no colour of it can be read
    fn of(g: &book::Gradient, at: &Frame) -> Option<Fade> {
        let (stops, mut alphas): (Vec<(f32, Rgb)>, Vec<f32>) = g
            .stops
            .iter()
            .enumerate()
            .filter_map(|(k, (p, c))| {
                let a = g.alphas.get(k).map_or(1.0, |a| *a as f32 / 100_000.0);
                Some(((*p as f32 / 1000.0, hex_rgb(c)?), a))
            })
            .unzip();
        if stops.is_empty() {
            return None;
        }
        if alphas.iter().all(|a| *a >= 1.0) {
            alphas.clear();
        }
        let way = match g.path.as_deref() {
            // It starts at a point and goes out to the edge of the box (`a:path`, ECMA-376
            // 20.1.8.46), in ellipses or rectangles
            Some(p) => {
                let (fx, fy) = g.center.unwrap_or((500, 500));
                let c = (at.x + at.w * fx as f32 / 1000.0, at.y_top - at.h * fy as f32 / 1000.0);
                Way::Out(path_kind_of(p, at.w, at.h), [c, (c.0 + 1.0, c.1), (c.0, c.1 + 1.0)])
            }
            // It runs across the box at its angle, clockwise from left to right (20.1.8.41). The
            // ends are where the corners of the box fall on that line, so the first and the last
            // colour just touch the corners. (Down the page is down in the file and up on paper)
            None => {
                let th = (g.degree_c as f32 / 100.0).to_radians();
                let (dx, dy) = (th.cos(), -th.sin());
                let half = (at.w * th.cos().abs() + at.h * th.sin().abs()) / 2.0;
                let (cx, cy) = at.centre();
                Way::Line([(cx - dx * half, cy - dy * half), (cx + dx * half, cy + dy * half)])
            }
        };
        Some(Fade { stops, alphas, way })
    }

    /// The points that turn with the shape
    fn points(&mut self) -> &mut [Pt] {
        match &mut self.way {
            Way::Line(ends) => ends,
            Way::Out(_, frame) => frame,
        }
    }

    /// Fills an outline. `c` is the colour for what cannot draw a gradient
    fn fill(&self, ink: &mut Ink, pts: &[Pt], c: Rgb, alpha: f32) {
        match &self.way {
            Way::Line([from, to]) => {
                let grad = pdfw::Grad {
                    from: *from,
                    to: *to,
                    stops: self.stops.clone(),
                    alphas: self.alphas.clone(),
                    shape: pdfw::GradShape::Linear,
                };
                ink.poly_grad(pts.to_vec(), c, alpha, grad);
            }
            Way::Out(kind, [centre, right, up]) => {
                let ex = (right.0 - centre.0, right.1 - centre.1);
                let ey = (up.0 - centre.0, up.1 - centre.1);
                for (pts, grad) in path_gradient(pts, *kind, *centre, ex, ey, &self.stops, &self.alphas) {
                    ink.poly_grad(pts, c, alpha, grad);
                }
            }
        }
    }
}

// ---- drawing ---------------------------------------------------------------

/// The shape while it is drawn, with its outlines turned
struct Body<'a, 'b> {
    ink: &'a mut Ink<'b>,
    sp: &'a book::SheetShape,
    at: &'a Frame,
    scale: f32,
    subs: Vec<book::Poly>,
    pen: Option<Rgb>,
    /// The width of the line (mm)
    pen_w: f32,
    dash: Option<Vec<f32>>,
    alpha: f32,
}

impl Body<'_, '_> {
    /// The same outlines in grey, down and to the right, below the shape: 4px, #9E9E9E and 0.35,
    /// as on the screen
    fn shadow(&mut self) {
        let off = 4.0 * 25.4 / 96.0 * self.scale;
        let grey = (0.62, 0.62, 0.62);
        for p in self.subs.iter().filter(|p| !p.pts.is_empty()) {
            let pts: Vec<Pt> = p.pts.iter().map(|(x, y)| (x + off, y - off)).collect();
            if p.fill && self.sp.fill.is_some() {
                self.ink.poly_a(pts.clone(), grey, 0.35);
            }
            if self.pen.is_some() && p.stroke {
                let sides = if p.closed { pts.len() } else { pts.len() - 1 };
                for i in 0..sides {
                    let ((x1, y1), (x2, y2)) = (pts[i], pts[(i + 1) % pts.len()]);
                    self.ink.line_a(x1, y1, x2, y2, self.pen_w, grey, 0.35);
                }
            }
        }
    }

    /// The fill of an outline: lighter or darker than the shape's, as it says
    fn colour(&self, shade: f32) -> Option<Rgb> {
        let c = self.sp.fill.as_deref().and_then(hex_rgb)?;
        Some((book::shaded(c.0, shade), book::shaded(c.1, shade), book::shaded(c.2, shade)))
    }

    /// The outlines of one path are filled together with the nonzero rule, so an inner outline
    /// that runs the other way is a hole (ECMA-376 20.1.9.15)
    fn fill_joined(&mut self) {
        for path in self.subs.chunk_by(|_, b| b.joined).filter(|c| c.len() > 1 && c[0].fill) {
            if let Some(c) = self.colour(path[0].shade) {
                let steps = path.iter().filter(|p| p.pts.len() >= 3).flat_map(|p| closed_path(&p.pts)).collect();
                self.ink.add_path(pdfw::InkPath { steps, fill: Some(c), a: self.alpha, ..Default::default() });
            }
        }
    }

    /// The picture that fills the shape. One that stays upright is stretched to the box around the
    /// turned shape and cut to the turned outline; another turns with the shape
    fn photo(&mut self, photo: &book::ShapePhoto, flat: pdfw::Within, rot: f32) {
        let &Frame { x, y_top, w, h } = self.at;
        let (s, c) = if photo.upright { rot.to_radians().sin_cos() } else { (0.0, 1.0) };
        let (bw, bh) = (w * c.abs() + h * s.abs(), w * s.abs() + h * c.abs());
        let (bx, by) = (x + (w - bw) / 2.0, y_top - (h - bh) / 2.0);
        let place = |[fx, fy, fw, fh]: [f32; 4]| [bx + fx * bw, by - (fy + fh) * bh, fw * bw, fh * bh];
        let [x_mm, y_mm, w_mm, h_mm] = place(photo.at);
        let clip = photo.clip.map(place);
        if crate::wmf::is_wmf(&photo.bytes) {
            for mut m in crate::wmf::to_paths(&photo.bytes, x_mm, y_mm, w_mm, h_mm).map(|r| r.0).unwrap_or_default() {
                if let Some(c) = clip {
                    m.cut_to(c);
                }
                self.ink.add_path(m);
            }
            return;
        }
        let (within, turn) = if photo.upright {
            (within(&self.subs, self.at), typeset::Turn::default())
        } else {
            (flat, typeset::Turn { deg: rot, flip_h: self.sp.flip_h, flip_v: self.sp.flip_v })
        };
        let z = self.ink.z;
        self.ink.leaf.images.push(pdfw::Image {
            x_mm, y_mm, w_mm, h_mm, data: photo.bytes.clone(), z, clip, turn, within: Some(within),
        });
    }

    fn fill(&mut self, i: usize, fade: Option<&Fade>) {
        let p = &self.subs[i];
        // (Drawn by `fill_joined`)
        let together = fade.is_none() && (p.joined || self.subs.get(i + 1).is_some_and(|q| q.joined));
        if !p.fill || together {
            return;
        }
        let Some(c) = self.colour(p.shade) else { return };
        match fade {
            Some(fade) => fade.fill(self.ink, &p.pts, c, self.alpha),
            None => self.ink.poly_a(p.pts.clone(), c, self.alpha),
        }
    }

    fn stroke(&mut self, i: usize) {
        let p = &self.subs[i];
        let Some(pen) = self.pen.filter(|_| p.stroke) else { return };
        let alpha = self.sp.line_alpha.unwrap_or(self.alpha).clamp(0.0, 1.0);
        // An open line has its arrow heads (`a:headEnd`, `a:tailEnd`)
        let mut line = std::borrow::Cow::Borrowed(&p.pts);
        if !p.closed && self.sp.ends.iter().any(Option::is_some) {
            let (pts, heads) = book::ends::dress(&p.pts, &self.sp.ends, self.pen_w, book::ends::THINNEST_MM * self.scale);
            line = std::borrow::Cow::Owned(pts);
            for h in heads {
                self.ink.poly_a(h, pen, alpha);
            }
        }
        let sides = if p.closed { line.len() } else { line.len().saturating_sub(1) };
        // An outline is one path: its corners are closed and its dashes run on from side to side.
        // (Paths lie under pictures, so the outline around a photo is lines)
        if sides > 1 && self.sp.photo.is_none() {
            let mut steps: Vec<pdfw::PathStep> = closed_path(&line).collect();
            if !p.closed {
                steps.pop();
            }
            let dash = self.dash.clone().unwrap_or_default();
            self.ink.add_path(pdfw::InkPath { steps, stroke: Some(pen), w_mm: self.pen_w, dash, a: alpha, ..Default::default() });
            return;
        }
        // (Around a photo the dashes run on over the corners too)
        let mut run = self.dash.as_deref().filter(|_| sides > 1).map(DashRun::new);
        for i in 0..sides {
            let (a, b) = (line[i], line[(i + 1) % line.len()]);
            match &mut run {
                Some(run) => {
                    for [p, q] in run.side(a, b) {
                        self.ink.line_dash(p.0, p.1, q.0, q.1, self.pen_w, pen, alpha, None);
                    }
                }
                None => self.ink.line_dash(a.0, a.1, b.0, b.1, self.pen_w, pen, alpha, self.dash.clone()),
            }
        }
    }
}

/// Dashes that run on from side to side of an outline drawn as separate lines
pub(super) struct DashRun<'a> {
    pattern: &'a [f32],
    /// The part of the pattern the last side ended in, and what is left of it
    at: usize,
    left: f32,
}

impl<'a> DashRun<'a> {
    pub(super) fn new(pattern: &'a [f32]) -> Self {
        // (A pattern without length would never get to the end of a side)
        let pattern = if pattern.iter().sum::<f32>() > 0.001 { pattern } else { &[] };
        DashRun { pattern, at: 0, left: pattern.first().copied().unwrap_or(0.0) }
    }

    /// The drawn parts of the side from `a` to `b`
    pub(super) fn side(&mut self, a: (f32, f32), b: (f32, f32)) -> Vec<[(f32, f32); 2]> {
        if self.pattern.is_empty() {
            return vec![[a, b]];
        }
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let on = |t: f32| (a.0 + (b.0 - a.0) * t / len, a.1 + (b.1 - a.1) * t / len);
        let mut out = Vec::new();
        let mut t = 0.0;
        while t < len {
            let step = self.left.min(len - t);
            if self.at.is_multiple_of(2) && step > 0.0 {
                out.push([on(t), on(t + step)]);
            }
            t += step;
            self.left -= step;
            if self.left > 1e-5 {
                break;
            }
            self.at = (self.at + 1) % (2 * self.pattern.len());
            self.left = self.pattern[self.at % self.pattern.len()];
        }
        out
    }
}

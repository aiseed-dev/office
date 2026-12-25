//! The form of a drawn shape (`draw:enhanced-geometry`, ODF 1.3 part 3, 10.6.2) as DrawingML.
//!
//! LibreOffice writes a shape it read from a docx as `ooxml-<preset>` with the adjust values of the
//! preset, which is handed on by name. Every other form is worked out here: its equations
//! (`draw:equation`, 19.171) and its path (`draw:enhanced-path`, 19.145) become the points of an
//! `a:custGeom` in the size of the shape

use super::xml::Node;
use std::collections::HashMap;
use std::fmt::Write as _;

/// The form of a shape as DrawingML, and what its path says about the fill and the line
pub struct Form {
    /// The name of the preset, empty for a free form
    pub prst: String,
    /// `a:prstGeom` or `a:custGeom`
    pub xml: String,
    /// No outline of the path is filled (`F`), no outline has a line (`S`)
    pub no_fill: bool,
    pub no_line: bool,
}

/// The form of a geometry whose shape is `w_mm` by `h_mm`. `None` when the path uses something
/// that is not known
pub fn form(e: &Node, w_mm: f32, h_mm: f32) -> Option<Form> {
    if let Some(name) = e.attr("draw:type").and_then(|t| t.strip_prefix("ooxml-")).filter(|n| book::spec_has(n)) {
        let values = numbers(e.attr("draw:modifiers").unwrap_or(""));
        let mut adj = String::new();
        for (n, v) in book::spec_adj(name).iter().zip(&values) {
            let _ = write!(adj, r#"<a:gd name="{n}" fmla="val {}"/>"#, v.round() as i64);
        }
        let list = if adj.is_empty() { "<a:avLst/>".to_string() } else { format!("<a:avLst>{adj}</a:avLst>") };
        return Some(Form { prst: name.into(), xml: format!(r#"<a:prstGeom prst="{name}">{list}</a:prstGeom>"#), no_fill: false, no_line: false });
    }
    free_form(e, w_mm, h_mm)
}

/// The outlines of a preset geometry as `draw:enhanced-path` commands. A line that is not
/// filled (or not drawn) says so before its first point. With `shades` the lighter and the darker
/// parts are marked too, which only LibreOffice's own `drawooo:enhanced-path` can hold
pub fn polys_path(polys: &[book::Poly], shades: bool) -> String {
    let mut out = String::new();
    for (i, p) in polys.iter().enumerate() {
        // (a path of several outlines says it once and ends once)
        if !p.fill && !p.joined {
            out.push_str("F ");
        }
        if !p.stroke && !p.joined {
            out.push_str("S ");
        }
        if shades && p.shade != 0.0 && !p.joined {
            out.push_str(if p.shade < -0.3 { "H " } else if p.shade < 0.0 { "I " } else if p.shade > 0.3 { "J " } else { "K " });
        }
        for (i, (x, y)) in p.pts.iter().enumerate() {
            let _ = write!(out, "{} {} {} ", if i == 0 { "M" } else { "L" }, x.round() as i64, y.round() as i64);
        }
        if p.closed {
            out.push_str("Z ");
        }
        if !polys.get(i + 1).is_some_and(|q| q.joined) {
            out.push_str("N ");
        }
    }
    out.trim_end().to_string()
}

/// The path attributes of the outlines of a preset, as LibreOffice writes them
pub fn path_attrs(polys: &[book::Poly]) -> String {
    let mut out = format!(r#"draw:enhanced-path="{}""#, polys_path(polys, false));
    if polys.iter().any(|p| p.shade != 0.0) {
        let _ = write!(out, r#" drawooo:enhanced-path="{}""#, polys_path(polys, true));
    }
    out
}

/// The points of a free form as the commands of `draw:enhanced-path`, in a box of `w` by `h`
pub fn points_path(points: &[book::PathPoint], w: f32, h: f32, filled: bool) -> String {
    let at = |p: (f32, f32)| format!("{} {}", (p.0 * w).round() as i64, (p.1 * h).round() as i64);
    let mut out = String::from(if filled { "" } else { "F " });
    let mut first = 0;
    for (i, p) in points.iter().enumerate() {
        if i == 0 || p.start {
            first = i;
            let _ = write!(out, "M {} ", at(p.at));
            continue;
        }
        let q = &points[i - 1];
        match (q.c_out, p.c_in) {
            (None, None) => {
                let _ = write!(out, "L {} ", at(p.at));
            }
            (a, b) => {
                let _ = write!(out, "C {} {} {} ", at(a.unwrap_or(q.at)), at(b.unwrap_or(p.at)), at(p.at));
            }
        }
        // An outline that comes back to its first point is closed
        if p.at == points[first].at && points.get(i + 1).is_none_or(|n| n.start) {
            out.push_str("Z ");
        }
    }
    out.push('N');
    out
}

/// The points of an `svg:d` (SVG 1.1, 8.3) in its own coordinates. `None` for an arc, or for
/// something that is no path
pub fn svg_points(d: &str) -> Option<Vec<book::PathPoint>> {
    // A number ends where the next begins: at a space, a comma, a letter or a sign
    let mut words: Vec<String> = Vec::new();
    for c in d.chars() {
        let last = words.last().map(String::as_str).unwrap_or("");
        let in_number = last.starts_with(|c: char| !c.is_ascii_alphabetic());
        match c {
            'e' | 'E' if in_number && !last.is_empty() => words.last_mut()?.push(c),
            'a'..='z' | 'A'..='Z' => words.push(c.to_string()),
            '0'..='9' | '.' | '-' | '+' => {
                let joins = in_number
                    && !last.is_empty()
                    && match c {
                        '-' | '+' => last.ends_with(['e', 'E']),
                        '.' => !last.contains('.'),
                        _ => true,
                    };
                if joins { words.last_mut()?.push(c) } else { words.push(c.to_string()) }
            }
            _ => words.push(String::new()),
        }
    }
    words.retain(|w| !w.is_empty());
    let mut out: Vec<book::PathPoint> = Vec::new();
    let (mut cur, mut first) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    let mut cmd = ' ';
    let mut k = 0;
    while k < words.len() {
        if let Some(c) = words[k].chars().next().filter(|c| c.is_ascii_alphabetic()) {
            cmd = c;
            k += 1;
            if matches!(c, 'z' | 'Z') {
                if out.last().is_some_and(|p| p.at != first) {
                    out.push(book::PathPoint::at(first.0, first.1));
                }
                cur = first;
                continue;
            }
        }
        let n = match cmd.to_ascii_lowercase() {
            'm' | 'l' | 't' => 2,
            'h' | 'v' => 1,
            'c' => 6,
            's' | 'q' => 4,
            _ => return None,
        };
        let v: Vec<f32> = words.get(k..k + n)?.iter().map(|w| w.parse().ok()).collect::<Option<_>>()?;
        k += n;
        let (ox, oy) = if cmd.is_ascii_lowercase() { cur } else { (0.0, 0.0) };
        let p = |i: usize| (v[i] + ox, v[i + 1] + oy);
        let to = match cmd.to_ascii_lowercase() {
            'h' => (v[0] + ox, cur.1),
            'v' => (cur.0, v[0] + oy),
            _ => p(n - 2),
        };
        let mut point = book::PathPoint::at(to.0, to.1);
        // (a curve goes on in the direction the last one came in with)
        let on = out.last().and_then(|q| q.c_in).map_or(cur, |c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1));
        let curve = match cmd.to_ascii_lowercase() {
            'c' => Some((p(0), p(2))),
            's' => Some((on, p(0))),
            'q' => {
                let (a, b, c) = (cur, p(0), to);
                Some(((a.0 + (b.0 - a.0) * 2.0 / 3.0, a.1 + (b.1 - a.1) * 2.0 / 3.0), (c.0 + (b.0 - c.0) * 2.0 / 3.0, c.1 + (b.1 - c.1) * 2.0 / 3.0)))
            }
            _ => None,
        };
        if let (Some((a, b)), Some(q)) = (curve, out.last_mut()) {
            (q.c_out, point.c_in) = (Some(a), Some(b));
        }
        if matches!(cmd, 'm' | 'M') {
            point.start = !out.is_empty();
            first = to;
            // More points after a move are lines
            cmd = if cmd == 'm' { 'l' } else { 'L' };
        }
        cur = to;
        out.push(point);
    }
    (out.len() > 1).then_some(out)
}

/// The points moved from the box `[x, y, w, h]` to shares of it
pub fn in_box(points: &mut [book::PathPoint], [x, y, w, h]: [f32; 4]) {
    let share = |p: (f32, f32)| (if w > 0.0 { (p.0 - x) / w } else { 0.0 }, if h > 0.0 { (p.1 - y) / h } else { 0.0 });
    for p in points {
        p.at = share(p.at);
        p.c_in = p.c_in.map(share);
        p.c_out = p.c_out.map(share);
    }
}

pub fn numbers(s: &str) -> Vec<f64> {
    s.split_whitespace().filter_map(|v| v.parse().ok()).collect()
}

fn free_form(e: &Node, w_mm: f32, h_mm: f32) -> Option<Form> {
    // LibreOffice writes the path a second time with its own commands when ODF has none for them
    let path = e.attr("drawooo:enhanced-path").or_else(|| e.attr("draw:enhanced-path"))?;
    let ev = Eval::new(e, w_mm, h_mm);
    let views: Vec<f64> = numbers(e.attr("drawooo:sub-view-size").unwrap_or(""));
    let mirror = |k: &str| e.attr(k) == Some("true");
    let (mx, my) = (mirror("draw:mirror-horizontal"), mirror("draw:mirror-vertical"));
    let (cx, cy) = ((w_mm as f64 * 36000.0).max(1.0), (h_mm as f64 * 36000.0).max(1.0));
    let words = words_of(path);
    let mut out = Pen { cx, cy, mx, my, ..Default::default() };
    let (mut filled, mut lined, mut drawn) = (false, false, 0);
    for (k, sub) in words.split(|w| w == "N").filter(|s| !s.is_empty()).enumerate() {
        // The space the coordinates are in: the sub path's own, the view box, or the shape's size
        let (ox, oy, vw, vh) = match views.get(k * 2..k * 2 + 2) {
            Some([w, h]) if *w > 0.0 && *h > 0.0 => (0.0, 0.0, *w, *h),
            _ if ev.view[2] > 0.0 && ev.view[3] > 0.0 => (ev.view[0], ev.view[1], ev.view[2], ev.view[3]),
            _ => (0.0, 0.0, ev.w, ev.h),
        };
        out.space = [ox, oy, if vw > 0.0 { cx / vw } else { 0.0 }, if vh > 0.0 { cy / vh } else { 0.0 }];
        sub_path(sub, &ev, &mut out)?;
        filled |= !sub.iter().any(|w| w == "F");
        lined |= !sub.iter().any(|w| w == "S");
        drawn += 1;
    }
    if drawn == 0 || out.xml.is_empty() {
        return None;
    }
    let xml = format!(
        concat!(
            r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/>"#,
            r#"<a:pathLst><a:path w="{}" h="{}"{}>{}</a:path></a:pathLst></a:custGeom>"#
        ),
        cx.round() as i64,
        cy.round() as i64,
        if filled { "" } else { r#" fill="none""# },
        out.xml
    );
    Some(Form { prst: String::new(), xml, no_fill: !filled, no_line: !lined })
}

/// The commands and the parameters of a path: a letter stands alone even when no space follows
fn words_of(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in path.chars() {
        let name = cur.starts_with('?');
        if c.is_whitespace() || c == ',' {
            out.extend((!cur.is_empty()).then(|| std::mem::take(&mut cur)));
        } else if (c.is_ascii_uppercase() && !name) || matches!(c, '?' | '$') || (c == '-' && !name && !cur.ends_with(['e', 'E'])) {
            out.extend((!cur.is_empty()).then(|| std::mem::take(&mut cur)));
            cur.push(c);
            if c.is_ascii_uppercase() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    out.extend((!cur.is_empty()).then_some(cur));
    out
}

/// Writes the points of a path as DrawingML, in EMU of the shape
#[derive(Default)]
struct Pen {
    xml: String,
    cx: f64,
    cy: f64,
    mx: bool,
    my: bool,
    /// The origin and the scale of the coordinates being read
    space: [f64; 4],
    /// The current point, in the coordinates being read
    at: (f64, f64),
}

impl Pen {
    fn pt(&self, p: (f64, f64)) -> String {
        let [ox, oy, sx, sy] = self.space;
        let (mut x, mut y) = ((p.0 - ox) * sx, (p.1 - oy) * sy);
        if self.mx {
            x = self.cx - x;
        }
        if self.my {
            y = self.cy - y;
        }
        format!(r#"<a:pt x="{}" y="{}"/>"#, x.round() as i64, y.round() as i64)
    }

    fn move_to(&mut self, p: (f64, f64)) {
        let _ = write!(self.xml, "<a:moveTo>{}</a:moveTo>", self.pt(p));
        self.at = p;
    }

    fn line_to(&mut self, p: (f64, f64)) {
        let _ = write!(self.xml, "<a:lnTo>{}</a:lnTo>", self.pt(p));
        self.at = p;
    }

    fn cubic_to(&mut self, a: (f64, f64), b: (f64, f64), p: (f64, f64)) {
        let _ = write!(self.xml, "<a:cubicBezTo>{}{}{}</a:cubicBezTo>", self.pt(a), self.pt(b), self.pt(p));
        self.at = p;
    }

    /// An arc of the ellipse around `c` from the angle `from` over `sweep` (radians of the
    /// ellipse's own parameter, clockwise on the page), in pieces of a quarter at most
    fn arc(&mut self, c: (f64, f64), r: (f64, f64), from: f64, sweep: f64) {
        let n = (sweep.abs() / std::f64::consts::FRAC_PI_2 - 1e-6).ceil().max(1.0);
        let step = sweep / n;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n as usize {
            let (a, b) = (from + step * i as f64, from + step * (i + 1) as f64);
            let on = |t: f64| (c.0 + r.0 * t.cos(), c.1 + r.1 * t.sin());
            let (p, q) = (on(a), on(b));
            self.cubic_to((p.0 - k * r.0 * a.sin(), p.1 + k * r.1 * a.cos()), (q.0 + k * r.0 * b.sin(), q.1 - k * r.1 * b.cos()), q);
        }
    }
}

/// One sub path (what stands between two `N`)
fn sub_path(words: &[String], ev: &Eval, pen: &mut Pen) -> Option<()> {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let mut i = 0;
    while i < words.len() {
        let cmd = words[i].chars().next().filter(char::is_ascii_uppercase)?;
        i += 1;
        let end = words[i..].iter().position(|w| w.starts_with(|c: char| c.is_ascii_uppercase())).map_or(words.len(), |k| i + k);
        let v: Vec<f64> = words[i..end].iter().map(|w| ev.value(w, 0)).collect::<Option<_>>()?;
        i = end;
        let pts: Vec<(f64, f64)> = v.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect();
        match cmd {
            'M' => {
                for (k, p) in pts.iter().enumerate() {
                    if k == 0 { pen.move_to(*p) } else { pen.line_to(*p) }
                }
            }
            'L' => pts.iter().for_each(|p| pen.line_to(*p)),
            'C' => pts.as_chunks::<3>().0.iter().for_each(|p| pen.cubic_to(p[0], p[1], p[2])),
            'Q' => {
                for p in pts.as_chunks::<2>().0.iter() {
                    let (s, q, e) = (pen.at, p[0], p[1]);
                    let near = |a: (f64, f64)| (a.0 + (q.0 - a.0) * 2.0 / 3.0, a.1 + (q.1 - a.1) * 2.0 / 3.0);
                    pen.cubic_to(near(s), near(e), e);
                }
            }
            // A quarter of an ellipse that leaves along x (`X`) or along y (`Y`); each further
            // one leaves the other way
            'X' | 'Y' => {
                for (k, p) in pts.iter().enumerate() {
                    let s = pen.at;
                    let along_x = (cmd == 'X') == (k % 2 == 0);
                    const K: f64 = 0.552_284_75;
                    let (dx, dy) = (p.0 - s.0, p.1 - s.1);
                    if along_x {
                        pen.cubic_to((s.0 + dx * K, s.1), (p.0, p.1 - dy * K), *p);
                    } else {
                        pen.cubic_to((s.0, s.1 + dy * K), (p.0 - dx * K, p.1), *p);
                    }
                }
            }
            // An arc by its centre, radii and the angles of its start and end in degrees
            'T' | 'U' => {
                for a in v.as_chunks::<6>().0.iter() {
                    let (c, r) = ((a[0], a[1]), (a[2], a[3]));
                    let from = a[4].to_radians();
                    let mut sweep = (a[5] - a[4]).to_radians();
                    if sweep.abs() < 1e-9 || sweep.abs() > TAU {
                        sweep = TAU;
                    }
                    let p = (c.0 + r.0 * from.cos(), c.1 + r.1 * from.sin());
                    if cmd == 'U' { pen.move_to(p) } else { pen.line_to(p) }
                    pen.arc(c, r, from, sweep);
                }
            }
            // An arc by the box of its ellipse and two points that give the angles; `W` and `V`
            // go clockwise, `B` and `V` begin a new outline
            'A' | 'B' | 'W' | 'V' => {
                for a in v.as_chunks::<8>().0.iter() {
                    let c = ((a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0);
                    let r = ((a[2] - a[0]).abs() / 2.0, (a[3] - a[1]).abs() / 2.0);
                    if r.0 <= 0.0 || r.1 <= 0.0 {
                        continue;
                    }
                    let angle = |x: f64, y: f64| ((y - c.1) / r.1).atan2((x - c.0) / r.0);
                    let (from, to) = (angle(a[4], a[5]), angle(a[6], a[7]));
                    let sweep = if matches!(cmd, 'W' | 'V') { (to - from).rem_euclid(TAU) } else { -(from - to).rem_euclid(TAU) };
                    let p = (c.0 + r.0 * from.cos(), c.1 + r.1 * from.sin());
                    if matches!(cmd, 'B' | 'V') { pen.move_to(p) } else { pen.line_to(p) }
                    pen.arc(c, r, from, sweep);
                }
            }
            // LibreOffice's own: the radii, the start and the sweep in degrees, from the current
            // point (`a:arcTo`)
            'G' => {
                for a in v.as_chunks::<4>().0.iter() {
                    let r = (a[0], a[1]);
                    // The angle of a point seen from the centre, as the parameter of the ellipse
                    let param = |d: f64| {
                        let turns = (d / 90.0).floor();
                        let rest = (d - turns * 90.0).to_radians();
                        let (p, q) = if (turns as i64).rem_euclid(2) == 0 { r } else { (r.1, r.0) };
                        turns * FRAC_PI_2 + (p * rest.sin()).atan2(q * rest.cos())
                    };
                    let (from, to) = (param(a[2]), param(a[2] + a[3]));
                    let s = pen.at;
                    pen.arc((s.0 - r.0 * from.cos(), s.1 - r.1 * from.sin()), r, from, to - from);
                }
            }
            'Z' => pen.xml.push_str("<a:close/>"),
            'F' | 'S' | 'H' | 'I' | 'J' | 'K' => {}
            _ => return None,
        }
    }
    Some(())
}

/// The values the equations of a geometry can name
struct Eval<'a> {
    eq: HashMap<&'a str, &'a str>,
    modifiers: Vec<f64>,
    view: [f64; 4],
    /// The size of the shape in 1/100 mm (`logwidth`, `logheight`)
    w: f64,
    h: f64,
    fill: bool,
    known: std::cell::RefCell<HashMap<String, f64>>,
}

impl<'a> Eval<'a> {
    fn new(e: &'a Node, w_mm: f32, h_mm: f32) -> Self {
        let v = numbers(e.attr("svg:viewBox").unwrap_or(""));
        Eval {
            eq: e.nodes().filter(|n| n.name == "draw:equation").filter_map(|n| Some((n.attr("draw:name")?, n.attr("draw:formula")?))).collect(),
            modifiers: numbers(e.attr("draw:modifiers").unwrap_or("")),
            view: [0, 1, 2, 3].map(|i| v.get(i).copied().unwrap_or(0.0)),
            w: w_mm as f64 * 100.0,
            h: h_mm as f64 * 100.0,
            fill: true,
            known: Default::default(),
        }
    }

    /// A parameter of a path: a number, a modifier (`$0`) or an equation (`?f0`)
    fn value(&self, word: &str, depth: usize) -> Option<f64> {
        if let Some(n) = word.strip_prefix('$') {
            return Some(n.parse::<usize>().ok().and_then(|i| self.modifiers.get(i)).copied().unwrap_or(0.0));
        }
        let Some(name) = word.strip_prefix('?') else { return self.constant(word) };
        if let Some(v) = self.known.borrow().get(name) {
            return Some(*v);
        }
        // An equation that names itself has no value
        if depth > 200 {
            return None;
        }
        let mut p = Parser { s: self.eq.get(name)?.as_bytes(), i: 0, ev: self, depth: depth + 1 };
        let v = p.sum()?;
        p.space();
        if p.i < p.s.len() {
            return None;
        }
        self.known.borrow_mut().insert(name.to_string(), v);
        Some(v)
    }

    fn constant(&self, word: &str) -> Option<f64> {
        let [x, y, w, h] = self.view;
        Some(match word {
            "logwidth" => self.w,
            "logheight" => self.h,
            "left" => x,
            "top" => y,
            "right" => x + w,
            "bottom" => y + h,
            "width" => w,
            "height" => h,
            "pi" => std::f64::consts::PI,
            "xstretch" | "ystretch" => 0.0,
            "hasstroke" => 1.0,
            "hasfill" => f64::from(self.fill),
            _ => return word.parse().ok(),
        })
    }
}

/// A formula of an equation (19.171)
struct Parser<'a, 'b> {
    s: &'b [u8],
    i: usize,
    ev: &'b Eval<'a>,
    depth: usize,
}

impl Parser<'_, '_> {
    fn space(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn take(&mut self, c: u8) -> bool {
        self.space();
        let yes = self.s.get(self.i) == Some(&c);
        self.i += usize::from(yes);
        yes
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.take(b'+') {
                v += self.product()?;
            } else if self.take(b'-') {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            if self.take(b'*') {
                v *= self.unary()?;
            } else if self.take(b'/') {
                let d = self.unary()?;
                v = if d == 0.0 { 0.0 } else { v / d };
            } else {
                return Some(v);
            }
        }
    }

    fn unary(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 400 {
            return None;
        }
        let v = if self.take(b'-') {
            -self.unary()?
        } else if self.take(b'+') {
            self.unary()?
        } else if self.take(b'(') {
            let v = self.sum()?;
            if !self.take(b')') {
                return None;
            }
            v
        } else {
            self.word()?
        };
        self.depth -= 1;
        Some(v)
    }

    fn word(&mut self) -> Option<f64> {
        self.space();
        let from = self.i;
        while let Some(&c) = self.s.get(self.i) {
            // (the sign of an exponent belongs to the number)
            let exponent = matches!(c, b'+' | b'-')
                && self.i > from + 1
                && matches!(self.s[self.i - 1], b'e' | b'E')
                && (self.s[from].is_ascii_digit() || self.s[from] == b'.');
            if !(c.is_ascii_alphanumeric() || matches!(c, b'.' | b'?' | b'$' | b'_') || exponent) {
                break;
            }
            self.i += 1;
        }
        let word = std::str::from_utf8(&self.s[from..self.i]).ok().filter(|w| !w.is_empty())?;
        if !self.take(b'(') {
            return self.ev.value(word, self.depth);
        }
        let mut a = vec![self.sum()?];
        while self.take(b',') {
            a.push(self.sum()?);
        }
        if !self.take(b')') {
            return None;
        }
        Some(match (word, a.as_slice()) {
            ("abs", [v]) => v.abs(),
            ("sqrt", [v]) => v.max(0.0).sqrt(),
            ("sin", [v]) => v.sin(),
            ("cos", [v]) => v.cos(),
            ("tan", [v]) => v.tan(),
            ("atan", [v]) => v.atan(),
            ("atan2", [y, x]) => y.atan2(*x),
            ("min", [x, y]) => x.min(*y),
            ("max", [x, y]) => x.max(*y),
            ("if", [c, x, y]) => if *c > 0.0 { *x } else { *y },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(xml: &str) -> Node {
        crate::odf::xml::parse(xml).nodes().next().cloned().unwrap()
    }

    #[test]
    fn an_svg_path_gives_its_points() {
        let p = svg_points("M10 20l5-5h10v.5c1 1 2,2 3-3z m1 1 2 2").unwrap();
        let at: Vec<(f32, f32)> = p.iter().map(|p| p.at).collect();
        assert_eq!(at, [(10.0, 20.0), (15.0, 15.0), (25.0, 15.0), (25.0, 15.5), (28.0, 12.5), (10.0, 20.0), (11.0, 21.0), (13.0, 23.0)]);
        assert_eq!((p[3].c_out, p[4].c_in), (Some((26.0, 16.5)), Some((27.0, 17.5))));
        assert!(p[6].start && !p[0].start);
        assert!(svg_points("M0 0a5 5 0 0 1 3 3").is_none() && svg_points("").is_none());
    }

    #[test]
    fn the_points_of_a_free_form_come_back_from_their_path() {
        let mut p = svg_points("M0 0L1 0C1 .5 .5 1 0 1zM.25 .25L.5 .25L.5 .5").unwrap();
        in_box(&mut p, [0.0, 0.0, 1.0, 1.0]);
        let path = points_path(&p, 1000.0, 1000.0, true);
        assert_eq!(path, "M 0 0 L 1000 0 C 1000 500 500 1000 0 1000 L 0 0 Z M 250 250 L 500 250 L 500 500 N");
        let e = crate::odf::xml::parse(&format!(r#"<g svg:viewBox="0 0 1000 1000" draw:type="non-primitive" draw:enhanced-path="{path}"/>"#));
        let form = form(e.nodes().next().unwrap(), 10.0, 10.0).unwrap();
        assert_eq!(book::freeform::points_of(&form.xml), p);
    }

    #[test]
    fn a_preset_keeps_its_adjust_values() {
        let f = form(&geometry(r#"<draw:enhanced-geometry draw:type="ooxml-wedgeRectCallout" draw:modifiers="-20833 62500"/>"#), 40.0, 20.0).unwrap();
        assert_eq!(f.prst, "wedgeRectCallout");
        assert!(f.xml.contains(r#"<a:gd name="adj1" fmla="val -20833"/><a:gd name="adj2" fmla="val 62500"/>"#), "{}", f.xml);
    }

    #[test]
    fn a_path_of_its_own_is_worked_out_in_the_size_of_the_shape() {
        // Numbers count in the size the sub path says; equations in the size of the shape
        let f = form(
            &geometry(concat!(
                r#"<draw:enhanced-geometry svg:viewBox="0 0 0 0" drawooo:sub-view-size="200 100" draw:type="ooxml-non-primitive" "#,
                r#"draw:enhanced-path="M 0 0 L 200 0 C 200 50 150 100 100 100 Z N"/>"#
            )),
            20.0,
            10.0,
        )
        .unwrap();
        assert!(f.xml.contains(r#"<a:path w="720000" h="360000"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="720000" y="0"/></a:lnTo>"#), "{}", f.xml);
        assert!(f.xml.contains(r#"<a:cubicBezTo><a:pt x="720000" y="180000"/><a:pt x="540000" y="360000"/><a:pt x="360000" y="360000"/></a:cubicBezTo><a:close/>"#), "{}", f.xml);
        assert!(!f.no_fill && !f.no_line);
        let f = form(
            &geometry(concat!(
                r#"<draw:enhanced-geometry svg:viewBox="0 0 0 0" draw:type="x" draw:modifiers="25" draw:enhanced-path="M ?f1 0L?f1 ?f2 F N">"#,
                r#"<draw:equation draw:name="f0" draw:formula="logwidth*$0 /100"/><draw:equation draw:name="f1" draw:formula="if(1-2,0,max(?f0 ,-(3+4)))"/>"#,
                r#"<draw:equation draw:name="f2" draw:formula="logheight*sin(pi/2)"/></draw:enhanced-geometry>"#
            )),
            20.0,
            10.0,
        )
        .unwrap();
        assert!(f.xml.contains(r#"fill="none"><a:moveTo><a:pt x="180000" y="0"/></a:moveTo><a:lnTo><a:pt x="180000" y="360000"/></a:lnTo></a:path>"#), "{}", f.xml);
        assert!(f.no_fill && !f.no_line);
    }

    #[test]
    fn an_arc_of_libreoffice_ends_where_its_angle_says() {
        // A quarter from the left end of an ellipse of 100 by 50 up to its top
        let f = form(
            &geometry(r#"<draw:enhanced-geometry svg:viewBox="0 0 200 100" draw:type="x" draw:enhanced-path="M 0 50" drawooo:enhanced-path="M 0 50 G 100 50 180 90 N"/>"#),
            200.0,
            100.0,
        )
        .unwrap();
        assert!(f.xml.contains(r#"<a:pt x="3600000" y="0"/></a:cubicBezTo></a:path>"#), "{}", f.xml);
    }

    #[test]
    fn a_formula_that_names_itself_is_no_form() {
        let own = r#"<draw:enhanced-geometry draw:type="x" draw:enhanced-path="M ?f0 0 L 1 1 N"><draw:equation draw:name="f0" draw:formula="?f0 +1"/></draw:enhanced-geometry>"#;
        assert!(form(&geometry(own), 10.0, 10.0).is_none());
    }
}

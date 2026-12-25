//! The form of a drawn shape (`draw:enhanced-geometry`, ODF 1.3 part 3, 10.6.2) as DrawingML.
//!
//! LibreOffice writes a shape it read from a docx as `ooxml-<preset>` with the adjust values of the
//! preset, which is handed on by name. Every other form is worked out here: its equations
//! (`draw:equation`, 19.171) and its path (`draw:enhanced-path`, 19.145) become the points of an
//! `a:custGeom` in the size of the shape

use crate::xml::Node;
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

fn numbers(s: &str) -> Vec<f64> {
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
            'F' | 'S' => {}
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
        crate::xml::parse(xml).nodes().next().cloned().unwrap()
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

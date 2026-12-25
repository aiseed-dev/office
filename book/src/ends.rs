//! The decorations at the ends of lines: arrow heads, diamonds and circles (`a:headEnd` and
//! `a:tailEnd`, ECMA-376 20.1.8.38 and 20.1.8.57). The page, the PDF and the screen draw them from
//! here.
//!
//! ECMA-376 gives no numbers for the sizes. LibreOffice 26.8.3.1 and Euro-Office use 2, 3 and 5
//! times the width of the line for `sm`, `med` and `lg`, and take a line thinner than 2pt as 2pt

/// The shape of a line end (`ST_LineEndType`, 20.1.10.33)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndKind {
    Triangle,
    /// Two open strokes
    Arrow,
    Stealth,
    Diamond,
    Oval,
}

/// One end of a line. The width and the length are 0 `sm`, 1 `med`, 2 `lg`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineEnd {
    pub kind: EndKind,
    pub w: u8,
    pub len: u8,
}

/// The ends of a line: at its first point (`a:headEnd`) and at its last (`a:tailEnd`)
pub type LineEnds = [Option<LineEnd>; 2];

const KINDS: [(&str, EndKind); 5] = [
    ("triangle", EndKind::Triangle),
    ("arrow", EndKind::Arrow),
    ("stealth", EndKind::Stealth),
    ("diamond", EndKind::Diamond),
    ("oval", EndKind::Oval),
];
const SIZES: [&str; 3] = ["sm", "med", "lg"];

/// The thinnest line the size of an end is taken from (2pt)
pub const THINNEST_MM: f32 = 25.4 / 36.0;

type Pt = (f32, f32);

impl LineEnd {
    /// From the attributes of the element; a size that is not said is `med`. `None` for no end
    pub fn of(kind: &str, w: Option<&str>, len: Option<&str>) -> Option<LineEnd> {
        let kind = KINDS.iter().find(|k| k.0 == kind)?.1;
        let size = |v: Option<&str>| v.and_then(|v| SIZES.iter().position(|s| *s == v)).unwrap_or(1) as u8;
        Some(LineEnd { kind, w: size(w), len: size(len) })
    }

    /// The names of the kind, the width and the length
    pub fn names(&self) -> (&'static str, &'static str, &'static str) {
        let kind = KINDS.iter().find(|k| k.1 == self.kind).map_or("triangle", |k| k.0);
        (kind, SIZES[self.w.min(2) as usize], SIZES[self.len.min(2) as usize])
    }

    /// The width and the length in widths of the line
    pub fn factors(&self) -> (f32, f32) {
        let f = |v: u8| [2.0, 3.0, 5.0][v.min(2) as usize];
        (f(self.w), f(self.len))
    }

    /// The middle of the decoration stands on the end of the line; the tip of the others does
    pub fn centred(&self) -> bool {
        matches!(self.kind, EndKind::Diamond | EndKind::Oval)
    }

    /// The outline of a decoration `w` wide and `len` long on a line `line` thick: x to the side, y
    /// from the end back along the line
    pub fn outline(&self, w: f32, len: f32, line: f32) -> Vec<Pt> {
        let h = w / 2.0;
        match self.kind {
            EndKind::Triangle => vec![(0.0, 0.0), (h, len), (-h, len)],
            EndKind::Stealth => vec![(0.0, 0.0), (h, len), (0.0, len * 0.6), (-h, len)],
            EndKind::Diamond => vec![(0.0, -len / 2.0), (h, 0.0), (0.0, len / 2.0), (-h, 0.0)],
            EndKind::Oval => (0..24)
                .map(|i| {
                    let t = i as f32 / 24.0 * std::f32::consts::TAU;
                    (h * t.sin(), -len / 2.0 * t.cos())
                })
                .collect(),
            EndKind::Arrow => {
                // Two strokes as thick as the line, their outer sides meeting in the tip
                let side = h.hypot(len).max(1e-6);
                let (s, c) = (h / side, len / side);
                let inner = (h - line * c, len + line * s);
                vec![(0.0, 0.0), (h, len), inner, (0.0, line / s.max(1e-6)), (-inner.0, inner.1), (-h, len)]
            }
        }
    }
}

/// The ends as one word each, `oval,med,med` and `none`: for the tables of an adoc
pub fn to_text(ends: &LineEnds) -> String {
    ends.iter()
        .map(|e| e.map_or("none".to_string(), |e| { let (k, w, l) = e.names(); format!("{k},{w},{l}") }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The reverse of [`to_text`]
pub fn from_text(s: &str) -> LineEnds {
    let mut it = s.split_whitespace().map(|x| {
        let mut p = x.split(',');
        LineEnd::of(p.next().unwrap_or_default(), p.next(), p.next())
    });
    [it.next().flatten(), it.next().flatten()]
}

/// The ends as the elements `a:headEnd` and `a:tailEnd`, the last children of `a:ln`
pub fn to_xml(ends: &LineEnds) -> String {
    ["headEnd", "tailEnd"]
        .iter()
        .zip(ends)
        .filter_map(|(tag, e)| {
            let (k, w, l) = (*e)?.names();
            Some(format!(r#"<a:{tag} type="{k}" w="{w}" len="{l}"/>"#))
        })
        .collect()
}

/// The ends an `a:ln` says, as text of the element
pub fn from_xml(ln: &str) -> LineEnds {
    let one = |tag: &str| {
        let i = ln.find(tag)?;
        let head = &ln[i..i + ln[i..].find('>')?];
        let get = |k: &str| {
            let j = head.find(&format!(" {k}=\""))? + k.len() + 3;
            Some(&head[j..j + head[j..].find('"')?])
        };
        LineEnd::of(get("type")?, get("w"), get("len"))
    };
    [one("<a:headEnd"), one("<a:tailEnd")]
}

/// An open line with its ends: the line itself, cut back so that it does not show beside a tip, and
/// the outlines to fill with its colour. `line` is its width and `thinnest` is [`THINNEST_MM`], both
/// in the unit of the points
pub fn dress(pts: &[Pt], ends: &LineEnds, line: f32, thinnest: f32) -> (Vec<Pt>, Vec<Vec<Pt>>) {
    let (mut pts, mut out) = (pts.to_vec(), Vec::new());
    for (k, end) in ends.iter().enumerate() {
        let Some(end) = end else { continue };
        if k == 1 {
            pts.reverse();
        }
        let unit = line.max(thinnest);
        let (fw, fl) = end.factors();
        let (w, len) = (fw * unit, fl * unit);
        let total: f32 = pts.windows(2).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)).sum();
        if total > 1e-4 {
            // It points from where the line has gone its length to the end
            let (tip, back) = (pts[0], at(&pts, len.min(total)));
            let d = (back.0 - tip.0).hypot(back.1 - tip.1).max(1e-6);
            let (dx, dy) = ((back.0 - tip.0) / d, (back.1 - tip.1) / d);
            out.push(end.outline(w, len, line).into_iter().map(|(x, y)| (tip.0 + dx * y - dy * x, tip.1 + dy * y + dx * x)).collect());
            if !end.centred() {
                // As far as the head is narrower than the line
                pts = after(&pts, (len * line / w).min(total * 0.999));
            }
        }
        if k == 1 {
            pts.reverse();
        }
    }
    (pts, out)
}

/// The segment and the point of a line that is `d` from its start
fn place(pts: &[Pt], mut d: f32) -> (usize, Pt) {
    for (i, p) in pts.windows(2).enumerate() {
        let l = (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1);
        if d <= l && l > 0.0 {
            let t = d / l;
            return (i, (p[0].0 + (p[1].0 - p[0].0) * t, p[0].1 + (p[1].1 - p[0].1) * t));
        }
        d -= l;
    }
    (pts.len().saturating_sub(2), pts.last().copied().unwrap_or_default())
}

fn at(pts: &[Pt], d: f32) -> Pt {
    place(pts, d).1
}

/// The line without its first `d`
fn after(pts: &[Pt], d: f32) -> Vec<Pt> {
    let (i, p) = place(pts, d);
    std::iter::once(p).chain(pts[i + 1..].iter().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_go_through_xml_and_text() {
        let ln = r#"<a:ln w="28575"><a:headEnd type="oval" w="med" len="med"/><a:tailEnd type="stealth" len="lg"/></a:ln>"#;
        let e = from_xml(ln);
        assert_eq!(to_text(&e), "oval,med,med stealth,med,lg");
        assert_eq!(from_text(&to_text(&e)), e);
        assert_eq!(from_xml(&to_xml(&e)), e);
        assert_eq!(from_xml(r#"<a:ln><a:headEnd/><a:tailEnd type="none"/></a:ln>"#), [None, None]);
    }

    #[test]
    fn a_head_points_along_the_line_and_the_line_ends_inside_it() {
        // To the right, 1 thick: a triangle 3 x 3 with its tip on the end
        let (line, heads) = dress(&[(0.0, 0.0), (10.0, 0.0)], &from_text("oval triangle"), 1.0, 0.5);
        assert_eq!(heads.len(), 2);
        let near = |a: Pt, b: Pt| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
        assert!(near(heads[1][0], (10.0, 0.0)) && near(heads[1][1], (7.0, -1.5)) || near(heads[1][1], (7.0, 1.5)), "{:?}", heads[1]);
        // The circle stands on the start, the line begins there and ends where the head is as wide
        assert!(near(line[0], (0.0, 0.0)) && near(line[1], (9.0, 0.0)), "{line:?}");
        // A line thinner than 2pt has the head of one of 2pt
        let (_, heads) = dress(&[(0.0, 0.0), (10.0, 0.0)], &from_text("none triangle"), 0.1, 0.5);
        assert!(near(heads[0][1], (8.5, 0.75)) || near(heads[0][1], (8.5, -0.75)), "{:?}", heads[0]);
        // The bends a head reaches over go away
        let (line, _) = dress(&[(0.0, 0.0), (9.0, 0.0), (9.5, 0.5), (10.0, 0.0)], &from_text("none triangle"), 3.0, 0.5);
        assert_eq!(line.len(), 2, "{line:?}");
    }
}

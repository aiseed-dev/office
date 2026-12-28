//! **StarView metafiles, read into SVG.** The picture an ODF file keeps for an embedded object (a
//! sheet or a chart, `ObjectReplacements/…`) is in this format of LibreOffice: a list of drawing
//! actions, each with its own length, so that an action that is not known can be passed over.
//! `crate::svg` draws the result as it draws every SVG picture.
//!
//! Read are lines, polygons, rectangles, text, clipping and the state they need. The actions and
//! the order of their fields were worked out on the 23 objects of 255 odt files (LibreOffice
//! 26.8, 2026-12-26).

use std::collections::BTreeSet;
use std::fmt::Write;

/// Whether the bytes are a StarView metafile
pub fn is_svm(b: &[u8]) -> bool {
    b.starts_with(b"VCLMTF")
}

/// A font a picture asks for
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Face {
    pub name: String,
    pub bold: bool,
    pub italic: bool,
    /// The family type and the pitch, as a font declaration of an odt says them
    pub generic: &'static str,
    pub pitch: &'static str,
}

struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Rd<'a> {
    fn new(b: &'a [u8]) -> Self {
        Rd { b, at: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let v = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(v)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2)?.try_into().ok().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }
    fn i32(&mut self) -> Option<f64> {
        self.take(4)?.try_into().ok().map(|b| i32::from_le_bytes(b) as f64)
    }
    fn point(&mut self) -> Option<(f64, f64)> {
        Some((self.i32()?, self.i32()?))
    }
    /// A part with a version and a length in front of it
    fn part(&mut self) -> Option<(u16, Rd<'a>)> {
        let v = self.u16()?;
        let n = self.u32()? as usize;
        Some((v, Rd::new(self.take(n)?)))
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.u16()? as usize;
        self.take(n)
    }
    fn points(&mut self) -> Option<Vec<(f64, f64)>> {
        let n = self.u16()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(self.point()?);
        }
        Some(v)
    }
    /// The points of a polygon that may have curves: a flag for each point, 2 for one that a
    /// curve is drawn towards
    fn curved(&mut self) -> Option<Poly> {
        let (_, mut p) = self.part()?;
        let points = p.points()?;
        let control = if p.u8()? != 0 { p.take(points.len())?.iter().map(|f| *f == 2).collect() } else { Vec::new() };
        Some(Poly { points, control })
    }
}

#[derive(Default, Clone)]
struct Poly {
    points: Vec<(f64, f64)>,
    control: Vec<bool>,
}

/// The way from the coordinates of the actions to hundredths of a millimetre
#[derive(Clone, Copy)]
struct Map {
    scale: (f64, f64),
    shift: (f64, f64),
}

impl Map {
    fn at(&self, p: (f64, f64)) -> (f64, f64) {
        (p.0 * self.scale.0 + self.shift.0, p.1 * self.scale.1 + self.shift.1)
    }
}

/// A map mode (`MapMode`): a unit, an origin and a scale; one unit is relative to the mode before
fn map_mode(r: &mut Rd, before: Map) -> Option<Map> {
    let (_, mut m) = r.part()?;
    let unit = m.u16()?;
    let origin = m.point()?;
    let mut ratio = || -> Option<f64> {
        let (n, d) = (m.i32()?, m.i32()?);
        Some(if d != 0.0 && n != 0.0 { n / d } else { 1.0 })
    };
    let (sx, sy) = (ratio()?, ratio()?);
    let mm100 = match unit {
        0 | 13 => 1.0,
        1 => 10.0,
        2 => 100.0,
        3 => 1000.0,
        4 => 2.54,
        5 => 25.4,
        6 => 254.0,
        7 => 2540.0,
        8 => 2540.0 / 72.0,
        9 => 2540.0 / 1440.0,
        _ => 2540.0 / 96.0,
    };
    let own = Map { scale: (sx * mm100, sy * mm100), shift: (origin.0 * sx * mm100, origin.1 * sy * mm100) };
    Some(if unit == 13 {
        Map { scale: (own.scale.0 * before.scale.0, own.scale.1 * before.scale.1), shift: before.at(own.shift) }
    } else {
        own
    })
}

#[derive(Clone)]
struct Font {
    face: Face,
    size: f64,
    underline: bool,
    strike: bool,
    /// Tenths of a degree, against the clock
    turn: f64,
}

#[derive(Clone)]
struct State {
    line: Option<String>,
    fill: Option<String>,
    text: String,
    font: Font,
    /// Where the point of a text lies on its line: 0 top, 1 baseline, 2 bottom
    align: u16,
    map: Map,
    /// The boxes the drawing is cut to (x0, y0, x1, y1); `None` is no cut
    clip: Option<Vec<[f64; 4]>>,
}

#[derive(Default)]
struct Pen {
    width: f64,
    dash: Vec<f64>,
}

fn color(v: u32) -> String {
    format!("#{:06x}", v & 0x00ff_ffff)
}

/// A colour that may be switched off
fn color_or_none(r: &mut Rd) -> Option<Option<String>> {
    let c = r.u32()?;
    Some((r.u8()? != 0).then(|| color(c)))
}

fn pen(r: &mut Rd) -> Option<Pen> {
    let (v, mut l) = r.part()?;
    let dashed = l.u16()? == 2;
    let mut p = Pen { width: l.i32()?, dash: Vec::new() };
    if v >= 2 && dashed {
        let (dashes, dash, dots, dot, gap) = (l.u16()?, l.i32()?, l.u16()?, l.i32()?, l.i32()?);
        for (n, len) in [(dashes, dash), (dots, dot)] {
            for _ in 0..n.min(8) {
                p.dash.extend([len.max(1.0), gap.max(1.0)]);
            }
        }
    }
    Some(p)
}

/// The text of a text action and where each of its characters ends. The text stands first in one
/// of two forms, which nothing in the file tells apart: `wide` is a length of four bytes and
/// UTF-16, the other a length of two bytes and one byte for each character. A form that does not
/// come out at the end of the action is the wrong one
fn text_array(b: &[u8], version: u16, wide: bool) -> Option<(Vec<u16>, Vec<f64>)> {
    let mut r = Rd::new(b);
    let utf16 = |b: &[u8]| b.chunks(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<u16>>();
    let mut units = if wide {
        let n = r.u32()? as usize;
        utf16(r.take(n.checked_mul(2)?)?)
    } else {
        String::from_utf8_lossy(r.bytes()?).encode_utf16().collect()
    };
    let (from, len) = (r.u16()? as usize, r.u16()? as usize);
    let n = r.u32()? as usize;
    let places = r.take(n.checked_mul(4)?)?;
    let dx = places.chunks(4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64).collect();
    if version >= 2 {
        let n = r.u16()? as usize;
        units = utf16(r.take(2 * n)?);
    }
    if version >= 3 {
        let n = r.u32()? as usize;
        r.take(n)?;
    }
    if version >= 4 {
        r.u8()?;
    }
    let units = units.get(from..from.checked_add(len)?)?.to_vec();
    (r.at == b.len()).then_some((units, dx))
}

fn font(r: &mut Rd) -> Option<Font> {
    let (_, mut f) = r.part()?;
    let name = String::from_utf8_lossy(f.bytes()?).into_owned();
    f.bytes()?; // the name of the style
    f.i32()?; // the width
    let size = f.i32()?.abs();
    let (_charset, family, pitch, weight, underline, strike, italic) = (f.u16()?, f.u16()?, f.u16()?, f.u16()?, f.u16()?, f.u16()?, f.u16()?);
    let (_language, _width) = (f.u16()?, f.u16()?);
    let turn = f.u16()? as i16 as f64;
    Some(Font {
        face: Face {
            // More than one name may stand here, each after the one it is wanted before
            name: name.split(';').next().unwrap_or_default().to_string(),
            bold: weight >= 7,
            italic: matches!(italic, 1 | 2),
            generic: ["", "decorative", "modern", "roman", "script", "swiss", "system"].get(family as usize).copied().unwrap_or(""),
            pitch: ["", "fixed", "variable"].get(pitch as usize).copied().unwrap_or(""),
        },
        size,
        underline: !matches!(underline, 0 | 4),
        strike: !matches!(strike, 0 | 3),
        turn,
    })
}

/// The boxes of a region; `None` is the region without bounds
fn region(r: &mut Rd) -> Option<Option<Vec<[f64; 4]>>> {
    let (_, mut g) = r.part()?;
    g.u16()?;
    match g.u16()? {
        0 => return Some(None),
        1 => return Some(Some(Vec::new())),
        _ => {}
    }
    // Bands (top and bottom), each followed by the stretches it has (left and right)
    let (mut boxes, mut band) = (Vec::new(), (0.0, 0.0));
    loop {
        match g.u16()? {
            0 => band = g.point()?,
            1 => {
                let (l, r) = g.point()?;
                boxes.push([l, band.0, r + 1.0, band.1 + 1.0]);
            }
            _ => return Some(Some(boxes)),
        }
    }
}

struct Out<'f> {
    svg: String,
    st: State,
    saved: Vec<(u16, State)>,
    clips: usize,
    /// The clipping the group that is open has
    open: Option<Vec<[f64; 4]>>,
    faces: &'f mut dyn FnMut(&Face) -> String,
}

impl Out<'_> {
    /// Opens a group with the clipping of the moment when it changed
    fn clipped(&mut self) {
        if self.open == self.st.clip {
            return;
        }
        if self.open.is_some() {
            self.svg.push_str("</g>");
        }
        self.open = self.st.clip.clone();
        if let Some(boxes) = &self.open {
            self.clips += 1;
            let mut d = String::new();
            for b in boxes {
                let _ = write!(d, "M{:.1} {:.1}H{:.1}V{:.1}H{:.1}Z", b[0], b[1], b[2], b[3], b[0]);
            }
            let _ = write!(self.svg, r#"<clipPath id="c{0}"><path d="{d}"/></clipPath><g clip-path="url(#c{0})">"#, self.clips);
        }
    }

    fn path(&mut self, polys: &[Poly], close: bool, pen: Option<Pen>, fill: bool, opacity: f64) {
        let mut d = String::new();
        for p in polys {
            let at: Vec<(f64, f64)> = p.points.iter().map(|q| self.st.map.at(*q)).collect();
            let control = |i: usize| p.control.get(i).copied().unwrap_or(false);
            let mut i = 0;
            while i < at.len() {
                if i == 0 {
                    let _ = write!(d, "M{:.1} {:.1}", at[0].0, at[0].1);
                } else if control(i) && i + 2 < at.len() {
                    let (a, b, c) = (at[i], at[i + 1], at[i + 2]);
                    let _ = write!(d, "C{:.1} {:.1} {:.1} {:.1} {:.1} {:.1}", a.0, a.1, b.0, b.1, c.0, c.1);
                    i += 2;
                } else {
                    let _ = write!(d, "L{:.1} {:.1}", at[i].0, at[i].1);
                }
                i += 1;
            }
            if close {
                d.push('Z');
            }
        }
        if d.is_empty() {
            return;
        }
        let paint = if fill { self.st.fill.clone() } else { None };
        let line = self.st.line.clone();
        if paint.is_none() && line.is_none() {
            return;
        }
        self.clipped();
        let _ = write!(self.svg, r#"<path d="{d}" fill-rule="evenodd" fill="{}""#, paint.as_deref().unwrap_or("none"));
        if let Some(c) = line {
            let pen = pen.unwrap_or_default();
            let scale = self.st.map.scale.0.abs();
            // (a line without a width is as thin as the device draws)
            let _ = write!(self.svg, r#" stroke="{c}" stroke-width="{:.1}""#, if pen.width > 0.0 { pen.width * scale } else { 5.0 });
            if !pen.dash.is_empty() {
                let v: Vec<String> = pen.dash.iter().map(|x| format!("{:.1}", x * scale)).collect();
                let _ = write!(self.svg, r#" stroke-dasharray="{}""#, v.join(" "));
            }
        }
        if opacity < 1.0 {
            let _ = write!(self.svg, r#" opacity="{opacity:.2}""#);
        }
        self.svg.push_str("/>");
    }

    /// Text at a point. `dx` holds how far from the point each character after the first begins
    fn text(&mut self, at: (f64, f64), text: &[u16], dx: &[f64]) {
        let shown = String::from_utf16_lossy(text);
        if shown.trim().is_empty() {
            return;
        }
        let f = self.st.font.clone();
        let (sx, sy) = self.st.map.scale;
        let size = f.size * sy.abs();
        let (x, mut y) = self.st.map.at(at);
        let family = (self.faces)(&f.face);
        let em = |v: Option<f32>, or: f64| v.map_or(or, f64::from) * size;
        match self.st.align {
            0 => y += em(typeset::font::line_ascent_em(Some(&family)), 0.88),
            2 => y -= em(typeset::font::line_foot_em(Some(&family)), 0.12),
            _ => {}
        }
        self.clipped();
        // One place for each character (a character may be two units of the text). A character
        // that takes no width belongs to the one before it, which ends where it does (the mark
        // of a half-width kana, say): it follows that one without a place of its own
        let begins = |unit: usize| if unit == 0 { Some(0.0) } else { dx.get(unit - 1).copied() };
        let mut parts: Vec<(Vec<String>, String)> = Vec::new();
        let mut unit = 0usize;
        let mut joined = true;
        for c in shown.chars() {
            let end = unit + c.len_utf16();
            let own = unit == 0 || begins(end).is_none() || begins(end) != begins(unit);
            match begins(unit).filter(|_| own) {
                Some(off) => {
                    if joined {
                        parts.push(Default::default());
                    }
                    if let Some(p) = parts.last_mut() {
                        p.0.push(format!("{:.1}", x + off * sx));
                        p.1.push(c);
                    }
                }
                None => {
                    if let Some(p) = parts.last_mut() {
                        p.1.push(c);
                    }
                }
            }
            joined = !own;
            unit = end;
        }
        let _ = write!(self.svg, r#"<text xml:space="preserve" y="{y:.1}" font-family="{}" font-size="{size:.1}" fill="{}""#, escape(&family), self.st.text);
        if f.face.bold {
            self.svg.push_str(r#" font-weight="bold""#);
        }
        if f.face.italic {
            self.svg.push_str(r#" font-style="italic""#);
        }
        if f.underline || f.strike {
            let _ = write!(self.svg, r#" text-decoration="{}{}""#, if f.underline { "underline " } else { "" }, if f.strike { "line-through" } else { "" });
        }
        if f.turn != 0.0 {
            let (x, y) = self.st.map.at(at);
            let _ = write!(self.svg, r#" transform="rotate({:.1} {x:.1} {y:.1})""#, -f.turn / 10.0);
        }
        self.svg.push('>');
        for (xs, text) in parts {
            let _ = write!(self.svg, r#"<tspan x="{}">{}</tspan>"#, xs.join(" "), escape(&text));
        }
        self.svg.push_str("</text>");
    }

    fn cut(&mut self, by: [f64; 4]) {
        let all = [f64::MIN, f64::MIN, f64::MAX, f64::MAX];
        let boxes = self.st.clip.take().unwrap_or_else(|| vec![all]);
        let cut = boxes.iter().map(|b| [b[0].max(by[0]), b[1].max(by[1]), b[2].min(by[2]), b[3].min(by[3])]);
        self.st.clip = Some(cut.filter(|b| b[0] < b[2] && b[1] < b[3]).collect());
    }

    fn mapped(&self, b: [f64; 4]) -> [f64; 4] {
        let ((x0, y0), (x1, y1)) = (self.st.map.at((b[0], b[1])), self.st.map.at((b[2], b[3])));
        [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
    }

    /// One action. `None` when it ends before its fields do
    fn action(&mut self, kind: u16, version: u16, r: &mut Rd) -> Option<()> {
        match kind {
            // A line and a rectangle
            102 => {
                let points = vec![r.point()?, r.point()?];
                let pen = if version >= 2 { pen(r) } else { None };
                self.path(&[Poly { points, ..Default::default() }], false, pen, false, 1.0);
            }
            103 => {
                let ((l, t), (e, b)) = (r.point()?, r.point()?);
                self.path(&[Poly { points: vec![(l, t), (e, t), (e, b), (l, b)], ..Default::default() }], true, None, true, 1.0);
            }
            109 => {
                let mut p = Poly { points: r.points()?, ..Default::default() };
                let pen = if version >= 2 { pen(r) } else { None };
                if version >= 3 && r.u8()? != 0 {
                    p = r.curved()?;
                }
                self.path(&[p], false, pen, false, 1.0);
            }
            110 => {
                let mut p = Poly { points: r.points()?, ..Default::default() };
                if version >= 2 && r.u8()? != 0 {
                    p = r.curved()?;
                }
                self.path(&[p], true, None, true, 1.0);
            }
            // Polygons drawn as one, and the same with a share of transparency
            111 | 142 => {
                let n = r.u16()?;
                let mut polys = Vec::new();
                for _ in 0..n {
                    polys.push(Poly { points: r.points()?, ..Default::default() });
                }
                let clear = if kind == 142 { r.u16()?.min(100) as f64 / 100.0 } else { 0.0 };
                if version >= 2 {
                    // Those with curves come again
                    for _ in 0..r.u16()? {
                        let i = r.u16()? as usize;
                        let p = r.curved()?;
                        *polys.get_mut(i)? = p;
                    }
                }
                self.path(&polys, true, None, true, 1.0 - clear);
            }
            113 => {
                let at = r.point()?;
                let rest = r.take(r.b.len() - r.at)?;
                let (text, dx) = text_array(rest, version, true).or_else(|| text_array(rest, version, false))?;
                self.text(at, &text, &dx);
            }
            129 => {
                let ((l, t), (e, b)) = (r.point()?, r.point()?);
                self.cut(self.mapped([l, t, e + 1.0, b + 1.0]));
            }
            130 => {
                let g = region(r)?;
                let clips = r.u8()? != 0;
                self.st.clip = g.filter(|_| clips).map(|v| v.into_iter().map(|b| self.mapped(b)).collect());
            }
            132 => self.st.line = color_or_none(r)?,
            133 => self.st.fill = color_or_none(r)?,
            134 => self.st.text = color(r.u32()?),
            136 => self.st.align = r.u16()?,
            137 => self.st.map = map_mode(r, self.st.map)?,
            138 => self.st.font = font(r)?,
            139 => {
                let what = r.u16()?;
                self.saved.push((what, self.st.clone()));
            }
            140 => {
                if let Some((what, old)) = self.saved.pop() {
                    let has = |bit: u16| what & bit != 0;
                    let now = std::mem::replace(&mut self.st, old);
                    // What was not saved stays as it is now
                    let st = &mut self.st;
                    if !has(0x0001) {
                        st.line = now.line;
                    }
                    if !has(0x0002) {
                        st.fill = now.fill;
                    }
                    if !has(0x0004) {
                        st.font = now.font;
                    }
                    if !has(0x0008) {
                        st.text = now.text;
                    }
                    if !has(0x0010) {
                        st.map = now.map;
                    }
                    if !has(0x0020) {
                        st.clip = now.clip;
                    }
                    if !has(0x0100) {
                        st.align = now.align;
                    }
                }
            }
            _ => {}
        }
        Some(())
    }
}

fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

/// The fonts a picture asks for
pub fn faces(data: &[u8]) -> BTreeSet<Face> {
    let mut all = BTreeSet::new();
    to_svg(data, &mut |f: &Face| {
        all.insert(f.clone());
        f.name.clone()
    });
    all
}

/// The picture as SVG; a unit is a hundredth of a millimetre. `family` gives the name the SVG
/// calls a font by. `None` when the bytes are no such picture, or a compressed one
pub fn to_svg(data: &[u8], family: &mut dyn FnMut(&Face) -> String) -> Option<String> {
    let mut r = Rd::new(data);
    if !is_svm(data) {
        return None;
    }
    r.take(6)?;
    let (_, mut head) = r.part()?;
    // (how the bitmaps in it are packed, which are not read)
    head.u32()?;
    let map = map_mode(&mut head, Map { scale: (1.0, 1.0), shift: (0.0, 0.0) })?;
    let (w, h) = head.point()?;
    let n = head.u32()?;
    let (w, h) = (w * map.scale.0, h * map.scale.1);
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let font = Font { face: Face::default(), size: 423.0, underline: false, strike: false, turn: 0.0 };
    let st = State { line: Some("#000000".into()), fill: Some("#ffffff".into()), text: "#000000".into(), font, align: 0, map, clip: None };
    let mut out = Out { svg: String::new(), st, saved: Vec::new(), clips: 0, open: None, faces: family };
    for _ in 0..n {
        let Some(kind) = r.u16() else { break };
        let Some((version, mut body)) = r.part() else { break };
        out.action(kind, version, &mut body);
    }
    if out.open.is_some() {
        out.svg.push_str("</g>");
    }
    Some(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}">{}</svg>"#, out.svg))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le32(v: &[i32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }
    fn le16(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }
    fn part(version: u16, body: &[u8]) -> Vec<u8> {
        [le16(&[version]), le32(&[body.len() as i32]), body.to_vec()].concat()
    }
    fn mapping(unit: u16) -> Vec<u8> {
        part(1, &[le16(&[unit]), le32(&[0, 0, 1, 1, 1, 1]), vec![1]].concat())
    }
    /// A picture of 40 x 20mm of these actions (kind, version, body)
    fn picture(actions: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let head = [le32(&[0]), mapping(0), le32(&[4000, 2000, actions.len() as i32])].concat();
        let mut b = [b"VCLMTF".to_vec(), part(1, &head)].concat();
        for (kind, version, body) in actions {
            b.extend(le16(&[*kind]));
            b.extend(part(*version, body));
        }
        b
    }
    fn svg(actions: &[(u16, u16, Vec<u8>)]) -> String {
        to_svg(&picture(actions), &mut |f| f.name.clone()).expect("read")
    }
    fn color(rgb: [u8; 3], on: bool) -> Vec<u8> {
        vec![rgb[2], rgb[1], rgb[0], 0, on as u8]
    }

    /// The way the bitmaps of a picture are packed does not keep its shapes from being read
    #[test]
    fn a_picture_with_packed_bitmaps_is_read() {
        let mut p = picture(&[(109, 1, le32(&[0, 0, 100, 100]))]);
        // (the first number after the mark, the version and the length of the head)
        p[12] = 1;
        assert!(to_svg(&p, &mut |f| f.name.clone()).is_some_and(|s| s.contains("<svg")));
    }

    #[test]
    fn shapes_take_the_colours_of_the_moment() {
        let square = [le16(&[1, 4]), le32(&[0, 0, 100, 0, 100, 100, 0, 100])].concat();
        let s = svg(&[
            (139, 1, le16(&[0xffff])),
            (132, 1, color([0, 0, 0], false)),
            (133, 1, color([255, 128, 0], true)),
            (111, 1, square.clone()),
            (140, 1, vec![]),
            // an action that is not known is passed over
            (999, 1, vec![1, 2, 3]),
            (111, 1, square),
        ]);
        assert!(s.contains(r##"width="4000" height="2000""##), "{s}");
        assert!(s.contains(r##"d="M0.0 0.0L100.0 0.0L100.0 100.0L0.0 100.0Z" fill-rule="evenodd" fill="#ff8000"/>"##), "{s}");
        // what was saved comes back
        assert!(s.contains(r##"fill="#ffffff" stroke="#000000""##), "{s}");
    }

    #[test]
    fn curves_and_dashes_are_read() {
        let line = part(5, &[le16(&[2]), le32(&[26]), le16(&[1]), le32(&[18]), le16(&[0]), le32(&[0, 35]), le16(&[4, 0]), vec![0; 32]].concat());
        let points = [le16(&[4]), le32(&[0, 0, 10, 0, 20, 10, 20, 20])].concat();
        let curve = part(1, &[points.clone(), vec![1, 0, 2, 2, 0]].concat());
        let s = svg(&[(109, 3, [points, line, vec![1], curve].concat())]);
        assert!(s.contains("M0.0 0.0C10.0 0.0 20.0 10.0 20.0 20.0"), "{s}");
        assert!(s.contains(r#"stroke-width="26.0" stroke-dasharray="18.0 35.0""#), "{s}");
    }

    #[test]
    fn text_is_read_in_both_forms_and_a_mark_stays_with_its_letter() {
        let wide: Vec<u16> = "ｸﾞ<".encode_utf16().collect();
        let tail = |n: u16, dx: &[i32], text: &[u16]| [le16(&[0, n]), le32(&[n as i32]), le32(dx), le16(&[n]), le16(text), le32(&[0]), vec![0]].concat();
        let a = [le32(&[50, 60, 3]), le16(&wide), tail(3, &[30, 30, 45], &wide)].concat();
        let b = [le32(&[70, 80]), le16(&[2]), b"0 ".to_vec(), tail(2, &[20, 30], &[0x30, 0x20])].concat();
        let s = svg(&[(136, 1, le16(&[1])), (113, 4, a), (113, 4, b)]);
        assert!(s.contains(r#"y="60.0""#) && s.contains(r#"<tspan x="50.0">ｸﾞ</tspan><tspan x="80.0">&lt;</tspan>"#), "{s}");
        assert!(s.contains(r#"<tspan x="70.0 90.0">0 </tspan>"#), "{s}");
    }

    #[test]
    fn a_region_and_a_box_cut_what_follows() {
        let region = [part(2, &[le16(&[2, 2, 0]), le32(&[0, 999]), le16(&[1]), le32(&[0, 1999]), le16(&[2]), vec![0]].concat()), vec![1]].concat();
        let line = le32(&[0, 0, 10, 10]);
        let s = svg(&[(130, 1, region), (129, 1, le32(&[500, 0, 3999, 499])), (102, 1, line)]);
        assert!(s.contains("M500.0 0.0H2000.0V500.0H500.0Z"), "{s}");
        assert!(s.contains(r#"<g clip-path="url(#c1)"><path"#) && s.ends_with("</g></svg>"), "{s}");
    }

    #[test]
    fn a_cut_or_damaged_picture_does_no_harm() {
        let whole = picture(&[(102, 1, le32(&[0, 0, 10, 10])), (111, 2, le16(&[1, 9]))]);
        for n in 0..whole.len() {
            to_svg(&whole[..n], &mut |f| f.name.clone());
        }
        assert!(to_svg(&whole, &mut |f| f.name.clone()).is_some());
        assert!(to_svg(b"VCLMTF", &mut |f| f.name.clone()).is_none());
        assert!(!is_svm(b"PK"));
    }
}

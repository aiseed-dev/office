//! **Shapes in a Markdown document.** Markdown has no shape, so a shape of the document is saved
//! as an SVG file next to the `.md` (`images/<name>.svg`) and the Markdown holds the picture line
//! `![description](images/<name>.svg)`. The SVG carries the definition of the shape in a
//! `<metadata>` element, so that opening the Markdown again turns the picture back into a shape
//! that can be edited. An SVG without that element stays a picture.
//!
//! In the model the picture line of a shape is a paragraph kept in [`Document::hidden_sections`]
//! (display [`MARK`]), so that it takes no room in the layout and still keeps the place of the
//! line in the source. [`adopt`] makes shapes of the pictures when a file is opened. [`sync`]
//! links the new shapes before the file is saved, and the Markdown writer puts the kept
//! paragraphs back in their place ([`merged`]).
//!
//! The metadata is one JSON object in `<shape xmlns="NS">`, written in a fixed order, so that the
//! same shape always makes the same text.

use crate::doc::{Block, Document, DocShape, HiddenSection, Paragraph};
use book::{HAlign, PathPoint, SheetShape, TextAnchor, TextFmt};

/// The `display` of a hidden section that holds the picture line of a shape
pub const MARK: &str = "md-shape";
/// The namespace of the metadata element
pub const NS: &str = "https://aiseed.dev/office/shape/1";
/// Pixels per millimetre of the SVG (CSS: 96 pixels to the inch)
const PX_PER_MM: f32 = 96.0 / 25.4;
/// The biggest SVG file that is read as a shape
pub const MAX_SVG_BYTES: u64 = 2_000_000;

impl HiddenSection {
    /// Whether this section holds the picture line of a shape of a Markdown document (the
    /// writers of docx and odt leave it out)
    pub fn is_md_shape(&self) -> bool {
        self.display == MARK
    }
}

// ---------------------------------------------------------------------------------------------
// The metadata
// ---------------------------------------------------------------------------------------------

fn esc_json(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn opt_str(v: &Option<String>, out: &mut String) {
    match v {
        Some(s) => esc_json(s, out),
        None => out.push_str("null"),
    }
}

fn halign_name(a: HAlign) -> &'static str {
    match a {
        HAlign::Left => "left",
        HAlign::Center => "center",
        HAlign::Right => "right",
        HAlign::Justify => "justify",
        _ => "general",
    }
}

fn halign_of(s: &str) -> HAlign {
    match s {
        "left" => HAlign::Left,
        "center" => HAlign::Center,
        "right" => HAlign::Right,
        "justify" => HAlign::Justify,
        _ => HAlign::General,
    }
}

/// The definition of the shape as JSON: what is stored in the SVG, and what two shapes are
/// compared by (the file of a shape that did not change is not written again)
pub fn meta_json(sp: &DocShape) -> String {
    let l = &sp.look;
    let t = &l.text_fmt;
    let mut s = String::new();
    s.push_str("{\"v\":1,\"kind\":");
    esc_json(&l.kind, &mut s);
    s.push_str(&format!(",\"page\":{},\"x\":{},\"y\":{},\"w\":{},\"h\":{}", sp.page, sp.x_mm, sp.y_mm, sp.w_mm, sp.h_mm));
    s.push_str(",\"fill\":");
    opt_str(&l.fill, &mut s);
    s.push_str(",\"line\":");
    opt_str(&l.line, &mut s);
    s.push_str(&format!(",\"line_w\":{}", l.line_w));
    s.push_str(",\"dash\":");
    opt_str(&l.dash, &mut s);
    if l.ends.iter().any(Option::is_some) {
        s.push_str(",\"ends\":");
        esc_json(&book::ends::to_text(&l.ends), &mut s);
    }
    s.push_str(&format!(",\"alpha\":{}", l.alpha));
    match l.line_alpha {
        Some(a) => s.push_str(&format!(",\"line_alpha\":{a}")),
        None => s.push_str(",\"line_alpha\":null"),
    }
    s.push_str(&format!(",\"rot\":{},\"flip_h\":{},\"flip_v\":{},\"shadow\":{},\"group\":{}", l.rot, l.flip_h, l.flip_v, l.shadow, l.group));
    s.push_str(",\"adj\":[");
    for (i, (k, v)) in l.adj.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push('[');
        esc_json(k, &mut s);
        s.push_str(&format!(",{v}]"));
    }
    s.push_str("],\"points\":[");
    for (i, p) in l.points.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("[{},{},{}", p.at.0, p.at.1, p.start));
        for c in [p.c_in, p.c_out] {
            match c {
                Some((x, y)) => s.push_str(&format!(",[{x},{y}]")),
                None => s.push_str(",null"),
            }
        }
        s.push(']');
    }
    s.push_str("],\"text\":");
    opt_str(&l.text, &mut s);
    s.push_str(",\"text_fmt\":{\"align\":");
    esc_json(halign_name(t.align), &mut s);
    s.push_str(",\"anchor\":");
    esc_json(
        match t.anchor {
            TextAnchor::Top => "top",
            TextAnchor::Middle => "middle",
            TextAnchor::Bottom => "bottom",
        },
        &mut s,
    );
    s.push_str(&format!(",\"vertical\":{},\"upright\":{},\"bold\":{}", t.vertical, t.upright, t.bold));
    match t.size_pt {
        Some(v) => s.push_str(&format!(",\"size_pt\":{v}")),
        None => s.push_str(",\"size_pt\":null"),
    }
    s.push_str(",\"font\":");
    opt_str(&t.font, &mut s);
    s.push_str(",\"color\":");
    opt_str(&t.color, &mut s);
    s.push_str(&format!(",\"ins\":[{},{},{},{}]}}}}", t.ins_mm.0, t.ins_mm.1, t.ins_mm.2, t.ins_mm.3));
    s
}

/// A JSON value (only what the metadata uses). Numbers keep their text so that a decimal reads
/// back to the same `f32`
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

struct JsonReader<'a> {
    s: &'a [u8],
    at: usize,
    depth: usize,
}

impl<'a> JsonReader<'a> {
    fn ws(&mut self) {
        while self.at < self.s.len() && self.s[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        self.ws();
        (self.s.get(self.at) == Some(&c)).then(|| self.at += 1)
    }

    fn word(&mut self, w: &str) -> Option<()> {
        self.s[self.at..].starts_with(w.as_bytes()).then(|| self.at += w.len())
    }

    fn string(&mut self) -> Option<String> {
        self.eat(b'"')?;
        let mut out = Vec::new();
        loop {
            let c = *self.s.get(self.at)?;
            self.at += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = *self.s.get(self.at)?;
                    self.at += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let h = std::str::from_utf8(self.s.get(self.at..self.at + 4)?).ok()?;
                            self.at += 4;
                            let ch = char::from_u32(u32::from_str_radix(h, 16).ok()?).unwrap_or('\u{fffd}');
                            let mut b = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                        }
                        other => out.push(other),
                    }
                }
                c => out.push(c),
            }
        }
        String::from_utf8(out).ok()
    }

    fn value(&mut self) -> Option<Json> {
        self.ws();
        self.depth += 1;
        if self.depth > 16 {
            return None;
        }
        let v = match *self.s.get(self.at)? {
            b'n' => self.word("null").map(|_| Json::Null),
            b't' => self.word("true").map(|_| Json::Bool(true)),
            b'f' => self.word("false").map(|_| Json::Bool(false)),
            b'"' => self.string().map(Json::Str),
            b'[' => {
                self.at += 1;
                let mut v = Vec::new();
                self.ws();
                if self.s.get(self.at) == Some(&b']') {
                    self.at += 1;
                } else {
                    loop {
                        v.push(self.value()?);
                        self.ws();
                        match *self.s.get(self.at)? {
                            b',' => self.at += 1,
                            b']' => {
                                self.at += 1;
                                break;
                            }
                            _ => return None,
                        }
                    }
                }
                Some(Json::Arr(v))
            }
            b'{' => {
                self.at += 1;
                let mut v = Vec::new();
                self.ws();
                if self.s.get(self.at) == Some(&b'}') {
                    self.at += 1;
                } else {
                    loop {
                        self.ws();
                        let k = self.string()?;
                        self.eat(b':')?;
                        v.push((k, self.value()?));
                        self.ws();
                        match *self.s.get(self.at)? {
                            b',' => self.at += 1,
                            b'}' => {
                                self.at += 1;
                                break;
                            }
                            _ => return None,
                        }
                    }
                }
                Some(Json::Obj(v))
            }
            b'-' | b'0'..=b'9' => {
                let from = self.at;
                while self.at < self.s.len() && matches!(self.s[self.at], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.at += 1;
                }
                Some(Json::Num(String::from_utf8_lossy(&self.s[from..self.at]).into_owned()))
            }
            _ => None,
        };
        self.depth -= 1;
        v
    }
}

impl Json {
    fn get(&self, k: &str) -> Option<&Json> {
        match self {
            Json::Obj(v) => v.iter().find(|(n, _)| n == k).map(|(_, v)| v),
            _ => None,
        }
    }
    fn f(&self) -> Option<f32> {
        match self {
            Json::Num(s) => s.parse::<f32>().ok().filter(|v| v.is_finite()),
            _ => None,
        }
    }
    fn s(&self) -> Option<String> {
        match self {
            Json::Str(s) => Some(s.clone()),
            _ => None,
        }
    }
    fn b(&self) -> bool {
        matches!(self, Json::Bool(true))
    }
    fn arr(&self) -> &[Json] {
        match self {
            Json::Arr(v) => v,
            _ => &[],
        }
    }
}

/// A colour as the model holds it: six hexadecimal digits (anything else is dropped)
fn colour(j: Option<&Json>) -> Option<String> {
    let s = j?.s()?;
    (s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit())).then_some(s)
}

fn pair(j: &Json) -> Option<(f32, f32)> {
    match j.arr() {
        [x, y] => Some((x.f()?, y.f()?)),
        _ => None,
    }
}

/// The shape a metadata text defines. Sizes and counts are kept inside sane limits, because the
/// file may come from anywhere
fn shape_of_json(text: &str) -> Option<DocShape> {
    let mut r = JsonReader { s: text.as_bytes(), at: 0, depth: 0 };
    let j = r.value()?;
    if j.get("v")?.f()? as i32 != 1 {
        return None;
    }
    let num = |k: &str, lo: f32, hi: f32| j.get(k).and_then(Json::f).map(|v| v.clamp(lo, hi));
    let kind = j.get("kind")?.s()?;
    if kind.is_empty() || kind.len() > 64 {
        return None;
    }
    let mut look = SheetShape { kind, ..Default::default() };
    look.fill = colour(j.get("fill"));
    look.line = colour(j.get("line"));
    look.line_w = num("line_w", 0.0, 100.0).unwrap_or(1.5);
    look.dash = j.get("dash").and_then(Json::s).filter(|d| d.len() <= 32);
    look.ends = j.get("ends").and_then(Json::s).map(|e| book::ends::from_text(&e)).unwrap_or_default();
    look.alpha = num("alpha", 0.0, 1.0).unwrap_or(1.0);
    look.line_alpha = j.get("line_alpha").and_then(Json::f).map(|v| v.clamp(0.0, 1.0));
    look.rot = num("rot", -3600.0, 3600.0).unwrap_or(0.0);
    look.flip_h = j.get("flip_h").is_some_and(Json::b);
    look.flip_v = j.get("flip_v").is_some_and(Json::b);
    look.shadow = j.get("shadow").is_some_and(Json::b);
    look.group = num("group", 0.0, 1.0e6).unwrap_or(0.0) as u32;
    if let Some(a) = j.get("adj") {
        for p in a.arr().iter().take(16) {
            if let [k, v] = p.arr() {
                if let (Some(k), Some(v)) = (k.s(), v.f()) {
                    look.adj.push((k, v));
                }
            }
        }
    }
    if let Some(a) = j.get("points") {
        for p in a.arr().iter().take(10_000) {
            let p = p.arr();
            if p.len() != 5 {
                continue;
            }
            let (Some(x), Some(y)) = (p[0].f(), p[1].f()) else { continue };
            look.points.push(PathPoint { at: (x, y), start: p[2].b(), c_in: pair(&p[3]), c_out: pair(&p[4]) });
        }
    }
    look.text = j.get("text").and_then(Json::s).filter(|t| t.len() <= 100_000);
    if let Some(t) = j.get("text_fmt") {
        let mut f = TextFmt::default();
        f.align = halign_of(&t.get("align").and_then(Json::s).unwrap_or_default());
        f.anchor = match t.get("anchor").and_then(Json::s).as_deref() {
            Some("middle") => TextAnchor::Middle,
            Some("bottom") => TextAnchor::Bottom,
            _ => TextAnchor::Top,
        };
        f.vertical = t.get("vertical").is_some_and(Json::b);
        f.upright = t.get("upright").is_some_and(Json::b);
        f.bold = t.get("bold").is_some_and(Json::b);
        f.size_pt = t.get("size_pt").and_then(Json::f).map(|v| v.clamp(1.0, 1000.0));
        f.font = t.get("font").and_then(Json::s).filter(|n| n.len() <= 128);
        f.color = colour(t.get("color"));
        if let [a, b, c, d] = t.get("ins").map(Json::arr).unwrap_or(&[]) {
            if let (Some(a), Some(b), Some(c), Some(d)) = (a.f(), b.f(), c.f(), d.f()) {
                f.ins_mm = (a.clamp(0.0, 200.0), b.clamp(0.0, 200.0), c.clamp(0.0, 200.0), d.clamp(0.0, 200.0));
            }
        }
        look.text_fmt = f;
    }
    let (w_mm, h_mm) = (num("w", 0.0, 5000.0)?, num("h", 0.0, 5000.0)?);
    Some(DocShape {
        page: num("page", 0.0, 100_000.0).unwrap_or(0.0) as usize,
        x_mm: num("x", -5000.0, 5000.0)?,
        y_mm: num("y", -5000.0, 5000.0)?,
        w_mm,
        h_mm,
        look,
        z: 0, boxed: None })
}

// ---------------------------------------------------------------------------------------------
// The SVG
// ---------------------------------------------------------------------------------------------

fn esc_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The faces a browser may use for text of a shape. The shape's own face comes first
const FACES: &str = "'Noto Sans CJK JP','Noto Sans JP','Hiragino Sans','Yu Gothic','Meiryo',sans-serif";

/// The width of a character as a fraction of the font size (a full-width character is 1)
fn char_em(c: char) -> f32 {
    if c.is_ascii() {
        if c == ' ' {
            0.3
        } else if c.is_ascii_uppercase() || c.is_ascii_digit() {
            0.62
        } else {
            0.55
        }
    } else if ('\u{ff61}'..='\u{ff9f}').contains(&c) {
        0.5
    } else {
        1.0
    }
}

/// The lines of the text after it is broken to `width` (px)
fn wrap(text: &str, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        let mut w = 0.0;
        for c in para.chars() {
            let cw = char_em(c) * size;
            if w + cw > width && !cur.is_empty() && c != ' ' {
                lines.push(std::mem::take(&mut cur));
                w = 0.0;
            }
            cur.push(c);
            w += cw;
        }
        lines.push(cur);
    }
    lines
}

/// The `<text>` elements of the shape's text, inside the canvas of `to_svg` (`pad` px around the
/// box). The text stays text, with a list of faces, so that it stays small and can be selected
fn text_svg(look: &SheetShape, w: f32, h: f32, pad: f32) -> String {
    let Some(text) = look.text.as_deref().filter(|t| !t.trim().is_empty()) else { return String::new() };
    let t = &look.text_fmt;
    let size = t.size_pt.unwrap_or(11.0) * 96.0 / 72.0;
    let (il, ir, it, ib) = (t.ins_mm.0 * PX_PER_MM, t.ins_mm.1 * PX_PER_MM, t.ins_mm.2 * PX_PER_MM, t.ins_mm.3 * PX_PER_MM);
    let fill = t.color.as_deref().map(|c| format!("#{c}")).unwrap_or_else(|| "#000000".into());
    let face = match t.font.as_deref() {
        Some(f) => format!("{},{FACES}", esc_xml(&format!("'{}'", f.replace('\'', "")))),
        None => FACES.to_string(),
    };
    let weight = if t.bold { " font-weight=\"bold\"" } else { "" };
    // The text turns with the shape (a flip does not turn the letters)
    let mut tf = format!("translate({:.2} {:.2})", pad + w / 2.0, pad + h / 2.0);
    if look.rot.rem_euclid(360.0) != 0.0 {
        tf.push_str(&format!(" rotate({:.2})", look.rot));
    }
    tf.push_str(&format!(" translate({:.2} {:.2})", -w / 2.0, -h / 2.0));
    let mut s = format!("<g transform=\"{tf}\" font-family=\"{face}\" font-size=\"{size:.2}\" fill=\"{fill}\"{weight} xml:space=\"preserve\">");
    if t.vertical || t.upright {
        // Vertical text: one column, from the top right
        let x = w - ir - size / 2.0;
        s.push_str(&format!(
            "<text x=\"{x:.2}\" y=\"{:.2}\" writing-mode=\"vertical-rl\" text-orientation=\"upright\" text-anchor=\"start\">{}</text>",
            it,
            esc_xml(&text.replace('\n', " "))
        ));
    } else {
        let pitch = t.line_pt.map(|p| p * 96.0 / 72.0).unwrap_or(size * 1.35);
        let avail = (w - il - ir).max(size);
        let lines = wrap(text, size, avail);
        let block = pitch * lines.len() as f32;
        let top = match t.anchor {
            TextAnchor::Top => it,
            TextAnchor::Middle => it + ((h - it - ib) - block) / 2.0,
            TextAnchor::Bottom => h - ib - block,
        };
        let (x, anchor) = match t.align {
            HAlign::Center => (il + avail / 2.0, "middle"),
            HAlign::Right => (il + avail, "end"),
            _ => (il, "start"),
        };
        for (i, line) in lines.iter().enumerate() {
            s.push_str(&format!(
                "<text x=\"{x:.2}\" y=\"{:.2}\" text-anchor=\"{anchor}\">{}</text>",
                top + pitch * i as f32 + (pitch - size) / 2.0 + size * 0.85,
                esc_xml(line)
            ));
        }
    }
    s.push_str("</g>");
    s
}

/// The SVG file of the shape: the drawing the editor shows, the text as text, and the
/// definition in `<metadata>`. It refers to no other file
pub fn svg_of(sp: &DocShape) -> String {
    let mut look = sp.look.clone();
    look.width_px = sp.w_mm * PX_PER_MM;
    look.height_px = sp.h_mm * PX_PER_MM;
    // The text is drawn here as text, not by the shape
    look.text = None;
    let pad = look.pad();
    let svg = look.to_svg();
    let (w, h) = (look.width_px.max(4.0), look.height_px.max(4.0));
    let meta = format!("<metadata><shape xmlns=\"{NS}\">{}</shape></metadata>", esc_xml(&meta_json(sp)).replace("&quot;", "\""));
    let text = text_svg(&sp.look, w, h, pad);
    let open = svg.find('>').map_or(0, |i| i + 1);
    let close = svg.rfind("</svg>").unwrap_or(svg.len());
    format!("{}{}{}{}</svg>\n", &svg[..open], meta, &svg[open..close], text)
}

/// The definition in an SVG file, as JSON text. `None` when the file has none (a picture)
fn metadata_of(svg: &str) -> Option<String> {
    use quick_xml::events::Event;
    if !svg.contains(NS) {
        return None;
    }
    let mut r = quick_xml::Reader::from_str(svg);
    let mut inside = false;
    let mut depth = 0u32;
    loop {
        match r.read_event().ok()? {
            Event::Start(e) => {
                depth += 1;
                if depth > 64 {
                    return None;
                }
                if e.local_name().as_ref() == b"shape" {
                    inside = e.attributes().flatten().any(|a| a.key.as_ref() == b"xmlns" && a.value.as_ref() == NS.as_bytes());
                }
            }
            Event::Text(t) if inside => return t.unescape().ok().map(|c| c.into_owned()),
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                inside = false;
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// The shape an SVG file defines, or `None` when the file is an ordinary picture
pub fn shape_of_svg(svg: &str) -> Option<DocShape> {
    shape_of_json(&metadata_of(svg)?)
}

/// Whether the file `existing` already holds the shape `sp`: then the file is left as it is
pub fn holds(existing: &str, sp: &DocShape) -> bool {
    match shape_of_svg(existing) {
        Some(old) => meta_json(&old) == meta_json(sp),
        None => false,
    }
}

// ---------------------------------------------------------------------------------------------
// The picture lines in the model
// ---------------------------------------------------------------------------------------------

/// The paragraph that stands for the picture line of a shape
pub fn mark_paragraph(url: &str, alt: &str) -> Paragraph {
    crate::md_doc::image_para(url, alt)
}

fn url_of_mark(p: &Paragraph) -> Option<&str> {
    p.images_new.first().or_else(|| p.images.first()).and_then(|i| i.src.as_deref())
}

/// Turns the pictures of the document whose SVG file defines a shape into shapes. `read` gives
/// the text of the SVG file at a relative path (`None` for a file that is not there or that may
/// not be read). The picture paragraph moves to a hidden section, where it keeps its place.
/// Returns how many shapes were made.
pub fn adopt(doc: &mut Document, read: &dyn Fn(&str) -> Option<String>) -> usize {
    let mut found: Vec<(usize, String, DocShape)> = Vec::new();
    for (i, b) in doc.blocks.iter().enumerate() {
        let Block::Para(p) = b else { continue };
        if !p.runs.iter().all(|r| r.text.is_empty()) {
            continue;
        }
        let Some(url) = url_of_mark(p) else { continue };
        if !url.to_ascii_lowercase().ends_with(".svg") {
            continue;
        }
        let Some(svg) = read(url) else { continue };
        let Some(mut sp) = shape_of_svg(&svg) else { continue };
        // Two pictures of the same file would be two shapes with one name
        if found.iter().any(|(_, u, _)| u == url) {
            continue;
        }
        sp.look.name = Some(url.to_string());
        found.push((i, url.to_string(), sp));
    }
    let n = found.len();
    // The line of the k-th picture stands before the block that followed it, and k blocks before
    // it are gone
    let mut marks: Vec<HiddenSection> = Vec::new();
    let mut idx: Vec<usize> = Vec::new();
    for (k, (i, url, sp)) in found.into_iter().enumerate() {
        idx.push(i);
        let Block::Para(p) = doc.blocks[i].clone() else { continue };
        marks.push(HiddenSection { at: i - k, name: url, display: MARK.to_string(), blocks: vec![Block::Para(p)], ..Default::default() });
        doc.shapes.push(sp);
    }
    // From the back: the numbers of the blocks before do not move
    for i in idx.into_iter().rev() {
        doc.blocks.remove(i);
    }
    doc.hidden_sections.extend(marks);
    n
}

/// What [`sync`] asks the caller to do: write this SVG to this relative path
pub struct ShapeFile {
    pub url: String,
    pub svg: String,
    pub shape: usize,
}

/// Links the shapes of the document to picture lines before a save. A shape that has none (a new
/// one, or a copy that took the name of another) gets a file name made from `stem` and a number
/// that no other shape and no existing file (`taken`) uses, and a picture line in a hidden
/// section at `place(shape number)` (the block it stands before). Returns the SVG file of every shape.
pub fn sync(doc: &mut Document, stem: &str, taken: &dyn Fn(&str) -> bool, place: &dyn Fn(usize) -> usize) -> Vec<ShapeFile> {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut files = Vec::new();
    for i in 0..doc.shapes.len() {
        let linked = doc.shapes[i]
            .look
            .name
            .clone()
            .filter(|n| !used.contains(n) && doc.hidden_sections.iter().any(|h| h.is_md_shape() && &h.name == n));
        let url = match linked {
            Some(u) => u,
            None => {
                let mut n = 1;
                let url = loop {
                    let u = format!("images/{stem}-図形{n}.svg");
                    let in_use = used.contains(&u) || taken(&u) || doc.hidden_sections.iter().any(|h| h.is_md_shape() && h.name == u);
                    if !in_use {
                        break u;
                    }
                    n += 1;
                };
                let at = place(i).min(doc.blocks.len());
                let alt = alt_of(&doc.shapes[i]);
                doc.shapes[i].look.name = Some(url.clone());
                doc.hidden_sections.push(HiddenSection {
                    at,
                    name: url.clone(),
                    display: MARK.to_string(),
                    blocks: vec![Block::Para(mark_paragraph(&url, &alt))],
                    ..Default::default()
                });
                url
            }
        };
        used.insert(url.clone());
        files.push(ShapeFile { url, svg: svg_of(&doc.shapes[i]), shape: i });
    }
    files
}

/// The description of a shape in the picture line: its first line of text, or its kind
fn alt_of(sp: &DocShape) -> String {
    let t = sp.look.text.as_deref().and_then(|t| t.lines().map(str::trim).find(|l| !l.is_empty())).unwrap_or("");
    let alt: String = if t.is_empty() { "図形".to_string() } else { t.chars().take(40).collect() };
    alt.replace(['[', ']', '\\', '\n'], " ")
}

/// The document with the picture lines of its shapes back among the blocks, for the writer. A
/// line whose shape is gone is left out. A shape without a line stays in `shapes` (the writer
/// lists it as lost)
pub fn merged(doc: &Document) -> Document {
    let mut out = doc.clone();
    let live = |h: &HiddenSection| doc.shapes.iter().any(|s| s.look.name.as_deref() == Some(h.name.as_str()));
    let mut marks: Vec<&HiddenSection> = doc.hidden_sections.iter().filter(|h| h.is_md_shape() && live(h)).collect();
    marks.sort_by_key(|h| h.at);
    let mut blocks = Vec::with_capacity(doc.blocks.len() + marks.len());
    let mut k = 0;
    for j in 0..=doc.blocks.len() {
        while k < marks.len() && marks[k].at <= j {
            blocks.extend(marks[k].blocks.iter().cloned());
            k += 1;
        }
        if let Some(b) = doc.blocks.get(j) {
            blocks.push(b.clone());
        }
    }
    out.blocks = blocks;
    out.hidden_sections.retain(|h| !h.is_md_shape());
    out.shapes.retain(|s| !doc.hidden_sections.iter().any(|h| h.is_md_shape() && Some(h.name.as_str()) == s.look.name.as_deref()));
    out
}

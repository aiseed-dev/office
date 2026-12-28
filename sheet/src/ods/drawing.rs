//! Comments, pictures and shapes in an ods.
//!
//! In a LibreOffice ods these sit inside the cell they are anchored to
//! (`table:table-cell` holds an `office:annotation`, a `draw:frame` with a
//! `draw:image`, or a `draw:custom-shape`), with `svg:x` / `svg:y` measured
//! from that cell's corner. Ones anchored to the page sit in `table:shapes`
//! with positions from the sheet's corner. A shape's colours and lines are
//! in a graphic style (`gr1`), on top of the default graphic style.
//!
//! The model counts positions in pixels at 96 dpi, as the xlsx reader does
//! (EMU / 9525).

use std::collections::HashMap;
use std::fmt::Write as _;

use book::{CommentEntry, CommentThread, Pos, SheetImage, SheetShape};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::read::{attr, length_mm};
use crate::odf::geometry;
use crate::odf::xml::{Kid, Node};

pub(super) fn mm_to_px(mm: f32) -> f32 {
    mm * 96.0 / 25.4
}

pub(super) fn px_to_mm(px: f32) -> f32 {
    px * 25.4 / 96.0
}

/// The look of a shape from its graphic style. None = not set here
#[derive(Debug, Clone, Default)]
struct GProps {
    parent: Option<String>,
    /// Some(None) = no fill
    fill: Option<Option<String>>,
    /// Some(None) = no line
    line: Option<Option<String>>,
    line_w_pt: Option<f32>,
    /// The name of a dash (empty when it has none); Some(None) = a solid line
    dash: Option<Option<String>>,
    line_alpha: Option<f32>,
    /// The name, the width (mm) and the place of the markers at the start and the end
    marker: [Option<String>; 2],
    marker_w: [Option<f32>; 2],
    centred: [Option<bool>; 2],
    shadow: Option<bool>,
    alpha: Option<f32>,
    anchor: Option<book::TextAnchor>,
    ins: Option<(f32, f32, f32, f32)>,
}

/// The look of a shape's text: from its graphic style, a paragraph style (`P2`) or a text
/// style (`T1`)
#[derive(Debug, Clone, Default)]
struct TProps {
    align: Option<book::HAlign>,
    /// Turned (`vertical`) and upright (`upright`) vertical text
    vertical: Option<(bool, bool)>,
    line_pt: Option<f32>,
    /// The look of the letters (its text is empty)
    look: book::RichRun,
}

impl TProps {
    /// These properties, and those of `under` where nothing is said here
    fn over(&self, under: &TProps) -> TProps {
        let (a, b) = (&self.look, &under.look);
        TProps {
            align: self.align.or(under.align),
            vertical: self.vertical.or(under.vertical),
            line_pt: self.line_pt.or(under.line_pt),
            look: book::RichRun {
                text: String::new(),
                font: a.font.clone().or_else(|| b.font.clone()),
                size_pt: a.size_pt.or(b.size_pt),
                bold: a.bold.or(b.bold),
                italic: a.italic.or(b.italic),
                color: a.color.clone().or_else(|| b.color.clone()),
                vert: a.vert.or(b.vert),
                underline: a.underline.or(b.underline),
                strike: a.strike.or(b.strike),
            },
        }
    }
}

/// Graphic styles of both parts, by name
#[derive(Default)]
pub(super) struct GraphicStyles {
    default: GProps,
    styles: HashMap<String, GProps>,
    /// Paragraph and text styles, by name; the text of a graphic style is under [`GR`] and its name
    texts: HashMap<String, TProps>,
    /// `draw:stroke-dash` and `draw:marker`, by name
    defs: HashMap<String, Node>,
    /// font-face name → family
    faces: HashMap<String, String>,
}

/// Before the name of a graphic style in [`GraphicStyles::texts`]
const GR: &str = "graphic:";

impl GraphicStyles {
    pub(super) fn parse(styles_xml: &str, content_xml: &str) -> GraphicStyles {
        let mut g = GraphicStyles::default();
        for xml in [styles_xml, content_xml] {
            let mut r = Reader::from_str(xml);
            // (name, is the default style)
            let mut cur: Option<(String, bool)> = None;
            let mut props = GProps::default();
            // A paragraph or text style being read
            let mut tcur: Option<(String, TProps)> = None;
            loop {
                let ev = r.read_event();
                match ev {
                    Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                        let empty = matches!(ev, Ok(Event::Empty(_)));
                        match e.name().as_ref() {
                            b"style:default-style" if attr(e, "style:family").as_deref() == Some("graphic") => {
                                props = GProps::default();
                                cur = (!empty).then(|| (String::new(), true));
                                tcur = (!empty).then(|| (GR.to_string(), TProps::default()));
                            }
                            b"style:style" if attr(e, "style:family").as_deref() == Some("graphic") => {
                                props = GProps { parent: attr(e, "style:parent-style-name"), ..GProps::default() };
                                let name = attr(e, "style:name").unwrap_or_default();
                                if empty {
                                    g.styles.insert(name, std::mem::take(&mut props));
                                } else {
                                    tcur = Some((format!("{GR}{name}"), TProps::default()));
                                    cur = Some((name, false));
                                }
                            }
                            b"style:graphic-properties" if cur.is_some() => graphic_props(e, &mut props),
                            b"style:style" if matches!(attr(e, "style:family").as_deref(), Some("paragraph") | Some("text")) => {
                                let name = attr(e, "style:name").unwrap_or_default();
                                if !empty {
                                    tcur = Some((name, TProps::default()));
                                }
                            }
                            b"style:paragraph-properties" => {
                                if let Some((_, t)) = tcur.as_mut() {
                                    t.align = attr(e, "fo:text-align").map(|a| match a.as_str() {
                                        "center" => book::HAlign::Center,
                                        "end" | "right" => book::HAlign::Right,
                                        "justify" => book::HAlign::Justify,
                                        _ => book::HAlign::Left,
                                    });
                                    t.vertical = attr(e, "loext:writing-mode")
                                        .or_else(|| attr(e, "style:writing-mode"))
                                        .map(|m| (matches!(m.as_str(), "tb-rl90" | "bt-lr"), matches!(m.as_str(), "tb-rl" | "tb-lr" | "tb")));
                                    t.line_pt = attr(e, "fo:line-height").and_then(|v| length_mm(&v)).map(|v| v / 25.4 * 72.0);
                                }
                            }
                            b"style:text-properties" => {
                                if let Some((_, t)) = tcur.as_mut() {
                                    let t = &mut t.look;
                                    if let Some(v) = attr(e, "fo:font-size").and_then(|v| length_mm(&v)) {
                                        t.size_pt = Some((v / 25.4 * 7200.0).round() / 100.0);
                                    }
                                    if let Some(w) = attr(e, "fo:font-weight") {
                                        t.bold = Some(w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
                                    }
                                    t.italic = attr(e, "fo:font-style").map(|v| v != "normal");
                                    t.color = attr(e, "fo:color").and_then(|c| color(&c));
                                    t.underline = attr(e, "style:text-underline-style").map(|v| v != "none");
                                    t.strike = attr(e, "style:text-line-through-style").map(|v| v != "none");
                                    t.vert = attr(e, "style:text-position").map(|v| {
                                        let v = v.trim_start();
                                        if v.starts_with("super") || v.starts_with(|c: char| ('1'..='9').contains(&c)) {
                                            book::RunPosition::Superscript
                                        } else if v.starts_with("sub") || v.starts_with('-') {
                                            book::RunPosition::Subscript
                                        } else {
                                            book::RunPosition::Baseline
                                        }
                                    });
                                    t.font = attr(e, "style:font-name-asian")
                                        .or_else(|| attr(e, "style:font-name"))
                                        .or_else(|| attr(e, "style:font-family-asian"))
                                        .or_else(|| attr(e, "fo:font-family"))
                                        .map(|v| v.trim_matches(|c| c == '\'' || c == '"').to_string())
                                        .or(t.font.take());
                                }
                            }
                            tag @ (b"draw:stroke-dash" | b"draw:marker") => {
                                let node = Node {
                                    name: String::from_utf8_lossy(tag).into_owned(),
                                    attrs: attrs_of(e).into_iter().collect(),
                                    kids: Vec::new(),
                                };
                                if let Some(n) = node.attr("draw:name") {
                                    g.defs.insert(n.to_string(), node);
                                }
                            }
                            b"style:font-face" => {
                                if let (Some(n), Some(f)) = (attr(e, "style:name"), attr(e, "svg:font-family")) {
                                    g.faces.insert(n, f.trim_matches(|c| c == '\'' || c == '"').to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(Event::End(ref e)) if matches!(e.name().as_ref(), b"style:style" | b"style:default-style") => {
                        if let Some((name, t)) = tcur.take() {
                            g.texts.insert(name, t);
                        }
                        if let Some((name, is_default)) = cur.take() {
                            if is_default {
                                g.default = std::mem::take(&mut props);
                            } else {
                                g.styles.insert(name, std::mem::take(&mut props));
                            }
                        }
                    }
                    Ok(Event::Eof) | Err(_) => break,
                    _ => {}
                }
            }
        }
        g
    }

    /// The look of a style, the default and the parents applied
    fn resolve(&self, name: Option<&str>) -> GProps {
        let mut chain = Vec::new();
        let mut at = name.map(str::to_string);
        while let Some(n) = at {
            if chain.len() > 16 || chain.contains(&n) {
                break;
            }
            let Some(p) = self.styles.get(&n) else { break };
            at = p.parent.clone();
            chain.push(n);
        }
        let mut out = self.default.clone();
        for n in chain.iter().rev() {
            let p = &self.styles[n];
            macro_rules! take {
                ($f:ident) => {
                    if p.$f.is_some() {
                        out.$f = p.$f.clone();
                    }
                };
            }
            take!(fill);
            take!(line);
            take!(line_w_pt);
            take!(dash);
            take!(shadow);
            take!(alpha);
            take!(anchor);
            take!(ins);
            take!(line_alpha);
            for k in 0..2 {
                out.marker[k] = p.marker[k].clone().or(out.marker[k].take());
                out.marker_w[k] = p.marker_w[k].or(out.marker_w[k]);
                out.centred[k] = p.centred[k].or(out.centred[k]);
            }
        }
        out
    }

    /// The look of the text a graphic style gives its shape, the default and the parents applied
    fn text_of(&self, name: Option<&str>) -> TProps {
        let mut out = TProps::default();
        let mut at = name.map(str::to_string);
        for _ in 0..16 {
            let Some(n) = at else { break };
            if let Some(t) = self.texts.get(&format!("{GR}{n}")) {
                out = out.over(t);
            }
            at = self.styles.get(&n).and_then(|p| p.parent.clone());
        }
        match self.texts.get(GR) {
            Some(t) => out.over(t),
            None => out,
        }
    }

    fn text(&self, name: Option<&str>) -> TProps {
        name.and_then(|n| self.texts.get(n)).cloned().unwrap_or_default()
    }
}

fn color(v: &str) -> Option<String> {
    let h = v.trim().strip_prefix('#')?;
    (h.len() == 6).then(|| h.to_ascii_uppercase())
}

fn graphic_props(e: &BytesStart, p: &mut GProps) {
    match attr(e, "draw:fill").as_deref() {
        Some("none") => p.fill = Some(None),
        Some(_) => p.fill = Some(attr(e, "draw:fill-color").and_then(|c| color(&c))),
        None => {
            if let Some(c) = attr(e, "draw:fill-color") {
                p.fill = Some(color(&c));
            }
        }
    }
    match attr(e, "draw:stroke").as_deref() {
        Some("none") => p.line = Some(None),
        Some(kind) => {
            p.line = Some(attr(e, "svg:stroke-color").and_then(|c| color(&c)).or(Some("000000".into())));
            p.dash = Some((kind == "dash").then(|| attr(e, "draw:stroke-dash").unwrap_or_default()));
        }
        None => {
            if let Some(c) = attr(e, "svg:stroke-color") {
                p.line = Some(color(&c));
            }
        }
    }
    if let Some(w) = attr(e, "svg:stroke-width").and_then(|v| length_mm(&v)) {
        p.line_w_pt = Some(w / 25.4 * 72.0);
    }
    if let Some(o) = attr(e, "svg:stroke-opacity").and_then(|v| v.trim_end_matches('%').parse::<f32>().ok()) {
        p.line_alpha = Some(o / 100.0);
    }
    for (k, side) in ["start", "end"].iter().enumerate() {
        p.marker[k] = attr(e, &format!("draw:marker-{side}"));
        p.marker_w[k] = attr(e, &format!("draw:marker-{side}-width")).and_then(|v| length_mm(&v));
        p.centred[k] = attr(e, &format!("draw:marker-{side}-center")).map(|v| v == "true");
    }
    if let Some(s) = attr(e, "draw:shadow") {
        p.shadow = Some(s == "visible");
    }
    if let Some(o) = attr(e, "draw:opacity").and_then(|v| v.trim_end_matches('%').parse::<f32>().ok()) {
        p.alpha = Some(o / 100.0);
    }
    let pad = |k: &str| attr(e, k).and_then(|v| length_mm(&v));
    if let (Some(l), Some(r), Some(t), Some(b)) =
        (pad("fo:padding-left"), pad("fo:padding-right"), pad("fo:padding-top"), pad("fo:padding-bottom"))
    {
        p.ins = Some((l, r, t, b));
    }
    if let Some(v) = attr(e, "draw:textarea-vertical-align") {
        p.anchor = Some(match v.as_str() {
            "middle" => book::TextAnchor::Middle,
            "bottom" => book::TextAnchor::Bottom,
            _ => book::TextAnchor::Top,
        });
    }
}

/// One drawing object as it is being read, from its first element to its
/// end
#[derive(Debug, Default)]
pub(super) struct Capture {
    /// The element that started it (`draw:frame`, `office:annotation`, …)
    pub(super) kind: String,
    attrs: HashMap<String, String>,
    depth: usize,
    image: Option<String>,
    chart: bool,
    /// The sub-document of an embedded object (`./Object 1`)
    pub(super) object: Option<String>,
    /// A Fontwork shape (`draw:text-path="true"` on its geometry): text art
    /// that the model has no shape for. It is kept as written, like a chart
    pub(super) fontwork: bool,
    /// Where the object starts in content.xml, to keep it as written
    pub(super) raw_start: usize,
    /// The object as a tree, for a drawn shape
    pub(super) node: Option<Node>,
    mirror_h: bool,
    mirror_v: bool,
    paras: Vec<String>,
    in_p: usize,
    /// The first paragraph's style and the first text style in it
    p_style: Option<String>,
    t_style: Option<String>,
    in_geometry: bool,
    who: String,
    when: String,
    in_meta: Option<&'static str>,
}

/// What a finished capture becomes
pub(super) enum Drawn {
    Comment(CommentThread),
    Image(SheetImage),
    Shape(Box<SheetShape>),
    /// Something counted in the report and not kept (charts, OLE objects)
    Other(String),
}

fn attrs_of(e: &BytesStart) -> HashMap<String, String> {
    e.attributes()
        .flatten()
        .map(|a| {
            (
                String::from_utf8_lossy(a.key.as_ref()).to_string(),
                a.unescape_value().map(|v| v.to_string()).unwrap_or_default(),
            )
        })
        .collect()
}

impl Capture {
    /// Begin with the element `e`. Returns None for elements that do not
    /// start an object (groups pass through: their children are read one
    /// by one)
    pub(super) fn start(e: &BytesStart) -> Option<Capture> {
        let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
        // Groups and links hold objects; their children are read one by one
        if name != "office:annotation" && (!name.starts_with("draw:") || matches!(name.as_str(), "draw:g" | "draw:a")) {
            return None;
        }
        let attrs = attrs_of(e);
        Some(Capture { kind: name, attrs, depth: 1, ..Capture::default() })
    }

    /// Feed one event from inside the object. True when the object ended
    pub(super) fn feed(&mut self, ev: &Event) -> bool {
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                let empty = matches!(ev, Event::Empty(_));
                if !empty {
                    self.depth += 1;
                }
                match e.name().as_ref() {
                    b"draw:image" => {
                        if self.image.is_none() {
                            self.image = attr(e, "xlink:href");
                        }
                    }
                    b"draw:object" | b"draw:object-ole" => {
                        self.chart = true;
                        if self.object.is_none() {
                            self.object = attr(e, "xlink:href");
                        }
                    }
                    b"draw:enhanced-geometry" => {
                        if attr(e, "draw:text-path").as_deref() == Some("true") {
                            self.fontwork = true;
                        }
                        self.mirror_h = attr(e, "draw:mirror-horizontal").as_deref() == Some("true");
                        self.mirror_v = attr(e, "draw:mirror-vertical").as_deref() == Some("true");
                        if !empty {
                            self.in_geometry = true;
                        }
                    }
                    b"text:p" | b"text:h" if !self.in_geometry => {
                        if self.paras.is_empty() {
                            self.p_style = attr(e, "text:style-name");
                        }
                        self.paras.push(String::new());
                        if !empty {
                            self.in_p += 1;
                        }
                    }
                    b"text:span" if self.in_p > 0 && self.t_style.is_none() => self.t_style = attr(e, "text:style-name"),
                    b"text:s" if self.in_p > 0 => {
                        let n = attr(e, "text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
                        if let Some(p) = self.paras.last_mut() {
                            p.extend(std::iter::repeat_n(' ', n));
                        }
                    }
                    b"text:line-break" if self.in_p > 0 => {
                        if let Some(p) = self.paras.last_mut() {
                            p.push('\n');
                        }
                    }
                    b"text:tab" if self.in_p > 0 => {
                        if let Some(p) = self.paras.last_mut() {
                            p.push('\t');
                        }
                    }
                    b"dc:creator" if !empty => self.in_meta = Some("who"),
                    b"dc:date" if !empty => self.in_meta = Some("when"),
                    _ => {}
                }
                false
            }
            Event::Text(t) => {
                let t = t.unescape().unwrap_or_default();
                match self.in_meta {
                    Some("who") => self.who.push_str(&t),
                    Some(_) => self.when.push_str(&t),
                    None => {
                        if self.in_p > 0 {
                            if let Some(p) = self.paras.last_mut() {
                                p.push_str(&t);
                            }
                        }
                    }
                }
                false
            }
            Event::End(e) => {
                match e.name().as_ref() {
                    b"text:p" | b"text:h" if self.in_p > 0 => self.in_p -= 1,
                    b"draw:enhanced-geometry" => self.in_geometry = false,
                    b"dc:creator" | b"dc:date" => self.in_meta = None,
                    _ => {}
                }
                self.depth = self.depth.saturating_sub(1);
                self.depth == 0
            }
            _ => false,
        }
    }

    /// Keep the object as a tree when it is a drawn shape or a text box
    pub(super) fn read_tree(&mut self, raw: &str) {
        if self.kind != "office:annotation" && self.object.is_none() && self.image.is_none() {
            self.node = crate::odf::xml::parse(raw).nodes().next().cloned();
        }
    }

    fn len(&self, key: &str) -> f32 {
        self.attrs.get(key).and_then(|v| length_mm(v)).unwrap_or(0.0)
    }

    /// The package paths an embedded object uses: its folder and the
    /// picture standing in for it, without a leading `./`
    pub(super) fn object_paths(&self) -> (Option<String>, Option<String>) {
        let clean = |h: &String| h.trim_start_matches("./").to_string();
        (self.object.as_ref().map(clean), self.image.as_ref().map(clean))
    }

    /// Offset and size in mm: (x, y, width, height), of the box before it
    /// is turned
    pub(super) fn rect_mm(&self) -> (f32, f32, f32, f32) {
        if let Some((_, [x, y, w, h])) = self.connector() {
            return (x, y, w, h);
        }
        if matches!(self.kind.as_str(), "draw:line" | "draw:connector") {
            let (x1, y1, x2, y2) = (self.len("svg:x1"), self.len("svg:y1"), self.len("svg:x2"), self.len("svg:y2"));
            return (x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs());
        }
        let (w, h) = (self.len("svg:width"), self.len("svg:height"));
        match self.attrs.get("draw:transform").and_then(|t| turn(t)) {
            Some((deg, tx, ty)) => {
                let (cx, cy) = turned_centre(deg, tx, ty, w, h);
                (cx - w / 2.0, cy - h / 2.0, w, h)
            }
            None => (self.len("svg:x"), self.len("svg:y"), w, h),
        }
    }

    /// Degrees clockwise the object is turned by (`draw:transform`)
    fn rot_deg(&self) -> f32 {
        self.attrs.get("draw:transform").and_then(|t| turn(t)).map_or(0.0, |(d, _, _)| d)
    }

    /// The cell at the far corner when the object resizes with the cells
    /// (`table:end-cell-address`, with `table:end-x` / `table:end-y`)
    pub(super) fn end(&self) -> Option<(Pos, f32, f32)> {
        let a = self.attrs.get("table:end-cell-address")?;
        let a1 = super::formula::to_a1(&format!("of:=[{a}]"))?;
        let cell = a1.rsplit('!').next()?.replace('$', "");
        let p = Pos::parse(&cell)?;
        Some((p, mm_to_px(self.len("table:end-x")), mm_to_px(self.len("table:end-y"))))
    }

    /// Turn the object into the model's piece, anchored at `at` with its
    /// offset already in mm from that cell's corner
    /// `offset` replaces the object's own `svg:x` / `svg:y` (mm), for an
    /// object anchored to the page and placed on a cell afterwards
    pub(super) fn finish(
        self,
        at: Pos,
        offset: Option<(f32, f32)>,
        pictures: &HashMap<String, Vec<u8>>,
        gs: &GraphicStyles,
        z: u32,
    ) -> Drawn {
        let (x, y, w, h) = self.rect_mm();
        let (x, y) = offset.unwrap_or((x, y));
        if self.kind == "office:annotation" {
            let text = self.paras.join("\n");
            let entry = CommentEntry { who: self.who.trim().to_string(), when: self.when.trim().to_string(), text };
            return Drawn::Comment(CommentThread { done: false, entries: vec![entry] });
        }
        if self.chart {
            return Drawn::Other("chart".into());
        }
        // (a text box is a frame too, without a picture)
        if self.kind == "draw:frame" && !self.node.as_ref().is_some_and(|n| n.child("draw:text-box").is_some()) {
            return match self.image.as_deref().map(|h| h.trim_start_matches("./")).and_then(|h| pictures.get(h)) {
                Some(data) => Drawn::Image(SheetImage {
                    file: String::new(),
                    look: Default::default(),
                    at,
                    dx_px: mm_to_px(x),
                    dy_px: mm_to_px(y),
                    width_px: mm_to_px(w),
                    height_px: mm_to_px(h),
                    data: data.clone(),
                    z,
                }),
                None => Drawn::Other("draw:frame".into()),
            };
        }
        let Some(form) = self.form(w, h) else {
            let what = self.node.as_ref().and_then(|n| n.child("draw:enhanced-geometry")).and_then(|g| g.attr("draw:type")).unwrap_or("");
            return Drawn::Other(format!("{} {what}", self.kind).trim_end().to_string());
        };
        let kind = form.kind.as_str();
        let g = gs.resolve(self.attrs.get("draw:style-name").map(String::as_str));
        let style = self.attrs.get("draw:style-name").map(String::as_str);
        let line_pt = g.line_w_pt.unwrap_or(0.0);
        let def = |n: &str| gs.defs.get(n).filter(|_| !n.is_empty());
        let ends = [0, 1].map(|k| {
            let marker = def(g.marker[k].as_deref().unwrap_or(""))?;
            let line = line_pt * 25.4 / 72.0;
            Some(crate::odf::ends::end_of(marker, g.marker_w[k].unwrap_or(3.0 * line), g.centred[k] == Some(true), line))
        });
        let alpha = g.alpha.unwrap_or(1.0);
        let mut s = SheetShape {
            at,
            width_px: mm_to_px(w),
            height_px: mm_to_px(h),
            kind: kind.to_string(),
            fill: g.fill.clone().flatten().filter(|_| form.filled),
            line: g.line.clone().flatten().filter(|_| form.lined),
            points: form.points,
            adj: form.adj,
            dx_px: mm_to_px(x),
            dy_px: mm_to_px(y),
            flip_h: form.flip_h,
            flip_v: form.flip_v,
            dash: g.dash.clone().flatten().map(|n| def(&n).map_or("dash", |d| crate::odf::dash::preset_of(d, line_pt)).to_string()),
            ends,
            shadow: g.shadow.unwrap_or(false),
            alpha,
            // The line has an opacity of its own
            line_alpha: Some(g.line_alpha.unwrap_or(1.0)).filter(|a| *a != alpha),
            to: self.end(),
            // (a shape that is mirrored once turns the other way)
            rot: if form.flip_h != form.flip_v { (360.0 - self.rot_deg()) % 360.0 } else { self.rot_deg() },
            name: self.attrs.get("draw:name").cloned(),
            z,
            ..SheetShape::default()
        };
        s.text_fmt.anchor = g.anchor.unwrap_or_default();
        if let Some(ins) = g.ins {
            s.text_fmt.ins_mm = ins;
        }
        if let Some(n) = self.node.as_ref().filter(|_| !self.fontwork) {
            text_of_shape(&mut s, n, gs, &gs.text_of(style));
        }
        if self.fontwork {
            let (pp, tt) = (gs.text(self.p_style.as_deref()), gs.text(self.t_style.as_deref()).look);
            s.text = Some(self.paras.join("\n")).filter(|t| !t.trim().is_empty());
            s.text_fmt.size_pt = tt.size_pt.or(pp.look.size_pt);
            s.text_fmt.font = tt.font.or(pp.look.font).map(|n| gs.faces.get(&n).cloned().unwrap_or(n));
            // Display only: the ods writes the original node (`KeptObject`).
            // The letters take the colour of the stroke when it is visible (it is what makes
            // the letters readable in LibreOffice), else the shape's fill; the box itself is
            // not drawn.
            s.kept = true;
            s.text_fmt.color = g.line.clone().flatten().or_else(|| g.fill.clone().flatten());
            s.fill = None;
            s.line = None;
            s.text_fmt.align = book::HAlign::Center;
            s.text_fmt.anchor = book::TextAnchor::Middle;
            // The text is fitted to the box on one line, as LibreOffice does, and
            // the size of the text style is ignored (see `book::fontwork`). Bold
            // and the font come from the text styles, the shape's own first
            let ts = gs.text(self.attrs.get("draw:text-style-name").map(String::as_str)).look;
            s.text_fmt.bold = tt.bold.or(pp.look.bold).or(ts.bold).unwrap_or(false);
            if s.text_fmt.font.is_none() {
                s.text_fmt.font = ts.font.map(|n| gs.faces.get(&n).cloned().unwrap_or(n));
            }
            s.text_fmt.size_pt = Some(book::fontwork_size_pt(s.text.as_deref().unwrap_or(""), w, h, s.text_fmt.bold));
        }
        if let Some(w) = g.line_w_pt {
            // (0 is a hairline, drawn as thin as the page and the screen can)
            s.line_w = w;
        }
        Drawn::Shape(Box::new(s))
    }

    /// The form of a drawn shape whose box is `w` by `h` mm. `None` for one that is not known
    fn form(&self, w: f32, h: f32) -> Option<Form> {
        let mut f = Form { filled: true, lined: true, ..Form::default() };
        // Text art is shown as plain text in a box (see `kept` of the shape)
        if self.fontwork {
            f.kind = "rect".into();
            return Some(f);
        }
        let free = |f: &mut Form, points: Vec<book::PathPoint>| {
            f.kind = "path".into();
            f.points = points;
        };
        let attr = |k: &str| self.attrs.get(k).map(String::as_str);
        match self.kind.as_str() {
            "draw:rect" | "draw:frame" => f.kind = "rect".into(),
            "draw:ellipse" | "draw:circle" => f.kind = "ellipse".into(),
            "draw:line" | "draw:connector" => match self.connector() {
                Some((points, _)) => {
                    f.filled = false;
                    free(&mut f, points);
                }
                None => {
                    // A line falling to the left or going up is a mirrored box
                    f.kind = "line".into();
                    f.flip_h = self.len("svg:x2") < self.len("svg:x1");
                    f.flip_v = self.len("svg:y2") < self.len("svg:y1");
                }
            },
            "draw:path" | "draw:polygon" | "draw:polyline" => {
                let mut points = match attr("svg:d") {
                    Some(d) => geometry::svg_points(d)?,
                    None => {
                        let mut d = format!("M{}", attr("draw:points")?);
                        if self.kind == "draw:polygon" {
                            d.push('z');
                        }
                        geometry::svg_points(&d)?
                    }
                };
                let view: [f32; 4] = <[f64; 4]>::try_from(geometry::numbers(attr("svg:viewBox")?)).ok()?.map(|v| v as f32);
                geometry::in_box(&mut points, view);
                f.filled = self.kind != "draw:polyline";
                free(&mut f, points);
            }
            "draw:custom-shape" => {
                let e = self.node.as_ref()?.child("draw:enhanced-geometry")?;
                let values = geometry::numbers(e.attr("draw:modifiers").unwrap_or(""));
                (f.flip_h, f.flip_v) = (self.mirror_h, self.mirror_v);
                match e.attr("draw:type").unwrap_or("") {
                    "rectangle" => f.kind = "rect".into(),
                    "round-rectangle" => {
                        f.kind = "roundRect".into();
                        // (in shares of 21600 there, of 100000 here)
                        f.adj = values.first().map(|v| ("adj".to_string(), (v / 0.216).round() as f32)).into_iter().collect();
                    }
                    "ellipse" => f.kind = "ellipse".into(),
                    "diamond" => f.kind = "diamond".into(),
                    "line" => f.kind = "line".into(),
                    "right-arrow" if values.is_empty() => f.kind = "rightArrow".into(),
                    _ => {
                        let form = geometry::form(e, w, h)?;
                        (f.filled, f.lined) = (!form.no_fill, !form.no_line);
                        if form.prst.is_empty() {
                            // (its points are mirrored already)
                            (f.flip_h, f.flip_v) = (false, false);
                            let points = book::freeform::points_of(&form.xml);
                            if points.is_empty() {
                                return None;
                            }
                            free(&mut f, points);
                        } else {
                            f.adj = book::spec_adj(&form.prst).iter().zip(&values).map(|(n, v)| (n.to_string(), *v as f32)).collect();
                            f.kind = form.prst;
                        }
                    }
                }
            }
            _ => return None,
        }
        Some(f)
    }

    /// The points of a connector that is not straight, and its box in mm. Its path (`svg:d`) is in
    /// 1/100 mm from the place its line starts at
    fn connector(&self) -> Option<(Vec<book::PathPoint>, [f32; 4])> {
        if self.kind != "draw:connector" || self.attrs.get("draw:type").is_some_and(|t| t == "line") {
            return None;
        }
        let mut points = geometry::svg_points(self.attrs.get("svg:d")?)?;
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for p in &points {
            for q in [Some(p.at), p.c_in, p.c_out].into_iter().flatten() {
                (lo, hi) = ((lo.0.min(q.0), lo.1.min(q.1)), (hi.0.max(q.0), hi.1.max(q.1)));
            }
        }
        let (w, h) = (hi.0 - lo.0, hi.1 - lo.1);
        let x = self.len("svg:x1") + (lo.0 - points[0].at.0) / 100.0;
        let y = self.len("svg:y1") + (lo.1 - points[0].at.1) / 100.0;
        geometry::in_box(&mut points, [lo.0, lo.1, w, h]);
        Some((points, [x, y, w / 100.0, h / 100.0]))
    }
}

/// The form of a shape: a preset with its adjust values, or points
#[derive(Default)]
struct Form {
    kind: String,
    adj: Vec<(String, f32)>,
    points: Vec<book::PathPoint>,
    flip_h: bool,
    flip_v: bool,
    /// The outlines are filled, and have a line
    filled: bool,
    lined: bool,
}

/// The text of a shape with the looks of its paragraphs and letters. The look of the first letters
/// is that of the shape's text, and the others say what differs from it
fn text_of_shape(s: &mut SheetShape, n: &Node, gs: &GraphicStyles, base: &TProps) {
    let mut paras: Vec<(TProps, Vec<book::RichRun>)> = Vec::new();
    gather(n, gs, base, &mut paras);
    (s.text_fmt.vertical, s.text_fmt.upright) = base.vertical.unwrap_or_default();
    let first = paras.iter().find(|(_, r)| r.iter().any(|r| !r.text.trim().is_empty()));
    let Some((para, look)) = first.map(|(p, r)| (p.clone(), r[0].clone())) else { return };
    let align = para.align.unwrap_or_default();
    let tf = &mut s.text_fmt;
    tf.align = align;
    tf.line_pt = para.line_pt;
    let (turned, upright) = para.vertical.unwrap_or_default();
    (tf.vertical, tf.upright) = (tf.vertical || turned, tf.upright || upright);
    (tf.bold, tf.strike) = (look.bold == Some(true), look.strike == Some(true));
    (tf.size_pt, tf.font, tf.color) = (look.size_pt, look.font.clone(), look.color.clone());
    let same = |a: Option<bool>, b: Option<bool>| (a == Some(true)) == (b == Some(true));
    let paras = paras
        .into_iter()
        .map(|(p, runs)| {
            let mut out: Vec<book::RichRun> = Vec::new();
            for r in runs {
                let run = book::RichRun {
                    font: r.font.filter(|f| Some(f) != look.font.as_ref()),
                    size_pt: r.size_pt.filter(|v| Some(*v) != look.size_pt),
                    bold: (!same(r.bold, look.bold)).then_some(r.bold == Some(true)),
                    strike: (!same(r.strike, look.strike)).then_some(r.strike == Some(true)),
                    italic: r.italic.filter(|v| *v),
                    underline: r.underline.filter(|v| *v),
                    color: (r.color != look.color).then(|| r.color.unwrap_or_else(|| "000000".into())),
                    vert: r.vert.filter(|v| *v != book::RunPosition::Baseline),
                    text: r.text,
                };
                match out.last_mut() {
                    Some(l) if (book::RichRun { text: String::new(), ..l.clone() }) == (book::RichRun { text: String::new(), ..run.clone() }) => l.text.push_str(&run.text),
                    _ => out.push(run),
                }
            }
            let own = p.align.unwrap_or_default();
            book::shaperuns::ShapePara { runs: out, align: (own != align).then_some(own), ..Default::default() }
        })
        .collect();
    s.set_paras(paras);
}

/// The paragraphs inside a shape, with their look and that of their letters
fn gather(n: &Node, gs: &GraphicStyles, base: &TProps, out: &mut Vec<(TProps, Vec<book::RichRun>)>) {
    for k in n.nodes() {
        match k.name.as_str() {
            "text:p" | "text:h" => {
                let look = gs.text(k.attr("text:style-name")).over(base);
                let mut runs = Vec::new();
                letters(k, gs, &look, &mut runs);
                out.push((look, runs));
            }
            "draw:enhanced-geometry" | "svg:desc" | "svg:title" | "office:annotation" => {}
            _ => gather(k, gs, base, out),
        }
    }
}

fn letters(n: &Node, gs: &GraphicStyles, look: &TProps, out: &mut Vec<book::RichRun>) {
    let push = |t: &str, out: &mut Vec<book::RichRun>| {
        let font = look.look.font.as_ref().map(|n| gs.faces.get(n).unwrap_or(n).clone());
        // (black is what a letter without a colour is)
        let color = look.look.color.clone().filter(|c| c != "000000");
        out.push(book::RichRun { text: t.to_string(), font, color, ..look.look.clone() });
    };
    for k in &n.kids {
        match k {
            Kid::Text(t) => push(t, out),
            Kid::Node(k) => match k.name.as_str() {
                "text:s" => push(&" ".repeat(k.attr("text:c").and_then(|v| v.parse().ok()).unwrap_or(1).min(10_000)), out),
                "text:tab" => push("\t", out),
                "text:line-break" => push(&book::shaperuns::LINE_BREAK.to_string(), out),
                "office:annotation" => {}
                "text:span" => letters(k, gs, &gs.text(k.attr("text:style-name")).over(look), out),
                _ => letters(k, gs, look, out),
            },
        }
    }
}

/// `rotate (a) translate (x y)` as (degrees clockwise, x mm, y mm). ODF
/// keeps the angle mirrored: LibreOffice writes `rotate(-φ)` for a shape
/// turned by φ (xmloff/source/draw/shapeexport.cxx, #i78696#), and turns
/// clockwise on the page for a positive φ, since y grows downwards. The
/// translation is where the turned box's first corner lands
fn turn(t: &str) -> Option<(f32, f32, f32)> {
    let arg = |name: &str| -> Option<&str> {
        let i = t.find(name)? + name.len();
        let rest = t[i..].trim_start().strip_prefix('(')?;
        Some(&rest[..rest.find(')')?])
    };
    let a: f32 = arg("rotate")?.trim().parse().ok()?;
    let (tx, ty) = match arg("translate") {
        Some(v) => {
            let mut it = v.split_whitespace();
            (length_mm(it.next()?)?, length_mm(it.next().unwrap_or("0cm")).unwrap_or(0.0))
        }
        None => (0.0, 0.0),
    };
    let deg = (-a).to_degrees().rem_euclid(360.0);
    Some(((deg * 1000.0).round() / 1000.0 % 360.0, tx, ty))
}

/// The centre of a `w` × `h` box turned `deg` clockwise whose first corner
/// was moved to `(tx, ty)`
fn turned_centre(deg: f32, tx: f32, ty: f32, w: f32, h: f32) -> (f32, f32) {
    let (s, c) = deg.to_radians().sin_cos();
    (tx + c * w / 2.0 - s * h / 2.0, ty + s * w / 2.0 + c * h / 2.0)
}

/// Where the first corner of a `w` × `h` box at `(x, y)` lands when it is
/// turned `deg` clockwise about its centre: the inverse of
/// [`turned_centre`]
fn turned_corner(deg: f32, x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
    let (s, c) = deg.to_radians().sin_cos();
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    (cx - (c * w / 2.0 - s * h / 2.0), cy - (s * w / 2.0 + c * h / 2.0))
}

/// Which cell holds the point `(x, y)` mm from the sheet's corner, and the
/// offset from that cell's corner, for objects anchored to the page
pub(super) fn cell_at(sh: &book::Sheet, basis: &book::ColBasis, x: f32, y: f32) -> (Pos, f32, f32) {
    let mut c = 0u32;
    let mut left = 0.0f32;
    while c < 16383 {
        let w = sh.col_width_mm(c, basis);
        if left + w > x {
            break;
        }
        left += w;
        c += 1;
    }
    let mut r = 0u32;
    let mut top = 0.0f32;
    while r < 1_048_575 {
        let h = sh.row_height.get(&r).copied().or(sh.default_row_height).unwrap_or(book::DEFAULT_ROW_PT) * 25.4 / 72.0;
        if top + h > y {
            break;
        }
        top += h;
        r += 1;
    }
    (Pos::new(r, c), x - left, y - top)
}

/// A comment as an `office:annotation`. A thread with replies becomes one
/// note: ODF keeps one author and one date per note
pub(super) fn comment_xml(t: &CommentThread) -> String {
    let first = t.entries.first();
    let mut s = String::from("<office:annotation>");
    if let Some(e) = first {
        if !e.who.is_empty() {
            let _ = write!(s, "<dc:creator>{}</dc:creator>", super::write::esc(&e.who));
        }
        if !e.when.is_empty() {
            let _ = write!(s, "<dc:date>{}</dc:date>", super::write::esc(&e.when));
        }
    }
    let mut lines: Vec<String> = Vec::new();
    for (i, e) in t.entries.iter().enumerate() {
        for (k, line) in e.text.split('\n').enumerate() {
            if i > 0 && k == 0 && !e.who.is_empty() {
                lines.push(format!("{}: {line}", e.who));
            } else {
                lines.push(line.to_string());
            }
        }
    }
    for l in lines {
        let _ = write!(s, "<text:p>{}</text:p>", super::write::esc(&l));
    }
    s.push_str("</office:annotation>");
    s
}

/// A picture's file type by its first bytes: (extension, media type). A JPEG is `.jpg` as
/// LibreOffice names it; a picture of no known format is written as a png, as before
pub(super) fn picture_type(data: &[u8]) -> (&'static str, &'static str) {
    match book::image_format(data) {
        Some(f) if f.ext == "jpeg" => ("jpg", f.mime),
        Some(f) => (f.ext, f.mime),
        None => ("png", "image/png"),
    }
}

/// Definitions the graphic styles name (dashes and the markers of line ends), for `office:styles`
#[derive(Default)]
pub(super) struct Defs(Vec<(String, String)>);

impl Defs {
    /// The name of a definition, written under the bare name `bare`. The same one is kept once
    fn name(&mut self, bare: &str, xml: String) -> String {
        if let Some((n, _)) = self.0.iter().find(|(_, x)| *x == xml) {
            return n.clone();
        }
        // (LibreOffice takes the name to show as the name, with `_20_` for a space)
        let shown = xml.split_once("draw:display-name=\"").and_then(|(_, r)| r.split('"').next());
        let name = match shown {
            Some(s) => s.replace(' ', "_20_"),
            None => format!("{bare}{}", self.0.len() + 1),
        };
        self.0.push((name.clone(), xml));
        name
    }

    pub(super) fn xml(&self) -> String {
        self.0
            .iter()
            .map(|(n, x)| {
                let (a, b) = x.split_once("draw:name=\"").unwrap_or((x, ""));
                format!("{a}draw:name=\"{n}{}", &b[b.find('"').unwrap_or(0)..])
            })
            .collect()
    }
}

/// The ODF shape type of the kinds that have one of their own
fn shape_type(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "rect" => "rectangle",
        "roundRect" => "round-rectangle",
        "ellipse" => "ellipse",
        "rightArrow" => "right-arrow",
        "diamond" => "diamond",
        "line" => "line",
        _ => return None,
    })
}

/// The graphic properties of a shape, the inside of `style:graphic-properties`
pub(super) fn shape_graphic(s: &SheetShape, defs: &mut Defs) -> String {
    let mut a = String::new();
    match &s.fill {
        Some(c) => {
            let _ = write!(a, r##"draw:fill="solid" draw:fill-color="#{}""##, c.to_ascii_lowercase());
        }
        None => a.push_str(r#"draw:fill="none""#),
    }
    match &s.line {
        Some(c) => {
            let kind = if s.dash.is_some() { "dash" } else { "solid" };
            let _ = write!(
                a,
                r##" draw:stroke="{kind}" svg:stroke-color="#{}" svg:stroke-width="{:.4}cm""##,
                c.to_ascii_lowercase(),
                s.line_w * 2.54 / 72.0
            );
            if let Some(d) = &s.dash {
                let _ = write!(a, r#" draw:stroke-dash="{}""#, defs.name("OwDash", crate::odf::dash::definition(d)));
            }
            let alpha = s.line_alpha.unwrap_or(s.alpha);
            if alpha < 1.0 {
                let _ = write!(a, r#" svg:stroke-opacity="{}%""#, (alpha * 100.0).round());
            }
            for (side, end) in ["start", "end"].iter().zip(&s.ends) {
                let Some(end) = end else { continue };
                let (xml, wide, centred) = crate::odf::ends::definition(end, s.line_w * 25.4 / 72.0);
                let name = defs.name("msArrow", xml);
                let _ = write!(
                    a,
                    r#" draw:marker-{side}="{name}" draw:marker-{side}-width="{}" draw:marker-{side}-center="{centred}""#,
                    cm(wide)
                );
            }
        }
        None => a.push_str(r#" draw:stroke="none""#),
    }
    if s.shadow {
        a.push_str(r#" draw:shadow="visible" draw:shadow-offset-x="0.1cm" draw:shadow-offset-y="0.1cm""#);
    }
    if s.alpha < 1.0 {
        let _ = write!(a, r#" draw:opacity="{}%""#, (s.alpha * 100.0).round());
    }
    // The text box spans the shape and the paragraph style aligns the
    // lines, as LibreOffice's xlsx import does
    let v = match s.text_fmt.anchor {
        book::TextAnchor::Top => "top",
        book::TextAnchor::Middle => "middle",
        book::TextAnchor::Bottom => "bottom",
    };
    let _ = write!(a, r#" draw:textarea-horizontal-align="justify" draw:textarea-vertical-align="{v}""#);
    // The text wraps inside the box, with the box's inner margins
    let (l, r, t, b) = s.text_fmt.ins_mm;
    let _ = write!(
        a,
        r#" fo:wrap-option="wrap" draw:auto-grow-height="false" draw:auto-grow-width="false" fo:padding-left="{}" fo:padding-right="{}" fo:padding-top="{}" fo:padding-bottom="{}""#,
        cm(l),
        cm(r),
        cm(t),
        cm(b)
    );
    a
}

/// The paragraph style of a shape's text, the inside of a paragraph style
pub(super) fn shape_paragraph(s: &SheetShape, align: book::HAlign) -> String {
    let al = match align {
        book::HAlign::General => "",
        book::HAlign::Center | book::HAlign::CenterContinuous => "center",
        book::HAlign::Right => "end",
        book::HAlign::Justify | book::HAlign::Distribute => "justify",
        _ => "start",
    };
    let tf = &s.text_fmt;
    let line = tf.line_pt.map(|pt| format!(r#" fo:line-height="{pt}pt""#)).unwrap_or_default();
    let al = if al.is_empty() { String::new() } else { format!(r#" fo:text-align="{al}""#) };
    let mut x = format!("<style:paragraph-properties{al}{line}/>");
    let mut tp = String::new();
    if let Some(pt) = tf.size_pt {
        let pt = (pt * 100.0).round() / 100.0;
        let _ = write!(tp, r#" fo:font-size="{pt}pt" style:font-size-asian="{pt}pt""#);
    }
    if s.text.is_some() {
        // (LibreOffice picks a light colour of its own on a dark fill when none is said)
        let _ = write!(tp, r##" fo:color="#{}""##, tf.color.as_deref().unwrap_or("000000").to_ascii_lowercase());
    }
    if tf.bold {
        tp.push_str(r#" fo:font-weight="bold" style:font-weight-asian="bold" style:font-weight-complex="bold""#);
    }
    if tf.strike {
        tp.push_str(r#" style:text-line-through-style="solid" style:text-line-through-type="single""#);
    }
    if tf.sup || tf.sub {
        let _ = write!(tp, r#" style:text-position="{} 58%""#, if tf.sup { "super" } else { "sub" });
    }
    if let Some(f) = &s.text_fmt.font {
        let f = super::write::esc(f);
        let _ = write!(tp, r#" style:font-name="{f}" style:font-name-asian="{f}""#);
    }
    if !tp.is_empty() {
        let _ = write!(x, "<style:text-properties{tp}/>");
    }
    x
}

/// Lengths in cm, as LibreOffice writes them
pub(super) fn cm(mm: f32) -> String {
    let v = format!("{:.4}", mm / 10.0);
    format!("{}cm", v.trim_end_matches('0').trim_end_matches('.'))
}

/// `table:end-cell-address` and its offsets, for an object that resizes
/// with the cells
pub(super) fn end_attrs(sheet: &str, to: Option<(Pos, f32, f32)>) -> String {
    match to {
        Some((p, ex, ey)) => format!(
            r#" table:end-cell-address="{}.{}" table:end-x="{}" table:end-y="{}""#,
            super::write::esc(&format!("${}", super::write::quote_sheet(sheet))),
            p.a1(),
            cm(px_to_mm(ex)),
            cm(px_to_mm(ey))
        ),
        None => String::new(),
    }
}

/// The `draw:enhanced-geometry` of a shape, without its mirror. A preset keeps its docx name and
/// its adjust values, as LibreOffice writes one it read from an xlsx, with its outlines worked out.
/// None for a kind that is not known
pub(super) fn shape_geometry(s: &SheetShape) -> Option<String> {
    let (w, h) = ((px_to_mm(s.width_px) * 100.0).round().max(1.0), (px_to_mm(s.height_px) * 100.0).round().max(1.0));
    if !s.points.is_empty() {
        let bars = matches!(s.kind.as_str(), "spark-col" | "spark-wl");
        let path = if bars {
            let half = (0.35 / s.points.len() as f32).max(0.006);
            let polys: Vec<book::Poly> = s
                .points
                .iter()
                .map(|p| {
                    let (l, r, t, b) = ((p.at.0 - half) * w, (p.at.0 + half) * w, p.at.1 * h, s.base * h);
                    book::Poly { pts: vec![(l, t), (r, t), (r, b), (l, b)], closed: true, fill: true, shade: 0.0, stroke: true, joined: false }
                })
                .collect();
            geometry::polys_path(&polys, false)
        } else {
            geometry::points_path(&s.points, w, h, s.kind == "path" && s.fill.is_some())
        };
        return Some(format!(r#"svg:viewBox="0 0 {w} {h}" draw:type="non-primitive" draw:enhanced-path="{path}""#));
    }
    if let Some(ty) = shape_type(&s.kind).filter(|_| s.adj.is_empty()) {
        return Some(format!(r#"svg:viewBox="0 0 21600 21600" draw:type="{ty}""#));
    }
    let path = geometry::path_attrs(&book::spec_polys(&s.kind, 0.0, 0.0, w, h, &s.adj)?);
    let values: Vec<String> = book::spec_adj_values(&s.kind, &s.adj).iter().map(|v| v.round().to_string()).collect();
    let values = if values.is_empty() { String::new() } else { format!(r#" draw:modifiers="{}""#, values.join(" ")) };
    Some(format!(r#"svg:viewBox="0 0 {w} {h}" draw:type="ooxml-{}"{values} {path}"#, s.kind))
}

/// A shape as ODF, with its graphic style already named. None for shapes
/// this does not write yet
pub(super) fn shape_xml(s: &SheetShape, sheet: &str, style: &str, text: &str) -> Option<String> {
    let (x, y, w, h) = (px_to_mm(s.dx_px), px_to_mm(s.dy_px), px_to_mm(s.width_px), px_to_mm(s.height_px));
    let name = s.name.as_ref().map(|n| format!(r#" draw:name="{}""#, super::write::esc(n))).unwrap_or_default();
    let end = end_attrs(sheet, s.to);
    let z = s.z;
    if matches!(s.kind.as_str(), "line" | "straightConnector1") {
        let (x1, x2) = if s.flip_h { (x + w, x) } else { (x, x + w) };
        let (y1, y2) = if s.flip_v { (y + h, y) } else { (y, y + h) };
        // A turned line is its two ends turned about the middle
        let (sn, cs) = s.rot.to_radians().sin_cos();
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let spin = |px: f32, py: f32| (cx + cs * (px - cx) - sn * (py - cy), cy + sn * (px - cx) + cs * (py - cy));
        let ((x1, y1), (x2, y2)) = (spin(x1, y1), spin(x2, y2));
        return Some(format!(
            r#"<draw:line draw:z-index="{z}"{name} draw:style-name="{style}" svg:x1="{}" svg:y1="{}" svg:x2="{}" svg:y2="{}"{end}><text:p/></draw:line>"#,
            cm(x1),
            cm(y1),
            cm(x2),
            cm(y2)
        ));
    }
    let geometry = shape_geometry(s)?;
    let mirror = format!(
        "{}{}",
        if s.flip_h { r#" draw:mirror-horizontal="true""# } else { "" },
        if s.flip_v { r#" draw:mirror-vertical="true""# } else { "" }
    );
    // A turned shape gives its place as a transform instead of svg:x / svg:y
    let place = if s.rot.rem_euclid(360.0) == 0.0 {
        format!(r#" svg:x="{}" svg:y="{}""#, cm(x), cm(y))
    } else {
        // (LibreOffice turns a shape that is mirrored once the other way)
        let rot = if s.flip_h != s.flip_v { -s.rot } else { s.rot };
        let (tx, ty) = turned_corner(rot, x, y, w, h);
        format!(r#" draw:transform="rotate ({}) translate ({} {})""#, -rot.to_radians(), cm(tx), cm(ty))
    };
    Some(format!(
        r#"<draw:custom-shape draw:z-index="{z}"{name} draw:style-name="{style}" svg:width="{}" svg:height="{}"{place}{end}>{text}<draw:enhanced-geometry {geometry}{mirror}/></draw:custom-shape>"#,
        cm(w),
        cm(h)
    ))
}

/// A picture as an ODF frame, its file already named in the package
pub(super) fn image_xml(i: &SheetImage, href: &str, style: &str) -> String {
    format!(
        r#"<draw:frame draw:z-index="{}" draw:style-name="{style}" svg:width="{}" svg:height="{}" svg:x="{}" svg:y="{}"><draw:image xlink:href="{href}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"><text:p/></draw:image></draw:frame>"#,
        i.z,
        cm(px_to_mm(i.width_px)),
        cm(px_to_mm(i.height_px)),
        cm(px_to_mm(i.dx_px)),
        cm(px_to_mm(i.dy_px))
    )
}

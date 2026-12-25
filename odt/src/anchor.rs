//! A frame or a shape of an odt as a DrawingML anchor (`wp:anchor`), the form
//! the page layout takes pictures and shapes in. The docx reader leaves them
//! on the paragraph as written (`Paragraph::anchors`), and the layout works
//! out the place from them: the page, the margin or the paragraph a box is
//! counted from, its offset or alignment, whether it stands behind the text,
//! its order. An odt says the same things in `text:anchor-type`,
//! `style:horizontal-rel`, `style:vertical-pos` and the like, so they are
//! written in the other form and take the same road, the way LibreOffice
//! does it when it saves a docx.

use crate::styles::{len_mm, Props};
use crate::xml::{Kid, Node};

/// What a frame or a shape says about where it stands
#[derive(Debug, Default, Clone)]
pub struct Place {
    pub anchor_type: String,
    pub x_mm: f32,
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
    pub hpos: String,
    pub hrel: String,
    pub vpos: String,
    pub vrel: String,
    pub wrap: String,
    /// The distance kept between the object and the text: left, right, top, bottom (`fo:margin-*`), mm
    pub dist_mm: [f32; 4],
    pub behind: bool,
    pub z: i32,
    /// How far the object is turned about its middle, clockwise in degrees (`a:xfrm@rot`). The
    /// place and the size are those before the turn
    pub rot: f32,
    /// How far the group of the object is moved to its alignment (`from-left` and `from-top` for
    /// the object); `x_mm` and `y_mm` hold it, the file does not
    pub shift: (f32, f32),
}

/// The turn of a `draw:transform` as LibreOffice writes it (`rotate (a) translate (x y)`), the
/// angle clockwise in degrees, and where the upper left corner of the object goes, in mm
pub fn turn_of(transform: &str) -> Option<(f32, f32, f32)> {
    let (mut angle, mut at) = (0.0, (0.0, 0.0));
    let mut turned = false;
    for step in transform.split(')').map(str::trim).filter(|s| !s.is_empty()) {
        let (name, args) = step.split_once('(')?;
        let args: Vec<&str> = args.split([' ', ',']).filter(|a| !a.is_empty()).collect();
        match (name.trim(), args.as_slice()) {
            // (the angle runs counter-clockwise, in radians)
            ("rotate", [a]) if !turned => {
                angle = -a.parse::<f32>().ok()?.to_degrees();
                turned = true;
            }
            ("translate", [x]) => at.0 += len_mm(x)?,
            ("translate", [x, y]) => {
                at.0 += len_mm(x)?;
                at.1 += len_mm(y)?;
            }
            _ => return None,
        }
    }
    Some((angle.rem_euclid(360.0), at.0, at.1))
}

/// The upper left corner of a box of `w` by `h` seen from its middle, after a clockwise turn
pub fn turned_corner(angle: f32, w: f32, h: f32) -> (f32, f32) {
    let (s, c) = angle.to_radians().sin_cos();
    (-w / 2.0 * c + h / 2.0 * s, -w / 2.0 * s - h / 2.0 * c)
}

/// The `draw:transform` of a box that stands at `x`, `y` before a clockwise turn about its middle
pub fn transform_text(angle: f32, x: f32, y: f32, w: f32, h: f32) -> String {
    let (dx, dy) = turned_corner(angle, w, h);
    format!("rotate ({:.6}) translate ({:.4}mm {:.4}mm)", -angle.to_radians(), x + w / 2.0 + dx, y + h / 2.0 + dy)
}

impl Place {
    /// From the attributes of the element and the properties of its graphic style
    pub fn of(n: &crate::xml::Node, g: &Props) -> Place {
        let mm = |k: &str| n.attr(k).and_then(len_mm).unwrap_or(0.0);
        let anchor_type = n.attr("text:anchor-type").unwrap_or("paragraph").to_string();
        let page = anchor_type == "page";
        let get = |k: &str| g.get(k).cloned().unwrap_or_default();
        let (w_mm, h_mm) = (mm("svg:width"), mm("svg:height"));
        let (mut x_mm, mut y_mm, mut rot) = (mm("svg:x"), mm("svg:y"), 0.0);
        if let Some((angle, tx, ty)) = n.attr("draw:transform").and_then(turn_of) {
            let (dx, dy) = turned_corner(angle, w_mm, h_mm);
            x_mm += tx - dx - w_mm / 2.0;
            y_mm += ty - dy - h_mm / 2.0;
            // A shape that is mirrored once is turned the other way in LibreOffice's model
            let mirrored = |k: &str| n.child("draw:enhanced-geometry").and_then(|e| e.attr(k)) == Some("true");
            rot = if mirrored("draw:mirror-horizontal") != mirrored("draw:mirror-vertical") { (360.0 - angle).rem_euclid(360.0) } else { angle };
        }
        Place {
            x_mm,
            y_mm,
            w_mm,
            h_mm,
            rot,
            hpos: get("style:horizontal-pos"),
            hrel: if get("style:horizontal-rel").is_empty() && page { "page".into() } else { get("style:horizontal-rel") },
            vpos: get("style:vertical-pos"),
            vrel: if get("style:vertical-rel").is_empty() && page { "page".into() } else { get("style:vertical-rel") },
            wrap: get("style:wrap"),
            dist_mm: {
                let all = g.get("fo:margin").and_then(|v| len_mm(v));
                let one = |k: &str| g.get(k).and_then(|v| len_mm(v)).or(all).unwrap_or(0.0);
                [one("fo:margin-left"), one("fo:margin-right"), one("fo:margin-top"), one("fo:margin-bottom")]
            },
            behind: get("style:run-through") == "background",
            z: n.attr("draw:z-index").and_then(|v| v.parse().ok()).unwrap_or(0),
            anchor_type,
            shift: (0.0, 0.0),
        }
    }

    /// The box the object takes on the page, after its turn: left, top, right, bottom
    pub fn around(&self) -> [f32; 4] {
        let (s, c) = self.rot.to_radians().sin_cos();
        let (hw, hh) = ((self.w_mm * c.abs() + self.h_mm * s.abs()) / 2.0, (self.w_mm * s.abs() + self.h_mm * c.abs()) / 2.0);
        let (cx, cy) = (self.x_mm + self.w_mm / 2.0, self.y_mm + self.h_mm / 2.0);
        [cx - hw, cy - hh, cx + hw, cy + hh]
    }

    /// Where a picture anchored as a character stands in the height of its
    /// line. LibreOffice puts `top`, `middle` and `bottom` relative to the
    /// baseline as the picture's bottom, centre and top on the baseline, and
    /// relative to the line as the line's top, centre and bottom; `from-top`
    /// is an offset from the baseline in both. `char` is read like `baseline`
    /// (checked on LibreOffice 25.2's PDF)
    pub fn char_valign(&self) -> typeset::ImgVAlign {
        use typeset::ImgVAlign as V;
        let line = self.vrel == "line";
        match self.vpos.as_str() {
            "from-top" => V::FromBaseline(self.y_mm),
            "middle" if line => V::LineMiddle,
            "middle" => V::BaselineMiddle,
            "bottom" if line => V::LineBottom,
            "bottom" => V::BaselineBottom,
            "top" if line => V::LineTop,
            _ if self.dist_mm[2] > 0.0 || self.dist_mm[3] > 0.0 => V::Margins { top_mm: self.dist_mm[2].max(0.0), bottom_mm: self.dist_mm[3].max(0.0) },
            _ => V::Baseline,
        }
    }

    fn h_from(&self) -> &'static str {
        match self.hrel.as_str() {
            "page" | "page-start" => "page",
            "page-content" => "margin",
            "page-start-margin" => "leftMargin",
            "page-end-margin" => "rightMargin",
            "char" => "character",
            _ => "column",
        }
    }

    fn v_from(&self) -> &'static str {
        match self.vrel.as_str() {
            "page" => "page",
            "page-content" => "margin",
            "char" | "line" | "baseline" => "line",
            _ => "paragraph",
        }
    }
}

/// `a:xfrm@rot`, in 60,000ths of a degree
fn rot_attr(degrees: f32) -> String {
    if degrees.abs() < 0.001 { String::new() } else { format!(r#" rot="{}""#, (degrees * 60_000.0).round() as i64) }
}

fn emu(mm: f32) -> i64 {
    (mm * 36000.0).round() as i64
}

/// The `w:r` that holds the drawing. `inner` is the `a:graphic` element
pub fn anchor(p: &Place, inner: &str, name: &str, id: u32) -> String {
    let h = match p.hpos.as_str() {
        "left" | "center" | "right" | "inside" | "outside" => format!("<wp:align>{}</wp:align>", p.hpos),
        _ => format!("<wp:posOffset>{}</wp:posOffset>", emu(p.x_mm)),
    };
    let v = match p.vpos.as_str() {
        "top" | "bottom" | "inside" | "outside" => format!("<wp:align>{}</wp:align>", p.vpos),
        "middle" => "<wp:align>center</wp:align>".to_string(),
        _ => format!("<wp:posOffset>{}</wp:posOffset>", emu(p.y_mm)),
    };
    let wrap = match p.wrap.as_str() {
        "parallel" | "biggest" => r#"<wp:wrapSquare wrapText="bothSides"/>"#,
        // LibreOffice sets the text on the side with more room only (measured, 25.2/26.8)
        "dynamic" => r#"<wp:wrapSquare wrapText="largest"/>"#,
        "left" => r#"<wp:wrapSquare wrapText="left"/>"#,
        "right" => r#"<wp:wrapSquare wrapText="right"/>"#,
        "none" => r#"<wp:wrapTopAndBottom/>"#,
        _ => "<wp:wrapNone/>",
    };
    // `relativeHeight` is the order; a box behind the text is told by `behindDoc`
    let z = 251_658_240 + i64::from(p.z.max(0));
    format!(
        concat!(
            r#"<w:r xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
            r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
            r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<w:drawing><wp:anchor distT="{dt}" distB="{db}" distL="{dl}" distR="{dr}" simplePos="0" relativeHeight="{z}" "#,
            r#"behindDoc="{behind}" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="{hf}">{h}</wp:positionH>"#,
            r#"<wp:positionV relativeFrom="{vf}">{v}</wp:positionV>"#,
            r#"<wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>{wrap}"#,
            r#"<wp:docPr id="{id}" name="{name}"/><wp:cNvGraphicFramePr/>{inner}</wp:anchor></w:drawing></w:r>"#
        ),
        z = z,
        dl = emu(p.dist_mm[0]),
        dr = emu(p.dist_mm[1]),
        dt = emu(p.dist_mm[2]),
        db = emu(p.dist_mm[3]),
        behind = if p.behind { 1 } else { 0 },
        hf = p.h_from(),
        vf = p.v_from(),
        h = h,
        v = v,
        cx = emu(p.w_mm),
        cy = emu(p.h_mm),
        wrap = wrap,
        id = id,
        name = escape(name),
        inner = inner,
    )
}

/// The box around two boxes
fn both(b: Option<[f32; 4]>, one: [f32; 4]) -> [f32; 4] {
    match b {
        Some(b) => [b[0].min(one[0]), b[1].min(one[1]), b[2].max(one[2]), b[3].max(one[3])],
        None => one,
    }
}

/// The box around everything in a group (`draw:g`), as the coordinates in the file say it
pub fn group_box(group: &crate::xml::Node) -> Option<[f32; 4]> {
    let none = Props::default();
    group.nodes().fold(None, |b, c| {
        let one = match c.name.as_str() {
            "draw:g" | "draw:a" => group_box(c),
            "draw:line" => {
                let v = |k: &str| c.attr(k).and_then(len_mm).unwrap_or(0.0);
                let (x1, y1, x2, y2) = (v("svg:x1"), v("svg:y1"), v("svg:x2"), v("svg:y2"));
                Some([x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)])
            }
            n if n.starts_with("draw:") => Some(Place::of(c, &none).around()),
            _ => None,
        };
        one.map_or(b, |o| Some(both(b, o)))
    })
}

/// A drawing that stands in the line (`wp:inline`): one shape, or a group of the shapes and the
/// pictures `children`, each an anchor as [`anchor`] makes it with the box it stands in. `None`
/// when there is nothing in it. The second value is the box of the whole (x, y, width, height)
pub fn inline(children: &[(String, Place)], id: u32) -> Option<(String, [f32; 4])> {
    let mut b: Option<[f32; 4]> = None;
    for (_, p) in children {
        // A turned object takes the room of the box around it
        b = Some(both(b, p.around()));
    }
    let [x0, y0, x1, y1] = b?;
    let (w, h) = (x1 - x0, y1 - y0);
    let cut = |a: &str, open: &str, close: &str| -> Option<String> {
        // (what stands before the graphic is the note, whose text is escaped)
        let i = a.find(open)?;
        let e = a.rfind(close)? + close.len();
        (i < e).then(|| a[i..e].to_string())
    };
    let inner = match children {
        [(a, p)] if p.rot == 0.0 => cut(a, "<a:graphic ", "</a:graphic>")?,
        _ => {
            let mut kids = String::new();
            for (a, p) in children {
                let x = cut(a, "<wps:wsp>", "</wps:wsp>").or_else(|| cut(a, "<pic:pic ", "</pic:pic>"))?;
                kids.push_str(&x.replacen(r#"<a:off x="0" y="0"/>"#, &format!(r#"<a:off x="{}" y="{}"/>"#, emu(p.x_mm - x0), emu(p.y_mm - y0)), 1));
            }
            let (cx, cy) = (emu(w), emu(h));
            format!(
                concat!(
                    r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">"#,
                    r#"<a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup">"#,
                    r#"<wpg:wgp xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:cNvGrpSpPr/>"#,
                    r#"<wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/><a:chOff x="0" y="0"/><a:chExt cx="{cx}" cy="{cy}"/></a:xfrm></wpg:grpSpPr>"#,
                    r#"{kids}</wpg:wgp></a:graphicData></a:graphic>"#
                ),
                cx = cx,
                cy = cy,
                kids = kids
            )
        }
    };
    let mut note = Node { name: "inline".into(), attrs: vec![("w".into(), emu(w).to_string()), ("h".into(), emu(h).to_string())], kids: Vec::new() };
    for (a, _) in children {
        note.kids.push(Kid::Node(Node { name: "child".into(), attrs: vec![("xml".into(), a.clone())], kids: Vec::new() }));
    }
    let xml = format!(
        concat!(
            r#"<w:r xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
            r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
            r#"xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{}" cy="{}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
            r#"<wp:docPr id="{}" name="shape"/><wp:cNvGraphicFramePr/>{}</wp:inline></w:drawing></w:r>"#
        ),
        emu(w),
        emu(h),
        id,
        inner
    );
    Some((attach_note(&xml, &note.to_xml()), [x0, y0, w, h]))
}

/// The anchors of the objects of an [`inline`] drawing as the model has it now: the text, the
/// fill and the line of a single shape come from it, and a drawing that got another size gives
/// its objects their share of it
pub fn children_of(a: &str, note: &Node) -> Vec<String> {
    let mut kids: Vec<String> = note.nodes().filter(|k| k.name == "child").filter_map(|k| k.attr("xml").map(str::to_string)).collect();
    let graphic = |x: &str| Some((x.find("<a:graphic ")?, x.rfind("</a:graphic>")?));
    let is_group = a.contains("<wpg:wgp");
    if let ([one], false, Some((i, e))) = (kids.as_mut_slice(), is_group, graphic(a)) {
        if let Some((from, to)) = graphic(one) {
            one.replace_range(from..to, &a[i..e]);
        }
    }
    let size = |k: &str| {
        let i = a.find("<wp:extent ")?;
        let v = a[i..].split_once(&format!("{k}=\""))?.1.split_once('"')?.0;
        Some((v.parse::<f64>().ok()?, note.attr(if k == "cx" { "w" } else { "h" })?.parse::<f64>().ok()?))
    };
    if let (Some((w, w0)), Some((h, h0))) = (size("cx"), size("cy")) {
        if (w - w0).abs() > 180.0 || (h - h0).abs() > 180.0 {
            let (kx, ky) = (if w0 > 0.0 { w / w0 } else { 1.0 }, if h0 > 0.0 { h / h0 } else { 1.0 });
            for k in &mut kids {
                scale(k, kx, ky);
            }
        }
    }
    kids
}

/// Scales the place and the size an anchor states
fn scale(a: &mut String, kx: f64, ky: f64) {
    let end = a.find("<wp:docPr").unwrap_or(a.len());
    let mut head = a[..end].to_string();
    for (from, open, close, k) in [
        ("<wp:positionH", "<wp:posOffset>", "<", kx),
        ("<wp:positionV", "<wp:posOffset>", "<", ky),
        ("<wp:extent", "cx=\"", "\"", kx),
        ("<wp:extent", "cy=\"", "\"", ky),
    ] {
        let Some(at) = head.find(from) else { continue };
        let Some(i) = head[at..].find(open).map(|i| at + i + open.len()) else { continue };
        let Some(e) = head[i..].find(close).map(|e| i + e) else { continue };
        if let Ok(v) = head[i..e].parse::<f64>() {
            head.replace_range(i..e, &((v * k).round() as i64).to_string());
        }
    }
    a.replace_range(..end, &head);
}

/// The relationship a picture anchor names (`r:embed`)
pub fn picture_rid(a: &str) -> Option<&str> {
    Some(a.split_once("<a:blip r:embed=\"")?.1.split_once('"')?.0)
}

/// How a picture is shown in its box: cut (`fo:clip`, shares of the picture's size from the left,
/// the top, the right and the bottom) and mirrored left to right (`style:mirror`)
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Shown {
    pub crop: Option<[f32; 4]>,
    pub mirrored: bool,
}

impl Shown {
    /// Of a graphic style and the file of the picture: the lengths of `fo:clip` are measured on the
    /// picture's own size. LibreOffice 26.8 does not mirror `vertical` in a text document
    pub fn of(g: &Props, bytes: &[u8]) -> Shown {
        let rect = g.get("fo:clip").and_then(|v| v.trim().strip_prefix("rect(")?.strip_suffix(')'));
        let edges: Vec<f32> = rect
            .map(|r| r.split([',', ' ']).filter(|x| !x.is_empty()).map(|x| crate::len_mm(x).unwrap_or(0.0)).collect())
            .unwrap_or_default();
        let crop = match edges[..] {
            [t, r, b, l] if edges.iter().any(|e| e.abs() > 0.005) => book::form::picture_mm(bytes).map(|(w, h)| [l / w, t / h, r / w, b / h]),
            _ => None,
        };
        let crop = crop.filter(|[l, t, r, b]| l + r < 1.0 && t + b < 1.0);
        Shown { crop, mirrored: g.get("style:mirror").is_some_and(|m| m.split_whitespace().any(|x| x == "horizontal")) }
    }

    /// The same cut as offsets of the whole picture from its box ([`ooxml::shown_of`])
    pub fn fill(&self) -> Option<[f32; 4]> {
        self.crop.map(|[l, t, r, b]| {
            let (w, h) = (1.0 - l - r, 1.0 - t - b);
            [-l / w, -t / h, -r / w, -b / h]
        })
    }
}

/// A picture
pub fn picture(p: &Place, rid: &str, shown: Shown) -> String {
    let src = shown.crop.map(|c| {
        let [l, t, r, b] = c.map(|x| (x * 100_000.0).round() as i64);
        format!(r#"<a:srcRect l="{l}" t="{t}" r="{r}" b="{b}"/>"#)
    });
    format!(
        concat!(
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">"#,
            r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<pic:nvPicPr><pic:cNvPr id="1" name="picture"/><pic:cNvPicPr/></pic:nvPicPr>"#,
            r#"<pic:blipFill><a:blip r:embed="{rid}"/>{src}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
            r#"<pic:spPr><a:xfrm{rot}{flip}><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>"#,
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#
        ),
        rid = rid,
        src = src.unwrap_or_default(),
        rot = rot_attr(p.rot),
        flip = if shown.mirrored { r#" flipH="1""# } else { "" },
        cx = emu(p.w_mm),
        cy = emu(p.h_mm),
    )
}

/// What the box looks like: its geometry, fill, line and the text inside
#[derive(Debug, Default, Clone)]
pub struct Look {
    /// A text box as high as its text needs (`fo:min-height` of `draw:text-box`), which the
    /// layout works out ([`typeset::Sheet::box_heights`])
    pub grows: bool,
    /// A text box as wide as its text needs too (`fo:min-width`, a frame with no `svg:width`)
    pub widens: bool,
    pub prst: String,
    /// `RRGGBB`, or None for no fill
    pub fill: Option<String>,
    pub line: Option<(String, f32)>,
    /// The preset dash of the line (`a:prstDash`); None is a solid line
    pub dash: Option<&'static str>,
    /// The decorations at the start and the end of the line (`a:headEnd`, `a:tailEnd`)
    pub ends: book::ends::LineEnds,
    /// The relationship of the picture that fills the shape, stretched to its box
    pub picture: Option<String>,
    /// Where that picture lies when it reaches past the box: the offsets of its edges
    /// (left, top, right, bottom) in shares of the box (`a:fillRect`)
    pub picture_at: Option<[f32; 4]>,
    /// How opaque the fill and the line are (0 to 1; `draw:opacity` and
    /// `svg:stroke-opacity`). None is opaque
    pub fill_alpha: Option<f32>,
    pub line_alpha: Option<f32>,
    /// A gradient fill (`a:gradFill`) that stands in place of `fill`
    pub grad: Option<String>,
    /// WordprocessingML paragraphs of the text in the box
    pub text: Option<String>,
    /// Insets (left, top, right, bottom) in mm
    pub inset: [f32; 4],
    /// `t`, `ctr` or `b`
    pub anchor: &'static str,
    /// The form (`a:prstGeom` with its adjust values, or `a:custGeom`); `prst` alone when None
    pub form: Option<String>,
    /// Mirrored along the line's direction (a line from the bottom left)
    pub flip_v: bool,
    pub flip_h: bool,
}

/// A colour (`a:srgbClr`) with `a:alpha` when it is not opaque (ECMA-376 20.1.2.3.1)
fn colour_xml(c: &str, a: Option<f32>) -> String {
    match a {
        Some(a) if a < 0.999 => format!(r#"<a:srgbClr val="{c}"><a:alpha val="{}"/></a:srgbClr>"#, (a.clamp(0.0, 1.0) * 100_000.0).round() as i64),
        _ => format!(r#"<a:srgbClr val="{c}"/>"#),
    }
}

/// An opacity as ODF writes it: a percentage (`40%`) or a number (`0.4`)
pub fn opacity_of(v: &str) -> Option<f32> {
    let v = v.trim();
    match v.strip_suffix('%') {
        Some(p) => p.trim().parse::<f32>().ok().map(|p| (p / 100.0).clamp(0.0, 1.0)),
        None => v.parse::<f32>().ok().map(|p| p.clamp(0.0, 1.0)),
    }
}

/// A percentage or a fraction as ODF writes it (`40%`, `0.4`), as a fraction
fn frac_of(v: &str) -> Option<f32> {
    opacity_of(v)
}

/// An angle of a `draw:gradient` in degrees: `45deg`, `0.5rad` or, as ODF 1.1 wrote it, a number
/// of tenths of a degree
fn angle_of(v: &str) -> Option<f32> {
    let v = v.trim();
    if let Some(d) = v.strip_suffix("deg") {
        return d.trim().parse().ok();
    }
    if let Some(r) = v.strip_suffix("rad") {
        return r.trim().parse::<f32>().ok().map(f32::to_degrees);
    }
    v.parse::<f32>().ok().map(|t| t / 10.0)
}

/// A colour `RRGGBB` as its three channels
pub fn rgb_hex(v: &str) -> Option<[f32; 3]> {
    rgb_of(v)
}

fn rgb_of(v: &str) -> Option<[f32; 3]> {
    let h = v.trim().strip_prefix('#').unwrap_or(v.trim());
    if h.len() != 6 {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f32::from);
    Some([c(0)?, c(2)?, c(4)?])
}

/// The colour stops of a `draw:gradient`: the stops LibreOffice 7.6 and later write
/// (`loext:gradient-stop`), or the start and the end colour scaled by their intensities
fn colour_stops(g: &crate::xml::Node) -> Option<Vec<(f32, [f32; 3])>> {
    let stops: Vec<(f32, [f32; 3])> = g
        .nodes()
        .filter(|n| n.name == "loext:gradient-stop")
        .filter_map(|n| Some((frac_of(n.attr("svg:offset")?)?, rgb_of(n.attr("loext:color-value")?)?)))
        .collect();
    if stops.len() >= 2 {
        return Some(stops);
    }
    let scaled = |colour: &str, intensity: &str| {
        let k = g.attr(intensity).and_then(frac_of).unwrap_or(1.0);
        rgb_of(g.attr(colour)?).map(|c| [c[0] * k, c[1] * k, c[2] * k])
    };
    Some(vec![(0.0, scaled("draw:start-color", "draw:start-intensity")?), (1.0, scaled("draw:end-color", "draw:end-intensity")?)])
}

/// The opacity stops of a `draw:opacity`: `loext:opacity-stop`, or the opacity at the start and
/// at the end
fn opacity_stops(o: &crate::xml::Node) -> Vec<(f32, f32)> {
    let stops: Vec<(f32, f32)> = o
        .nodes()
        .filter(|n| n.name == "loext:opacity-stop")
        .filter_map(|n| Some((frac_of(n.attr("svg:offset")?)?, frac_of(n.attr("svg:stop-opacity")?)?)))
        .collect();
    if stops.len() >= 2 {
        return stops;
    }
    let at = |k: &str| o.attr(k).and_then(frac_of).unwrap_or(1.0);
    vec![(0.0, at("draw:start")), (1.0, at("draw:end"))]
}

fn lerp_at<T: Copy>(stops: &[(f32, T)], p: f32, mix: impl Fn(T, T, f32) -> T) -> T {
    let mut sorted = stops.to_vec();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if p <= sorted[0].0 {
        return sorted[0].1;
    }
    for w in sorted.windows(2) {
        if p <= w[1].0 {
            let span = (w[1].0 - w[0].0).max(1e-6);
            return mix(w[0].1, w[1].1, ((p - w[0].0) / span).clamp(0.0, 1.0));
        }
    }
    sorted[sorted.len() - 1].1
}

/// **A gradient fill of an odt as `a:gradFill`** (ECMA-376 20.1.8.33), so that it is drawn the way a
/// docx's is. `gradient` is the `draw:gradient` the style names, `opacity` the `draw:opacity` it
/// names for the transparency, and `solid` the colour of a solid fill that has such a
/// transparency. `alpha` multiplies every stop (`draw:opacity` of the style).
///
/// ODF's angle runs counter-clockwise from the top to the bottom, DrawingML's clockwise from the
/// left to the right, so a linear gradient turns by `90 - angle` degrees. An axial gradient has
/// its start colour in the middle, and the gradients that follow the shape (radial, ellipsoid,
/// square, rectangular) their start colour on the outside, where DrawingML starts from the
/// middle: their stops run the other way. `draw:border` is the share at the start that keeps the
/// start colour
pub fn gradient_fill(gradient: Option<&crate::xml::Node>, opacity: Option<&crate::xml::Node>, solid: Option<[f32; 3]>, alpha: f32) -> Option<String> {
    let geometry = gradient.or(opacity)?;
    let colours: Vec<(f32, [f32; 3])> = match gradient {
        Some(g) => colour_stops(g)?,
        None => vec![(0.0, solid?), (1.0, solid?)],
    };
    let opacities: Vec<(f32, f32)> = opacity.map(opacity_stops).unwrap_or_else(|| vec![(0.0, 1.0), (1.0, 1.0)]);
    let mut positions: Vec<f32> = colours.iter().map(|c| c.0).chain(opacities.iter().map(|o| o.0)).collect();
    positions.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    positions.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let mix3 = |a: [f32; 3], b: [f32; 3], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
    let mut stops: Vec<(f32, [f32; 3], f32)> = positions
        .iter()
        .map(|&p| (p, lerp_at(&colours, p, mix3), lerp_at(&opacities, p, |a, b, t| a + (b - a) * t) * alpha))
        .collect();
    let border = geometry.attr("draw:border").and_then(frac_of).unwrap_or(0.0).clamp(0.0, 0.95);
    if border > 0.0 {
        let first = stops[0];
        for s in &mut stops {
            s.0 = border + s.0 * (1.0 - border);
        }
        stops.insert(0, (0.0, first.1, first.2));
    }
    let style = geometry.attr("draw:style").unwrap_or("linear");
    let around = matches!(style, "radial" | "ellipsoid" | "square" | "rectangular");
    let stops: Vec<(f32, [f32; 3], f32)> = match style {
        "axial" => {
            let mut v: Vec<_> = stops.iter().rev().map(|s| (0.5 - s.0 / 2.0, s.1, s.2)).collect();
            v.extend(stops.iter().skip(1).map(|s| (0.5 + s.0 / 2.0, s.1, s.2)));
            v
        }
        _ if around => stops.iter().rev().map(|s| (1.0 - s.0, s.1, s.2)).collect(),
        _ => stops,
    };
    let mut gs = String::new();
    for (p, c, a) in &stops {
        let hex = format!("{:02X}{:02X}{:02X}", c[0].round().clamp(0.0, 255.0) as u8, c[1].round().clamp(0.0, 255.0) as u8, c[2].round().clamp(0.0, 255.0) as u8);
        gs.push_str(&format!(r#"<a:gs pos="{}">{}</a:gs>"#, (p.clamp(0.0, 1.0) * 100_000.0).round() as i64, colour_xml(&hex, Some(*a))));
    }
    let direction = if around {
        let pc = |k: &str| (geometry.attr(k).and_then(frac_of).unwrap_or(0.5) * 100_000.0).round() as i64;
        let (cx, cy) = (pc("draw:cx"), pc("draw:cy"));
        let path = if matches!(style, "radial" | "ellipsoid") { "circle" } else { "rect" };
        // `radial` is a circle that reaches the corners and `square` a square, where DrawingML
        // has an ellipse and a rectangle of the shape's size: `odf` names the style
        let odf = if matches!(style, "radial" | "square") { format!(r#" odf="{style}""#) } else { String::new() };
        format!(r#"<a:path path="{path}"{odf}><a:fillToRect l="{cx}" t="{cy}" r="{}" b="{}"/></a:path>"#, 100_000 - cx, 100_000 - cy)
    } else {
        let theta = geometry.attr("draw:angle").and_then(angle_of).unwrap_or(0.0);
        format!(r#"<a:lin ang="{}" scaled="0"/>"#, ((90.0 - theta).rem_euclid(360.0) * 60_000.0).round() as i64)
    };
    Some(format!(r#"<a:gradFill rotWithShape="1"><a:gsLst>{gs}</a:gsLst>{direction}</a:gradFill>"#))
}

/// A drawn shape or a text box
pub fn shape(p: &Place, l: &Look) -> String {
    let fill = match &l.fill {
        _ if l.grad.is_some() => l.grad.clone().unwrap_or_default(),
        // (LibreOffice 26.8 stretches the picture upright to the box around the turned shape)
        _ if l.picture.is_some() => format!(
            r#"<a:blipFill rotWithShape="0"><a:blip r:embed="{}"/><a:stretch><a:fillRect{}/></a:stretch></a:blipFill>"#,
            l.picture.as_deref().unwrap_or_default(),
            l.picture_at.map(|v| {
                let [l, t, r, b] = v.map(|x| (x * 100_000.0).round() as i64);
                format!(r#" l="{l}" t="{t}" r="{r}" b="{b}""#)
            }).unwrap_or_default()
        ),
        Some(c) => format!(r#"<a:solidFill>{}</a:solidFill>"#, colour_xml(c, l.fill_alpha)),
        None => "<a:noFill/>".to_string(),
    };
    let line = match &l.line {
        Some((c, w)) => format!(
            r#"<a:ln w="{}"><a:solidFill>{}</a:solidFill>{}{}</a:ln>"#,
            (w * 12700.0).round() as i64,
            colour_xml(c, l.line_alpha),
            l.dash.map(|d| format!(r#"<a:prstDash val="{d}"/>"#)).unwrap_or_default(),
            book::ends::to_xml(&l.ends)
        ),
        None => "<a:ln><a:noFill/></a:ln>".to_string(),
    };
    let txbx = l
        .text
        .as_ref()
        .map(|t| format!("<wps:txbx><w:txbxContent>{t}</w:txbxContent></wps:txbx>"))
        .unwrap_or_default();
    format!(
        concat!(
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">"#,
            r#"<a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm{rot}{flip}><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>"#,
            r#"{form}{fill}{line}</wps:spPr>{txbx}"#,
            r#"<wps:bodyPr rot="0" vert="horz" wrap="{wrap}" lIns="{l}" tIns="{t}" rIns="{r}" bIns="{b}" "#,
            r#"anchor="{anchor}" anchorCtr="0">{fit}</wps:bodyPr></wps:wsp></a:graphicData></a:graphic>"#
        ),
        wrap = if l.widens { "none" } else { "square" },
        fit = if l.grows { "<a:spAutoFit/>" } else { "<a:noAutofit/>" },
        rot = rot_attr(p.rot),
        flip = match (l.flip_h, l.flip_v) {
            (true, true) => r#" flipH="1" flipV="1""#,
            (true, false) => r#" flipH="1""#,
            (false, true) => r#" flipV="1""#,
            (false, false) => "",
        },
        cx = emu(p.w_mm),
        cy = emu(p.h_mm),
        form = match &l.form {
            Some(f) => f.clone(),
            None => format!(r#"<a:prstGeom prst="{}"><a:avLst/></a:prstGeom>"#, if l.prst.is_empty() { "rect" } else { &l.prst }),
        },
        fill = fill,
        line = line,
        txbx = txbx,
        l = emu(l.inset[0]),
        t = emu(l.inset[1]),
        r = emu(l.inset[2]),
        b = emu(l.inset[3]),
        anchor = if l.anchor.is_empty() { "t" } else { l.anchor },
    )
}

/// The attributes of an ODF element that name a style of the file; a save names its own styles
const STYLE_REFS: [&str; 4] = ["draw:style-name", "draw:text-style-name", "draw:class-names", "presentation:style-name"];

/// What an ODF shape (or group) says that DrawingML does not: its element, its attributes, the
/// properties of its own graphic style (`gp`) and the children that are not text (the geometry,
/// the title) and the parent of its style. A save writes the shape back from it
pub fn note_node(name: &str, n: &Node, own_style: &Props, parent: Option<String>) -> Node {
    let mut attrs = vec![("element".to_string(), n.name.clone())];
    attrs.extend(parent.map(|p| ("parent".to_string(), p)));
    attrs.extend(n.attrs.iter().filter(|(k, _)| !STYLE_REFS.contains(&k.as_str())).cloned());
    let mut kids = vec![Kid::Node(Node { name: "gp".into(), attrs: own_style.iter().map(|(k, v)| (k.clone(), v.clone())).collect(), kids: Vec::new() })];
    for c in n.nodes() {
        // A group keeps its title and description (the shapes in it are notes of their own)
        let kept = if name == "grp" { matches!(c.name.as_str(), "svg:title" | "svg:desc") } else { !matches!(c.name.as_str(), "text:p" | "text:h" | "text:list" | "draw:text-box" | "draw:image" | "loext:table") };
        if kept {
            kids.push(Kid::Node(c.clone()));
        }
    }
    Node { name: name.into(), attrs, kids }
}

const NOTE_URI: &str = "urn:officework:odf";

/// Put a note (as XML text) into the extension list of the drawing's properties
/// (`wp:docPr`, ECMA-376 20.4.2.5), where a reader that does not know it passes it on
pub fn attach_note(anchor_xml: &str, note: &str) -> String {
    let text = note.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    anchor_xml.replacen(
        "/><wp:cNvGraphicFramePr/>",
        &format!(
            r#"><a:extLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:ext uri="{NOTE_URI}"><ow:odf xmlns:ow="{NOTE_URI}">{text}</ow:odf></a:ext></a:extLst></wp:docPr><wp:cNvGraphicFramePr/>"#
        ),
        1,
    )
}

/// Put the note of a shape into its anchor, together with the anchor as the reader made it
/// (without the text). A save compares the anchor of the model with that copy: what differs was
/// edited after the file was read and is written from the model; the rest comes from the note
pub fn attach_shape(anchor_xml: &str, mut note: Node, shift: (f32, f32)) -> String {
    let mut orig = anchor_xml.to_string();
    if let (Some(a), Some(b)) = (orig.find("<w:txbxContent>"), orig.rfind("</w:txbxContent>")) {
        orig.replace_range(a + "<w:txbxContent>".len()..b, "");
    }
    let mut attrs = vec![("xml".into(), orig)];
    if shift != (0.0, 0.0) {
        attrs.extend([("dx".into(), format!("{:.4}", shift.0)), ("dy".into(), format!("{:.4}", shift.1))]);
    }
    note.kids.push(Kid::Node(Node { name: "orig".into(), attrs, kids: Vec::new() }));
    attach_note(anchor_xml, &note.to_xml())
}

/// The note of an anchor, if it has one
pub fn note_of(anchor_xml: &str) -> Option<Node> {
    // Only the properties of the drawing itself count: the text of a text box can hold drawings
    let d = anchor_xml.find("<wp:docPr")?;
    let tag_end = anchor_xml[d..].find('>')? + d;
    if anchor_xml[..tag_end].ends_with('/') {
        return None;
    }
    let d_end = anchor_xml[d..].find("</wp:docPr>")? + d;
    let anchor_xml = &anchor_xml[..d_end];
    let i = anchor_xml[d..].find("<ow:odf")? + d;
    let from = anchor_xml[i..].find('>')? + i + 1;
    let to = anchor_xml[from..].find("</ow:odf>")? + from;
    let xml = anchor_xml[from..to].replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    crate::xml::parse(&xml).nodes().next().cloned()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_anchored_picture_is_counted_from_the_page_and_stands_behind() {
        let p = Place {
            anchor_type: "page".into(),
            x_mm: 10.0,
            y_mm: 20.0,
            w_mm: 100.0,
            h_mm: 50.0,
            hrel: "page".into(),
            vrel: "page".into(),
            behind: true,
            wrap: "run-through".into(),
            ..Default::default()
        };
        let x = anchor(&p, &picture(&p, "rId1", Shown::default()), "p", 1);
        assert!(x.contains(r#"<wp:positionH relativeFrom="page"><wp:posOffset>360000</wp:posOffset>"#), "{x}");
        assert!(x.contains(r#"<wp:positionV relativeFrom="page"><wp:posOffset>720000</wp:posOffset>"#));
        assert!(x.contains(r#"behindDoc="1""#));
        assert!(x.contains(r#"<wp:extent cx="3600000" cy="1800000"/>"#));
        assert!(x.contains("<wp:wrapNone/>"));
    }

    #[test]
    fn an_aligned_box_takes_an_alignment() {
        let p = Place {
            hpos: "center".into(),
            hrel: "page-content".into(),
            vpos: "top".into(),
            vrel: "paragraph".into(),
            ..Default::default()
        };
        let x = anchor(&p, "", "s", 2);
        assert!(x.contains(r#"relativeFrom="margin"><wp:align>center</wp:align>"#));
        assert!(x.contains(r#"relativeFrom="paragraph"><wp:align>top</wp:align>"#));
    }

    /// LibreOffice 26.8 (2026-12-11, `tools/odt_wrap_samples.py`): the margins of a frame are the
    /// distance to the text, and `dynamic` sets the text on the side with more room only
    #[test]
    fn the_margins_of_a_frame_are_the_distance_and_dynamic_takes_the_larger_side() {
        let p = Place { wrap: "dynamic".into(), dist_mm: [1.0, 2.0, 3.0, 4.0], w_mm: 10.0, h_mm: 10.0, ..Default::default() };
        let x = anchor(&p, "", "s", 1);
        assert!(x.contains(r#"distT="108000" distB="144000" distL="36000" distR="72000""#), "{x}");
        assert!(x.contains(r#"<wp:wrapSquare wrapText="largest"/>"#));
        let q = Place { wrap: "biggest".into(), ..Default::default() };
        assert!(anchor(&q, "", "s", 1).contains(r#"wrapText="bothSides""#));
    }
}

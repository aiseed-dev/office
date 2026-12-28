//! Text wrapping around floating drawings: pictures, shapes, text boxes, groups and SmartArt
//! that a docx anchors with `wp:anchor` (ECMA-376 20.4.2.3) and a wrapping element:
//! `wrapSquare` 20.4.2.17, `wrapTight` 20.4.2.19, `wrapThrough` 20.4.2.18 (both with
//! `wrapPolygon` 20.4.2.16) and `wrapTopAndBottom` 20.4.2.20. `wrapNone` 20.4.2.15 wraps nothing.
//!
//! The rules were measured in Word 16.0 build 20625 (Windows 11, 2026-12-11) with
//! `tools/word_wrap_samples.py`; DESIGN.adoc has the numbers:
//!
//! * A line is narrowed by a float when its box (top to top + height) meets the float's box
//!   enlarged by `distT`/`distB` and `wp:effectExtent` (square and top-and-bottom; tight and
//!   through use the polygon and ignore the effect extent). A line that starts exactly at the
//!   lower edge still counts as meeting it.
//! * Beside the float the line has the free stretches of the paragraph's width: left of it
//!   and right of it (`wrapText` bothSides), or only one side (left, right, largest).
//!   The float's side takes `distL`/`distR` and, for square, the effect extent.
//! * A stretch narrower than 18 pt (360 twips) is not used. A word wider than the stretch is
//!   not put into it either.
//! * A line that finds no usable stretch moves down to just under the float (0.125 pt below its
//!   lower edge). Top-and-bottom floats move every line that meets them.
//! * Tight and through follow the polygon: the line is as narrow as the polygon is widest
//!   over the line's height.


const EMU_MM: f32 = 1.0 / 36000.0;
/// The narrowest stretch Word puts text into: 18 pt
pub const MIN_ROOM_MM: f32 = 18.0 * 25.4 / 72.0;
/// A line whose top is within this of a float's lower edge still meets it
const EDGE_MM: f32 = 0.02;
/// A drawing aligned on the lower edge of its line (or of its paragraph, in ODF) stands this far (mm)
/// above the edge, so that the next line, which starts at the edge, does not meet it (the paper
/// side uses the same)
pub const LINE_EDGE_MM: f32 = 0.03;
/// Where Word starts the line it moves under a float: 0.125 pt below the edge
pub const BELOW_MM: f32 = 0.044;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Both,
    Left,
    Right,
    Largest,
}

#[derive(Clone, Debug)]
pub enum FloatKind {
    Square,
    /// The polygon of `wrapTight`/`wrapThrough`, in sheet mm
    Polygon(Vec<(f32, f32)>),
    TopBottom,
}

/// A floating drawing as the text sees it, in sheet mm (x from the left margin, y down the
/// continuous sheet)
#[derive(Clone, Debug)]
pub struct Float {
    pub kind: FloatKind,
    pub side: Side,
    /// The extent box: x0, x1, y0, y1
    pub ext: [f32; 4],
    /// distL, distR, distT, distB
    pub dist: [f32; 4],
    /// effectExtent l, r, t, b (zero for tight and through)
    pub eff: [f32; 4],
    /// The top of the body of the page the float stands on (Ctx::margin_top)
    pub page: f32,
    /// Lines whose box ends above this y are not moved by the float (f32::MIN: none). In an ODF
    /// document a top-and-bottom drawing counted from its anchor's line leaves that line and the
    /// ones above it where they are (LibreOffice 26.8.3.1, tdf146597)
    pub clear_above: f32,
}

impl Float {
    /// The float `dy` lower
    pub fn shifted(&self, dy: f32) -> Float {
        let mut f = self.clone();
        f.ext[2] += dy;
        f.ext[3] += dy;
        f.page += dy;
        if f.clear_above > f32::MIN {
            f.clear_above += dy;
        }
        if let FloatKind::Polygon(p) = &mut f.kind {
            for q in p.iter_mut() {
                q.1 += dy;
            }
        }
        f
    }

    /// The vertical range the float keeps text out of
    pub fn y_range(&self) -> (f32, f32) {
        (self.ext[2] - self.eff[2] - self.dist[2], self.ext[3] + self.eff[3] + self.dist[3])
    }

    pub fn bottom(&self) -> f32 {
        self.y_range().1
    }

    /// Does a line box `top..bot` meet the float? A line that starts exactly at the float's
    /// lower edge meets it; a line that ends exactly at the float's upper edge does not (Word
    /// keeps the line of the paragraph above a top-and-bottom picture whose top is that line's
    /// lower edge, `pic_tb_full`)
    pub fn hits(&self, top: f32, bot: f32) -> bool {
        let (a, b) = self.y_range();
        top <= b + EDGE_MM && bot > a + EDGE_MM && bot > self.clear_above + EDGE_MM
    }

    /// The stretch of x the float takes from a line box `top..bot`, with the distances
    pub fn x_span(&self, top: f32, bot: f32) -> (f32, f32) {
        match &self.kind {
            FloatKind::Polygon(p) if !p.is_empty() => {
                let (y0, y1) = (self.ext[2], self.ext[3]);
                // The polygon is widened by the distances like a box: the line meets what lies
                // within `distB` above its top and `distT` below its foot (Word 16.0, a triangle
                // with distT 5: the text right of it starts 3.8 pt further right, 5 pt of slope)
                let (bt, bb) = ((top - self.dist[3]).clamp(y0, y1), (bot + self.dist[2]).clamp(y0, y1));
                let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                for i in 0..p.len() {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    let (ya, yb) = (a.1.min(b.1), a.1.max(b.1));
                    let (s, e) = (ya.max(bt), yb.min(bb));
                    if s > e {
                        continue;
                    }
                    let at = |y: f32| if (b.1 - a.1).abs() < 1e-6 { None } else { Some(a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1)) };
                    for x in [at(s), at(e)].into_iter().flatten().chain(if (b.1 - a.1).abs() < 1e-6 { vec![a.0, b.0] } else { vec![] }) {
                        lo = lo.min(x);
                        hi = hi.max(x);
                    }
                }
                if lo > hi {
                    (self.ext[0] - self.dist[0], self.ext[1] + self.dist[1])
                } else {
                    (lo - self.dist[0], hi + self.dist[1])
                }
            }
            _ => (self.ext[0] - self.eff[0] - self.dist[0], self.ext[1] + self.eff[1] + self.dist[1]),
        }
    }
}

/// The floats of one run of the layout, kept for the next run (see `layout`)
#[derive(Default)]
pub struct Hints {
    /// Per anchor paragraph: its block number, the top of its first line, and its floats
    pub floats: Vec<(usize, f32, Vec<Float>)>,
    /// Some float reaches above the first line of its anchor paragraph
    pub reach_up: bool,
    /// Some drawing of an ODF paragraph stands aligned on the paragraph's height, which is only
    /// known after the paragraph is laid out: set the document again with the heights known
    pub dynamic: bool,
    /// Per block of an ODF document: the height of the paragraph after its text wrapped
    /// (mm, the top of its first line to the foot of its last line)
    pub para_h: std::collections::HashMap<usize, f32>,
    /// Per drawing aligned on its line (docx; by its block and the anchor XML): where the line stood before the
    /// text wrapped, as its top below the top of the page body, and its height. The next run
    /// puts the drawing there, the paper side takes the height
    pub line_box: std::collections::HashMap<(usize, String), (f32, f32)>,
    /// The drawings of an odt and its empty paragraphs
    pub covers: Covers,
    /// Per block: the top of the page body its first line stood on (NaN when unknown)
    pages: Vec<f32>,
}

impl Hints {
    pub fn set_page(&mut self, bi: usize, top: f32) {
        if self.pages.len() <= bi {
            self.pages.resize(bi + 1, f32::NAN);
        }
        self.pages[bi] = top;
    }

    pub fn page(&self, bi: usize) -> Option<f32> {
        self.pages.get(bi).copied().filter(|p| !p.is_nan())
    }
}

/// What the layout knows about the page and the anchor paragraph when a drawing is anchored
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    /// Top of the anchor paragraph, space before included
    pub para_top: f32,
    /// Top of the first line of the paragraph
    pub line_top: f32,
    /// Left edge of the paragraph's text
    pub indent: f32,
    /// The column's width
    pub col_w: f32,
    pub page_left: f32,
    pub page_w: f32,
    pub page_h: f32,
    /// Top of the page's body (the line top at the top margin)
    pub margin_top: f32,
    /// Top margin of the page
    pub top_mm: f32,
    pub body_h: f32,
    /// Height of the line that holds the anchor (a drawing aligned on its line)
    pub line_h: f32,
    /// An ODF document (LibreOffice's rules for a drawing's place)
    pub odf: bool,
    /// Height of the anchor paragraph after the text wrapped, when an earlier run measured it
    pub para_h: Option<f32>,
    /// The sizes of the text boxes that are as big as their text ([`text_box_sizes`])
    pub box_sizes: Option<&'a std::collections::HashMap<String, BoxSize>>,
}

/// The size of a text box that is as high (and as wide) as its text needs, in mm
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoxSize {
    pub h_mm: f32,
    /// The width of a box whose text does not wrap (`wrap="none"`)
    pub w_mm: Option<f32>,
    /// What each digit after the first of a page number in it adds to that width
    pub digit_mm: f32,
}

impl BoxSize {
    /// The width on the page with this printed number
    pub fn width_on(&self, number: usize) -> Option<f32> {
        self.w_mm.map(|w| w + self.digit_mm * number.max(1).ilog10() as f32)
    }
}

/// **The text boxes that are as high as their text needs** (`a:spAutoFit`, ECMA-376 21.1.2.1.4),
/// each by the XML of its anchor, with their sizes. Only for a file of LibreOffice, where
/// the frame says its least height (`fo:min-height`) and the program works out the rest; the
/// other files hold the height the program that wrote them worked out. A box whose text does not
/// wrap (`wrap="none"`, 21.1.2.1.1; a frame with `fo:min-width`) is as wide as its longest line
pub fn text_box_sizes(doc: &crate::Document, m: &crate::Metrics) -> std::collections::HashMap<String, BoxSize> {
    let mut out = std::collections::HashMap::new();
    if !doc.odf_source || doc.text_boxes.is_empty() {
        return out;
    }
    let base_pt = doc.style_pt(None).unwrap_or(doc.base_pt());
    let page = doc.page.unwrap_or_default();
    doc.each_anchor(&mut |a| {
        // (the last one: the text of the box comes before it and can hold boxes of its own)
        let Some(body) = a.rfind("<wps:bodyPr").map(|i| &a[i..]).filter(|b| b.contains("<a:spAutoFit/>")) else { return };
        if out.contains_key(a) {
            return;
        }
        let Some(blocks) = crate::txbx::text_box_contents(a).first().and_then(|c| doc.text_boxes.get(*c)) else { return };
        let Some(ext) = open_tag(a, "<wp:extent") else { return };
        let Some(body) = open_tag(body, "<wps:bodyPr") else { return };
        let ins = |k: &str| attr_f(body, k) * EMU_MM;
        let (sides, least) = (ins("lIns") + ins("rIns"), attr_f(ext, "cx") * EMU_MM);
        let lay = |w: f32, num: &str| crate::layout_text_box(blocks, m, w, base_pt, Some(doc), num, num);
        let mut size = BoxSize::default();
        if attr(body, "wrap").as_deref() == Some("none") {
            let room = page.w_mm - page.left_mm - page.right_mm - sides;
            // (a hair more than the line, so that it does not wrap in its own width)
            let wide = |num: &str| (longest_line_mm(&lay(room, num)) + 0.05 + sides).max(least);
            let w = wide("0");
            size.w_mm = Some(w);
            size.digit_mm = wide("00") - w;
        }
        let laid = lay((size.w_mm.unwrap_or(least) - sides).max(1.0), "0");
        size.h_mm = (text_box_used_mm(&laid) + ins("tIns") + ins("bIns")).max(attr_f(ext, "cy") * EMU_MM);
        out.insert(a.to_string(), size);
    });
    out
}

/// The width of the longest line, from its first letter to its last
fn longest_line_mm(laid: &crate::Sheet) -> f32 {
    laid.lines
        .iter()
        .filter_map(|l| Some(l.cells.last()?.x_mm + l.cells.last()?.w_mm - l.cells.first()?.x_mm))
        .fold(0.0f32, f32::max)
}

/// The room the content of a text box needs, from the top of its text area to the foot of the lowest
/// line, of the lowest cell of its tables or of the rule under it
pub fn text_box_used_mm(laid: &crate::Sheet) -> f32 {
    let lines = laid.lines.iter().map(|l| l.y_mm + crate::foot_mm(laid, l));
    let cells = laid.cell_boxes.iter().map(|c| c.top_mm + c.h_mm);
    let rules = laid.rules.iter().map(|r| r.at[1].max(r.at[3]) + if r.at[1] == r.at[3] { r.pt * 25.4 / 72.0 / 2.0 } else { 0.0 });
    lines.chain(cells).chain(rules).fold(0.0f32, f32::max) + crate::BASE_UP_MM
}

/// The space above the paragraph (`before` mm) when the drawing's vertical position counts from the
/// paragraph, whose top is above its first line by it (Word 16.0: with 15 pt before the paragraph a
/// picture at offset 0 stands at the paragraph's top, `spb_sq_both`); 0 for any other base
pub fn space_above(a: &str, before: f32) -> f32 {
    match position(a, "<wp:positionV") {
        Some((from, _, _)) if from == "paragraph" => before,
        _ => 0.0,
    }
}

fn attr(tag: &str, key: &str) -> Option<String> {
    let pat = format!(" {key}=\"");
    let i = tag.find(&pat)? + pat.len();
    let e = tag[i..].find('"')?;
    Some(tag[i..i + e].to_string())
}

fn attr_f(tag: &str, key: &str) -> f32 {
    attr(tag, key).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0)
}

fn open_tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let i = s.find(name)?;
    let e = s[i..].find('>')? + i;
    Some(&s[i..e])
}

/// The offset or alignment of `positionH`/`positionV`: (relativeFrom, offset mm, align)
/// Does the drawing count its vertical position from its paragraph or line?
pub fn counts_from_paragraph(a: &str) -> bool {
    matches!(position(a, "<wp:positionV"), Some((f, _, _)) if f == "paragraph" || f == "line")
}

fn position(s: &str, name: &str) -> Option<(String, f32, Option<String>)> {
    let i = s.find(name)?;
    let end = s[i..].find(&format!("</{}", &name[1..]))? + i;
    let body = &s[i..end];
    let from = attr(&body[..body.find('>')?], "relativeFrom")?;
    let off = body
        .find("<wp:posOffset>")
        .and_then(|k| {
            let v = k + 14;
            body[v..].find('<').and_then(|e| body[v..v + e].trim().parse::<f32>().ok())
        })
        .map_or(0.0, |n| n * EMU_MM);
    let align = body.find("<wp:align>").and_then(|k| {
        let v = k + 10;
        body[v..].find('<').map(|e| body[v..v + e].trim().to_string())
    });
    Some((from, off, align))
}

/// A floating drawing aligned (`wp:align`) on the line that holds the anchor
pub fn aligned_on_line(a: &str) -> bool {
    a.contains("<wp:anchor ") && matches!(position(a, "<wp:positionV"), Some((from, _, Some(_))) if from == "line")
}

/// A floating drawing aligned (`wp:align`) on its paragraph
pub fn aligned_on_paragraph(a: &str) -> bool {
    a.contains("<wp:anchor ") && matches!(position(a, "<wp:positionV"), Some((from, _, Some(_))) if from == "paragraph")
}

/// Where a drawing `h` high stands in a box `room` high, by `wp:align`
pub fn align_in(align: &str, room: f32, h: f32) -> f32 {
    match align {
        "center" => (room - h) / 2.0,
        "bottom" => room - h,
        _ => 0.0,
    }
}

/// A floating drawing whose vertical position counts from the line that holds the anchor
pub fn from_line(a: &str) -> bool {
    a.contains("<wp:anchor ") && matches!(position(a, "<wp:positionV"), Some((from, _, _)) if from == "line")
}

/// **The drawings of an anchor's XML** (`wp:anchor` and `wp:inline`), each from its start to its own
/// end: the text of a box can hold drawings, which belong to the box and are not given
pub fn outer_drawings(a: &str) -> Vec<std::ops::Range<usize>> {
    const OPEN: [&str; 2] = ["<wp:anchor", "<wp:inline"];
    const CLOSE: [&str; 2] = ["</wp:anchor>", "</wp:inline>"];
    let first = |from: usize, tags: [&str; 2]| tags.iter().filter_map(|t| a[from..].find(t).map(|k| (from + k, from + k + t.len()))).min();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some((start, _)) = first(at, OPEN) {
        let (mut e, mut depth) = (start, 0usize);
        loop {
            match (first(e, OPEN), first(e, CLOSE)) {
                (Some((o, end)), Some((c, _))) if o < c => (e, depth) = (end, depth + 1),
                (_, Some((_, end))) => (e, depth) = (end, depth - 1),
                (_, None) => return out,
            }
            if depth == 0 {
                break;
            }
        }
        out.push(start..e);
        at = e;
    }
    out
}

/// The floating drawings of an anchor's XML, each up to the first one in its own text
fn floating(a: &str) -> impl Iterator<Item = &str> {
    outer_drawings(a).into_iter().map(|r| &a[r]).filter(|one| one.starts_with("<wp:anchor ")).map(|one| &one[..one[1..].find("<wp:anchor ").map_or(one.len(), |k| k + 1)])
}

/// The floats that the drawings of an anchor (the XML of one run) hang on the paragraph
pub fn parse_floats(a: &str, c: &Ctx) -> Vec<Float> {
    let grown = c.box_sizes.and_then(|b| b.get(a)).copied();
    floating(a).filter_map(|one| parse_one(one, grown, c)).collect()
}

/// Where a floating drawing stands: x, y, width, height in sheet mm
fn place(s: &str, grown: Option<BoxSize>, c: &Ctx) -> Option<[f32; 4]> {
    let ext = open_tag(s, "<wp:extent")?;
    let w = grown.and_then(|g| g.w_mm).unwrap_or(attr_f(ext, "cx") * EMU_MM);
    let h = grown.map_or(attr_f(ext, "cy") * EMU_MM, |g| g.h_mm);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (hf, hoff, halign) = position(s, "<wp:positionH")?;
    let (vf, voff, valign) = position(s, "<wp:positionV")?;
    let x = match (hf.as_str(), halign.as_deref()) {
        // (the paper side counts these from where the paragraph's text starts, so does this)
        ("column" | "margin", Some("center")) => c.indent + (c.col_w - w) / 2.0,
        ("column" | "margin", Some("right" | "outside")) => c.indent + c.col_w - w,
        ("column" | "margin", Some(_)) => c.indent,
        ("column" | "margin", None) => c.indent + hoff,
        ("page", Some("center")) => (c.page_w - w) / 2.0 - c.page_left,
        ("page", Some("right")) => c.page_w - w - c.page_left,
        ("page" | "leftMargin" | "insideMargin" | "outsideMargin", Some(_)) => -c.page_left,
        ("page" | "leftMargin" | "insideMargin" | "outsideMargin", None) => -c.page_left + hoff,
        // Word moves a picture that would stick out at the right edge of the page back in (`pic_sq_both_h_rightMargin_0`)
        ("rightMargin", None) => (c.col_w + hoff).min(c.page_w - c.page_left - w),
        ("character", None) => c.indent + hoff,
        _ => hoff,
    };
    let page_edge = c.margin_top - c.top_mm;
    let bottom_mm = c.page_h - c.top_mm - c.body_h;
    // The area the position counts in: where it starts and how high it is. The inside margin is
    // the top margin and the outside margin the bottom one (an odd page; Word 16.0 puts a picture
    // at offset 100 pt of `insideMargin` 100 pt from the top of the page)
    let (v0, vh) = match vf.as_str() {
        "page" => (page_edge, c.page_h),
        "topMargin" | "insideMargin" => (page_edge, c.top_mm),
        "bottomMargin" | "outsideMargin" => (page_edge + c.page_h - bottom_mm, bottom_mm),
        _ => (c.margin_top, c.body_h),
    };
    let y = match (vf.as_str(), valign.as_deref()) {
        // LibreOffice aligns on the height of the paragraph after its text wrapped around the
        // drawing (26.8.3.1, 2026-12-11); the height is known from an earlier run
        ("paragraph", Some(al)) if c.odf => {
            let eps = if al == "bottom" { LINE_EDGE_MM } else { 0.0 };
            c.para_top + align_in(al, c.para_h.unwrap_or(h), h) - eps
        }
        // Word 16.0 (2026-12-11) ignores the alignment of a drawing counted from its paragraph:
        // it stands at the top of the paragraph
        ("paragraph", _) => c.para_top + voff,
        // Word aligns on the box of the line that holds the anchor, `inside` and `outside` as
        // `bottom`, and keeps the drawing under the top of the page body
        ("line", Some(al)) if !c.odf => {
            let al = if matches!(al, "inside" | "outside") { "bottom" } else { al };
            // (a drawing on the line's lower edge does not meet the next line, whose top is that edge:
            // Word 16.0, `valign_line_bottom`; the edge is taken `LINE_EDGE_MM` up)
            let eps = if al == "bottom" { LINE_EDGE_MM } else { 0.0 };
            (c.line_top + align_in(al, c.line_h, h) - eps).max(c.margin_top)
        }
        ("line", _) => c.line_top + voff,
        (_, Some("center")) => v0 + (vh - h) / 2.0,
        (_, Some("bottom")) => v0 + vh - h,
        (_, Some(_)) => v0,
        (_, None) => v0 + voff,
    };
    // LibreOffice (26.8.3.1, 2026-12-11) moves a drawing counted from its paragraph up only when
    // it would cross the bottom edge of the page; it may stand in the bottom margin
    let y = if c.odf && matches!(vf.as_str(), "paragraph" | "line") { y.min(page_edge + c.page_h - h) } else { y };
    Some([x, y, w, h])
}

/// **The room the floating drawings of an anchor take on the page of an odt, whatever the text
/// does about them** (x0, x1, y0, y1 in sheet mm, with their distances): behind the text and in
/// front of it too ([`Covers`])
pub fn drawing_boxes(a: &str, c: &Ctx) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    for one in floating(a) {
        let (Some(head), Some([x, y, w, h])) = (open_tag(one, "<wp:anchor "), place(one, c.box_sizes.and_then(|b| b.get(a)).copied(), c)) else { continue };
        let d = |k: &str| attr_f(head, k) * EMU_MM;
        out.push([x - d("distL"), x + w + d("distR"), y - d("distT"), y + h + d("distB")]);
    }
    out
}

/// **The drawings that lie over the empty paragraphs of an odt.** An empty paragraph that
/// LibreOffice does not format is as high as its Western face; with any drawing over it, behind
/// the text too, it is formatted and as high as its mark. MEASURED on 26.8.3.1 (2026-12-26) with
/// 12pt MS Gothic over Liberation Serif: 13.8pt, and 17.4pt under a rectangle as big as the page
/// (behind, in front, in a group) or beside the middle of the line; a drawing in the margin alone
/// changes nothing
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Covers {
    drawings: Vec<(Page, [f32; 4])>,
    empty: Vec<(Page, [f32; 4])>,
    /// Where the body of the first page and of the page after each break begins, and the height of
    /// the body of a page (mm)
    pages: (Vec<f32>, f32),
    /// The drawings are those of an earlier run
    known: bool,
    /// A drawing was found to lie over an empty paragraph that was set before it
    pub late: bool,
}

/// A page of the continuous sheet: the number of the break it follows, how many full pages come
/// between, and where its body begins (mm)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Page {
    no: (usize, usize),
    top: f32,
}

impl Covers {
    /// The covers for the next run, which knows all drawings from the start
    pub fn next_run(&self) -> Covers {
        Covers { drawings: self.drawings.clone(), known: true, ..Default::default() }
    }

    pub fn set_pages(&mut self, tops: Vec<f32>, body_h: f32) {
        self.pages = (tops, body_h);
    }

    fn page_of(&self, y: f32) -> Page {
        let (tops, body) = (&self.pages.0, self.pages.1.max(1.0));
        let from = tops.iter().rposition(|t| *t <= y + 0.01).unwrap_or(0);
        let top = tops.get(from).copied().unwrap_or(0.0);
        let full = ((y - top) / body).floor().max(0.0);
        Page { no: (from, full as usize), top: top + full * body }
    }

    fn meet(a: &[f32; 4], b: &[f32; 4]) -> bool {
        a[0] < b[1] && b[0] < a[1] && a[2] < b[3] && b[2] < a[3]
    }

    /// A drawing anchored on the page whose body holds the line at `line`
    pub fn add(&mut self, line: f32, at: [f32; 4]) {
        if self.known {
            return;
        }
        let page = self.page_of(line);
        self.late |= self.empty.iter().any(|(p, e)| p.no == page.no && Covers::meet(&at, e));
        self.drawings.push((page, at));
    }

    /// Whether a drawing lies over the empty paragraph with the box `at` (x0, x1, y0, y1)
    pub fn over(&mut self, at: [f32; 4]) -> bool {
        let page = self.page_of(at[2]);
        let hit = self.drawings.iter().filter(|(p, _)| p.no == page.no).any(|(p, d)| {
            // (the lines above may have moved the page since the run before)
            let dy = page.top - p.top;
            Covers::meet(&[d[0], d[1], d[2] + dy, d[3] + dy], &at)
        });
        self.empty.push((page, at));
        hit
    }
}

fn parse_one(s: &str, grown: Option<BoxSize>, c: &Ctx) -> Option<Float> {
    let head = open_tag(s, "<wp:anchor ")?;
    let (wrap_name, kind_is_tb) = if s.contains("<wp:wrapTopAndBottom") {
        ("<wp:wrapTopAndBottom", true)
    } else if s.contains("<wp:wrapSquare") {
        ("<wp:wrapSquare", false)
    } else if s.contains("<wp:wrapTight") {
        ("<wp:wrapTight", false)
    } else if s.contains("<wp:wrapThrough") {
        ("<wp:wrapThrough", false)
    } else {
        return None;
    };
    let wrap_tag = open_tag(s, wrap_name)?;
    let side = match attr(wrap_tag, "wrapText").as_deref() {
        Some("left") => Side::Left,
        Some("right") => Side::Right,
        Some("largest") => Side::Largest,
        _ => Side::Both,
    };
    let [x, y, w, h] = place(s, grown, c)?;
    let (vf, _, _) = position(s, "<wp:positionV")?;
    let dist = [attr_f(head, "distL") * EMU_MM, attr_f(head, "distR") * EMU_MM, attr_f(head, "distT") * EMU_MM, attr_f(head, "distB") * EMU_MM];
    let polygon = (wrap_name == "<wp:wrapTight" || wrap_name == "<wp:wrapThrough").then(|| {
        let i = s.find("<wp:wrapPolygon")?;
        let e = s[i..].find("</wp:wrapPolygon>")? + i;
        let body = &s[i..e];
        let mut pts = Vec::new();
        for tag in ["<wp:start", "<wp:lineTo"] {
            let mut r = body;
            while let Some(k) = r.find(tag) {
                let t_end = r[k..].find('>').map_or(r.len(), |e| e + k);
                let t = &r[k..t_end];
                pts.push((k + body.len() - r.len(), attr_f(t, "x"), attr_f(t, "y")));
                r = &r[t_end..];
            }
        }
        pts.sort_by_key(|p| p.0);
        let poly: Vec<(f32, f32)> = pts
            .into_iter()
            .map(|(_, px, py)| (x + px / 21600.0 * w, y + py / 21600.0 * h))
            .collect();
        (poly.len() >= 3).then_some(poly)
    });
    let polygon = polygon.flatten();
    let eff_tag = open_tag(s, "<wp:effectExtent").unwrap_or("");
    let eff = [attr_f(eff_tag, "l") * EMU_MM, attr_f(eff_tag, "r") * EMU_MM, attr_f(eff_tag, "t") * EMU_MM, attr_f(eff_tag, "b") * EMU_MM];
    let kind = if kind_is_tb {
        FloatKind::TopBottom
    } else if let Some(p) = polygon {
        FloatKind::Polygon(p)
    } else {
        FloatKind::Square
    };
    let eff = if matches!(kind, FloatKind::Polygon(_)) { [0.0; 4] } else { eff };
    // A line of LibreOffice that does not fit above the foot of the page's body starts the next page, which the
    // drawing (it may stand in the bottom margin) does not reach: the text there is set as it is without it.
    // Text pushed under a top-and-bottom drawing goes on to that page too
    let y_end = if c.odf && matches!(vf.as_str(), "paragraph" | "line") { (y + h).min(c.margin_top + c.body_h - if kind_is_tb { 0.0 } else { c.line_h } - 0.05).max(y) } else { y + h };
    // ODF 1.3 20.393 style:wrap="none" with 20.387 style:vertical-rel="char" or "line": the text of the
    // anchor's own line and of the lines above it is not set around the drawing
    let clear_above = if c.odf && kind_is_tb && vf == "line" { c.line_top + c.line_h } else { f32::MIN };
    Some(Float { kind, side, ext: [x, x + w, y, y_end], dist, eff, page: c.margin_top, clear_above })
}

#[derive(Clone, Debug)]
pub struct Slot {
    /// Left edge and width of the stretch the line is set in
    pub x0: f32,
    pub width: f32,
    /// Top of the row the stretch belongs to
    pub top: f32,
    /// False for the second and later stretches of one row (the text continues beside a float)
    pub new_row: bool,
    /// The row meets a float, so a word that does not fit may be refused
    pub constrained: bool,
}

/// The rows a paragraph's lines fall into: the stretches each row offers and where rows move
/// under floats. The breaker asks for the width of line `k` ([`WrapPlan::width`]) and may
/// refuse a stretch a word does not fit in ([`WrapPlan::reject`]); the placing of the lines
/// then reads [`WrapPlan::slots`].
pub struct WrapPlan<'a> {
    floats: &'a [Float],
    left: f32,
    right: f32,
    lh: f32,
    /// Where the text's own box starts in the row and how high it is: on a document grid the
    /// row is the grid's pitch and the text stands in the middle of it
    box_off: f32,
    box_h: f32,
    next_top: f32,
    row_top: f32,
    row_bottom: f32,
    pending: std::collections::VecDeque<(f32, f32)>,
    constrained: bool,
    pub slots: Vec<Slot>,
}

impl<'a> WrapPlan<'a> {
    /// `top` is the top of the paragraph's first line, `lh` the height of a line, `box_h` the
    /// height of the text in it (less than `lh` on a document grid; Word keeps it in the middle
    /// of the row, `grid_tight_tri`)
    pub fn new(floats: &'a [Float], left: f32, right: f32, top: f32, lh: f32, box_h: f32) -> Self {
        let box_h = box_h.min(lh);
        WrapPlan {
            floats, left, right, lh, box_off: (lh - box_h) / 2.0, box_h, next_top: top, row_top: top, row_bottom: top,
            pending: Default::default(), constrained: false, slots: Vec::new(),
        }
    }

    fn open_row(&mut self) {
        let mut top = self.next_top;
        loop {
            let (bt, bb) = (top + self.box_off, top + self.box_off + self.box_h);
            let hit: Vec<&Float> = self.floats.iter().filter(|f| f.hits(bt, bb)).collect();
            if hit.is_empty() {
                self.pending = std::iter::once((self.left, self.right)).collect();
                self.constrained = false;
                self.row_bottom = top;
                break;
            }
            let below = hit.iter().map(|f| f.bottom()).fold(f32::MIN, f32::max) + BELOW_MM;
            let tb_below = hit.iter().filter(|f| matches!(f.kind, FloatKind::TopBottom)).map(|f| f.bottom()).fold(f32::MIN, f32::max);
            if tb_below > f32::MIN {
                top = tb_below + BELOW_MM;
                continue;
            }
            let segs = free_stretches(&hit, bt, bb, self.left, self.right);
            if segs.is_empty() {
                top = below;
                continue;
            }
            self.pending = segs.into_iter().collect();
            self.constrained = true;
            self.row_bottom = below;
            break;
        }
        self.row_top = top;
        self.next_top = top + self.lh;
    }

    fn push_next(&mut self) {
        let new_row = self.pending.is_empty();
        if new_row {
            self.open_row();
        }
        let (a, b) = self.pending.pop_front().unwrap_or((self.left, self.right));
        self.slots.push(Slot { x0: a, width: b - a, top: self.row_top, new_row, constrained: self.constrained });
    }

    /// The width line `k` may have; makes the slots up to `k`
    pub fn width(&mut self, k: usize) -> f32 {
        while self.slots.len() <= k {
            self.push_next();
        }
        self.slots[k].width
    }

    /// The first-line indent of the paragraph where line `k` (the first) stands in its stretch.
    /// A hanging indent (negative) does not pull the line out of a stretch that begins right of
    /// the paragraph's own left edge; a positive indent is added to the stretch's start (Word
    /// 16.0, `ind_hang_leftobj` and `ind_first_leftobj`)
    pub fn first_indent(&self, k: usize, first: f32) -> f32 {
        match self.slots.get(k) {
            Some(s) if first < 0.0 && s.x0 > self.left + 0.01 => 0.0,
            _ => first,
        }
    }

    pub fn can_reject(&self, k: usize) -> bool {
        self.slots.len() == k + 1 && self.slots[k].constrained
    }

    /// The stretch of line `k` takes no word: use the next stretch of the row, or move the
    /// line under the floats it meets
    pub fn reject(&mut self, k: usize) {
        // The stretch that takes the place of the refused one is in the same row; if the refused
        // stretch opened the row, so does this one (else the line stands at the height of the
        // line before it and the lines of the paragraph are drawn on top of each other)
        let opened = self.slots.get(k).is_some_and(|s| s.new_row);
        self.slots.truncate(k);
        if self.pending.is_empty() {
            self.next_top = self.row_bottom + BELOW_MM;
        }
        self.push_next();
        if let Some(s) = self.slots.last_mut() {
            s.new_row |= opened;
        }
    }
}

/// The stretches of `left..right` the floats leave to a line box `top..bot`
fn free_stretches(hit: &[&Float], top: f32, bot: f32, left: f32, right: f32) -> Vec<(f32, f32)> {
    let mut occ: Vec<(f32, f32)> = Vec::new();
    for f in hit {
        let (xa, xb) = f.x_span(top, bot);
        match f.side {
            Side::Both => occ.push((xa, xb)),
            Side::Left => occ.push((xa, f32::MAX)),
            Side::Right => occ.push((f32::MIN, xb)),
            Side::Largest => {
                if right - xb >= xa - left {
                    occ.push((f32::MIN, xb));
                } else {
                    occ.push((xa, f32::MAX));
                }
            }
        }
    }
    occ.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut free = Vec::new();
    let mut x = left;
    for (a, b) in occ {
        if a > x {
            free.push((x, a.min(right)));
        }
        x = x.max(b);
        if x >= right {
            break;
        }
    }
    if x < right {
        free.push((x, right));
    }
    free.retain(|(a, b)| b - a >= MIN_ROOM_MM - 0.01);
    free
}

/// The numbers are from Word 16.0 build 20625 (Windows 11, 2026-12-11): `tools/word_wrap_samples.py`
/// makes the docx files, Word's PDFs give the lines. Page A4, margins 72 pt, `ＭＳ 明朝` 10.5 pt
/// (a line of 13.625 pt, a character of 10.5 pt), so the column is 451.3 pt wide and starts at x = 0
/// here.
#[cfg(test)]
mod tests {
    use super::*;

    const PT: f32 = 25.4 / 72.0;
    const LH: f32 = 13.625 * PT;
    const COL: f32 = 451.3 * PT;

    fn ctx() -> Ctx<'static> {
        Ctx {
            para_top: 13.625 * PT, line_top: 13.625 * PT, indent: 0.0, col_w: COL, page_left: 72.0 * PT, page_w: 595.3 * PT,
            page_h: 841.9 * PT, margin_top: 0.0, top_mm: 72.0 * PT, body_h: 697.9 * PT,
            line_h: LH, odf: false, para_h: None, box_sizes: None,
        }
    }

    /// An anchored picture of `w` x `h` pt with the wrapping element `wrap`, `dist` = l, t, r, b pt
    fn anchor(h_off: f32, v_off: f32, w: f32, h: f32, wrap: &str, dist: [f32; 4], eff: [f32; 4]) -> String {
        let e = |v: f32| (v * 12700.0) as i64;
        format!(
            "<w:drawing><wp:anchor distT=\"{}\" distB=\"{}\" distL=\"{}\" distR=\"{}\" simplePos=\"0\" behindDoc=\"0\">\
             <wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"column\"><wp:posOffset>{}</wp:posOffset></wp:positionH>\
             <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>{}</wp:posOffset></wp:positionV>\
             <wp:extent cx=\"{}\" cy=\"{}\"/><wp:effectExtent l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>{}\
             <wp:docPr id=\"1\" name=\"o\"/></wp:anchor></w:drawing>",
            e(dist[1]), e(dist[3]), e(dist[0]), e(dist[2]), e(h_off), e(v_off), e(w), e(h), e(eff[0]), e(eff[1]), e(eff[2]), e(eff[3]), wrap)
    }

    fn floats(a: &str) -> Vec<Float> {
        parse_floats(a, &ctx())
    }

    /// The rows of the first `n` lines: (x0 pt, width pt, top pt, new row)
    fn rows(fl: &[Float], n: usize) -> Vec<(f32, f32, f32, bool)> {
        let mut p = WrapPlan::new(fl, 0.0, COL, 13.625 * PT, LH, LH);
        (0..n).map(|k| { p.width(k); let s = &p.slots[k]; (s.x0 / PT, s.width / PT, s.top / PT, s.new_row) }).collect()
    }

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.15, "{a} vs Word {b}");
    }

    /// wrapSquare bothSides, 120 x 80 pt in the middle (x 165 pt): six lines hold a stretch on each
    /// side (15 characters each), the seventh is whole
    #[test]
    fn square_both_sides_leaves_a_stretch_on_each_side() {
        let fl = floats(&anchor(165.0, 0.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"bothSides\"/>", [0.0; 4], [0.0; 4]));
        let r = rows(&fl, 14);
        for k in 0..6 {
            near(r[2 * k].0, 0.0);
            near(r[2 * k].1, 165.0);
            assert!(r[2 * k].3 && !r[2 * k + 1].3, "row {k}");
            near(r[2 * k + 1].0, 285.0);
            near(r[2 * k + 1].1, 166.3);
        }
        near(r[12].1, 451.3);
        assert!(r[12].3 && r[13].3);
        near(r[12].2, 13.625 + 6.0 * 13.625);
    }

    /// wrapSquare left, or right, with the picture at the column's edge: no stretch on the allowed
    /// side, so the first line starts just under the picture (165.75 - 85.625 = 80.1 below the
    /// picture's top, Word's PDF)
    #[test]
    fn a_side_with_no_room_moves_the_text_under_the_picture() {
        let fl = floats(&anchor(0.0, 0.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"left\"/>", [0.0; 4], [0.0; 4]));
        let r = rows(&fl, 3);
        near(r[0].2, 13.625 + 80.0);
        near(r[0].1, 451.3);
        let fl = floats(&anchor(0.0, 0.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"right\"/>", [0.0; 4], [0.0; 4]));
        let r = rows(&fl, 3);
        near(r[0].0, 120.0);
        near(r[0].1, 331.3);
    }

    /// `largest` takes the larger side: the picture at 150 pt leaves 150 on the left and 181.3 on
    /// the right
    #[test]
    fn largest_takes_the_wider_side() {
        let fl = floats(&anchor(150.0, 0.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"largest\"/>", [0.0; 4], [0.0; 4]));
        let r = rows(&fl, 2);
        near(r[0].0, 270.0);
        near(r[0].1, 181.3);
        let fl = floats(&anchor(181.0, 0.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"largest\"/>", [0.0; 4], [0.0; 4]));
        let r = rows(&fl, 2);
        near(r[0].0, 0.0);
        near(r[0].1, 181.0);
    }

    /// A stretch under 18 pt is not used (Word: 17 pt refused, 18 pt takes one character of
    /// 10.5 pt; 7 pt text in a 16 pt stretch is refused too)
    #[test]
    fn a_stretch_narrower_than_18_pt_is_not_used() {
        for (gap, used) in [(14.0, false), (17.0, false), (17.9, false), (18.0, true), (22.0, true)] {
            let fl = floats(&anchor(0.0, 0.0, 451.3 - gap, 60.0, "<wp:wrapSquare wrapText=\"bothSides\"/>", [0.0; 4], [0.0; 4]));
            let r = rows(&fl, 1);
            if used {
                near(r[0].1, gap);
                near(r[0].2, 13.625);
            } else {
                near(r[0].2, 13.625 + 60.0);
            }
        }
    }

    /// Distances and the effect extent: the text starts `distR` right of a picture at the column's
    /// left edge (201.1 - 192 = 9.1), `effectExtent` r adds to it (198.1: 6) and both add (207.1);
    /// the rows end with the first line whose top is not under the lower edge plus `distB` and `b`
    #[test]
    fn distances_and_the_effect_extent_widen_the_picture() {
        let a = |dist, eff| anchor(0.0, 10.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"bothSides\"/>", dist, eff);
        let r = rows(&floats(&a([7.0, 5.0, 9.0, 11.0], [0.0; 4])), 11);
        near(r[0].0, 129.0);
        near(r[0].1, 451.3 - 129.0);
        // lines of top 13.625 k from 0: the 8th (k = 7, top 95.4) is narrowed, the 9th (top 109) is not
        near(r[7].0, 129.0);
        near(r[8].0, 0.0);
        let r = rows(&floats(&a([0.0; 4], [3.0, 4.0, 6.0, 8.0])), 11);
        near(r[0].0, 126.0);
        // effect extent b 8 and distB 11: the line that starts at 13.625 + 10 + 80 + 8 + 11 - ... is narrowed
        let r = rows(&floats(&a([7.0, 5.0, 9.0, 11.0], [3.0, 4.0, 6.0, 8.0])), 12);
        near(r[0].0, 135.0);
        // Word 16.0: the top of the 9th line is exactly the lower edge (9 x 13.625 = 10 + 80 + 8 + 11
        // under the paragraph's top + 13.625) and is still narrowed; the 10th is not
        near(r[8].0, 135.0);
        near(r[9].0, 0.0);
    }

    /// wrapTight/wrapThrough with a rectangle polygon is the same as square, and the effect
    /// extent does not count (Word: text at 192.1 with `r` 6 and `b` 8, and the lines end where
    /// the picture does)
    #[test]
    fn a_rectangle_polygon_is_square_without_the_effect_extent() {
        let poly = "<wp:wrapTight wrapText=\"bothSides\"><wp:wrapPolygon edited=\"0\"><wp:start x=\"0\" y=\"0\"/><wp:lineTo x=\"0\" y=\"21600\"/>\
                    <wp:lineTo x=\"21600\" y=\"21600\"/><wp:lineTo x=\"21600\" y=\"0\"/><wp:lineTo x=\"0\" y=\"0\"/></wp:wrapPolygon></wp:wrapTight>";
        let r = rows(&floats(&anchor(0.0, 10.0, 120.0, 80.0, poly, [0.0; 4], [3.0, 4.0, 6.0, 8.0])), 9);
        near(r[0].0, 120.0);
        // the 8th line (top 95.4) is narrowed; the 9th (top 109) is not: 10 + 80 = 90 is the lower edge
        near(r[6].0, 120.0);
        near(r[7].0, 0.0);
    }

    /// A triangle polygon (apex at the top): line k is as narrow as the triangle is at the line's
    /// lower edge. Word: left text of 20, 19, 18, 17, 16, 15 characters of 10.5 pt, and the right
    /// text starts at 307.2 - 72 = 235.2, 245.5, 255.7, 265.9, 276.2, 285.1 (the line at the foot
    /// reaches the full width)
    #[test]
    fn a_triangle_polygon_follows_its_slope() {
        let poly = "<wp:wrapTight wrapText=\"bothSides\"><wp:wrapPolygon edited=\"0\"><wp:start x=\"0\" y=\"21600\"/><wp:lineTo x=\"10800\" y=\"0\"/>\
                    <wp:lineTo x=\"21600\" y=\"21600\"/><wp:lineTo x=\"0\" y=\"21600\"/></wp:wrapPolygon></wp:wrapTight>";
        let r = rows(&floats(&anchor(165.0, 0.0, 120.0, 80.0, poly, [0.0; 4], [0.0; 4])), 12);
        for (k, (chars, right)) in [(20.0, 235.2), (19.0, 245.5), (18.0, 255.7), (17.0, 265.9), (16.0, 276.2), (15.0, 285.0)].into_iter().enumerate() {
            let (l, rt) = (r[2 * k], r[2 * k + 1]);
            assert!(l.1 >= chars * 10.5 && l.1 < (chars + 1.0) * 10.5, "row {k}: left {} pt holds {chars} characters", l.1);
            near(rt.0, right);
        }
    }

    /// wrapTopAndBottom: the lines that meet the picture (with distT, distB) move below it, a line
    /// above stays (Word: picture top 20 pt, distT 5, distB 11: the first line stays, the second
    /// starts at 20 + 80 + 11 under the paragraph)
    #[test]
    fn top_and_bottom_moves_every_line_that_meets_the_picture() {
        let fl = floats(&anchor(0.0, 20.0, 120.0, 80.0, "<wp:wrapTopAndBottom/>", [7.0, 5.0, 9.0, 11.0], [0.0; 4]));
        let r = rows(&fl, 3);
        near(r[0].2, 13.625);
        near(r[0].1, 451.3);
        near(r[1].2, 13.625 + 20.0 + 80.0 + 11.0);
        // a picture whose top is 14 pt down meets the first line (its bottom is 13.625 pt) through distT
        let fl = floats(&anchor(0.0, 14.0, 120.0, 80.0, "<wp:wrapTopAndBottom/>", [7.0, 5.0, 9.0, 11.0], [0.0; 4]));
        near(rows(&fl, 1)[0].2, 13.625 + 14.0 + 80.0 + 11.0);
    }

    /// A line above a picture whose top is the line's lower edge keeps its place; with `distT` of
    /// 7 pt it meets the picture and moves under it (Word: `pic_tb_full` and `en_pic_tb_mid`, the
    /// line of the paragraph above the anchor, 13.625 pt high, picture top 13.625 pt down)
    #[test]
    fn a_line_that_ends_at_the_pictures_top_is_not_moved() {
        let touch = floats(&anchor(0.0, 0.0, 120.0, 80.0, "<wp:wrapTopAndBottom/>", [0.0; 4], [0.0; 4]));
        assert!(!touch[0].hits(0.0, 13.625 * PT));
        let gap = floats(&anchor(0.0, 0.0, 120.0, 80.0, "<wp:wrapTopAndBottom/>", [0.0, 5.0, 0.0, 11.0], [0.0; 4]));
        assert!(gap[0].hits(0.0, 13.625 * PT));
    }

    /// The triangle is widened by the distances like a box: the line meets the slope within `distB`
    /// above its top and `distT` under its foot. Word: text right of a 120 x 80 pt triangle with
    /// distR 9 and distT 5 starts at 319.3 - 72 pt on a line of 12.65 pt that starts at the top
    #[test]
    fn a_triangle_with_distances_is_widened_by_them() {
        let poly = "<wp:wrapTight wrapText=\"bothSides\"><wp:wrapPolygon edited=\"0\"><wp:start x=\"0\" y=\"21600\"/><wp:lineTo x=\"10800\" y=\"0\"/>\
                    <wp:lineTo x=\"21600\" y=\"21600\"/><wp:lineTo x=\"0\" y=\"21600\"/></wp:wrapPolygon></wp:wrapTight>";
        let fl = floats(&anchor(165.0, 0.0, 120.0, 80.0, poly, [7.0, 5.0, 9.0, 11.0], [0.0; 4]));
        let (_, right) = fl[0].x_span(13.625 * PT, (13.625 + 12.65) * PT);
        near(right / PT, 165.0 + 60.0 + 0.75 * (12.65 + 5.0) + 9.0);
    }

    /// On a document grid the row is the pitch (18 pt) and the text, 13.625 pt high, stands in the
    /// middle of it; a triangle is met at the foot of the text. Word: text right of the triangle
    /// starts at 308.9 - 72 pt, where the slope is 15.9 pt down
    #[test]
    fn on_a_grid_the_text_stands_in_the_middle_of_the_row() {
        let poly = "<wp:wrapTight wrapText=\"bothSides\"><wp:wrapPolygon edited=\"0\"><wp:start x=\"0\" y=\"21600\"/><wp:lineTo x=\"10800\" y=\"0\"/>\
                    <wp:lineTo x=\"21600\" y=\"21600\"/><wp:lineTo x=\"0\" y=\"21600\"/></wp:wrapPolygon></wp:wrapTight>";
        let fl = floats(&anchor(165.0, 0.0, 120.0, 80.0, poly, [0.0; 4], [0.0; 4]));
        let mut p = WrapPlan::new(&fl, 0.0, COL, 13.625 * PT, 18.0 * PT, 13.625 * PT);
        p.width(0);
        p.width(1);
        near((p.slots[1].x0) / PT, 165.0 + 60.0 + 0.75 * (2.1875 + 13.625));
    }

    /// Two pictures with 10 pt between them: the gap is under 18 pt and takes no text
    #[test]
    fn a_gap_between_two_pictures_under_18_pt_takes_no_text() {
        let a = anchor(0.0, 0.0, 120.0, 80.0, "<wp:wrapSquare wrapText=\"bothSides\"/>", [0.0; 4], [0.0; 4])
            + &anchor(130.0, 0.0, 100.0, 100.0, "<wp:wrapSquare wrapText=\"bothSides\"/>", [0.0; 4], [0.0; 4]);
        let r = rows(&floats(&a), 2);
        near(r[0].0, 230.0);
        assert!(r[0].3 && r[1].3, "one stretch per row");
    }

    /// The anchor of a 120 x `h` pt picture whose vertical position counts from `from` and is aligned by `al`
    fn aligned(from: &str, al: &str, h: f32) -> String {
        anchor(0.0, 0.0, 120.0, h, "<wp:wrapSquare wrapText=\"bothSides\"/>", [0.0; 4], [0.0; 4])
            .replace("relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset>", &format!("relativeFrom=\"{from}\"><wp:align>{al}</wp:align>"))
    }

    /// Word 16.0 (2026-12-11, `valign_paragraph_*`): `top`, `center`, `bottom`, `inside` and
    /// `outside` all leave a drawing counted from its paragraph at the paragraph's top
    #[test]
    fn word_ignores_the_alignment_of_a_drawing_counted_from_its_paragraph() {
        for al in ["top", "center", "bottom", "inside", "outside"] {
            let f = parse_floats(&aligned("paragraph", al, 80.0), &ctx());
            near(f[0].ext[2] / PT, 13.625);
        }
    }

    /// Word 16.0 (2026-12-11, `valign_line_*`): the box of the line that holds the anchor; `inside`
    /// and `outside` stand as `bottom`; not above the top of the page body
    #[test]
    fn word_aligns_a_drawing_on_the_box_of_its_line() {
        let c = Ctx { line_top: 200.0 * PT, line_h: 13.625 * PT, ..ctx() };
        let y = |al: &str, h: f32| parse_floats(&aligned("line", al, h), &c)[0].ext[2] / PT;
        near(y("top", 30.0), 200.0);
        near(y("center", 30.0), 200.0 + (13.625 - 30.0) / 2.0);
        // the lower edge stands 0.03 mm over the line's, so that the next line does not meet it
        near(y("bottom", 30.0), 200.0 + 13.625 - 30.0);
        near(y("inside", 30.0), y("bottom", 30.0));
        near(y("outside", 30.0), y("bottom", 30.0));
        // an 80 pt picture on the lower edge of a line 200 pt down would stand above the body (top 0 here)
        let c = Ctx { line_top: 20.0 * PT, ..c };
        near(parse_floats(&aligned("line", "bottom", 80.0), &c)[0].ext[2] / PT, 0.0);
    }

    /// LibreOffice 26.8.3.1 (2026-12-11, `pic_valign_*`): the height of the paragraph after its text
    /// wrapped, which an earlier run measured; the first run puts the drawing at the top
    #[test]
    fn libreoffice_aligns_a_drawing_on_the_height_of_its_paragraph() {
        let c = Ctx { odf: true, para_h: Some(100.0 * PT), ..ctx() };
        let y = |al: &str| parse_floats(&aligned("paragraph", al, 40.0), &c)[0].ext[2] / PT;
        near(y("top"), 13.625);
        near(y("center"), 13.625 + 30.0);
        near(y("bottom"), 13.625 + 60.0);
        let first = Ctx { para_h: None, ..c };
        near(parse_floats(&aligned("paragraph", "center", 40.0), &first)[0].ext[2] / PT, 13.625);
    }

    /// LibreOffice (2026-12-11, `pic_*_low_*`): a drawing moves up only when it would cross the
    /// bottom edge of the page, and the text of the next page is not narrowed by it
    #[test]
    fn libreoffice_keeps_a_drawing_in_the_bottom_margin_and_moves_it_up_at_the_page_edge() {
        let mut c = Ctx { odf: true, ..ctx() };
        let body_bottom = c.margin_top + c.body_h;
        let low = |c: &Ctx, off: f32, h: f32| parse_floats(&anchor(0.0, off, 120.0, h, "<wp:wrapSquare wrapText=\"bothSides\"/>", [0.0; 4], [0.0; 4]), c);
        // 80 pt high, ending 8 pt into the bottom margin: it stays
        c.para_top = body_bottom - 80.0 * PT + 8.0 * PT;
        c.line_top = c.para_top;
        let f = low(&c, 0.0, 80.0);
        near(f[0].ext[2] / PT, c.para_top / PT);
        // the lines of the next page start at the body's foot: the wrapped stretch ends a line before it
        assert!(f[0].ext[3] <= body_bottom - c.line_h);
        // a 120 pt drawing at 700 pt would end past the page's edge (769.9 pt here): its lower edge becomes the page's
        c.para_top = 700.0 * PT;
        c.line_top = c.para_top;
        let f = low(&c, 0.0, 120.0);
        near(f[0].ext[2] / PT, 769.9 - 120.0);
        // Word's rule is another one: a docx drawing is not moved by this
        let w = Ctx { odf: false, ..c };
        near(low(&w, 0.0, 120.0)[0].ext[2] / PT, 700.0);
    }
}

//! Pictures and frames (`draw:frame`, ODF 1.3, 10.4.2).

use std::fmt::Write as _;
use std::sync::Arc;

use typeset::{InlineImage, Paragraph};

use crate::anchor;
use crate::xml::Node;

use super::{esc, mm, pt, W};

/// The extension and media type of a picture, from its first bytes. LibreOffice names a
/// JPEG `.jpg`; a picture of no known format is written as a png, as before
fn media_type(b: &[u8]) -> (&'static str, &'static str) {
    match book::image_format(b) {
        Some(f) if f.ext == "jpeg" => ("jpg", f.mime),
        Some(f) => (f.ext, f.mime),
        None => ("png", "image/png"),
    }
}

impl W<'_> {
    /// The path of a picture in the package, added when it is new
    pub(crate) fn picture(&mut self, bytes: &Arc<Vec<u8>>) -> String {
        if let Some((p, _, _)) = self.pictures.iter().find(|(_, b, _)| Arc::ptr_eq(b, bytes) || **b == **bytes) {
            return p.clone();
        }
        let (ext, mime) = media_type(bytes);
        // The name comes from the content, as LibreOffice names a picture, so that two documents
        // never use one name for two pictures
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &byte in bytes.iter() {
            h = (h ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        let path = format!("Pictures/{h:016X}{:08X}.{ext}", bytes.len() as u32);
        self.pictures.push((path.clone(), bytes.clone(), mime));
        path
    }

    /// The name of a gradient or an opacity. `xml` defines it under the bare `prefix`. A
    /// definition the document carries with the same content is used again, so that a file saved
    /// twice has one definition of each name
    fn drawing_def(&mut self, prefix: &str, key: String, xml: String) -> String {
        let name_of = |x: &str| x.split("draw:name=\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or_default().to_string();
        if let Some((_, x)) = self.gradients.iter().find(|(k, _)| *k == key) {
            return name_of(x);
        }
        // What a definition says apart from its name
        let bare = |x: &str| -> Option<String> {
            let tree = crate::xml::parse(x);
            let mut n = tree.nodes().next()?.clone();
            n.attrs.retain(|(k, _)| k != "draw:name" && k != "draw:display-name");
            n.attrs.sort();
            Some(n.to_xml())
        };
        let want = bare(&xml);
        if let Some(d) = self.doc.odf_draw_defs.iter().find(|d| name_of(&d.xml).starts_with(prefix) && d.picture.is_none() && bare(&d.xml) == want) {
            return name_of(&d.xml);
        }
        let used: std::collections::HashSet<String> = self.doc.odf_draw_defs.iter().map(|d| name_of(&d.xml)).chain(self.gradients.iter().map(|(_, x)| name_of(x))).collect();
        let mut k = 0;
        let name = loop {
            k += 1;
            let name = format!("{prefix}{k}");
            if !used.contains(&name) && !self.taken.contains(&name) {
                break name;
            }
        };
        self.gradients.push((key, xml.replacen(&format!("draw:name=\"{prefix}\""), &format!("draw:name=\"{name}\""), 1)));
        name
    }

    /// A picture that stands in the line
    pub(crate) fn inline_image(&mut self, img: &InlineImage) -> Option<String> {
        if img.bytes.is_empty() {
            self.note("図形(odt に書けない種類。保存で失われる)");
            return None;
        }
        let path = self.picture(&img.bytes);
        use typeset::ImgVAlign as V;
        // The same pairs LibreOffice writes for each place in the line
        let (pos, rel, y_attr) = match img.valign {
            V::Baseline | V::Effect { .. } | V::Margins { .. } => ("top", "baseline", String::new()),
            V::BaselineMiddle => ("middle", "baseline", String::new()),
            V::BaselineBottom => ("bottom", "baseline", String::new()),
            V::LineTop => ("top", "line", String::new()),
            V::LineMiddle => ("middle", "line", String::new()),
            V::LineBottom => ("bottom", "line", String::new()),
            V::FromBaseline(y) => ("from-top", "baseline", format!(r#" svg:y="{}""#, mm(y))),
        };
        let style = self.auto_style(
            "graphic",
            "fr",
            Some("Graphics"),
            "",
            &format!(r#"<style:graphic-properties style:vertical-pos="{pos}" style:vertical-rel="{rel}"{}/>"#, clip_attr(img.fill, &img.bytes)),
        );
        self.next_frame += 1;
        let mut x = format!(
            r#"<draw:frame draw:style-name="{style}" draw:name="Image{}" text:anchor-type="as-char" svg:width="{}" svg:height="{}"{} draw:z-index="0">"#,
            self.next_frame,
            mm(img.w_mm),
            mm(img.h_mm),
            y_attr
        );
        let _ = write!(x, r#"<draw:image xlink:href="{path}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/>"#);
        if let Some(t) = &img.tex {
            let _ = write!(x, "<svg:desc>{}</svg:desc>", esc(t));
        }
        x.push_str("</draw:frame>");
        Some(x)
    }

    /// Pictures, frames and shapes that the page layout places (the model
    /// holds them as DrawingML anchors, the form the page layout takes
    /// them in). They stand at the start of the paragraph they are anchored to
    pub(crate) fn anchored(&mut self, p: &Paragraph) -> Vec<(usize, String)> {
        let mut out = Vec::new();
        // The pictures the text of its boxes uses
        for im in &p.images {
            if let Some(rid) = im.shape.as_deref().and_then(|s| s.strip_prefix(crate::BOX_PICTURE)).and_then(|s| s.strip_suffix("-->")) {
                self.box_media.insert(rid.to_string(), im.bytes.clone());
            }
        }
        // The groups being written, the outer one first: the id of the group, what the file said
        // of it and the shapes (and groups) written in it so far
        let mut open: Vec<(String, Node, Vec<String>)> = Vec::new();
        // The pictures of the paragraph whose drawing in the line is written
        let mut used: Vec<usize> = Vec::new();
        for a in &p.anchors {
            if let Some(note) = a.contains("<wp:inline").then(|| anchor::note_of(a)).flatten().filter(|n| n.name == "inline") {
                self.close_groups(&mut open, 0, &mut out);
                let at = p.images.iter().find(|i| i.shape.as_deref() == Some(a.as_str())).map(|i| i.off);
                let at = at.or_else(|| p.anchor_offs.get(a).copied()).unwrap_or(0);
                out.push((at, self.inline_drawing(a, &note)));
                continue;
            }
            let in_line = a.contains("<wp:inline");
            // An inline picture is written with the pictures; anything that is neither is not
            // a drawing
            if in_line && !a.contains("<wps:wsp") && !a.contains("<wpg:wgp") {
                continue;
            }
            if !in_line && !a.contains("<wp:anchor") {
                self.note("図形・枠・画像(odt に書けない種類。保存で失われる)");
                continue;
            }
            let noted = anchor::note_of(a).is_some();
            if in_line || (!noted && a.contains("<wpg:wgp")) {
                // A drawing of a docx that stands in the line, or a group of one
                self.close_groups(&mut open, 0, &mut out);
                let shown = p.images.iter().enumerate().find(|(k, i)| !used.contains(k) && i.shape.as_deref().is_some_and(|s| !s.is_empty() && a.contains(s)));
                let (mut at, mut parts) = (0, Vec::new());
                if let (true, Some((k, i))) = (in_line, shown) {
                    used.push(k);
                    at = if i.off == usize::MAX { 0 } else { i.off };
                    parts = i.parts.iter().map(|x| x.0.clone()).collect();
                }
                let x = if a.contains("<wpg:wgp") { self.docx_group(a, p, &parts) } else { self.anchor_xml(a, p, Stand::Line) };
                match x {
                    Some(x) => out.push((at, x)),
                    None => self.note("図形・枠・画像(odt に書けない種類。保存で失われる)"),
                }
                continue;
            }
            let chain: Vec<(String, Node)> = anchor::note_of(a)
                .map(|n| n.nodes().filter(|k| k.name == "group").filter_map(|g| Some((g.attr("id")?.to_string(), g.child("grp")?.clone()))).collect())
                .unwrap_or_default();
            match self.anchor_xml(a, p, Stand::Page) {
                Some(x) => {
                    // Close the groups this shape is not in, then open the ones it is in
                    let keep = open.iter().zip(&chain).take_while(|(o, c)| o.0 == c.0).count();
                    self.close_groups(&mut open, keep, &mut out);
                    for (id, g) in chain.into_iter().skip(keep) {
                        open.push((id, g, Vec::new()));
                    }
                    match open.last_mut() {
                        Some(o) => o.2.push(x),
                        None => out.push((0, x)),
                    }
                }
                None => self.note("図形・枠・画像(odt に書けない種類。保存で失われる)"),
            }
        }
        self.close_groups(&mut open, 0, &mut out);
        out
    }

    /// The blocks of a text box of a docx with the look of its styles worked out, as the body
    /// has it when it is written
    fn box_look(&mut self, blocks: Vec<typeset::Block>) -> Vec<typeset::Block> {
        let doc = self.doc;
        // (the document without its text: its styles and defaults are what is needed)
        let shell = self.box_shell.get_or_insert_with(|| {
            let mut s = Box::new(doc.clone());
            s.blocks.clear();
            s.header = Default::default();
            s.footer = Default::default();
            s.sect_hf.clear();
            s.footnotes.clear();
            s.text_boxes.clear();
            s
        });
        shell.blocks = blocks;
        typeset::theme::compose(shell, &typeset::theme::default_theme()).blocks
    }

    /// Works out the drawing order of a docx ([`W::z_order`])
    pub(crate) fn order_drawings(&mut self) {
        let mut all = std::collections::BTreeSet::new();
        super::for_each_para(self.doc, &mut |p| {
            for g in p.anchors.iter().filter(|a| a.contains("<wp:anchor")).filter_map(|a| Anchor::of(a)) {
                all.insert((!g.behind, g.z));
            }
        });
        self.z_line = all.iter().filter(|k| !k.0).count() as i32;
        let line = self.z_line;
        self.z_order = all.into_iter().enumerate().map(|(k, key)| (key, k as i32 + i32::from(k as i32 >= line))).collect();
    }

    /// The `draw:z-index` of a drawing. In a document that was an odt the drawings keep the
    /// numbers of the file
    fn z_of(&self, g: &Anchor, in_line: bool) -> i32 {
        if self.doc.odf_source {
            g.z
        } else if in_line {
            self.z_line
        } else {
            self.z_order.get(&(!g.behind, g.z)).copied().unwrap_or(g.z)
        }
    }

    /// A group of a docx (`wpg:wgp`, ECMA-376 20.4.2.39) as a `draw:g` of its shapes and
    /// pictures. The groups inside it are opened: each child stands at its place in the drawing.
    /// `parts` are the pictures of a group in the line, in the order of the file
    fn docx_group(&mut self, a: &str, p: &Paragraph, parts: &[Arc<Vec<u8>>]) -> Option<String> {
        use ooxml::group::{group_leaves, group_xf, xf_num, GroupXf};
        let in_line = a.contains("<wp:inline");
        let mut g = Anchor::of(a)?;
        g.z = self.z_of(&g, in_line);
        let from = a.find("<wpg:grpSpPr")?;
        let to = from + a[from..].find("</wpg:grpSpPr>")?;
        let gp = &a[from..to];
        let (gw, gh) = (xf_num(gp, "<a:ext", "cx").filter(|v| *v > 0.0)?, xf_num(gp, "<a:ext", "cy").filter(|v| *v > 0.0)?);
        // The box of the group is the extent of the drawing
        let (ax, ay) = (g.w_mm * 36000.0 / gw, g.h_mm * 36000.0 / gh);
        let (x0, y0) = if in_line { (0.0, 0.0) } else { (g.x_mm * 36000.0, g.y_mm * 36000.0) };
        let up = GroupXf {
            ax,
            bx: x0 - xf_num(gp, "<a:off", "x").unwrap_or(0.0) * ax,
            ay,
            by: y0 - xf_num(gp, "<a:off", "y").unwrap_or(0.0) * ay,
            rot: Vec::new(),
            fill: String::new(),
        };
        let mut leaves = Vec::new();
        // (the drawing goes on after the group with a copy for older programs, whose shapes and
        // pictures are not the group's)
        let end = ooxml::group::tag_end(a, a.find("<wpg:wgp")?, "wpg:wgp").unwrap_or(a.len()).max(to);
        group_leaves(&a[to..end], &group_xf(gp, &up), &mut leaves);
        let mut kids = String::new();
        let mut parts = parts.iter();
        for k in &leaves {
            let uri = if k.pic { "picture" } else { "wordprocessingShape" };
            let x = format!(
                concat!(
                    r#"<w:drawing><wp:anchor><wp:positionH relativeFrom="column"><wp:posOffset>{}</wp:posOffset></wp:positionH>"#,
                    r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>{}</wp:posOffset></wp:positionV><wp:extent cx="{}" cy="{}"/><wp:wrapNone/>"#,
                    r#"<a:graphic><a:graphicData uri="{}">{}</a:graphicData></a:graphic></wp:anchor></w:drawing>"#
                ),
                k.x.round() as i64,
                k.y.round() as i64,
                k.w.round() as i64,
                k.h.round() as i64,
                uri,
                k.xml
            );
            let mut q = Paragraph::default();
            let filled = !k.pic && ooxml::shape_has_picture_fill(&k.xml);
            // (the pictures in the text of a shape are among the parts, and stay in the text)
            if in_line && !k.pic && !filled {
                let inner = k.xml.matches("<pic:pic>").count() + k.xml.matches("<pic:pic ").count();
                if let Some(last) = inner.checked_sub(1) {
                    parts.nth(last);
                }
            }
            if k.pic || filled {
                let rid = attr_of(&k.xml, "<a:blip ", "r:embed");
                let of_rid = || p.images.iter().find(|i| i.shape.as_deref().and_then(|s| attr_of(s, "<a:blip ", "r:embed")) == rid && !i.bytes.is_empty()).map(|i| i.bytes.clone());
                match if in_line { parts.next().cloned() } else { of_rid() } {
                    Some(bytes) => q.images.push(InlineImage {
                        bytes, shape: Some(x.clone()), w_mm: 0.0, h_mm: 0.0, tex: None, src: None, off: usize::MAX, fill: None,
                        parts: Vec::new(), valign: Default::default(),
                    }),
                    None => {
                        self.note("図形・枠・画像(odt に書けない種類。保存で失われる)");
                        // (a shape without its picture still has its line and its text)
                        if k.pic {
                            continue;
                        }
                    }
                }
            }
            match self.anchor_xml(&x, &q, Stand::Group) {
                Some(x) => kids.push_str(&x),
                None => self.note("図形・枠・画像(odt に書けない種類。保存で失われる)"),
            }
        }
        if kids.is_empty() {
            return None;
        }
        self.next_frame += 1;
        let style = self.auto_style("graphic", "gr", Some("Graphics"), "", &format!("<style:graphic-properties{}/>", g.place_props(in_line)));
        let anchored = if in_line { "as-char" } else { "paragraph" };
        Some(format!(
            r#"<draw:g draw:style-name="{style}" draw:name="Group{}" text:anchor-type="{anchored}" draw:z-index="{}">{kids}</draw:g>"#,
            self.next_frame, g.z
        ))
    }

    /// A shape or a group that stands in the line, written as the file had it
    fn inline_drawing(&mut self, a: &str, note: &Node) -> String {
        let mut q = Paragraph { anchors: anchor::children_of(a, note), ..Default::default() };
        for k in &q.anchors {
            if let Some(bytes) = anchor::picture_rid(k).and_then(|r| self.box_media.get(r)) {
                q.images.push(InlineImage {
                    bytes: bytes.clone(), shape: Some(k.clone()), w_mm: 0.0, h_mm: 0.0, tex: None, src: None, off: usize::MAX,
                    fill: None, parts: Vec::new(), valign: Default::default(),
                });
            }
        }
        self.anchored(&q).into_iter().map(|(_, x)| x).collect()
    }

    /// Close the innermost groups until `keep` are left open. A group goes into the group
    /// around it, or into the paragraph
    fn close_groups(&mut self, open: &mut Vec<(String, Node, Vec<String>)>, keep: usize, out: &mut Vec<(usize, String)>) {
        while open.len() > keep {
            let (_, g, shapes) = open.pop().expect("open");
            let x = self.group_xml(&g, &shapes, !open.is_empty());
            match open.last_mut() {
                Some(o) => o.2.push(x),
                None => out.push((0, x)),
            }
        }
    }

    /// A group of shapes (`draw:g`), with the style and the attributes the file gave it
    fn group_xml(&mut self, g: &Node, shapes: &[String], in_group: bool) -> String {
        let style = self.graphic_style_for(g.child("gp"), in_group, g.attr("parent"));
        let mut x = format!(r#"<draw:g draw:style-name="{style}""#);
        for (k, v) in g.attrs.iter().filter(|(k, _)| !matches!(k.as_str(), "element" | "parent")) {
            let _ = write!(x, r#" {k}="{}""#, esc(v));
        }
        x.push('>');
        for c in g.nodes().filter(|c| matches!(c.name.as_str(), "svg:title" | "svg:desc")) {
            x.push_str(&c.to_xml());
        }
        for s in shapes {
            x.push_str(s);
        }
        x.push_str("</draw:g>");
        x
    }

    /// The automatic graphic style of the properties a note holds
    fn graphic_style_for(&mut self, gp: Option<&Node>, in_group: bool, parent: Option<&str>) -> String {
        let mut props = String::from("<style:graphic-properties");
        // The children of the properties (the theme colours of LibreOffice, `loext:*-complex-color`)
        // are held as attributes named `#child:` and the element, which hold the element as text
        let mut kids = String::new();
        if let Some(gp) = gp {
            for (k, v) in &gp.attrs {
                if k.starts_with(crate::styles::CHILD_PREFIX) {
                    kids.push_str(v);
                    continue;
                }
                if in_group && (k.starts_with("style:wrap") || k.starts_with("style:number-wrapped") || k.starts_with("style:horizontal-") || k.starts_with("style:vertical-")) {
                    continue;
                }
                // The default style of the file gives every style a place and an anchor, which
                // the element says for itself
                if matches!(k.as_str(), "svg:x" | "svg:y" | "text:anchor-type") {
                    continue;
                }
                let _ = write!(props, r#" {k}="{}""#, esc(v));
            }
        }
        if kids.is_empty() {
            props.push_str("/>");
        } else {
            let _ = write!(props, ">{kids}</style:graphic-properties>");
        }
        // The properties are the whole of what the file said (its named styles folded in). The
        // parent is the one the file named, or none: LibreOffice then stands the style on the
        // default style of shapes, as it did in the file (a shape on `Graphics` shows no text,
        // checked with LibreOffice 25.2)
        self.auto_style("graphic", "gr", parent, "", &props)
    }

    /// A shape that was read from an odt, written as the file had it: the element, its
    /// attributes, its graphic style, its geometry. Its text, and everything that was edited
    /// after the file was read (see [`edits`]), come from the model
    fn odf_shape(&mut self, a: &str, note: &Node) -> Option<String> {
        let mut text = String::new();
        if let Some(t) = between(a, "<w:txbxContent>", "</w:txbxContent>") {
            // Text art that is still as it was shown is written as the file had it, without the
            // size and the colour the display added
            let t = note.child("shown").filter(|s| s.attr("xml") == Some(t)).and_then(|s| s.attr("base")).unwrap_or(t);
            let xml = format!(
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{t}</w:body></w:document>"#
            );
            let (d, _) = ooxml::parse_document_with(&xml, &self.box_media);
            let items = super::block::items_of_blocks(&d.blocks);
            text = tables_in_shape(self.items(items, "Standard"));
        }
        self.odf_element(a, note, &text, "")
    }

    /// The element of a note with its style and attributes. `a` is the anchor of the model, whose
    /// edits win over the note. `body` is what stands after the title and the description of the
    /// shape (its text, its picture), `tail` after the rest
    fn odf_element(&mut self, a: &str, note: &Node, body: &str, tail: &str) -> Option<String> {
        let element = note.attr("element")?;
        // A shape in a group has no place of its own: the group is anchored, and how the text goes
        // round is the group's. What a named style gave it is not written, or LibreOffice makes
        // the text go round the shape (the page of c48edb3f got a second page)
        let in_group = note.child("group").is_some();
        let (attrs, mut gp) = edits(a, note, element);
        for (_, v) in gp.iter_mut().flat_map(|g| g.attrs.iter_mut()) {
            if let Some(d) = v.strip_prefix(NEW_DASH) {
                let xml = crate::dash::definition(d);
                *v = self.drawing_def("OwDash", xml.clone(), xml);
            }
        }
        let style = self.graphic_style_for(gp.as_ref(), in_group, note.attr("parent"));
        self.next_frame += 1;
        let mut x = format!("<{element} draw:style-name=\"{style}\"");
        let mut done: Vec<&str> = Vec::new();
        for (k, v) in note.attrs.iter().filter(|(k, _)| !matches!(k.as_str(), "element" | "parent")) {
            match attrs.iter().find(|(e, _)| e == k) {
                Some((_, nv)) => {
                    if !nv.is_empty() {
                        let _ = write!(x, r#" {k}="{}""#, esc(nv));
                    }
                    done.push(k);
                }
                None => {
                    let _ = write!(x, r#" {k}="{}""#, esc(v));
                }
            }
        }
        for (k, v) in attrs.iter().filter(|(k, v)| !done.contains(&k.as_str()) && note.attr(k).is_none() && !v.is_empty()) {
            let _ = write!(x, r#" {k}="{}""#, esc(v));
        }
        x.push('>');
        let kids: Vec<&Node> = note.nodes().filter(|c| !matches!(c.name.as_str(), "gp" | "group" | "orig" | "shown")).collect();
        // A picture is followed by its title; a shape has the title first, then the text, then
        // the geometry
        let picture = element == "draw:frame";
        if picture {
            x.push_str(body);
        }
        for c in kids.iter().filter(|c| matches!(c.name.as_str(), "svg:title" | "svg:desc")) {
            x.push_str(&c.to_xml());
        }
        if !picture {
            x.push_str(body);
        }
        for c in kids.iter().filter(|c| !matches!(c.name.as_str(), "svg:title" | "svg:desc")) {
            x.push_str(&c.to_xml());
        }
        x.push_str(tail);
        let _ = write!(x, "</{element}>");
        Some(x)
    }

    /// The name of the `draw:gradient` that says a gradient fill of DrawingML. A linear gradient
    /// turns by `90 - angle` degrees (DrawingML's angle runs clockwise from left to right, ODF's
    /// counter-clockwise from top to bottom); a gradient that follows the shape starts from the
    /// outside in ODF and from the middle in DrawingML, so its stops run the other way. Every
    /// stop is written as LibreOffice writes them, so that more than two colours survive
    ///
    /// The transparency of the stops (`a:alpha`) is a second definition, `draw:opacity`, with the
    /// same shape and the same stops, as LibreOffice writes a gradient with transparent stops; its
    /// name is the second thing returned
    fn gradient(&mut self, g: &book::Gradient) -> (String, Option<String>) {
        let hex = |c: &str| format!("#{}", c.trim_start_matches('#').to_ascii_lowercase());
        let path = g.path.is_some();
        let mut stops: Vec<(f32, &str)> = g.stops.iter().map(|(p, c)| (*p as f32 / 1000.0, c.as_str())).collect();
        let mut alphas: Vec<f32> = (0..stops.len()).map(|k| g.alphas.get(k).map_or(1.0, |a| *a as f32 / 100_000.0)).collect();
        if path {
            stops = stops.into_iter().rev().map(|(p, c)| (1.0 - p, c)).collect();
            alphas.reverse();
        }
        let (first, last) = (stops[0].1, stops[stops.len() - 1].1);
        let style = match g.path.as_deref() {
            None => "linear",
            Some("circle") => "radial",
            Some(_) => "rectangular",
        };
        let mut attrs = format!(r#" draw:style="{style}""#);
        match g.path.as_deref() {
            None => {
                let odf = (90.0 - g.degree_c as f32 / 100.0).rem_euclid(360.0);
                let _ = write!(attrs, r#" draw:angle="{}deg""#, odf.round() as i32);
            }
            Some(p) => {
                attrs.push_str(r#" draw:cx="50%" draw:cy="50%""#);
                if p != "circle" {
                    attrs.push_str(r#" draw:angle="90deg""#);
                }
            }
        }
        let mut inner = String::new();
        for (p, c) in &stops {
            let _ = write!(inner, r#"<loext:gradient-stop svg:offset="{}" loext:color-type="rgb" loext:color-value="{}"/>"#, (p * 1000.0).round() / 1000.0, hex(c));
        }
        let key = format!("{attrs}|{inner}|{}|{}", hex(first), hex(last));
        let xml = format!(
            r#"<draw:gradient draw:name="OwGradient"{attrs} draw:start-color="{}" draw:end-color="{}" draw:start-intensity="100%" draw:end-intensity="100%" draw:border="0%">{inner}</draw:gradient>"#,
            hex(first),
            hex(last)
        );
        let name = self.drawing_def("OwGradient", key, xml);
        if alphas.iter().all(|a| (*a - 1.0).abs() < 0.0005) {
            return (name, None);
        }
        let pc = |a: f32| format!("{}%", (a * 100.0).round());
        let mut op = String::new();
        for ((p, _), a) in stops.iter().zip(&alphas) {
            let _ = write!(op, r#"<loext:opacity-stop svg:offset="{}" svg:stop-opacity="{}"/>"#, (p * 1000.0).round() / 1000.0, (a * 1000.0).round() / 1000.0);
        }
        let okey = format!("opacity|{attrs}|{op}|{}|{}", pc(alphas[0]), pc(alphas[alphas.len() - 1]));
        let xml = format!(
            r#"<draw:opacity draw:name="OwOpacity"{attrs} draw:start="{}" draw:end="{}" draw:border="0%">{op}</draw:opacity>"#,
            pc(alphas[0]),
            pc(alphas[alphas.len() - 1])
        );
        let oname = self.drawing_def("OwOpacity", okey, xml);
        (name, Some(oname))
    }

    fn anchor_xml(&mut self, a: &str, p: &Paragraph, stand: Stand) -> Option<String> {
        if let Some(note) = anchor::note_of(a).filter(|n| n.name == "shape") {
            if note.attr("element") == Some("draw:frame") {
                let img = p.images.iter().find(|i| i.shape.as_deref() == Some(a))?;
                let path = self.picture(&img.bytes.clone());
                return self.odf_element(a, &note, &format!(r#"<draw:image xlink:href="{path}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/>"#), "");
            }
            return self.odf_shape(a, &note);
        }
        let mut g = Anchor::of(a)?;
        g.z = self.z_of(&g, stand == Stand::Line);
        // What it holds
        // (A picture inside the text of a text box, such as one in a cell of a table the box holds,
        // is not the picture of the shape: the box stays a box)
        let outside = match (a.find("<w:txbxContent>"), a.rfind("</w:txbxContent>")) {
            (Some(i), Some(j)) if j > i => format!("{}{}", &a[..i], &a[j..]),
            _ => a.to_string(),
        };
        let bytes = if outside.contains("<pic:pic") {
            let img = p.images.iter().find(|i| i.shape.as_deref() == Some(a)).or_else(|| p.images.iter().find(|i| i.off == usize::MAX && !i.bytes.is_empty()))?;
            Some(img.bytes.clone())
        } else {
            None
        };
        if bytes.is_none() && !a.contains("<wps:wsp") {
            return None;
        }
        self.next_frame += 1;
        let name = format!("{}{}", if bytes.is_some() { "Image" } else { "Shape" }, self.next_frame);
        // The graphic style: where it stands, how the text goes round it, its fill and line
        let mut gp = if stand == Stand::Group { String::new() } else { g.place_props(stand == Stand::Line) };
        let sp = between(a, "<wps:spPr", "</wps:spPr>").unwrap_or("");
        let mut shape = Shape::of(a, sp);
        // The colours of the theme and of the shape's style (`wps:style`) worked out
        let resolved = if bytes.is_none() { ooxml::foreign_shape_with(&outside, &self.doc.theme_colors, &self.doc.theme_line_pt) } else { None };
        if let Some(f) = &resolved {
            shape.take_look(&f.look);
        }
        // A rectangle with text is a text box, a frame: LibreOffice gives a frame its fill as
        // `fo:background-color` and its line as `fo:border`; any other shape has `draw:fill`
        // and `draw:stroke`
        let turned = shape.rot != 0.0 || shape.flip_h || shape.flip_v;
        // (A frame has a colour for its background and no gradient)
        // (in a group it is a shape too: a group of Writer holds no frames with text)
        let is_box = stand != Stand::Group && a.contains("<wps:txbx>") && shape.prst == "rect" && shape.custom.is_none() && !turned && shape.grad.is_none() && !ooxml::shape_has_picture_fill(&outside);
        if bytes.is_none() {
            if is_box {
                if let Some(c) = &shape.fill {
                    let _ = write!(gp, r##" fo:background-color="#{c}""##);
                    if let Some(a) = shape.fill_alpha {
                        let _ = write!(gp, r#" style:background-transparency="{}%""#, (100.0 - a as f32 / 1000.0).round());
                    }
                }
                match &shape.line {
                    Some((c, w)) => {
                        let _ = write!(gp, r##" fo:border="{} solid #{c}""##, pt(*w));
                    }
                    None => gp.push_str(r#" fo:border="none""#),
                }
            } else {
                // A picture that fills the shape, stretched to its box
                let photo = if ooxml::shape_has_picture_fill(&outside) {
                    // (a drawing of a docx is known by its own xml, without the run around it; one in
                    // the line has its picture as the one part of the drawing)
                    p.images.iter().filter(|i| i.shape.as_deref().is_some_and(|s| !s.is_empty() && a.contains(s))).find_map(|i| match &i.parts[..] {
                        _ if !i.bytes.is_empty() => Some(i.bytes.clone()),
                        [one] => Some(one.0.clone()),
                        _ => None,
                    })
                } else {
                    None
                };
                match (&shape.grad, &shape.fill) {
                    _ if photo.is_some() => {
                        let path = self.picture(&photo.unwrap_or_default());
                        let xml = format!(r#"<draw:fill-image draw:name="OwPicture" xlink:href="{path}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/>"#);
                        let name = self.drawing_def("OwPicture", xml.clone(), xml);
                        let _ = write!(gp, r#" draw:fill="bitmap" draw:fill-image-name="{name}"{}"#, photo_place(photo_shown(a), shape.rot != 0.0, g.w_mm, g.h_mm));
                    }
                    (Some(g), _) => {
                        let (name, opacity) = self.gradient(g);
                        let _ = write!(gp, r#" draw:fill="gradient" draw:fill-gradient-name="{name}""#);
                        if let Some(o) = opacity {
                            let _ = write!(gp, r#" draw:opacity-name="{o}""#);
                        }
                    }
                    (_, Some(c)) => {
                        let _ = write!(gp, r##" draw:fill="solid" draw:fill-color="#{c}""##);
                        if let Some(a) = shape.fill_alpha {
                            let _ = write!(gp, r#" draw:opacity="{}%""#, (a as f32 / 1000.0).round());
                        }
                    }
                    _ => gp.push_str(r#" draw:fill="none""#),
                }
                match &shape.line {
                    Some((c, w)) => {
                        match &shape.dash {
                            Some(d) => {
                                let xml = crate::dash::definition(d);
                                let _ = write!(gp, r#" draw:stroke="dash" draw:stroke-dash="{}""#, self.drawing_def("OwDash", xml.clone(), xml));
                            }
                            None => gp.push_str(r#" draw:stroke="solid""#),
                        }
                        let _ = write!(gp, r##" svg:stroke-color="#{c}" svg:stroke-width="{}""##, pt(*w));
                        for (side, end) in ["start", "end"].iter().zip(&shape.ends) {
                            let Some(end) = end else { continue };
                            let (xml, wide, centred) = crate::ends::definition(end, w * 25.4 / 72.0);
                            let name = self.drawing_def("msArrow", xml.clone(), xml);
                            let _ = write!(
                                gp,
                                r#" draw:marker-{side}="{name}" draw:marker-{side}-width="{}" draw:marker-{side}-center="{centred}""#,
                                mm(wide)
                            );
                        }
                        if let Some(a) = shape.line_alpha {
                            let _ = write!(gp, r#" svg:stroke-opacity="{}%""#, (a as f32 / 1000.0).round());
                        }
                    }
                    None => gp.push_str(r#" draw:stroke="none""#),
                }
                // The box keeps the size the file gave it, whatever text it holds (LibreOffice
                // shrinks a shape to its text otherwise)
                gp.push_str(r#" draw:auto-grow-height="false" draw:auto-grow-width="false""#);
                // The text turns at the side of the shape (`wps:bodyPr wrap`, ECMA-376 21.1.2.1.1:
                // `square` when it is not said); without a word LibreOffice does not turn it
                let own = outside.rfind("<wps:bodyPr").map_or("", |i| &outside[i..]);
                let wrap = attr_of(own, "<wps:bodyPr", "wrap").is_none_or(|w| w != "none");
                gp.push_str(if wrap { r#" fo:wrap-option="wrap""# } else { r#" fo:wrap-option="no-wrap""# });
            }
            let [l, t, r, b] = shape.inset;
            let _ = write!(
                gp,
                r#" fo:padding-left="{}" fo:padding-top="{}" fo:padding-right="{}" fo:padding-bottom="{}" draw:textarea-vertical-align="{}""#,
                mm(l),
                mm(t),
                mm(r),
                mm(b),
                match shape.anchor.as_str() {
                    "ctr" => "middle",
                    "b" => "bottom",
                    _ => "top",
                }
            );
        }
        // The cut of a picture and its turn
        let turn = if bytes.is_some() { a.find("<pic:spPr").map(|i| ooxml::group::xfrm_turn(&a[i..])).unwrap_or_default() } else { Default::default() };
        if let Some(b) = &bytes {
            gp.push_str(&clip_attr(ooxml::shown_of(&outside), b));
            // (LibreOffice mirrors left to right only; top to bottom is that and half a turn)
            if turn.flip_h != turn.flip_v {
                gp.push_str(r#" style:mirror="horizontal""#);
            }
        }
        let style = self.auto_style("graphic", "gr", Some("Graphics"), "", &format!("<style:graphic-properties{gp}/>"));
        // (the shapes of a group have no anchor of their own; a shape in the line has no place)
        let (anchored, z) = match stand {
            Stand::Page => (r#" text:anchor-type="paragraph""#, format!(r#" draw:z-index="{}""#, g.z)),
            Stand::Line => (r#" text:anchor-type="as-char""#, format!(r#" draw:z-index="{}""#, g.z)),
            Stand::Group => ("", String::new()),
        };
        let at = if stand == Stand::Line { String::new() } else { format!(r#" svg:x="{}" svg:y="{}""#, mm(g.x_mm), mm(g.y_mm)) };
        let pos = format!(r#"{anchored}{at} svg:width="{}" svg:height="{}"{z}"#, mm(g.w_mm), mm(g.h_mm));
        if let Some(b) = bytes {
            let path = self.picture(&b);
            let deg = (turn.deg + if turn.flip_v { 180.0 } else { 0.0 }).rem_euclid(360.0);
            let pos = if deg != 0.0 && stand != Stand::Line {
                let to = anchor::transform_text(deg, g.x_mm, g.y_mm, g.w_mm, g.h_mm);
                format!(r#"{anchored} draw:transform="{to}" svg:width="{}" svg:height="{}"{z}"#, mm(g.w_mm), mm(g.h_mm))
            } else {
                pos
            };
            return Some(format!(
                r#"<draw:frame draw:style-name="{style}" draw:name="{name}"{pos}><draw:image xlink:href="{path}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/></draw:frame>"#
            ));
        }
        // The text inside
        let text = between(a, "<w:txbxContent>", "</w:txbxContent>").map(|t| {
            let xml = format!(
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{t}</w:body></w:document>"#
            );
            let (mut d, _) = ooxml::parse_document_with(&xml, &self.box_media);
            // (the blocks the document keeps for the box have the look of its styles)
            // (a drawing in the line is not in that list: its text is read the same way here)
            if self.doc.odf_source {
                if let (Some(read), false) = (&self.doc.box_reader.0, self.doc.box_lists.is_empty()) {
                    d.blocks = read(t);
                }
            } else {
                if let Some(b) = self.doc.text_boxes.get(t) {
                    d.blocks = b.as_ref().clone();
                } else if let Some(read) = &self.doc.box_reader.0 {
                    d.blocks = read(t);
                }
                d.blocks = self.box_look(d.blocks);
            }
            // Text that names no colour takes the one the shape's style gives (`a:fontRef`)
            if let Some(c) = resolved.as_ref().and_then(|f| f.font_ref.as_deref()) {
                for b in d.blocks.iter_mut() {
                    if let typeset::Block::Para(p) = b {
                        p.runs.iter_mut().filter(|r| r.fmt.color.is_none()).for_each(|r| r.fmt.color = Some(c.to_string()));
                    }
                }
            }
            let items = super::block::items_of_blocks(&d.blocks);
            let was = std::mem::replace(&mut self.in_shape, !is_box && !self.doc.odf_source);
            let x = self.items(items, "Standard");
            self.in_shape = was;
            if is_box { x } else { tables_in_shape(x) }
        });
        // A text box that is only a box with text is a frame with a text box; any other
        // shape is a custom shape (which holds its text itself)
        if is_box && text.is_some() {
            let body = text.unwrap_or_default();
            return Some(format!(
                r#"<draw:frame draw:style-name="{style}" draw:name="{name}"{pos}><draw:text-box fo:min-height="{}">{body}</draw:text-box></draw:frame>"#,
                mm(g.h_mm)
            ));
        }
        if shape.prst == "line" && shape.custom.is_none() {
            // The ends of the line, turned about the middle of its box
            let (cx, cy) = (g.x_mm + g.w_mm / 2.0, g.y_mm + g.h_mm / 2.0);
            let (hw, hh) = (g.w_mm / 2.0, g.h_mm / 2.0);
            let (fx, fy) = (if shape.flip_h { -1.0 } else { 1.0 }, if shape.flip_v { -1.0 } else { 1.0 });
            let (s_, c_) = shape.rot.to_radians().sin_cos();
            let end = |sx: f32, sy: f32| {
                let (dx, dy) = (sx * fx * hw, sy * fy * hh);
                (cx + dx * c_ - dy * s_, cy + dx * s_ + dy * c_)
            };
            let ((x1, y1), (x2, y2)) = (end(-1.0, -1.0), end(1.0, 1.0));
            return Some(format!(
                r#"<draw:line draw:style-name="{style}" draw:name="{name}"{anchored} svg:x1="{}" svg:y1="{}" svg:x2="{}" svg:y2="{}"{z}><text:p/></draw:line>"#,
                mm(x1),
                mm(y1),
                mm(x2),
                mm(y2)
            ));
        }
        let body = text.unwrap_or_default();
        // The geometry: a free form as its own path; a preset that has an ODF type of its own
        // (and no adjust value) by that type; any other preset as the outlines of its definition
        let geometry = match &shape.custom {
            Some(c) => {
                if c.path.is_empty() {
                    return None;
                }
                format!(r#"svg:viewBox="0 0 {} {}" draw:type="non-primitive" draw:enhanced-path="{}""#, c.w, c.h, c.path)
            }
            None => match draw_type(&shape.prst).filter(|_| shape.adj.is_empty()) {
                Some(t) => format!(r#"svg:viewBox="0 0 21600 21600" draw:type="{t}""#),
                None => {
                    let (w, h) = ((g.w_mm * 100.0).round().max(1.0), (g.h_mm * 100.0).round().max(1.0));
                    let polys = book::spec_polys(&shape.prst, 0.0, 0.0, w, h, &shape.adj)?;
                    format!(r#"svg:viewBox="0 0 {w} {h}" draw:type="non-primitive" {}"#, crate::geometry::path_attrs(&polys))
                }
            },
        };
        let mirror = format!(
            "{}{}",
            if shape.flip_h { r#" draw:mirror-horizontal="true""# } else { "" },
            if shape.flip_v { r#" draw:mirror-vertical="true""# } else { "" }
        );
        // A turned shape has no place of its own: `draw:transform` says where the corner of its
        // box goes to after the turn (the box turns about its middle), which is what LibreOffice
        // writes. The angle is counter-clockwise
        // (A shape that is mirrored once turns the other way in LibreOffice's model: the file's
        // 330 degrees with a flip is stored as 30)
        let rot = if shape.flip_h != shape.flip_v { (360.0 - shape.rot).rem_euclid(360.0) } else { shape.rot };
        let pos = if rot != 0.0 {
            format!(
                r#"{anchored} draw:transform="{}" svg:width="{}" svg:height="{}"{z}"#,
                anchor::transform_text(rot, g.x_mm, g.y_mm, g.w_mm, g.h_mm),
                mm(g.w_mm),
                mm(g.h_mm)
            )
        } else {
            pos
        };
        Some(format!(
            r#"<draw:custom-shape draw:style-name="{style}" draw:name="{name}"{pos}>{body}<draw:enhanced-geometry {geometry}{mirror}/></draw:custom-shape>"#
        ))
    }
}

/// Where the photo that fills a shape lies over the shape's box ([`ooxml::shown_of`]); `None` when it
/// fills the box
fn photo_shown(a: &str) -> Option<[f32; 4]> {
    let i = a.find("<a:blipFill")?;
    ooxml::shown_of(&a[i..i + a[i..].find("</a:blipFill>")?])
}

/// The attributes that place a photo over the box of the shape it fills. LibreOffice 26.8 has no cut
/// for it (`fo:clip` does nothing), so a photo that reaches past the box is a repeated one whose
/// first copy covers the box: its size, and where it begins as a share of that size. LibreOffice
/// takes whole percents only; the share is rounded so that no second copy comes into the box
fn photo_place(shown: Option<[f32; 4]>, turned: bool, w_mm: f32, h_mm: f32) -> String {
    let axis = |lo: f32, hi: f32| {
        // (a photo that does not reach the edge is stretched to it)
        let (lo, hi) = ((-lo).max(0.0), (-hi).max(0.0));
        let size = 1.0 + lo + hi;
        let near = (lo / size * 100.0).round();
        let cut = if size * (1.0 - near / 100.0) >= 0.9999 { near } else { (lo / size * 100.0).floor() };
        (size, (100.0 - cut) % 100.0)
    };
    match shown {
        // (in a turned shape the measures would be those of the box around it)
        Some([l, t, r, b]) if !turned && [l, t, r, b].iter().any(|v| *v < -0.002) => {
            let ((w, x), (h, y)) = (axis(l, r), axis(t, b));
            format!(
                concat!(
                    r#" style:repeat="repeat" draw:fill-image-width="{}" draw:fill-image-height="{}" draw:fill-image-ref-point="top-left""#,
                    r#" draw:fill-image-ref-point-x="{}%" draw:fill-image-ref-point-y="{}%""#
                ),
                mm(w * w_mm),
                mm(h * h_mm),
                x,
                y
            )
        }
        _ => r#" style:repeat="stretch""#.to_string(),
    }
}

/// The `fo:clip` of a picture whose whole lies over its box with these offsets
/// ([`ooxml::shown_of`]): the lengths are measured on the picture's own size
fn clip_attr(shown: Option<[f32; 4]>, bytes: &[u8]) -> String {
    let (Some([l, t, r, b]), Some((w, h))) = (shown, book::form::picture_mm(bytes)) else { return String::new() };
    let (x, y) = (-w / (1.0 - l - r), -h / (1.0 - t - b));
    format!(r#" fo:clip="rect({}, {}, {}, {})""#, mm(t * y), mm(r * x), mm(b * y), mm(l * x))
}

/// The path of a free form, as the commands of `draw:enhanced-path` (ODF 1.3, 19.164) say it
struct CustomPath {
    path: String,
    w: i64,
    h: i64,
}

impl CustomPath {
    /// Empty `path` when the form cannot be said (an arc, or a guide in place of a number)
    fn of(sp: &str) -> CustomPath {
        let none = CustomPath { path: String::new(), w: 1, h: 1 };
        let Some(from) = sp.find("<a:pathLst") else { return none };
        let to = sp[from..].find("</a:pathLst>").map_or(sp.len(), |e| from + e);
        let (mut path, mut size): (String, Option<(f32, f32)>) = (String::new(), None);
        let (mut sx, mut sy) = (1.0f32, 1.0f32);
        let mut open_paths = 0;
        let mut at = from;
        while let Some(i) = sp[at..to].find('<') {
            let s = at + i;
            let e = sp[s..to].find('>').map_or(to, |e| s + e + 1);
            let tag = &sp[s..e];
            at = e;
            let name = tag[1..].split([' ', '/', '>']).next().unwrap_or("");
            match name {
                "a:path" => {
                    let num = |k: &str| attr_of(tag, "<a:path", k).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0);
                    let (w, h) = (num("w"), num("h"));
                    let (w, h) = (
                        w.unwrap_or_else(|| attr_of(sp, "<a:ext", "cx").and_then(|v| v.parse().ok()).unwrap_or(1.0)),
                        h.unwrap_or_else(|| attr_of(sp, "<a:ext", "cy").and_then(|v| v.parse().ok()).unwrap_or(1.0)),
                    );
                    // Every path is drawn in the space of the first
                    let (w0, h0) = *size.get_or_insert((w, h));
                    (sx, sy) = (w0 / w, h0 / h);
                    if open_paths > 0 {
                        path.push_str("N ");
                    }
                    open_paths += 1;
                    if attr_of(tag, "<a:path", "fill").as_deref() == Some("none") {
                        path.push_str("F ");
                    }
                    if matches!(attr_of(tag, "<a:path", "stroke").as_deref(), Some("0") | Some("false")) {
                        path.push_str("S ");
                    }
                }
                "a:moveTo" | "a:lnTo" | "a:cubicBezTo" | "a:quadBezTo" => {
                    let close = format!("</{name}>");
                    let end = sp[at..to].find(&close).map_or(to, |e| at + e);
                    let mut nums: Vec<i64> = Vec::new();
                    let mut k = at;
                    while let Some(j) = sp[k..end].find("<a:pt ") {
                        let seg = &sp[k + j..end];
                        let (Some(x), Some(y)) = (
                            attr_of(seg, "<a:pt", "x").and_then(|v| v.parse::<f32>().ok()),
                            attr_of(seg, "<a:pt", "y").and_then(|v| v.parse::<f32>().ok()),
                        ) else {
                            return none;
                        };
                        nums.push((x * sx).round() as i64);
                        nums.push((y * sy).round() as i64);
                        k += j + 5;
                    }
                    let cmd = match name {
                        "a:moveTo" => "M",
                        "a:lnTo" => "L",
                        "a:cubicBezTo" => "C",
                        _ => "Q",
                    };
                    let want = match name {
                        "a:moveTo" | "a:lnTo" => 2,
                        "a:cubicBezTo" => 6,
                        _ => 4,
                    };
                    if nums.len() != want {
                        return none;
                    }
                    let _ = write!(path, "{cmd} {} ", nums.iter().map(i64::to_string).collect::<Vec<_>>().join(" "));
                }
                "a:close" => path.push_str("Z "),
                "a:arcTo" => return none,
                _ => {}
            }
        }
        let (w, h) = size.unwrap_or((1.0, 1.0));
        CustomPath { path: path.trim_end().to_string(), w: w.round().max(1.0) as i64, h: h.round().max(1.0) as i64 }
    }
}

/// What the model says differently from the note of a shape. The note holds the anchor as the
/// reader made it (`orig`); a property of the anchor of the model that differs from it was edited
/// since (moved, resized, put in front, filled again) and is written from the model. The result
/// is the attributes of the element and the graphic properties of its style, with those changes
fn edits(a: &str, note: &Node, element: &str) -> (Vec<(String, String)>, Option<Node>) {
    let mut gp = note.child("gp").cloned();
    let mut attrs: Vec<(String, String)> = Vec::new();
    let Some(orig) = note.child("orig").and_then(|o| o.attr("xml")) else { return (attrs, gp) };
    let (Some(mut cur), Some(mut old)) = (Anchor::of(a), Anchor::of(orig)) else { return (attrs, gp) };
    // The object of a group that is aligned as a whole: the file says its place without the move
    // to that alignment
    let by = |k: &str| note.child("orig").and_then(|o| o.attr(k)).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    for p in [&mut cur, &mut old] {
        p.x_mm -= by("dx");
        p.y_mm -= by("dy");
    }
    let ne = |x: f32, y: f32| (x - y).abs() > 0.005;
    let set = |gp: &mut Option<Node>, k: &str, v: Option<String>| {
        let g = gp.get_or_insert_with(|| Node { name: "gp".into(), ..Default::default() });
        g.attrs.retain(|(n, _)| n != k);
        if let Some(v) = v {
            g.attrs.push((k.to_string(), v));
        }
    };
    let (shape_now, shape_old) = (Shape::of(a, between(a, "<wps:spPr", "</wps:spPr>").unwrap_or("")), Shape::of(orig, between(orig, "<wps:spPr", "</wps:spPr>").unwrap_or("")));
    if element == "draw:line" {
        if ne(cur.x_mm, old.x_mm) || ne(cur.y_mm, old.y_mm) || ne(cur.w_mm, old.w_mm) || ne(cur.h_mm, old.h_mm) || shape_now.flip_v != shape_old.flip_v {
            let (y1, y2) = if shape_now.flip_v { (cur.y_mm + cur.h_mm, cur.y_mm) } else { (cur.y_mm, cur.y_mm + cur.h_mm) };
            attrs.push(("svg:x1".into(), mm(cur.x_mm)));
            attrs.push(("svg:y1".into(), mm(y1)));
            attrs.push(("svg:x2".into(), mm(cur.x_mm + cur.w_mm)));
            attrs.push(("svg:y2".into(), mm(y2)));
        }
    } else if shape_now.rot != 0.0 || shape_old.rot != 0.0 {
        // The place of a turned shape is in its `draw:transform`. (Mirrored once, it is turned the
        // other way there)
        let moved = ne(cur.x_mm, old.x_mm) || ne(cur.y_mm, old.y_mm) || ne(cur.w_mm, old.w_mm) || ne(cur.h_mm, old.h_mm);
        if moved || (shape_now.rot - shape_old.rot).abs() > 0.001 {
            let mirrored = |k: &str| note.child("draw:enhanced-geometry").and_then(|e| e.attr(k)) == Some("true");
            let once = mirrored("draw:mirror-horizontal") != mirrored("draw:mirror-vertical");
            let angle = if once { (360.0 - shape_now.rot).rem_euclid(360.0) } else { shape_now.rot };
            attrs.push(("draw:transform".into(), anchor::transform_text(angle, cur.x_mm, cur.y_mm, cur.w_mm, cur.h_mm)));
            // (an empty value takes the attribute away)
            attrs.push(("svg:x".into(), String::new()));
            attrs.push(("svg:y".into(), String::new()));
            attrs.push(("svg:width".into(), mm(cur.w_mm)));
            attrs.push(("svg:height".into(), mm(cur.h_mm)));
        }
    } else {
        if ne(cur.x_mm, old.x_mm) {
            attrs.push(("svg:x".into(), mm(cur.x_mm)));
        }
        if ne(cur.y_mm, old.y_mm) {
            attrs.push(("svg:y".into(), mm(cur.y_mm)));
        }
        if ne(cur.w_mm, old.w_mm) {
            attrs.push(("svg:width".into(), mm(cur.w_mm)));
        }
        if ne(cur.h_mm, old.h_mm) {
            attrs.push(("svg:height".into(), mm(cur.h_mm)));
        }
    }
    if cur.z != old.z {
        attrs.push(("draw:z-index".into(), cur.z.to_string()));
    }
    // (A shape in a group states none of these: the group does)
    for (key, now, was) in [
        ("style:horizontal-pos", cur.hpos.as_str(), old.hpos.as_str()),
        ("style:horizontal-rel", cur.hrel, old.hrel),
        ("style:vertical-pos", cur.vpos.as_str(), old.vpos.as_str()),
        ("style:vertical-rel", cur.vrel, old.vrel),
        ("style:wrap", cur.wrap, old.wrap),
    ] {
        if now != was {
            set(&mut gp, key, Some(now.to_string()));
        }
    }
    if cur.behind != old.behind {
        set(&mut gp, "style:run-through", Some(if cur.behind { "background" } else { "foreground" }.into()));
    }
    // The fill, the line and the room inside are those of a shape drawn by wps
    if a.contains("<wps:wsp") && orig.contains("<wps:wsp") {
        if shape_now.fill != shape_old.fill {
            match &shape_now.fill {
                Some(c) => {
                    set(&mut gp, "draw:fill", Some("solid".into()));
                    set(&mut gp, "draw:fill-color", Some(format!("#{c}")));
                }
                None => set(&mut gp, "draw:fill", Some("none".into())),
            }
            drop_colour_child(&mut gp, "fill-complex-color");
        }
        let same_dash = shape_now.dash == shape_old.dash;
        let same_line = match (&shape_now.line, &shape_old.line) {
            _ if !same_dash => false,
            (Some(x), Some(y)) => x.0 == y.0 && !ne(x.1, y.1),
            (None, None) => true,
            _ => false,
        };
        if !same_line {
            match &shape_now.line {
                Some((c, w)) => {
                    // (a dash that was edited is named by its preset here; the caller puts its
                    // definition in)
                    match &shape_now.dash {
                        Some(_) if same_dash => {}
                        Some(d) => {
                            set(&mut gp, "draw:stroke", Some("dash".into()));
                            set(&mut gp, "draw:stroke-dash", Some(format!("{NEW_DASH}{d}")));
                        }
                        None => set(&mut gp, "draw:stroke", Some("solid".into())),
                    }
                    set(&mut gp, "svg:stroke-color", Some(format!("#{c}")));
                    set(&mut gp, "svg:stroke-width", Some(pt(*w)));
                }
                None => set(&mut gp, "draw:stroke", Some("none".into())),
            }
            drop_colour_child(&mut gp, "stroke-complex-color");
        }
        if shape_now.inset.iter().zip(&shape_old.inset).any(|(x, y)| ne(*x, *y)) {
            for (side, v) in ["left", "top", "right", "bottom"].iter().zip(shape_now.inset) {
                set(&mut gp, &format!("fo:padding-{side}"), Some(mm(v)));
            }
            set(&mut gp, "fo:padding", None);
        }
        if shape_now.anchor != shape_old.anchor {
            let v = match shape_now.anchor.as_str() {
                "ctr" => "middle",
                "b" => "bottom",
                _ => "top",
            };
            set(&mut gp, "draw:textarea-vertical-align", Some(v.into()));
        }
    }
    (attrs, gp)
}

/// A theme colour of the style (`loext:fill-complex-color`) would win over the colour that was set
fn drop_colour_child(gp: &mut Option<Node>, name: &str) {
    if let Some(g) = gp {
        g.attrs.retain(|(k, _)| !(k.starts_with(crate::styles::CHILD_PREFIX) && k.contains(name)));
    }
}

/// Where the line properties of a shape start (`a:ln`, not the `a:lnTo` of a path)
fn ln_at(sp: &str) -> Option<usize> {
    [sp.find("<a:ln "), sp.find("<a:ln>")].into_iter().flatten().min()
}

/// The text between two markers. A pair inside the first one (a text box in a cell of the table
/// that fills a text box) belongs to the first one, so the closing marker is the one that
/// balances the opening marker
fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let i = s.find(open)?;
    let from = s[i..].find('>')? + i + 1;
    let mut depth = 1usize;
    let mut at = from;
    loop {
        let next_close = s[at..].find(close)? + at;
        match s[at..next_close].find(open) {
            Some(k) => {
                depth += 1;
                at = at + k + open.len();
            }
            None => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[from..next_close]);
                }
                at = next_close + close.len();
            }
        }
    }
}

/// The value of an attribute of the first element of this name
fn attr_of(s: &str, tag: &str, name: &str) -> Option<String> {
    let i = s.find(tag)?;
    let end = s[i..].find('>')? + i;
    let seg = &s[i..end];
    let k = seg.find(&format!(" {name}=\""))? + name.len() + 3;
    let e = seg[k..].find('"')? + k;
    Some(seg[k..e].to_string())
}

fn emu_mm(s: &str) -> f32 {
    s.trim().parse::<f32>().map_or(0.0, |v| v / 36000.0)
}

/// Where a DrawingML anchor puts a drawing, as ODF says it
struct Anchor {
    x_mm: f32,
    y_mm: f32,
    w_mm: f32,
    h_mm: f32,
    hpos: String,
    hrel: &'static str,
    vpos: String,
    vrel: &'static str,
    wrap: &'static str,
    behind: bool,
    z: i32,
}

/// How a drawing stands in the document
#[derive(Clone, Copy, PartialEq)]
enum Stand {
    /// On the page, by its anchor
    Page,
    /// In the line, as a character does
    Line,
    /// In a group
    Group,
}

impl Anchor {
    /// The properties of a graphic style that say where the drawing stands
    fn place_props(&self, in_line: bool) -> String {
        if in_line {
            return r#" style:run-through="foreground" style:vertical-pos="top" style:vertical-rel="baseline""#.into();
        }
        format!(
            r#" style:wrap="{}" style:run-through="{}" style:horizontal-pos="{}" style:horizontal-rel="{}" style:vertical-pos="{}" style:vertical-rel="{}""#,
            self.wrap,
            if self.behind { "background" } else { "foreground" },
            self.hpos,
            self.hrel,
            self.vpos,
            self.vrel
        )
    }

    fn of(a: &str) -> Option<Anchor> {
        let w_mm = emu_mm(&attr_of(a, "<wp:extent", "cx")?);
        let h_mm = emu_mm(&attr_of(a, "<wp:extent", "cy")?);
        let place = |tag: &str, close: &str| -> (String, f32, String) {
            let from = attr_of(a, tag, "relativeFrom").unwrap_or_default();
            let body = between(a, tag, close).unwrap_or("");
            let off = between(body, "<wp:posOffset>", "</wp:posOffset>").map_or(0.0, emu_mm);
            let align = between(body, "<wp:align>", "</wp:align>").unwrap_or("").trim().to_string();
            (from, off, align)
        };
        let (hf, hx, ha) = place("<wp:positionH", "</wp:positionH>");
        let (vf, vy, va) = place("<wp:positionV", "</wp:positionV>");
        let hrel = match hf.as_str() {
            "page" => "page",
            "margin" => "page-content",
            "leftMargin" => "page-start-margin",
            "rightMargin" => "page-end-margin",
            "character" => "char",
            _ => "paragraph",
        };
        let vrel = match vf.as_str() {
            "page" => "page",
            "margin" => "page-content",
            "line" => "line",
            _ => "paragraph",
        };
        let hpos = match ha.as_str() {
            "left" | "center" | "right" | "inside" | "outside" => ha.clone(),
            _ => "from-left".into(),
        };
        let vpos = match va.as_str() {
            "top" | "bottom" | "inside" | "outside" => va.clone(),
            "center" => "middle".into(),
            _ => "from-top".into(),
        };
        let wrap = if a.contains("<wp:wrapTopAndBottom") {
            "none"
        } else if a.contains("<wp:wrapSquare") || a.contains("<wp:wrapTight") || a.contains("<wp:wrapThrough") {
            match attr_of(a, "<wp:wrap", "wrapText").as_deref() {
                Some("left") => "left",
                Some("right") => "right",
                _ => "parallel",
            }
        } else {
            "run-through"
        };
        let z = attr_of(a, "<wp:anchor", "relativeHeight").and_then(|v| v.parse::<i64>().ok()).map_or(0, |v| (v - 251_658_240).clamp(0, i64::from(i32::MAX)) as i32);
        Some(Anchor {
            x_mm: if hpos == "from-left" { hx } else { 0.0 },
            y_mm: if vpos == "from-top" { vy } else { 0.0 },
            w_mm,
            h_mm,
            hpos,
            hrel,
            vpos,
            vrel,
            wrap,
            behind: attr_of(a, "<wp:anchor", "behindDoc").as_deref() == Some("1"),
            z,
        })
    }
}

/// The text of a shape with the elements of its tables as LibreOffice writes them there: ODF has
/// no table in a shape, so they are in its own namespace (`loext:table`)
fn tables_in_shape(text: String) -> String {
    if !text.contains("<table:table ") {
        return text;
    }
    text.replace("<table:", "<loext:").replace("</table:", "</loext:")
}

/// Stands before the preset of a dash in the graphic style that [`edits`] returns
const NEW_DASH: &str = "\u{0}dash:";

/// The geometry, fill and line of a `wps:wsp`
struct Shape {
    prst: String,
    /// The adjust values the file gives the preset geometry (`a:avLst`)
    adj: Vec<(String, f32)>,
    /// A free form (`a:custGeom`): the path of its commands as ODF says them, and the size of
    /// the coordinate space it is drawn in
    custom: Option<CustomPath>,
    /// Clockwise degrees, and the flips (`a:xfrm`)
    rot: f32,
    flip_h: bool,
    fill: Option<String>,
    line: Option<(String, f32)>,
    /// The preset dash of the line, when it is not solid
    dash: Option<String>,
    ends: book::ends::LineEnds,
    inset: [f32; 4],
    anchor: String,
    flip_v: bool,
    /// A gradient fill (`a:gradFill`), which `fill` then holds no colour of
    grad: Option<book::Gradient>,
    /// The opacity of a solid fill (`a:alpha`, thousandths of a percent) when it is not opaque
    fill_alpha: Option<u32>,
    /// The opacity of the line (`a:alpha` in `a:ln`) when it is not opaque
    line_alpha: Option<u32>,
}

impl Shape {
    /// The fill and the line as the page draws them
    fn take_look(&mut self, l: &book::SheetShape) {
        let part = |a: f32| (a < 0.999).then_some((a * 100_000.0).round() as u32);
        let hex = |c: &String| c.trim_start_matches('#').to_ascii_lowercase();
        self.grad = l.fill_grad.clone().filter(|g| g.stops.len() >= 2);
        self.fill = l.fill.as_ref().filter(|_| self.grad.is_none()).map(hex);
        self.fill_alpha = part(l.alpha);
        self.line = l.line.as_ref().map(|c| (hex(c), l.line_w));
        self.dash = l.dash.clone();
        self.ends = l.ends;
        self.line_alpha = part(l.line_alpha.unwrap_or(l.alpha));
    }

    fn of(a: &str, sp: &str) -> Shape {
        let prst = attr_of(sp, "<a:prstGeom", "prst").unwrap_or_else(|| "rect".into());
        // The fill is what stands before the line
        let before_ln = ln_at(sp).map_or(sp, |i| &sp[..i]);
        let grad = ooxml::gradient_fill(a, &[]).filter(|g| g.stops.len() >= 2);
        let fill = between(before_ln, "<a:solidFill>", "</a:solidFill>")
            .and_then(|f| attr_of(f, "<a:srgbClr", "val"))
            .map(|c| c.to_ascii_lowercase());
        let fill_alpha = between(before_ln, "<a:solidFill>", "</a:solidFill>")
            .and_then(|f| attr_of(f, "<a:alpha", "val"))
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|a| *a < 100_000);
        let line_alpha = ln_at(sp)
            .and_then(|i| {
                let seg = &sp[i..];
                let seg = &seg[..seg.find("</a:ln>").unwrap_or(seg.len())];
                attr_of(seg, "<a:alpha", "val")
            })
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|a| *a < 100_000);
        let line = ln_at(sp).and_then(|i| {
            let seg = &sp[i..];
            let seg = &seg[..seg.find("</a:ln>").unwrap_or(seg.len())];
            if seg.contains("<a:noFill") {
                return None;
            }
            let c = attr_of(seg, "<a:srgbClr", "val")?.to_ascii_lowercase();
            let w = attr_of(seg, "<a:ln", "w").and_then(|v| v.parse::<f32>().ok()).map_or(0.75, |v| v / 12700.0);
            Some((c, w))
        });
        // The body properties of the shape itself come after its text; the text can hold shapes
        // with body properties of their own
        let a = match between(a, "<w:txbxContent>", "</w:txbxContent>") {
            Some(t) => &a[(t.as_ptr() as usize - a.as_ptr() as usize) + t.len()..],
            None => a,
        };
        let ins = |n: &str| attr_of(a, "<wps:bodyPr", n).map_or(0.0, |v| emu_mm(&v));
        let adj_xml = between(sp, "<a:avLst", "</a:avLst>").unwrap_or("");
        let mut adj: Vec<(String, f32)> = Vec::new();
        let mut at = 0;
        while let Some(i) = adj_xml[at..].find("<a:gd ") {
            let seg = &adj_xml[at + i..];
            if let (Some(n), Some(f)) = (attr_of(seg, "<a:gd", "name"), attr_of(seg, "<a:gd", "fmla")) {
                if let Some(v) = f.strip_prefix("val ").and_then(|v| v.trim().parse::<f32>().ok()) {
                    adj.push((n, v));
                }
            }
            at += i + 5;
        }
        let dash = ln_at(sp).and_then(|i| attr_of(&sp[i..], "<a:prstDash", "val")).filter(|d| d != "solid");
        Shape {
            prst,
            adj,
            custom: if sp.contains("<a:custGeom") { Some(CustomPath::of(sp)) } else { None },
            rot: attr_of(sp, "<a:xfrm", "rot").and_then(|v| v.parse::<f32>().ok()).map_or(0.0, |v| v / 60000.0).rem_euclid(360.0),
            flip_h: attr_of(sp, "<a:xfrm", "flipH").as_deref() == Some("1"),
            fill,
            line,
            dash,
            ends: ln_at(sp).map(|i| book::ends::from_xml(&sp[i..i + sp[i..].find("</a:ln>").unwrap_or(sp.len() - i)])).unwrap_or_default(),
            inset: [ins("lIns"), ins("tIns"), ins("rIns"), ins("bIns")],
            anchor: attr_of(a, "<wps:bodyPr", "anchor").unwrap_or_else(|| "t".into()),
            flip_v: attr_of(sp, "<a:xfrm", "flipV").as_deref() == Some("1"),
            grad,
            fill_alpha,
            line_alpha,
        }
    }
}

/// The ODF type of a DrawingML preset geometry
fn draw_type(prst: &str) -> Option<&'static str> {
    match prst {
        "ellipse" => Some("ellipse"),
        "roundRect" => Some("round-rectangle"),
        "diamond" => Some("diamond"),
        "triangle" => Some("isosceles-triangle"),
        "rtTriangle" => Some("right-triangle"),
        "parallelogram" => Some("parallelogram"),
        "trapezoid" => Some("trapezoid"),
        "hexagon" => Some("hexagon"),
        "octagon" => Some("octagon"),
        "pentagon" => Some("pentagon"),
        "star4" => Some("star4"),
        "star5" => Some("star5"),
        "heart" => Some("heart"),
        "cloud" => Some("cloud"),
        "can" => Some("can"),
        "cube" => Some("cube"),
        "rightArrow" => Some("right-arrow"),
        "leftArrow" => Some("left-arrow"),
        "upArrow" => Some("up-arrow"),
        "downArrow" => Some("down-arrow"),
        "chevron" => Some("chevron"),
        "rect" => Some("rectangle"),
        _ => None,
    }
}

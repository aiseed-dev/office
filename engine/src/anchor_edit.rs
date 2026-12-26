//! Editing the drawings that stand on paragraphs as DrawingML anchors (`wp:anchor`): pictures,
//! text boxes and shapes that were read from a docx or an odt. The anchor is the model of such a
//! drawing, so a move, a new size or a new text is a change of the anchor, and every writer
//! (docx, odt) writes the drawing from it.

pub use crate::txbx::text_box_lines;
use crate::{Block, Document, InlineImage, Paragraph};

const EMU_PER_MM: f32 = 36000.0;

/// Where a drawing stands and what it says
#[derive(Debug, Clone, PartialEq)]
pub struct DrawingInfo {
    /// The place counted from what `relativeFrom` names (the page, the margin, the paragraph),
    /// in mm. An aligned drawing (`wp:align`) has no offset: 0
    pub x_mm: f32,
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
    /// `picture`, `shape` or `text box`
    pub kind: &'static str,
    /// The text inside it (paragraphs divided by a line feed)
    pub text: String,
    /// How the text goes round it (`wp:wrapSquare` and the others, `wp:anchor/@behindDoc`;
    /// ECMA-376 20.4.2.3, 20.4.2.15-20.4.2.19)
    pub wrap: WrapKind,
}

/// The wrapping styles Euro-Office lists besides "in line with text" (which is a `wp:inline`,
/// not an anchor)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapKind {
    /// `wp:wrapSquare`
    Square,
    /// `wp:wrapTight`
    Tight,
    /// `wp:wrapThrough`
    Through,
    /// `wp:wrapTopAndBottom`
    TopAndBottom,
    /// `wp:wrapNone`, in front of the text (`behindDoc="0"`)
    InFront,
    /// `wp:wrapNone`, behind the text (`behindDoc="1"`)
    Behind,
}

impl WrapKind {
    /// The wrapping an anchor has
    pub fn of(a: &str) -> WrapKind {
        if a.contains("<wp:wrapSquare") {
            WrapKind::Square
        } else if a.contains("<wp:wrapTight") {
            WrapKind::Tight
        } else if a.contains("<wp:wrapThrough") {
            WrapKind::Through
        } else if a.contains("<wp:wrapTopAndBottom") {
            WrapKind::TopAndBottom
        } else if attr(a, "<wp:anchor", "behindDoc").is_some_and(|v| v == "1" || v == "true") {
            WrapKind::Behind
        } else {
            WrapKind::InFront
        }
    }
}

/// What to change; a field that is `None` stays
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawingEdit {
    pub x_mm: Option<f32>,
    pub y_mm: Option<f32>,
    pub w_mm: Option<f32>,
    pub h_mm: Option<f32>,
    pub text: Option<String>,
    /// The letter where the change of `text` begins, when it is known
    pub at: Option<usize>,
    pub wrap: Option<WrapKind>,
    /// A character or paragraph button pressed on the text of a text box
    pub format: Option<crate::txbx::BoxFormat>,
}

fn attr(s: &str, tag: &str, name: &str) -> Option<String> {
    let i = s.find(tag)?;
    let end = s[i..].find('>')? + i;
    let seg = &s[i..end];
    let k = seg.find(&format!(" {name}=\""))? + name.len() + 3;
    let e = seg[k..].find('"')? + k;
    Some(seg[k..e].to_string())
}

fn inner<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let i = s.find(open)?;
    let from = s[i..].find('>')? + i + 1;
    let to = s[from..].find(close)? + from;
    Some(&s[from..to])
}

fn offset_mm(a: &str, tag: &str, close: &str) -> f32 {
    let Some(body) = inner(a, tag, close) else { return 0.0 };
    inner(body, "<wp:posOffset>", "</wp:posOffset>").and_then(|v| v.trim().parse::<f32>().ok()).map_or(0.0, |v| v / EMU_PER_MM)
}

/// The text of the paragraphs of the first text box of an anchor
fn text_of(a: &str) -> String {
    text_box_lines(a).map(|l| l.join("\n")).unwrap_or_default()
}


fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// What an anchor holds, or `None` for a drawing that is not an anchor
pub fn drawing_info(a: &str) -> Option<DrawingInfo> {
    if !a.contains("<wp:anchor") {
        return None;
    }
    let cx: f32 = attr(a, "<wp:extent", "cx")?.parse().ok()?;
    let cy: f32 = attr(a, "<wp:extent", "cy")?.parse().ok()?;
    let kind = if a.contains("<pic:pic") {
        "picture"
    } else if a.contains("<wps:txbx>") {
        "text box"
    } else {
        "shape"
    };
    Some(DrawingInfo {
        x_mm: offset_mm(a, "<wp:positionH", "</wp:positionH>"),
        y_mm: offset_mm(a, "<wp:positionV", "</wp:positionV>"),
        w_mm: cx / EMU_PER_MM,
        h_mm: cy / EMU_PER_MM,
        kind,
        text: text_of(a),
        wrap: WrapKind::of(a),
    })
}

fn emu(mm: f32) -> i64 {
    (mm * EMU_PER_MM).round() as i64
}

/// Put a place into the position element of an anchor (an alignment is replaced by the offset)
fn set_place(a: &mut String, tag: &str, close: &str, mm: f32) {
    let Some(i) = a.find(tag) else { return };
    let Some(from) = a[i..].find('>').map(|k| k + i + 1) else { return };
    let Some(to) = a[from..].find(close).map(|k| k + from) else { return };
    a.replace_range(from..to, &format!("<wp:posOffset>{}</wp:posOffset>", emu(mm)));
}

/// Put a size into `wp:extent` and into the `a:ext` of the first `a:xfrm` (the shape itself)
/// A picture of the older form that stands in the line: `w:pict`, or the picture of an embedded
/// object (`w:object`), with `v:imagedata`
fn vml_inline(a: &str) -> bool {
    a.contains("<v:imagedata") && !a.contains("<pic:pic") && !a.contains("position:absolute")
}

/// The width or the height of such a picture as its style gives it: where the number stands and
/// its value in millimetres. The style is the first of the element, as the reader takes it
fn vml_length(a: &str, key: &str) -> Option<(std::ops::Range<usize>, f32)> {
    let i = a.find(" style=\"")? + " style=\"".len();
    let st = &a[i..i + a[i..].find('"')?];
    let k = st.find(key)? + key.len();
    let n = st[k..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').count();
    let v: f32 = st[k..k + n].parse().ok()?;
    let rest = &st[k + n..];
    let (unit, len) = if rest.starts_with("in") { (25.4, 2) } else if rest.starts_with("cm") { (10.0, 2) } else { (25.4 / 72.0, if rest.starts_with("pt") { 2 } else { 0 }) };
    Some((i + k..i + k + n + len, v * unit))
}

fn set_size(a: &mut String, w: Option<f32>, h: Option<f32>) {
    if vml_inline(a) {
        for (key, v) in [("width:", w), ("height:", h)] {
            if let (Some((at, _)), Some(v)) = (vml_length(a, key), v) {
                a.replace_range(at, &format!("{:.2}pt", v * 72.0 / 25.4));
            }
        }
        return;
    }
    // A size given as a share of the page or the margins (`wp14:sizeRelH`, `wp14:sizeRelV`) goes
    // before `wp:extent`: 0 switches it off, as Word writes it
    for (tag, set) in [("wp14:pctWidth", w.is_some()), ("wp14:pctHeight", h.is_some())] {
        let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
        if let Some(i) = a.find(&open).filter(|_| set).map(|i| i + open.len()) {
            if let Some(e) = a[i..].find(&close) {
                a.replace_range(i..i + e, "0");
            }
        }
    }
    let cur = |a: &str, tag: &str, name: &str| attr(a, tag, name).unwrap_or_default();
    let (cx, cy) = (cur(a, "<wp:extent", "cx"), cur(a, "<wp:extent", "cy"));
    let (ncx, ncy) = (w.map_or(cx.clone(), |v| emu(v).to_string()), h.map_or(cy.clone(), |v| emu(v).to_string()));
    let old = format!(r#"<wp:extent cx="{cx}" cy="{cy}""#);
    *a = a.replacen(&old, &format!(r#"<wp:extent cx="{ncx}" cy="{ncy}""#), 1);
    if let Some(x) = a.find("<a:xfrm") {
        let tail = &a[x..];
        if let Some(e) = tail.find("<a:ext ") {
            let seg_end = tail[e..].find('>').map_or(tail.len(), |k| e + k);
            let seg = tail[e..seg_end].to_string();
            let (scx, scy) = (attr(&format!("{seg}>"), "<a:ext", "cx").unwrap_or_default(), attr(&format!("{seg}>"), "<a:ext", "cy").unwrap_or_default());
            let new = seg.replacen(&format!(r#"cx="{scx}""#), &format!(r#"cx="{ncx}""#), 1).replacen(&format!(r#"cy="{scy}""#), &format!(r#"cy="{ncy}""#), 1);
            let at = x + e;
            a.replace_range(at..at + seg.len(), &new);
        }
    }
}

fn set_text(a: &mut String, text: &str, at: Option<usize>) {
    // A text box that has paragraphs is edited in place: formats, tables and the copy for older
    // readers (`mc:Fallback`) are kept consistent
    if let Some(new) = crate::txbx::edited_text_box(a, text, at) {
        *a = new;
        return;
    }
    // The paragraph and run properties of the first paragraph are kept
    let old = a.find("<w:txbxContent>").and_then(|i| {
        let end = a.rfind("</w:txbxContent>")?;
        Some(a[i + "<w:txbxContent>".len()..end].to_string())
    });
    let part = |tag: &str| old.as_deref().and_then(|o| {
        let s = o.find(&format!("<{tag}>"))?;
        let e = o[s..].find(&format!("</{tag}>"))? + s + tag.len() + 3;
        Some(o[s..e].to_string())
    });
    let (ppr, rpr) = (part("w:pPr").unwrap_or_default(), part("w:rPr").unwrap_or_default());
    let body: String = text
        .split('\n')
        .map(|l| format!(r#"<w:p>{ppr}<w:r>{rpr}<w:t xml:space="preserve">{}</w:t></w:r></w:p>"#, escape(l)))
        .collect();
    if let (Some(i), Some(end)) = (a.find("<w:txbxContent>"), a.rfind("</w:txbxContent>")) {
        a.replace_range(i + "<w:txbxContent>".len()..end, &body);
    } else if let Some(i) = a.find("</wps:spPr>") {
        let at = i + "</wps:spPr>".len();
        a.insert_str(at, &format!("<wps:txbx><w:txbxContent>{body}</w:txbxContent></wps:txbx>"));
    }
}

/// An anchor with the edit made
pub fn edited_anchor(a: &str, e: &DrawingEdit) -> String {
    let mut a = a.to_string();
    if let Some(x) = e.x_mm {
        set_place(&mut a, "<wp:positionH", "</wp:positionH>", x);
    }
    if let Some(y) = e.y_mm {
        set_place(&mut a, "<wp:positionV", "</wp:positionV>", y);
    }
    if e.w_mm.is_some() || e.h_mm.is_some() {
        set_size(&mut a, e.w_mm, e.h_mm);
    }
    if let Some(t) = &e.text {
        set_text(&mut a, t, e.at);
    }
    if let Some(f) = &e.format {
        if let Some(new) = crate::txbx::formatted_text_box(&a, f) {
            a = new;
        }
    }
    if let Some(k) = e.wrap {
        set_wrap(&mut a, k);
    }
    a
}

/// The polygon Word writes for a picture that is wrapped tight or through: its rectangle
const RECT_POLYGON: &str = r#"<wp:wrapPolygon edited="0"><wp:start x="0" y="0"/><wp:lineTo x="0" y="21600"/><wp:lineTo x="21600" y="21600"/><wp:lineTo x="21600" y="0"/><wp:lineTo x="0" y="0"/></wp:wrapPolygon>"#;

/// Put a wrapping style into an anchor: the wrap element (`wrapText` and the polygon of the
/// element that was there are kept where the new one has them) and `behindDoc`
fn set_wrap(a: &mut String, kind: WrapKind) {
    // The element that is there
    let names = ["wrapNone", "wrapSquare", "wrapTight", "wrapThrough", "wrapTopAndBottom"];
    let mut old: Option<(usize, usize, String)> = None;
    for n in names {
        let open = format!("<wp:{n}");
        let Some(i) = a.find(&open) else { continue };
        // `<wp:wrapSquare/>`, `<wp:wrapSquare ...>...</wp:wrapSquare>`
        let Some(gt) = a[i..].find('>').map(|k| k + i) else { continue };
        let end = if a[..gt].ends_with('/') { gt + 1 } else { a[gt..].find(&format!("</wp:{n}>")).map_or(gt + 1, |k| k + gt + n.len() + 6) };
        old = Some((i, end, a[i..end].to_string()));
        break;
    }
    let wrap_text = old.as_ref().and_then(|(_, _, e)| attr(e, "<wp:", "wrapText")).unwrap_or_else(|| "bothSides".into());
    let polygon = old
        .as_ref()
        .and_then(|(_, _, e)| {
            let i = e.find("<wp:wrapPolygon")?;
            let j = e.find("</wp:wrapPolygon>")? + "</wp:wrapPolygon>".len();
            Some(e[i..j].to_string())
        })
        .unwrap_or_else(|| RECT_POLYGON.to_string());
    let new = match kind {
        WrapKind::Square => format!(r#"<wp:wrapSquare wrapText="{wrap_text}"/>"#),
        WrapKind::Tight => format!(r#"<wp:wrapTight wrapText="{wrap_text}">{polygon}</wp:wrapTight>"#),
        WrapKind::Through => format!(r#"<wp:wrapThrough wrapText="{wrap_text}">{polygon}</wp:wrapThrough>"#),
        WrapKind::TopAndBottom => "<wp:wrapTopAndBottom/>".to_string(),
        WrapKind::InFront | WrapKind::Behind => "<wp:wrapNone/>".to_string(),
    };
    match old {
        Some((i, end, _)) => a.replace_range(i..end, &new),
        None => {
            // The wrap element stands before `wp:docPr` (20.4.2.3)
            if let Some(i) = a.find("<wp:docPr") {
                a.insert_str(i, &new);
            }
        }
    }
    // `behindDoc` is an attribute of `wp:anchor`
    let behind = if kind == WrapKind::Behind { "1" } else { "0" };
    if let Some(i) = a.find("<wp:anchor") {
        let gt = a[i..].find('>').map_or(a.len(), |k| k + i);
        let tag = a[i..gt].to_string();
        let new_tag = if let Some(k) = tag.find(" behindDoc=\"") {
            let v0 = k + " behindDoc=\"".len();
            let v1 = tag[v0..].find('"').map_or(tag.len(), |q| q + v0);
            format!("{}{behind}{}", &tag[..v0], &tag[v1..])
        } else {
            format!("{tag} behindDoc=\"{behind}\"")
        };
        a.replace_range(i..gt, &new_tag);
    }
}

/// Every paragraph of the blocks, those in the cells of tables included, in the order of the text
pub fn each_paragraph(blocks: &[Block], f: &mut dyn FnMut(&Paragraph)) {
    for b in blocks {
        match b {
            Block::Para(p) => f(p),
            Block::Table(t) => t.all_paragraphs().into_iter().for_each(&mut *f),
        }
    }
}

/// [`each_paragraph`] for changing them
pub fn each_paragraph_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut Paragraph)) {
    each_para(blocks, f);
}

fn each_para(blocks: &mut [Block], f: &mut dyn FnMut(&mut Paragraph)) {
    for b in blocks {
        match b {
            Block::Para(p) => f(p),
            Block::Table(t) => t.for_each_paragraph_mut(f),
        }
    }
}

/// Whether the picture `im` is drawn from the anchor `a`. The anchor of a docx is its whole run
/// (`<w:r>…<w:drawing>…`), and the picture names the `w:drawing` in it
fn drawn_from(im: &InlineImage, a: &str) -> bool {
    im.shape.as_deref().is_some_and(|s| !s.is_empty() && a.contains(s))
}

/// What a picture of the anchor `old` names in `new`, the same anchor edited: all of it, its
/// `w:drawing`, or a part inside that (a picture in a group). Empty when the part is gone
fn named_in(name: &str, old: &str, new: &str) -> String {
    if new.contains(name) {
        return name.to_string();
    }
    if name == old {
        return new.to_string();
    }
    let drawing = |t: &str| {
        let from = t.find("<w:drawing")?;
        let to = t.rfind("</w:drawing>")? + "</w:drawing>".len();
        (from < to).then_some(from..to)
    };
    if let (Some(o), Some(n)) = (drawing(old), drawing(new)) {
        if name == &old[o] {
            return new[n].to_string();
        }
    }
    // A part that was edited itself: what stands between the same head and the same tail
    let part = || {
        let from = old.find(name)?;
        let behind = old.len() - from - name.len();
        let same_head = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        let same_tail = old.bytes().rev().zip(new.bytes().rev()).take_while(|(a, b)| a == b).count();
        if from > same_head || behind > same_tail {
            return None;
        }
        new.get(from..new.len().checked_sub(behind)?)
    };
    part().unwrap_or(name).to_string()
}

impl Paragraph {
    /// Replace an anchor of the paragraph, and the picture that goes with it
    fn replace_anchor(&mut self, at: usize, new: String) {
        let old = std::mem::replace(&mut self.anchors[at], new.clone());
        if let Some(off) = self.anchor_offs.remove(&old) {
            self.anchor_offs.insert(new.clone(), off);
        }
        self.images.retain_mut(|i| {
            if drawn_from(i, &old) {
                let name = named_in(i.shape.as_deref().unwrap_or(""), &old, &new);
                let there = !name.is_empty();
                i.shape = Some(name);
                return there;
            }
            true
        });
    }
}

impl Document {
    /// The drawings that stand on the paragraphs of the body (and of its tables), in the order of
    /// the text
    pub fn drawings(&self) -> Vec<DrawingInfo> {
        self.drawing_anchors().iter().filter_map(|a| drawing_info(a)).collect()
    }

    /// The anchors of [`Document::drawings`] as the paragraphs hold them, in the same order
    pub fn drawing_anchors(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut take = |p: &Paragraph| out.extend(p.anchors.iter().filter(|a| drawing_info(a).is_some()).cloned());
        for b in &self.blocks {
            match b {
                Block::Para(p) => take(p),
                Block::Table(t) => t.all_paragraphs().into_iter().for_each(&mut take),
            }
        }
        out
    }

    /// The block (paragraph or table) of the body that holds the `index`-th drawing
    pub fn drawing_block(&self, index: usize) -> Option<usize> {
        let mut n = 0;
        for (bi, b) in self.blocks.iter().enumerate() {
            let k = match b {
                Block::Para(p) => p.anchors.iter().filter(|a| drawing_info(a).is_some()).count(),
                Block::Table(t) => t.all_paragraphs().into_iter().map(|p| p.anchors.iter().filter(|a| drawing_info(a).is_some()).count()).sum(),
            };
            if index < n + k {
                return Some(bi);
            }
            n += k;
        }
        None
    }

    /// The block of the body the `index`-th drawing stands on, when that block is a paragraph
    /// (a drawing in a table cell has none)
    pub fn drawing_home(&self, index: usize) -> Option<usize> {
        self.drawing_block(index).filter(|&bi| matches!(self.blocks[bi], Block::Para(_)))
    }

    /// The place the `index`-th drawing stands in: the paragraph of the body that is its block,
    /// or the cell of a table of the body (the paragraph of a cell is told by the byte in the
    /// text of the cell, see [`Document::move_drawings_to`]). `None` for a drawing in a table
    /// inside a cell, or when there is no such drawing
    pub fn drawing_dest(&self, index: usize) -> Option<InlineDest> {
        let count = |p: &Paragraph| p.anchors.iter().filter(|a| drawing_info(a).is_some()).count();
        let nested_count = |p: &Paragraph| -> usize { p.nested.as_deref().map_or(0, |t| t.all_paragraphs().into_iter().map(count).sum()) };
        let mut n = 0;
        let mut table = 0;
        for (bi, b) in self.blocks.iter().enumerate() {
            match b {
                Block::Para(p) => {
                    let k = count(p);
                    if index < n + k {
                        return Some(InlineDest::Block(bi));
                    }
                    n += k;
                }
                Block::Table(t) => {
                    for (row, cells) in t.rows.iter().enumerate() {
                        for (col, c) in cells.iter().enumerate() {
                            for p in &c.paragraphs {
                                let k = count(p);
                                if index < n + k {
                                    return Some(InlineDest::Cell { table, row, col });
                                }
                                n += k;
                                let k = nested_count(p);
                                if index < n + k {
                                    return None;
                                }
                                n += k;
                            }
                        }
                    }
                    table += 1;
                }
            }
        }
        None
    }

    /// Move the `index`-th drawing to the paragraph that is the block `to_block` of the body, as
    /// Euro-Office moves the anchor of a drawing to the paragraph it is dropped on: the anchor
    /// (and the picture that goes with it) leaves its paragraph and joins that one. Returns the
    /// new number of the drawing (it stands after the other drawings of its new paragraph), or
    /// `None` when there is no such drawing or `to_block` is not a paragraph
    pub fn move_drawing(&mut self, index: usize, to_block: usize) -> Option<usize> {
        self.move_drawings_to(&[index], InlineDest::Block(to_block), 0).and_then(|v| v.first().copied())
    }

    /// Move the drawings `indices` (see [`Document::drawings`]) to the paragraph `dest` names: a
    /// paragraph of the body, or the paragraph of a cell that holds the byte `byte` of the text
    /// of the cell (the paragraphs of a cell are joined by line feeds, as for
    /// [`Document::move_inline_to`]). The anchors and the pictures that go with them leave their
    /// paragraphs together and stand after the drawings of the new one, in the order they had.
    /// Returns their new numbers in that order, or `None` when there is no such drawing or place
    /// (nothing moves then)
    pub fn move_drawings_to(&mut self, indices: &[usize], dest: InlineDest, byte: usize) -> Option<Vec<usize>> {
        if !self.inline_dest_ok(&dest) {
            return None;
        }
        let mut want: Vec<usize> = indices.to_vec();
        want.sort_unstable();
        want.dedup();
        if want.is_empty() || want.last().is_some_and(|&i| i >= self.drawing_anchors().len()) {
            return None;
        }
        // Take them out of their paragraphs
        let mut n = 0;
        let mut taken: Vec<(String, Vec<InlineImage>)> = Vec::new();
        each_para(&mut self.blocks, &mut |p| {
            let mut at = 0;
            while at < p.anchors.len() {
                if drawing_info(&p.anchors[at]).is_none() {
                    at += 1;
                    continue;
                }
                if want.contains(&n) {
                    let a = p.anchors.remove(at);
                    let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut p.images).into_iter().partition(|i| drawn_from(i, &a));
                    p.images = rest;
                    taken.push((a, mine));
                } else {
                    at += 1;
                }
                n += 1;
            }
        });
        // Put them on the new paragraph, after the drawings that stand there
        let (target, first): (*const Paragraph, usize) = {
            let p = self.inline_dest_mut(&dest, byte)?.0;
            let first = p.anchors.iter().filter(|a| drawing_info(a).is_some()).count();
            for (a, images) in taken {
                p.anchors.push(a);
                p.images.extend(images);
            }
            (p as *const Paragraph, first)
        };
        let mut n = 0usize;
        for b in &self.blocks {
            let ps: Vec<&Paragraph> = match b {
                Block::Para(p) => vec![p],
                Block::Table(t) => t.all_paragraphs(),
            };
            for p in ps {
                if std::ptr::eq(p, target) {
                    return Some((0..want.len()).map(|k| n + first + k).collect());
                }
                n += p.anchors.iter().filter(|a| drawing_info(a).is_some()).count();
            }
        }
        None
    }

    /// Change the `index`-th drawing (see [`Document::drawings`]). False when there is none
    pub fn edit_drawing(&mut self, index: usize, e: &DrawingEdit) -> bool {
        let mut n = 0;
        let mut done = false;
        each_para(&mut self.blocks, &mut |p| {
            for at in 0..p.anchors.len() {
                if drawing_info(&p.anchors[at]).is_none() {
                    continue;
                }
                if n == index {
                    let new = edited_anchor(&p.anchors[at], e);
                    p.replace_anchor(at, new);
                    done = true;
                }
                n += 1;
            }
        });
        if done && (e.text.is_some() || e.format.is_some()) {
            self.sync_text_boxes();
        }
        done
    }

    /// Delete the `index`-th drawing. False when there is none
    pub fn delete_drawing(&mut self, index: usize) -> bool {
        let mut n = 0;
        let mut done = false;
        each_para(&mut self.blocks, &mut |p| {
            let mut at = 0;
            while at < p.anchors.len() {
                if drawing_info(&p.anchors[at]).is_none() {
                    at += 1;
                    continue;
                }
                if n == index {
                    let old = p.anchors.remove(at);
                    p.images.retain(|i| !drawn_from(i, &old));
                    done = true;
                } else {
                    at += 1;
                }
                n += 1;
            }
        });
        done
    }
}

/// A shape inside a group (`wpg:wgp`): its place and size in mm, counted from the top left of
/// the group's own extent (`wp:extent`)
#[derive(Debug, Clone, PartialEq)]
pub struct ChildInfo {
    pub dx_mm: f32,
    pub dy_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
}

/// What to change of a shape of a group; a field that is `None` stays
#[derive(Debug, Clone, Default)]
pub struct ChildEdit {
    pub dx_mm: Option<f32>,
    pub dy_mm: Option<f32>,
    pub w_mm: Option<f32>,
    pub h_mm: Option<f32>,
}

/// The child coordinate space of a group (`a:chOff`, `a:chExt`, ECMA-376 20.1.7.2, 20.1.7.1):
/// the origin and the size the places of the shapes in it are counted in. Without `a:chExt` the
/// size of the group itself stands
fn child_space(a: &str, g: usize) -> Option<(f32, f32, f32, f32)> {
    let grp = a[g..].find("</wpg:grpSpPr>").map_or(&a[g..], |e| &a[g..g + e]);
    let num = |tag: &str, name: &str| attr(grp, tag, name).and_then(|v| v.parse::<f32>().ok());
    let (ox, oy) = (num("<a:chOff", "x").unwrap_or(0.0), num("<a:chOff", "y").unwrap_or(0.0));
    let cw = num("<a:chExt", "cx").or_else(|| num("<a:ext", "cx")).filter(|v| *v > 0.0)?;
    let ch = num("<a:chExt", "cy").or_else(|| num("<a:ext", "cy")).filter(|v| *v > 0.0)?;
    Some((ox, oy, cw, ch))
}

/// The byte spans of the shapes (`wps:wsp`) of a group, in the order of the file
fn child_spans(a: &str) -> Vec<(usize, usize)> {
    let Some(g) = a.find("<wpg:wgp>") else { return Vec::new() };
    let mut out = Vec::new();
    let mut at = g;
    while let Some(i) = a[at..].find("<wps:wsp>") {
        let s = at + i;
        let Some(e) = a[s..].find("</wps:wsp>") else { break };
        let e = s + e + "</wps:wsp>".len();
        out.push((s, e));
        at = e;
    }
    out
}

/// The shapes of a group in the order of the file; empty for an anchor that is not a group
pub fn group_children(a: &str) -> Vec<ChildInfo> {
    let (Some(info), Some(g)) = (drawing_info(a), a.find("<wpg:wgp>")) else { return Vec::new() };
    let Some((ox, oy, cw, ch)) = child_space(a, g) else { return Vec::new() };
    let (kx, ky) = (info.w_mm * EMU_PER_MM / cw, info.h_mm * EMU_PER_MM / ch);
    child_spans(a)
        .into_iter()
        .filter_map(|(s, e)| {
            let c = &a[s..e];
            let x = c.find("<a:xfrm")?;
            let num = |tag: &str, name: &str| attr(&c[x..], tag, name).and_then(|v| v.parse::<f32>().ok());
            Some(ChildInfo {
                dx_mm: (num("<a:off", "x")? - ox) * kx / EMU_PER_MM,
                dy_mm: (num("<a:off", "y")? - oy) * ky / EMU_PER_MM,
                w_mm: num("<a:ext", "cx")? * kx / EMU_PER_MM,
                h_mm: num("<a:ext", "cy")? * ky / EMU_PER_MM,
            })
        })
        .collect()
}

/// Put numbers into the `a:off` and `a:ext` of the first `a:xfrm` from `from` on
fn set_xfrm(a: &mut String, from: usize, off: (Option<i64>, Option<i64>), ext: (Option<i64>, Option<i64>)) {
    let Some(x) = a[from..].find("<a:xfrm").map(|k| k + from) else { return };
    let mut set = |tag: &str, names: [&str; 2], vals: (Option<i64>, Option<i64>)| {
        let Some(t) = a[x..].find(tag).map(|k| k + x) else { return };
        let end = a[t..].find('>').map_or(a.len(), |k| t + k);
        let mut seg = a[t..end].to_string();
        for (name, v) in names.iter().zip([vals.0, vals.1]) {
            if let Some(v) = v {
                if let Some(k) = seg.find(&format!(" {name}=\"")) {
                    let from = k + name.len() + 3;
                    if let Some(q) = seg[from..].find('"') {
                        seg.replace_range(from..from + q, &v.to_string());
                    }
                }
            }
        }
        a.replace_range(t..end, &seg);
    };
    set("<a:off", ["x", "y"], off);
    set("<a:ext", ["cx", "cy"], ext);
}

/// An anchor that is a group with the `n`-th shape of it changed. The numbers are in mm counted
/// in the group's extent, as [`group_children`] gives them
pub fn edited_child(a: &str, n: usize, e: &ChildEdit) -> String {
    let (Some(info), Some(g)) = (drawing_info(a), a.find("<wpg:wgp>")) else { return a.to_string() };
    let Some((ox, oy, cw, ch)) = child_space(a, g) else { return a.to_string() };
    let Some(&(s, _)) = child_spans(a).get(n) else { return a.to_string() };
    let (kx, ky) = (cw / (info.w_mm * EMU_PER_MM), ch / (info.h_mm * EMU_PER_MM));
    let to = |v: f32, k: f32, o: f32| (v * EMU_PER_MM * k + o).round() as i64;
    let mut out = a.to_string();
    set_xfrm(
        &mut out,
        s,
        (e.dx_mm.map(|v| to(v, kx, ox)), e.dy_mm.map(|v| to(v, ky, oy))),
        (e.w_mm.map(|v| to(v, kx, 0.0)), e.h_mm.map(|v| to(v, ky, 0.0))),
    );
    out
}

/// An anchor that is a group without its `n`-th shape
fn without_child(a: &str, n: usize) -> String {
    match child_spans(a).get(n) {
        Some(&(s, e)) => format!("{}{}", &a[..s], &a[e..]),
        None => a.to_string(),
    }
}

/// The id of the outermost group (`draw:g`) a shape read from an odt is in, or `None` for one that
/// is in no group or that was not read from an odt. The reader puts the groups a shape is in (the
/// outer one first) into its note, as `<group id="…">`, and the shapes of one group carry the same
/// id: an odt group is not one anchor, as a docx group is, but one anchor for each shape
pub fn odf_group_id(a: &str) -> Option<String> {
    let i = a.find("<ow:odf")?;
    let note = &a[i..];
    let k = note.find("&lt;group id=\"")? + "&lt;group id=\"".len();
    let e = note[k..].find('"')? + k;
    Some(note[k..e].to_string())
}

impl Document {
    /// The numbers (in [`Document::drawings`]) of the shapes that stand in the same odt group as
    /// the `index`-th drawing, the drawing itself included. A drawing that is in no group, or in a
    /// group of its own only, gives just itself
    pub fn drawing_group(&self, index: usize) -> Vec<usize> {
        let anchors = self.drawing_anchors();
        let Some(id) = anchors.get(index).and_then(|a| odf_group_id(a)) else { return vec![index] };
        (0..anchors.len()).filter(|&i| odf_group_id(&anchors[i]).as_deref() == Some(id.as_str())).collect()
    }
}

impl Document {
    /// Rewrites the XML of the drawings of the body and of its tables (`f` gives `None` for a drawing
    /// that stays as it is), and reads the text boxes again
    pub fn rewrite_drawings(&mut self, f: &mut dyn FnMut(&str) -> Option<String>) {
        each_para(&mut self.blocks, &mut |p| {
            for at in 0..p.anchors.len() {
                if let Some(new) = f(&p.anchors[at]) {
                    p.replace_anchor(at, new);
                }
            }
            for i in &mut p.images_new {
                if let Some(new) = i.shape.as_deref().and_then(&mut *f) {
                    i.shape = Some(new);
                }
            }
        });
        self.sync_text_boxes();
    }

    /// Run `f` on the anchor of the `index`-th drawing
    fn with_anchor(&mut self, index: usize, f: impl FnOnce(&str) -> String) -> bool {
        let mut n = 0;
        let mut f = Some(f);
        let mut done = false;
        each_para(&mut self.blocks, &mut |p| {
            for at in 0..p.anchors.len() {
                if drawing_info(&p.anchors[at]).is_none() {
                    continue;
                }
                if n == index {
                    if let Some(f) = f.take() {
                        let new = f(&p.anchors[at]);
                        p.replace_anchor(at, new);
                        done = true;
                    }
                }
                n += 1;
            }
        });
        done
    }

    /// Change the `child`-th shape of the `index`-th drawing, which is a group (the drawing is
    /// not a group, or has no such shape: false)
    pub fn edit_drawing_child(&mut self, index: usize, child: usize, e: &ChildEdit) -> bool {
        if group_children(&self.drawing_anchors().get(index).cloned().unwrap_or_default()).get(child).is_none() {
            return false;
        }
        self.with_anchor(index, |a| edited_child(a, child, e))
    }

    /// Delete the `child`-th shape of the `index`-th drawing, which is a group
    pub fn delete_drawing_child(&mut self, index: usize, child: usize) -> bool {
        if group_children(&self.drawing_anchors().get(index).cloned().unwrap_or_default()).get(child).is_none() {
            return false;
        }
        self.with_anchor(index, |a| without_child(a, child))
    }
}

impl Document {
    fn hf_part(&self, footer: bool) -> &crate::HeadFoot {
        if footer {
            &self.footer
        } else {
            &self.header
        }
    }

    /// The drawings of the header or the footer that is edited (the one every page shows): the
    /// number in its list of anchors, and what the anchor holds. An entry that holds more than
    /// one drawing is left out (it cannot be changed as one)
    pub fn hf_drawings(&self, footer: bool) -> Vec<(usize, DrawingInfo)> {
        self.hf_part(footer)
            .anchors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.matches("<wp:anchor").count() == 1)
            .filter_map(|(i, a)| drawing_info(a).map(|d| (i, d)))
            .collect()
    }

    /// Change the `at`-th anchor of the header or the footer (a number of [`Document::hf_drawings`]),
    /// and the picture that goes with it. Every page shows it, so every page changes
    pub fn edit_hf_drawing(&mut self, footer: bool, at: usize, e: &DrawingEdit) -> bool {
        if !self.hf_drawings(footer).iter().any(|(i, _)| *i == at) {
            return false;
        }
        let hf = if footer { &mut self.footer } else { &mut self.header };
        let old = std::mem::take(&mut hf.anchors[at]);
        let new = edited_anchor(&old, e);
        hf.anchors[at] = new.clone();
        // A docx is written from the paragraphs of the part, which hold the same anchor
        for p in &mut hf.paragraphs {
            for k in 0..p.anchors.len() {
                if p.anchors[k] == old {
                    p.replace_anchor(k, new.clone());
                }
            }
        }
        for im in hf.paragraphs.iter_mut().flat_map(|p| p.images.iter_mut()) {
            if let Some(s) = im.shape.as_ref().filter(|s| old.contains(s.as_str())) {
                im.shape = Some(edited_anchor(s, e));
            }
        }
        true
    }

    /// Delete the `at`-th anchor of the header or the footer, and its picture
    pub fn delete_hf_drawing(&mut self, footer: bool, at: usize) -> bool {
        if !self.hf_drawings(footer).iter().any(|(i, _)| *i == at) {
            return false;
        }
        let hf = if footer { &mut self.footer } else { &mut self.header };
        let old = hf.anchors.remove(at);
        if at < hf.anchor_para.len() {
            hf.anchor_para.remove(at);
        }
        for p in &mut hf.paragraphs {
            p.anchors.retain(|a| *a != old);
            p.images.retain(|im| !im.shape.as_ref().is_some_and(|s| old.contains(s.as_str())));
        }
        true
    }
}

/// An image or a drawing that stands in the line of a paragraph (`wp:inline` of a docx, a picture
/// that is anchored as a character in an odt): it is a character of the text, at a byte
#[derive(Debug, Clone, PartialEq)]
pub struct InlineInfo {
    pub w_mm: f32,
    pub h_mm: f32,
    /// The byte of the paragraph's text it stands before
    pub off: usize,
    /// `picture` or `shape`
    pub kind: &'static str,
    /// The picture, and the drawing of a shape: what the layout draws it from
    pub bytes: std::sync::Arc<Vec<u8>>,
    pub shape: Option<String>,
}

impl Paragraph {
    /// The images of the paragraph that stand in the line, as (made here, number in its list):
    /// first the ones the file held, then the ones put in here
    fn inline_slots(&self) -> Vec<(bool, usize)> {
        let mut v: Vec<(bool, usize)> = (0..self.images.len()).filter(|&i| self.images[i].off != usize::MAX).map(|i| (false, i)).collect();
        v.extend((0..self.images_new.len()).filter(|&i| self.images_new[i].off != usize::MAX).map(|i| (true, i)));
        v
    }

    fn slot(&self, s: (bool, usize)) -> &InlineImage {
        if s.0 {
            &self.images_new[s.1]
        } else {
            &self.images[s.1]
        }
    }

    fn slot_mut(&mut self, s: (bool, usize)) -> &mut InlineImage {
        if s.0 {
            &mut self.images_new[s.1]
        } else {
            &mut self.images[s.1]
        }
    }

    /// The anchor (the raw `w:drawing` run a docx is written from) that goes with an image the
    /// file held. A drawn shape carries its XML; a picture is the next inline picture of the
    /// same size that no earlier picture has taken. An image put in here has none
    fn anchor_of_slot(&self, s: (bool, usize)) -> Option<usize> {
        if s.0 {
            return None;
        }
        let im = &self.images[s.1];
        if let Some(raw) = &im.shape {
            // The display copy of a SmartArt is not the text of its anchor: it names the
            // anchor's data part (`r:dm`) in the name of its group
            if let Some(dm) = raw.split("name=\"jodiagram:").nth(1).and_then(|r| r.split('"').next()) {
                let pat = format!("r:dm=\"{dm}\"");
                return self.anchors.iter().position(|a| a.contains(&pat));
            }
            return self.anchors.iter().position(|a| a.contains(raw.as_str()));
        }
        let same = |a: &str, w: f32, h: f32| {
            let get = |n: &str| attr(a, "<wp:extent", n).and_then(|v| v.parse::<f32>().ok()).map(|v| v / EMU_PER_MM);
            matches!((get("cx"), get("cy")), (Some(cx), Some(cy)) if (cx - w).abs() < 0.01 && (cy - h).abs() < 0.01)
        };
        let rank = self.images[..s.1].iter().filter(|o| o.shape.is_none() && o.off != usize::MAX && same_size(o, im)).count();
        let find = |tag: &str| {
            self.anchors
                .iter()
                .enumerate()
                .filter(|(_, a)| {
                    // A picture of the older form stands in the line too
                    let old = tag == "<wp:inline" && vml_inline(a) && {
                        let near = |key: &str, v: f32| vml_length(a, key).is_some_and(|(_, l)| (l - v).abs() < 0.02);
                        near("width:", im.w_mm) && near("height:", im.h_mm)
                    };
                    old || a.contains(tag) && (a.contains("<pic:pic") || a.contains("<a:blip")) && same(a, im.w_mm, im.h_mm)
                })
                .nth(rank)
                .map(|(i, _)| i)
        };
        // A floating picture in a table cell stands in its line like an inline one (`wp:anchor`)
        find("<wp:inline").or_else(|| find("<wp:anchor"))
    }

    /// Makes the change `e` on the drawing of an inline image: on its anchor, which is saved, and
    /// on the copy the layout draws
    fn edit_slot(&mut self, s: (bool, usize), e: &DrawingEdit) {
        let at = self.anchor_of_slot(s);
        // The copy is taken before the anchor changes: `replace_anchor` changes it too when it is
        // the whole anchor
        let raw = self.slot(s).shape.clone();
        if let Some(a) = at {
            let new = edited_anchor(&self.anchors[a], e);
            self.replace_anchor(a, new);
        }
        if let Some(raw) = raw {
            self.slot_mut(s).shape = Some(edited_anchor(&raw, e));
        }
    }

    /// The pictures of the file that stand in the line and that no anchor draws: the pictures an
    /// odt anchors as a character (a docx keeps the drawing of each one in `anchors`). A docx
    /// written from the model has to make their drawings. Indexes into `images`
    pub fn unanchored_inline_pictures(&self) -> Vec<usize> {
        // A picture of a docx that is a VML picture (`w:pict` or `w:object` with `v:imagedata`) has
        // its drawing in `anchors` too, but no `wp:inline` to match by size: one per such anchor
        // is not unanchored (a save made a second, DrawingML copy of each one), where its size does
        // not tell which one it is
        let known: Vec<usize> = self.inline_slots().into_iter().filter_map(|s| self.anchor_of_slot(s)).collect();
        let vml = self
            .anchors
            .iter()
            .enumerate()
            .filter(|(i, a)| a.contains("<v:imagedata") && !a.contains("<pic:pic") && !known.contains(i))
            .count();
        self.inline_slots()
            .into_iter()
            .filter(|s| !s.0)
            .filter(|s| {
                let im = &self.images[s.1];
                im.shape.is_none() && im.tex.is_none() && !im.bytes.is_empty() && self.anchor_of_slot(*s).is_none()
            })
            .map(|s| s.1)
            .skip(vml)
            .collect()
    }

    /// Where each anchor stands in the text, when it is the drawing of an image that stands in the
    /// line past the start of the paragraph: a docx writes it there. The others (`None`) are
    /// written first, as before
    pub fn anchor_offsets(&self) -> Vec<Option<usize>> {
        let mut out = vec![None; self.anchors.len()];
        for s in self.inline_slots() {
            let off = self.slot(s).off;
            if off == 0 {
                continue;
            }
            if let Some(a) = self.anchor_of_slot(s) {
                out[a] = Some(off);
            }
        }
        out
    }
}

/// Where a picture or a drawing of a paragraph goes when the text around it is edited
pub(crate) enum Place {
    /// It stands at this byte of the new text
    At(usize),
    /// It is not in this part: an inline picture that was deleted with its text, or one that
    /// went to the other half of a split. A drawing that floats is never lost by a deletion
    Remove,
}

impl Paragraph {
    /// Puts what stands at a place of the text (the inline pictures and the drawings that
    /// float) at its new place. `f` gets the old byte offset and whether the drawing floats.
    /// An inline picture that is removed takes its drawing (`anchors`) with it
    pub(crate) fn attach_retain(&mut self, f: &dyn Fn(usize, bool) -> Place) {
        for s in self.inline_slots().into_iter().rev() {
            let k = self.slot(s).off;
            match f(k, false) {
                Place::At(n) => self.slot_mut(s).off = n,
                Place::Remove => {
                    if let Some(a) = self.anchor_of_slot(s) {
                        let gone = self.anchors.remove(a);
                        self.anchor_offs.remove(&gone);
                    }
                    if s.0 {
                        self.images_new.remove(s.1);
                    } else {
                        self.images.remove(s.1);
                    }
                }
            }
        }
        // The drawings that float and the ones that are not a picture in the line: an anchor
        // with no place listed stands at the start
        let inline_anchors: Vec<usize> = self.inline_slots().into_iter().filter_map(|s| self.anchor_of_slot(s)).collect();
        let offs = std::mem::take(&mut self.anchor_offs);
        let mut drop_at: Vec<usize> = Vec::new();
        for (i, a) in self.anchors.iter().enumerate() {
            if inline_anchors.contains(&i) {
                continue;
            }
            let k = offs.get(a).copied().unwrap_or(0);
            match f(k, true) {
                Place::At(n) => {
                    if n > 0 {
                        self.anchor_offs.insert(a.clone(), n);
                    }
                }
                Place::Remove => drop_at.push(i),
            }
        }
        // (the number each anchor that is left had before)
        let mut was: Vec<usize> = (0..self.anchors.len()).collect();
        for i in drop_at.into_iter().rev() {
            let gone = self.anchors.remove(i);
            was.remove(i);
            self.images.retain(|im| !im.shape.as_deref().is_some_and(|raw| gone.contains(raw)));
            // The pictures of a drawing that floats have no place in the text: the one of its
            // size goes with it, and with the last such drawing all that are left
            let extent = |n: &str| attr(&gone, "<wp:extent", n).and_then(|v| v.parse::<f32>().ok()).map(|v| v / EMU_PER_MM);
            let size = extent("cx").zip(extent("cy"));
            let floats = |im: &InlineImage| im.off == usize::MAX;
            if was.iter().all(|k| inline_anchors.contains(k)) {
                self.images.retain(|im| !floats(im));
            } else if let Some(k) = size.and_then(|(w, h)| self.images.iter().position(|im| floats(im) && (im.w_mm - w).abs() < 0.01 && (im.h_mm - h).abs() < 0.01)) {
                self.images.remove(k);
            }
        }
        // The places of the drawings in the line are the places of their pictures
        for (i, a) in was.iter().zip(&self.anchors) {
            if inline_anchors.contains(i) {
                if let Some(k) = offs.get(a) {
                    self.anchor_offs.insert(a.clone(), *k);
                }
            }
        }
    }

    /// Takes out the drawings that float (not the pictures in the line): what goes with a
    /// paragraph whose whole text is deleted by a selection
    pub fn drop_floating(&mut self) {
        self.attach_retain(&|k, floating| if floating { Place::Remove } else { Place::At(k) });
    }

    /// Adds what the paragraph `other` holds (already put at its new places) after what this one
    /// holds: the pictures, the drawings, the comments that this one has not got, the swapped
    /// pictures, and the end of a section
    pub(crate) fn attach_join(&mut self, other: Paragraph) {
        self.images.extend(other.images);
        self.images_new.extend(other.images_new);
        for a in other.anchors {
            if let Some(k) = other.anchor_offs.get(&a) {
                self.anchor_offs.insert(a.clone(), *k);
            }
            self.anchors.push(a);
        }
        for c in other.comments {
            if !self.comments.iter().any(|d| d.author == c.author && d.text == c.text && d.date == c.date) {
                self.comments.push(c);
            }
        }
        for sw in other.picture_swaps {
            if !self.picture_swaps.iter().any(|(r, _)| *r == sw.0) {
                self.picture_swaps.push(sw);
            }
        }
        if self.sect.is_none() {
            self.sect = other.sect;
        }
    }
}

fn same_size(a: &InlineImage, b: &InlineImage) -> bool {
    (a.w_mm - b.w_mm).abs() < 0.01 && (a.h_mm - b.h_mm).abs() < 0.01
}

impl Document {
    /// The pictures and drawings that stand in the line, in the order of the text (body and
    /// tables): a picture of a docx (`wp:inline`) or of an odt (as a character), a shape or a
    /// group in the line, and the pictures put in with the app
    pub fn inline_drawings(&self) -> Vec<InlineInfo> {
        let mut out = Vec::new();
        let mut take = |p: &Paragraph| {
            for s in p.inline_slots() {
                let im = p.slot(s);
                out.push(InlineInfo {
                    w_mm: im.w_mm,
                    h_mm: im.h_mm,
                    off: im.off,
                    kind: if im.shape.is_some() { "shape" } else { "picture" },
                    bytes: im.bytes.clone(),
                    shape: im.shape.clone(),
                });
            }
        };
        for b in &self.blocks {
            match b {
                Block::Para(p) => take(p),
                Block::Table(t) => t.all_paragraphs().into_iter().for_each(&mut take),
            }
        }
        out
    }

    /// The block of the body the `index`-th inline drawing stands on, when it is a paragraph
    pub fn inline_home(&self, index: usize) -> Option<usize> {
        self.inline_block(index).filter(|&bi| matches!(self.blocks[bi], Block::Para(_)))
    }

    /// The block (paragraph or table) of the body that holds the `index`-th inline drawing
    pub fn inline_block(&self, index: usize) -> Option<usize> {
        let mut n = 0;
        for (bi, b) in self.blocks.iter().enumerate() {
            let k = match b {
                Block::Para(p) => p.inline_slots().len(),
                Block::Table(t) => t.all_paragraphs().into_iter().map(|p| p.inline_slots().len()).sum(),
            };
            if index < n + k {
                return Some(bi);
            }
            n += k;
        }
        None
    }

    /// Run `f` on the paragraph and the image slot of the `index`-th inline drawing
    fn with_inline<R>(&mut self, index: usize, f: impl FnOnce(&mut Paragraph, (bool, usize)) -> R) -> Option<R> {
        let mut n = 0;
        let mut f = Some(f);
        let mut out = None;
        each_para(&mut self.blocks, &mut |p| {
            for s in p.inline_slots() {
                if n == index {
                    if let Some(f) = f.take() {
                        out = Some(f(p, s));
                    }
                }
                n += 1;
            }
        });
        out
    }

    /// A new size for the `index`-th inline drawing, in the image and in the drawing a docx is
    /// written from
    pub fn resize_inline(&mut self, index: usize, w_mm: f32, h_mm: f32) -> bool {
        self.with_inline(index, |p, s| {
            p.edit_slot(s, &DrawingEdit { w_mm: Some(w_mm), h_mm: Some(h_mm), ..Default::default() });
            let im = p.slot_mut(s);
            im.w_mm = w_mm;
            im.h_mm = h_mm;
        })
        .is_some()
    }

    /// The drawing of the `index`-th inline drawing when it is a shape whose own XML is saved. The
    /// display copy of a SmartArt is not: a change of it would be lost
    pub fn inline_shape_xml(&self, index: usize) -> Option<String> {
        self.inline_drawings().into_iter().nth(index)?.shape.filter(|x| !x.contains("name=\"jodiagram:"))
    }

    /// Change the text of the `index`-th inline drawing, or its look (`text` and `format` of
    /// [`DrawingEdit`]). False when it is not a shape
    pub fn edit_inline_text(&mut self, index: usize, e: &DrawingEdit) -> bool {
        if self.inline_shape_xml(index).is_none() {
            return false;
        }
        let done = self.with_inline(index, |p, s| p.edit_slot(s, e)).is_some();
        if done {
            self.sync_text_boxes();
        }
        done
    }

    /// The picture of the `index`-th inline drawing is another picture (its bytes); the size and the
    /// place stay. False when there is no such drawing or it is a drawn shape
    pub fn replace_inline_picture(&mut self, index: usize, bytes: std::sync::Arc<Vec<u8>>) -> bool {
        self.with_inline(index, |p, s| {
            {
                let im = p.slot(s);
                if im.shape.is_some() || im.bytes.is_empty() {
                    return false;
                }
            }
            // The drawing a docx is written from names the picture by a relationship id
            // (`a:blip r:embed`, ECMA-376 20.1.8.14); the save gives it the new picture
            if let Some(a) = p.anchor_of_slot(s) {
                if let Some(rid) = blip_embed(&p.anchors[a]) {
                    p.picture_swaps.retain(|(r, _)| *r != rid);
                    p.picture_swaps.push((rid, bytes.clone()));
                }
            }
            p.slot_mut(s).bytes = bytes;
            true
        })
        .unwrap_or(false)
    }

    /// Delete the `index`-th inline drawing with the drawing that goes with it. False when there
    /// is none
    pub fn delete_inline(&mut self, index: usize) -> bool {
        self.with_inline(index, |p, s| {
            if let Some(a) = p.anchor_of_slot(s) {
                let gone = p.anchors.remove(a);
                p.anchor_offs.remove(&gone);
            }
            if s.0 {
                p.images_new.remove(s.1);
            } else {
                p.images.remove(s.1);
            }
        })
        .is_some()
    }

    /// Put the `index`-th inline drawing before the byte `off` of the text of the paragraph that
    /// is the block `to_block` of the body, as a character (Euro-Office moves an inline drawing
    /// to where it is dropped in the text). Returns its new number, or `None` when there is no
    /// such drawing or `to_block` is not a paragraph
    pub fn move_inline(&mut self, index: usize, to_block: usize, off: usize) -> Option<usize> {
        self.move_inline_to(index, InlineDest::Block(to_block), off)
    }

    /// Put the `index`-th inline drawing in the text of `dest` before the byte `byte` of it: of
    /// the paragraph a body block is, or of a cell (the paragraphs of the cell are joined by line
    /// feeds, as the cell's text is). The drawing and the anchor that goes with it move together,
    /// out of a paragraph of the body or of a cell. Returns the new number, or `None` when there
    /// is no such drawing or place (the drawing then stays where it was)
    pub fn move_inline_to(&mut self, index: usize, dest: InlineDest, byte: usize) -> Option<usize> {
        // The place has to exist before anything is taken out
        if !self.inline_dest_ok(&dest) {
            return None;
        }
        let (anchor, mut im, was_new) = self.with_inline(index, |p, s| {
            let a = p.anchor_of_slot(s).map(|a| p.anchors.remove(a));
            if let Some(a) = &a {
                p.anchor_offs.remove(a);
            }
            let im = if s.0 { p.images_new.remove(s.1) } else { p.images.remove(s.1) };
            (a, im, s.0)
        })?;
        let target: *const Paragraph = {
            let (p, at) = self.inline_dest_mut(&dest, byte)?;
            im.off = at.min(p.runs.iter().map(|r| r.text.len()).sum());
            // A character boundary of the text
            let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            while !text.is_char_boundary(im.off) {
                im.off -= 1;
            }
            if was_new {
                p.images_new.push(im);
            } else {
                p.images.push(im);
            }
            if let Some(a) = anchor {
                p.anchors.push(a);
            }
            p as *const Paragraph
        };
        // Its number: the paragraphs in the order of the text, each with its slots
        let mut n = 0usize;
        for b in &self.blocks {
            let ps: Vec<&Paragraph> = match b {
                Block::Para(p) => vec![p],
                Block::Table(t) => t.all_paragraphs(),
            };
            for p in ps {
                let slots = p.inline_slots();
                if std::ptr::eq(p, target) {
                    let last = if was_new { (true, p.images_new.len() - 1) } else { (false, p.images.len() - 1) };
                    return Some(n + slots.iter().position(|s| *s == last)?);
                }
                n += slots.len();
            }
        }
        None
    }

    /// Whether a place names a paragraph
    fn inline_dest_ok(&self, dest: &InlineDest) -> bool {
        match *dest {
            InlineDest::Block(bi) => matches!(self.blocks.get(bi), Some(Block::Para(_))),
            InlineDest::Cell { table, row, col } => self
                .blocks
                .iter()
                .filter_map(|b| match b {
                    Block::Table(t) => Some(t),
                    _ => None,
                })
                .nth(table)
                .and_then(|t| t.rows.get(row)?.get(col))
                .is_some_and(|c| !c.paragraphs.is_empty()),
        }
    }

    /// The paragraph a place names (see [`Self::move_inline_to`]) and the byte in it
    fn inline_dest_mut(&mut self, dest: &InlineDest, byte: usize) -> Option<(&mut Paragraph, usize)> {
        match *dest {
            InlineDest::Block(bi) => match self.blocks.get_mut(bi) {
                Some(Block::Para(p)) => Some((p, byte)),
                _ => None,
            },
            InlineDest::Cell { table, row, col } => {
                let t = self.blocks.iter_mut().filter_map(|b| match b {
                    Block::Table(t) => Some(t),
                    _ => None,
                }).nth(table)?;
                let cell = t.rows.get_mut(row)?.get_mut(col)?;
                let mut start = 0usize;
                let last = cell.paragraphs.len().checked_sub(1)?;
                let mut hit = last;
                for (k, p) in cell.paragraphs.iter().enumerate() {
                    let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                    if byte <= start + len || k == last {
                        hit = k;
                        break;
                    }
                    start += len + 1;
                }
                let p = &mut cell.paragraphs[hit];
                Some((p, byte.saturating_sub(start)))
            }
        }
    }
}

// ---- A drawing in the line becomes a floating one and back (ECMA-376 20.4.2.8, 20.4.2.3) ----

/// The attributes of an open tag, as written: `<wp:inline distT="0" xmlns:a="…">`
fn open_tag_attrs(open: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = open.trim_start_matches('<');
    rest = rest.trim_end_matches('>').trim_end_matches('/');
    let Some(sp) = rest.find(char::is_whitespace) else { return out };
    let mut rest = &rest[sp..];
    while let Some(eq) = rest.find("=\"") {
        let name = rest[..eq].trim().to_string();
        let Some(end) = rest[eq + 2..].find('"') else { break };
        out.push((name, rest[eq + 2..eq + 2 + end].to_string()));
        rest = &rest[eq + 2 + end + 1..];
    }
    out
}

/// The self-closing element `<tag …/>` at the start of `body`'s first `tag`
fn empty_element<'a>(body: &'a str, tag: &str) -> Option<&'a str> {
    let i = body.find(tag)?;
    let e = body[i..].find("/>")? + i + 2;
    Some(&body[i..e])
}

/// What Word and Euro-Office leave out for a reader that knows DrawingML: the VML copy
fn without_fallback(raw: &str) -> String {
    match (raw.find("<mc:Fallback"), raw.find("</mc:Fallback>")) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &raw[..a], &raw[b + "</mc:Fallback>".len()..]),
        _ => raw.to_string(),
    }
}

/// Whether a drawing is one this change can turn: a picture or a shape, not a group or a diagram
fn turnable(raw: &str) -> bool {
    !raw.contains("<wpg:wgp") && !raw.contains("drawingml/2006/diagram") && !raw.contains("<v:imagedata")
}

/// The wrap and the place Euro-Office gives a drawing that leaves the line (`wp:anchor` attributes
/// and children as its Word-compatible file has them): left of the text 3.2 mm apart, from the
/// column and the paragraph, at 0 until the caller places it
fn inline_to_anchor_xml(raw: &str, kind: WrapKind) -> Option<String> {
    let i = raw.find("<wp:inline")?;
    let gt = raw[i..].find('>')? + i;
    if raw[..gt].ends_with('/') {
        return None;
    }
    let end = raw.find("</wp:inline>")?;
    let attrs = open_tag_attrs(&raw[i..=gt]);
    let extra: String = attrs.iter().filter(|(n, _)| !matches!(n.as_str(), "distT" | "distB" | "distL" | "distR")).map(|(n, v)| format!(" {n}=\"{v}\"")).collect();
    let body = &raw[gt + 1..end];
    let extent = empty_element(body, "<wp:extent")?;
    let eff = empty_element(body, "<wp:effectExtent").unwrap_or(r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#);
    let rest = &body[body.find("<wp:docPr")?..];
    let new = format!(
        concat!(
            r#"<wp:anchor distT="0" distB="0" distL="115200" distR="115200" simplePos="0" relativeHeight="2048" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"{extra}>"#,
            r#"<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>{extent}{eff}<wp:wrapNone/>{rest}</wp:anchor>"#
        ),
        extra = extra, extent = extent, eff = eff, rest = rest
    );
    let mut out = format!("{}{}{}", &raw[..i], new, &raw[end + "</wp:inline>".len()..]);
    set_wrap(&mut out, kind);
    Some(out)
}

/// The drawing in the line a floating one becomes: the size, the extra space, the name and the
/// picture or shape are kept; the place and the wrap go, and the distances are 0
fn anchor_to_inline_xml(raw: &str) -> Option<String> {
    let i = raw.find("<wp:anchor")?;
    let gt = raw[i..].find('>')? + i;
    let end = raw.find("</wp:anchor>")?;
    let attrs = open_tag_attrs(&raw[i..=gt]);
    let drop = ["distT", "distB", "distL", "distR", "simplePos", "relativeHeight", "behindDoc", "locked", "layoutInCell", "allowOverlap", "hidden"];
    let extra: String = attrs.iter().filter(|(n, _)| !drop.contains(&n.as_str())).map(|(n, v)| format!(" {n}=\"{v}\"")).collect();
    let body = &raw[gt + 1..end];
    let extent = empty_element(body, "<wp:extent")?;
    let eff = empty_element(body, "<wp:effectExtent").unwrap_or(r#"<wp:effectExtent l="0" t="0" r="0" b="0"/>"#);
    let from = body.find("<wp:docPr")?;
    let to = body.find("</a:graphic>")? + "</a:graphic>".len();
    if to < from {
        return None;
    }
    let new = format!(r#"<wp:inline distT="0" distB="0" distL="0" distR="0"{extra}>{extent}{eff}{}</wp:inline>"#, &body[from..to]);
    Some(format!("{}{}{}", &raw[..i], new, &raw[end + "</wp:anchor>".len()..]))
}

impl Paragraph {
    /// The next `wp:docPr` number that no drawing of the paragraph has
    fn next_doc_pr(&self) -> u32 {
        self.anchors.iter().filter_map(|a| attr(a, "<wp:docPr", "id")).filter_map(|v| v.parse::<u32>().ok()).max().unwrap_or(0) + 100
    }

    /// The drawing of an image slot leaves the line: it becomes a `wp:anchor` of the paragraph
    /// (at the place of the text it stood at) with the wrapping `kind`. Returns the place of the
    /// anchor in `anchors`; `None` for a picture that is a formula, a group, a diagram and the
    /// like. The place on the page is 0 from the column and the paragraph: the caller moves it
    fn make_floating(&mut self, s: (bool, usize), kind: WrapKind) -> Option<usize> {
        let im = self.slot(s).clone();
        if im.tex.is_some() {
            return None;
        }
        if s.0 {
            // A picture put in with the app: its bytes go with a marker the writer turns into a part
            if im.bytes.is_empty() || im.shape.is_some() {
                return None;
            }
            let id = self.next_doc_pr();
            let rid = format!("rIdodtfloat{id}");
            let (cx, cy) = (emu(im.w_mm), emu(im.h_mm));
            let raw = format!(
                concat!(
                    r#"<w:r xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
                    r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
                    r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
                    r#"<wp:docPr id="{id}" name="Picture {id}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr>"#,
                    r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="Picture {id}"/><pic:cNvPicPr/></pic:nvPicPr>"#,
                    r#"<pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
                    r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>"#,
                    r#"</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
                ),
                cx = cx, cy = cy, id = id, rid = rid
            );
            let new = inline_to_anchor_xml(&raw, kind)?;
            self.images_new.remove(s.1);
            self.anchor_offs.insert(new.clone(), im.off);
            self.anchors.push(new.clone());
            let mut shown = im.clone();
            shown.off = usize::MAX;
            shown.shape = Some(new);
            let mut marker = im;
            marker.off = usize::MAX;
            marker.shape = Some(format!("<!--odt-box-picture {rid}-->"));
            self.images.push(shown);
            self.images.push(marker);
            return Some(self.anchors.len() - 1);
        }
        let a = self.anchor_of_slot(s)?;
        let raw = without_fallback(&self.anchors[a]);
        if !turnable(&raw) {
            return None;
        }
        let new = inline_to_anchor_xml(&raw, kind)?;
        let old = std::mem::replace(&mut self.anchors[a], new.clone());
        self.anchor_offs.remove(&old);
        self.anchor_offs.insert(new.clone(), im.off);
        if im.shape.is_some() && im.bytes.is_empty() {
            // A drawn shape: the anchor draws it
            self.images.remove(s.1);
        } else {
            let i = &mut self.images[s.1];
            i.off = usize::MAX;
            i.shape = Some(new);
            i.valign = Default::default();
        }
        Some(a)
    }

    /// The anchor `at` of the paragraph goes into the line, at the byte of the text it stood at.
    /// Returns the slot of its image. `None` for a group, a diagram and the like
    fn make_inline(&mut self, at: usize) -> Option<(bool, usize)> {
        let old = self.anchors[at].clone();
        let raw = without_fallback(&old);
        if !turnable(&raw) || !raw.contains("<wp:anchor") {
            return None;
        }
        let new = anchor_to_inline_xml(&raw)?;
        let off = self.anchor_offs.get(&old).copied().unwrap_or(0);
        let picture = raw.contains("<pic:pic");
        let shown = self.images.iter().position(|i| i.off == usize::MAX && i.shape.as_deref().is_some_and(|sh| old.contains(sh) || sh.contains(old.as_str())));
        let slot = if picture {
            let k = shown?;
            let i = &mut self.images[k];
            i.off = off;
            i.shape = None;
            k
        } else {
            if !(raw.contains("<wps:wsp") && (raw.contains("<a:prstGeom") || raw.contains("<a:custGeom"))) {
                return None;
            }
            let ext = |n: &str| attr(&new, "<wp:extent", n).and_then(|v| v.parse::<f32>().ok()).map(|v| v / EMU_PER_MM);
            let (w_mm, h_mm) = (ext("cx")?, ext("cy")?);
            self.images.push(InlineImage { bytes: std::sync::Arc::new(Vec::new()), shape: Some(new.clone()), w_mm, h_mm, tex: None, src: None, off, fill: None, parts: Vec::new(), valign: Default::default() });
            self.images.len() - 1
        };
        self.anchor_offs.remove(&old);
        self.anchors[at] = new;
        Some((false, slot))
    }
}

impl Document {
    /// The number (see [`Document::drawings`]) of the anchor at place `at` of the paragraph `target`
    fn drawing_number_at(&self, target: *const Paragraph, at: usize) -> Option<usize> {
        let mut n = 0usize;
        for b in &self.blocks {
            let ps: Vec<&Paragraph> = match b {
                Block::Para(p) => vec![p],
                Block::Table(t) => t.all_paragraphs(),
            };
            for p in ps {
                if std::ptr::eq(p, target) {
                    return Some(n + p.anchors[..at].iter().filter(|a| drawing_info(a).is_some()).count());
                }
                n += p.anchors.iter().filter(|a| drawing_info(a).is_some()).count();
            }
        }
        None
    }

    /// The `index`-th drawing in the line (see [`Document::inline_drawings`]) leaves the line: it
    /// becomes a drawing of its paragraph with the wrapping `kind`, as Euro-Office's Wrapping list
    /// does (`wp:inline` to `wp:anchor`, ECMA-376 20.4.2.8, 20.4.2.3); the other attributes and
    /// children of the drawing stay. It is placed 0 from the column and the paragraph. Returns the
    /// number the drawing has now, or `None` when it cannot be turned (nothing changes then)
    pub fn inline_to_anchor(&mut self, index: usize, kind: WrapKind) -> Option<usize> {
        let (ptr, at) = self.with_inline(index, |p, s| p.make_floating(s, kind).map(|at| (p as *const Paragraph, at)))??;
        self.drawing_number_at(ptr, at)
    }

    /// The `index`-th drawing of a paragraph (see [`Document::drawings`]) goes into the line, at
    /// the place in the text it is anchored to. Returns its number among the drawings in the line
    /// (see [`Document::inline_drawings`]), or `None` when it cannot be turned
    pub fn anchor_to_inline(&mut self, index: usize) -> Option<usize> {
        let mut n = 0usize;
        let mut done: Option<(*const Paragraph, (bool, usize))> = None;
        let mut tried = false;
        each_para(&mut self.blocks, &mut |p| {
            for at in 0..p.anchors.len() {
                if drawing_info(&p.anchors[at]).is_none() {
                    continue;
                }
                if n == index && !tried {
                    tried = true;
                    done = p.make_inline(at).map(|s| (p as *const Paragraph, s));
                }
                n += 1;
            }
        });
        let (target, slot) = done?;
        let mut n = 0usize;
        for b in &self.blocks {
            let ps: Vec<&Paragraph> = match b {
                Block::Para(p) => vec![p],
                Block::Table(t) => t.all_paragraphs(),
            };
            for p in ps {
                let slots = p.inline_slots();
                if std::ptr::eq(p, target) {
                    return Some(n + slots.iter().position(|s| *s == slot)?);
                }
                n += slots.len();
            }
        }
        None
    }
}

/// Where an inline drawing is put: a paragraph of the body, or a cell of a table of the body
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InlineDest {
    /// The paragraph that is this block of the body
    Block(usize),
    /// A cell of the `table`-th table of the body (tables counted in the order of the body)
    Cell { table: usize, row: usize, col: usize },
}

/// The relationship id the picture of a drawing names (`a:blip r:embed`, ECMA-376 20.1.8.14)
pub fn blip_embed(anchor: &str) -> Option<String> {
    let b = &anchor[anchor.find("<a:blip")?..];
    let b = &b[..b.find('>')?];
    let i = b.find("r:embed=\"")? + "r:embed=\"".len();
    Some(b[i..i + b[i..].find('"')?].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = r#"<w:r><w:drawing><wp:anchor behindDoc="0"><wp:positionH relativeFrom="page"><wp:posOffset>360000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:align>top</wp:align></wp:positionV><wp:extent cx="3600000" cy="1800000"/><wp:wrapNone/><wp:docPr id="1" name="s"/><a:graphic><a:graphicData><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="3600000" cy="1800000"/></a:xfrm></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>old &amp; text</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#;

    /// The wrapping style is read from the wrap element and `behindDoc`, and written back as the
    /// element and the attribute (20.4.2.3, 20.4.2.15-20.4.2.19)
    #[test]
    fn the_wrapping_style_is_read_and_changed() {
        assert_eq!(WrapKind::of(A), WrapKind::InFront);
        let kinds = [
            (WrapKind::Square, "<wp:wrapSquare wrapText=\"bothSides\"/>", "behindDoc=\"0\""),
            (WrapKind::Tight, "<wp:wrapTight wrapText=\"bothSides\"><wp:wrapPolygon", "behindDoc=\"0\""),
            (WrapKind::Through, "<wp:wrapThrough wrapText=\"bothSides\"><wp:wrapPolygon", "behindDoc=\"0\""),
            (WrapKind::TopAndBottom, "<wp:wrapTopAndBottom/>", "behindDoc=\"0\""),
            (WrapKind::Behind, "<wp:wrapNone/>", "behindDoc=\"1\""),
            (WrapKind::InFront, "<wp:wrapNone/>", "behindDoc=\"0\""),
        ];
        let mut a = A.to_string();
        for (k, element, behind) in kinds {
            a = edited_anchor(&a, &DrawingEdit { wrap: Some(k), ..Default::default() });
            assert!(a.contains(element), "{k:?}: {a}");
            assert!(a.contains(behind), "{k:?}: {a}");
            assert_eq!(a.matches("<wp:wrap").count() - a.matches("<wp:wrapPolygon").count(), 1, "{k:?} leaves one wrap element");
            assert_eq!(WrapKind::of(&a), k);
            assert!(a.find("<wp:wrap").unwrap() < a.find("<wp:docPr").unwrap_or_else(|| panic!("{k:?}: {a}")), "the wrap element stands before docPr: {a}");
        }
        // The polygon and wrapText of the element that was there stay
        let pic = A.replace("<wp:wrapNone/>", "<wp:wrapTight wrapText=\"left\"><wp:wrapPolygon edited=\"1\"><wp:start x=\"1\" y=\"2\"/></wp:wrapPolygon></wp:wrapTight>");
        let through = edited_anchor(&pic, &DrawingEdit { wrap: Some(WrapKind::Through), ..Default::default() });
        assert!(through.contains("<wp:wrapThrough wrapText=\"left\"><wp:wrapPolygon edited=\"1\"><wp:start x=\"1\" y=\"2\"/>"), "{through}");
        // An anchor without `behindDoc` or a wrap element gets them
        let bare = A.replace(" behindDoc=\"0\"", "").replace("<wp:wrapNone/>", "");
        let b = edited_anchor(&bare, &DrawingEdit { wrap: Some(WrapKind::Behind), ..Default::default() });
        assert!(b.contains("behindDoc=\"1\"") && b.contains("<wp:wrapNone/><wp:docPr"), "{b}");
        // Other edits leave the wrapping alone
        let moved = edited_anchor(&b, &DrawingEdit { x_mm: Some(5.0), ..Default::default() });
        assert_eq!(WrapKind::of(&moved), WrapKind::Behind);
    }

    #[test]
    fn an_anchor_is_read_and_edited() {
        let i = drawing_info(A).expect("info");
        assert_eq!((i.x_mm, i.y_mm, i.w_mm, i.h_mm), (10.0, 0.0, 100.0, 50.0));
        assert_eq!((i.kind, i.text.as_str()), ("text box", "old & text"));
        let b = edited_anchor(A, &DrawingEdit { x_mm: Some(20.0), y_mm: Some(5.0), w_mm: Some(60.0), h_mm: None, text: Some("new <1>".into()), at: None, wrap: None, format: None });
        let j = drawing_info(&b).expect("info");
        assert_eq!((j.x_mm, j.y_mm, j.w_mm, j.h_mm), (20.0, 5.0, 60.0, 50.0));
        assert_eq!(j.text, "new <1>");
        assert!(b.contains(r#"<a:ext cx="2160000" cy="1800000"/>"#) && b.contains("<w:b/>"), "{b}");
    }

    fn two_paragraphs() -> Document {
        let mut d = Document::plain("one\ntwo\nthree");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(A.to_string());
        }
        if let Block::Para(p) = &mut d.blocks[2] {
            p.anchors.push(A.replace(r#"cx="3600000" cy="1800000"/><wp:wrapNone"#, r#"cx="720000" cy="720000"/><wp:wrapNone"#));
        }
        d
    }

    #[test]
    fn a_drawing_moves_to_another_paragraph_with_its_picture() {
        let mut d = two_paragraphs();
        // A picture that goes with the first anchor. It names the drawing in the run of a docx; the
        // picture stayed behind when the drawing was moved, and was not shown any more
        let named = |a: &str| a["<w:r>".len()..a.len() - "</w:r>".len()].to_string();
        if let Block::Para(p) = &mut d.blocks[0] {
            let img = InlineImage { shape: Some(named(&p.anchors[0])), bytes: std::sync::Arc::new(vec![1]), w_mm: 1.0, h_mm: 1.0, tex: None, src: None, off: usize::MAX, fill: None, parts: Vec::new(), valign: Default::default() };
            p.images.push(img);
        }
        assert_eq!(d.drawings().len(), 2);
        // drawing 0 goes to the second paragraph: it is the only one there, so it is drawing 1
        // (the one of the third paragraph follows)
        assert_eq!(d.move_drawing(0, 1), Some(0));
        let (Block::Para(a), Block::Para(b), Block::Para(c)) = (&d.blocks[0], &d.blocks[1], &d.blocks[2]) else { panic!() };
        assert!(a.anchors.is_empty() && a.images.is_empty());
        assert_eq!((b.anchors.len(), b.images.len()), (1, 1));
        assert_eq!(c.anchors.len(), 1);
        assert_eq!(d.drawings()[0].w_mm, 100.0);
        // and on to the third paragraph, after its own drawing
        assert_eq!(d.move_drawing(0, 2), Some(1));
        assert_eq!(d.drawings()[1].w_mm, 100.0);
        assert_eq!(d.drawings()[0].w_mm, 20.0);
        // A new place: the picture goes with the anchor; deleted: with it as well
        let picture = |d: &Document| match &d.blocks[2] {
            Block::Para(p) => p.images.first().and_then(|i| i.shape.clone()),
            _ => None,
        };
        assert!(d.edit_drawing(1, &DrawingEdit { x_mm: Some(12.0), ..Default::default() }));
        let Block::Para(p) = &d.blocks[2] else { panic!() };
        assert_eq!(picture(&d), Some(named(&p.anchors[1])));
        // A picture in a group names its part of the drawing: a move of the group leaves it, a move
        // of the picture in the group changes it, and with the part the picture goes
        let group = |x: &str| format!("<w:r><w:drawing>{x}</w:drawing></w:r>");
        let old = group("1<b x='1'/>");
        assert_eq!(named_in("<b x='1'/>", &old, &group("2<b x='1'/>")), "<b x='1'/>");
        assert_eq!(named_in("<b x='1'/>", &old, &group("1<b x='23'/>")), "<b x='23'/>");
        assert_eq!(named_in("<b x='1'/>", &old, &group("1")), "");
        // A text edited in two places (the shape and its copy for old programs) keeps the picture
        let two = |x: &str| format!("<w:r><a>{x}</a>{}</w:r>", format_args!("<w:drawing>{x}</w:drawing>"));
        assert_eq!(named_in("<w:drawing>1</w:drawing>", &two("1"), &two("22")), "<w:drawing>22</w:drawing>");
        let mut gone = d.clone();
        assert!(gone.delete_drawing(1));
        assert_eq!(picture(&gone), None);
        // nothing there, or not a paragraph
        assert_eq!(d.move_drawing(5, 0), None);
        assert_eq!(d.move_drawing(0, 9), None);
    }

    #[test]
    fn the_home_of_a_drawing_is_its_paragraph() {
        let d = two_paragraphs();
        assert_eq!((d.drawing_home(0), d.drawing_home(1), d.drawing_home(2)), (Some(0), Some(2), None));
    }

    #[test]
    fn moving_a_drawing_to_its_own_paragraph_keeps_it() {
        let mut d = two_paragraphs();
        assert_eq!(d.move_drawing(0, 0), Some(0));
        assert_eq!(d.drawings().len(), 2);
    }

    fn inline_pic(cx: i64) -> String {
        format!(r#"<w:r><w:drawing><wp:inline><wp:extent cx="{cx}" cy="{cx}"/><wp:docPr id="1" name="p"/><a:graphic><a:graphicData><pic:pic><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cx}"/></a:xfrm></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#)
    }

    fn with_inline_pictures() -> Document {
        let mut d = Document::plain("one two\nthree");
        let img = |off: usize, mm: f32| InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1]), w_mm: mm, h_mm: mm, tex: None, src: None, off, fill: None, parts: Vec::new(), valign: Default::default() };
        if let Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(inline_pic(360000));
            p.anchors.push(inline_pic(720000));
            p.images.push(img(3, 10.0));
            p.images.push(img(7, 20.0));
        }
        d
    }

    const GROUP: &str = r#"<w:r><w:drawing><wp:anchor behindDoc="0"><wp:positionH relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="3600000" cy="1800000"/><wp:wrapNone/><wp:docPr id="1" name="g"/><a:graphic><a:graphicData><wpg:wgp><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="3600000" cy="1800000"/><a:chOff x="1000" y="2000"/><a:chExt cx="7200" cy="3600"/></a:xfrm></wpg:grpSpPr><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="1000" y="2000"/><a:ext cx="3600" cy="1800"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr></wps:wsp><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="4600" y="3800"/><a:ext cx="3600" cy="1800"/></a:xfrm><a:prstGeom prst="ellipse"/></wps:spPr></wps:wsp></wpg:wgp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#;

    #[test]
    fn the_shapes_of_a_group_are_read_and_edited_in_the_groups_extent() {
        // the extent is 100 x 50 mm and the child space is 7200 x 3600: 72 units are 1 mm
        let c = group_children(GROUP);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].dx_mm, c[0].dy_mm, c[0].w_mm, c[0].h_mm), (0.0, 0.0, 50.0, 25.0));
        assert_eq!((c[1].dx_mm, c[1].dy_mm), (50.0, 25.0));
        // the second one at 40 mm and made 20 mm wide: 1000 + 2880 and 1440 units
        let b = edited_child(GROUP, 1, &ChildEdit { dx_mm: Some(40.0), w_mm: Some(20.0), ..Default::default() });
        let c = group_children(&b);
        assert_eq!((c[1].dx_mm, c[1].dy_mm, c[1].w_mm, c[1].h_mm), (40.0, 25.0, 20.0, 25.0));
        assert_eq!(c[0], group_children(GROUP)[0]);
        assert!(b.contains(r#"<a:off x="3880" y="3800"/><a:ext cx="1440" cy="1800"/>"#), "{b}");
        // the group itself is as it was
        assert!(b.contains(r#"<wp:extent cx="3600000" cy="1800000"/>"#) && b.contains(r#"<a:chExt cx="7200" cy="3600"/>"#));
        let mut d = Document::plain("x");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(GROUP.to_string());
        }
        assert!(d.edit_drawing_child(0, 0, &ChildEdit { w_mm: Some(10.0), ..Default::default() }));
        assert!(!d.edit_drawing_child(0, 5, &ChildEdit::default()));
        assert!(d.delete_drawing_child(0, 1));
        assert_eq!(group_children(&d.drawing_anchors()[0]).len(), 1);
    }

    #[test]
    fn an_inline_picture_is_resized_deleted_and_moved_with_its_drawing() {
        let mut d = with_inline_pictures();
        assert_eq!(d.inline_drawings().len(), 2);
        assert_eq!(d.inline_home(1), Some(0));
        // the drawing a docx is written from stands where the picture stands
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert_eq!(p.anchor_offsets(), vec![Some(3), Some(7)]);
        // a new size goes to the image and to its own drawing, not to the other one
        assert!(d.resize_inline(1, 40.0, 30.0));
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert_eq!((p.images[1].w_mm, p.images[1].h_mm), (40.0, 30.0));
        assert!(p.anchors[1].contains(r#"<wp:extent cx="1440000" cy="1080000"/>"#) && p.anchors[0].contains(r#"cx="360000""#), "{:?}", p.anchors);
        // moved to the second paragraph, before its byte 2: the drawing goes with it
        assert_eq!(d.move_inline(0, 1, 2), Some(1));
        let (Block::Para(a), Block::Para(b)) = (&d.blocks[0], &d.blocks[1]) else { panic!() };
        assert_eq!((a.images.len(), a.anchors.len(), b.images.len(), b.anchors.len()), (1, 1, 1, 1));
        assert_eq!(b.images[0].off, 2);
        assert_eq!(b.anchor_offsets(), vec![Some(2)]);
        // not a paragraph, or no such drawing
        assert_eq!(d.move_inline(0, 9, 0), None);
        assert_eq!(d.move_inline(5, 0, 0), None);
        assert!(d.delete_inline(1));
        assert_eq!(d.inline_drawings().len(), 1);
        let Block::Para(b) = &d.blocks[1] else { panic!() };
        assert!(b.images.is_empty() && b.anchors.is_empty());
    }

    /// The picture of an embedded object (`w:object`) and one of the older form (`w:pict`) stand in
    /// the line with their raw run: a deletion and a move take it along, and a new size is written
    /// in the style. The run was left behind, and the picture came back on opening the saved file
    #[test]
    fn the_picture_of_an_embedded_object_is_moved_resized_and_deleted_with_its_run() {
        let ole = r##"<w:r><w:object w:dxaOrig="100" w:dyaOrig="50"><v:shapetype id="t"><v:stroke joinstyle="miter"/></v:shapetype><v:shape id="s" type="#t" style="width:144pt;height:72pt" o:ole=""><v:imagedata r:id="rId5" o:title=""/></v:shape><o:OLEObject Type="Embed" r:id="rId6"/></w:object></w:r>"##;
        let mut d = Document::plain("one two\nthree");
        if let Block::Para(p) = &mut d.blocks[0] {
            p.anchors.push(ole.into());
            p.images.push(InlineImage {
                bytes: std::sync::Arc::new(vec![1, 2, 3]), w_mm: 50.8, h_mm: 25.4, tex: None, src: None, off: 3, shape: None, fill: None, parts: Vec::new(), valign: Default::default(),
            });
        }
        let p = |d: &Document, i: usize| -> Paragraph { let Block::Para(p) = &d.blocks[i] else { panic!() }; p.clone() };
        assert_eq!(p(&d, 0).anchor_offsets(), vec![Some(3)]);
        assert!(p(&d, 0).unanchored_inline_pictures().is_empty(), "no second drawing is made for it");
        // moved: the run goes along
        assert_eq!(d.move_inline(0, 1, 2), Some(0));
        assert_eq!((p(&d, 0).anchors.len(), p(&d, 0).images.len()), (0, 0));
        assert_eq!((p(&d, 1).anchors.clone(), p(&d, 1).anchor_offsets()), (vec![ole.to_string()], vec![Some(2)]));
        // another size
        assert!(d.resize_inline(0, 25.4, 12.7));
        assert_eq!(p(&d, 1).anchors[0], ole.replace("width:144pt;height:72pt", "width:72.00pt;height:36.00pt"));
        assert!(p(&d, 1).unanchored_inline_pictures().is_empty());
        // deleted
        assert!(d.delete_inline(0));
        assert_eq!((p(&d, 1).anchors.len(), p(&d, 1).images.len()), (0, 0));
    }

    /// A size given as a share of the page (`wp14:sizeRelH`) goes before `wp:extent`: a new size
    /// switches it off, or the drawing would stay as it was
    #[test]
    fn a_new_size_switches_the_share_of_the_page_off() {
        let a = r#"<wp:anchor><wp:extent cx="360000" cy="720000"/><wp14:sizeRelH relativeFrom="page"><wp14:pctWidth>94100</wp14:pctWidth></wp14:sizeRelH><wp14:sizeRelV relativeFrom="page"><wp14:pctHeight>50000</wp14:pctHeight></wp14:sizeRelV></wp:anchor>"#;
        let wide = edited_anchor(a, &DrawingEdit { w_mm: Some(20.0), ..Default::default() });
        assert!(wide.contains(r#"cx="720000" cy="720000""#) && wide.contains("<wp14:pctWidth>0<") && wide.contains("<wp14:pctHeight>50000<"), "{wide}");
        let moved = edited_anchor(r#"<wp:anchor><wp14:sizeRelH relativeFrom="page"><wp14:pctWidth>94100</wp14:pctWidth></wp14:sizeRelH></wp:anchor>"#, &DrawingEdit::default());
        assert!(moved.contains(">94100<"), "a move leaves it");
    }

    /// A picture in the line leaves it and goes back (20.4.2.8 and 20.4.2.3): the extent, the name
    /// and the picture stay, the anchor has the wrapping, and the file-held picture is drawn from
    /// the anchor
    #[test]
    fn a_picture_leaves_the_line_and_goes_back() {
        let mut d = with_inline_pictures();
        let before = d.inline_drawings().len();
        let n = d.inline_to_anchor(1, WrapKind::Square).expect("turned");
        assert_eq!(n, 0, "the only drawing on the page");
        assert_eq!(d.inline_drawings().len(), before - 1);
        let a = d.drawing_anchors()[0].clone();
        assert!(a.contains("<wp:anchor") && !a.contains("<wp:inline") && a.contains("<wp:wrapSquare wrapText=\"bothSides\"/>"), "{a}");
        assert!(a.contains(r#"<wp:extent cx="720000" cy="720000"/>"#) && a.contains(r#"<wp:docPr id="1" name="p"/>"#) && a.contains("<pic:pic>"), "{a}");
        assert!(a.contains(r#"<wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset>"#) && a.contains(r#"<wp:positionV relativeFrom="paragraph">"#), "{a}");
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert_eq!(p.images.iter().filter(|i| i.off == usize::MAX && i.shape.as_deref() == Some(a.as_str())).count(), 1, "the picture is drawn from the anchor");
        assert_eq!(p.anchor_offs.get(&a), Some(&7), "it stays at its place in the text");
        // and back in the line, at the same byte
        let m = d.anchor_to_inline(0).expect("back");
        assert_eq!(d.drawings().len(), 0);
        let inl = d.inline_drawings();
        assert_eq!(inl.len(), before);
        assert_eq!(inl[m].off, 7);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        let back = p.anchors.iter().find(|a| a.contains(r#"cx="720000""#)).unwrap();
        assert!(back.contains(r#"<wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="720000" cy="720000"/>"#) && !back.contains("wp:anchor") && !back.contains("positionH"), "{back}");
        assert_eq!(p.anchor_offsets(), vec![Some(3), Some(7)]);
        // a drawing that cannot be turned stays
        let mut g = Document::plain("x");
        if let Block::Para(p) = &mut g.blocks[0] {
            p.anchors.push(GROUP.to_string());
        }
        assert_eq!(g.anchor_to_inline(0), None);
        assert!(g.drawing_anchors()[0] == GROUP);
    }

    /// A picture put in with the app leaves the line as an anchor whose picture the writer takes from
    /// a marker, and a drawn shape goes both ways
    #[test]
    fn a_new_picture_and_a_shape_are_turned_too() {
        let mut d = Document::plain("one two");
        let img = InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1, 2, 3]), w_mm: 20.0, h_mm: 10.0, tex: None, src: None, off: 4, fill: None, parts: Vec::new(), valign: Default::default() };
        if let Block::Para(p) = &mut d.blocks[0] {
            p.images_new.push(img);
        }
        assert_eq!(d.inline_drawings().len(), 1);
        assert_eq!(d.inline_to_anchor(0, WrapKind::TopAndBottom), Some(0));
        assert_eq!(d.inline_drawings().len(), 0);
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        assert!(p.images_new.is_empty());
        let a = &p.anchors[0];
        assert!(a.contains("<wp:wrapTopAndBottom/>") && a.contains(r#"cx="720000" cy="360000""#) && a.contains(r#"r:embed="rIdodtfloat"#), "{a}");
        assert!(p.images.iter().any(|i| i.shape.as_deref().is_some_and(|s| s.starts_with("<!--odt-box-picture rIdodtfloat")) && *i.bytes == [1, 2, 3]));
        // the picture of a formula stays
        let mut f = Document::plain("x");
        let mut formula = InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1]), w_mm: 5.0, h_mm: 5.0, tex: Some("x^2".into()), src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() };
        formula.off = 0;
        if let Block::Para(p) = &mut f.blocks[0] {
            p.images_new.push(formula);
        }
        assert_eq!(f.inline_to_anchor(0, WrapKind::Square), None);
        assert_eq!(f.inline_drawings().len(), 1);
    }

    fn para0(d: &Document) -> &Paragraph {
        let Block::Para(p) = &d.blocks[0] else { panic!() };
        p
    }

    /// Typing before a picture in the line moves it with its text, as Euro-Office does
    #[test]
    fn a_picture_in_the_line_follows_text_typed_before_it() {
        let mut d = with_inline_pictures();
        d.splice_text(1, 1, "XY");
        assert_eq!(para0(&d).images.iter().map(|i| i.off).collect::<Vec<_>>(), vec![5, 9]);
        // text typed right at the place of a picture stays before it
        let mut d = with_inline_pictures();
        d.splice_text(3, 3, "Q");
        assert_eq!(para0(&d).images.iter().map(|i| i.off).collect::<Vec<_>>(), vec![3, 8]);
    }

    /// Deleting the text around a picture in the line takes the picture with it; text before
    /// or after the selection leaves it
    #[test]
    fn deleting_over_a_picture_in_the_line_deletes_it_with_its_drawing() {
        let mut d = with_inline_pictures();
        d.splice_text(2, 5, "");
        let p = para0(&d);
        assert_eq!(p.images.len(), 1, "the picture at 3 was deleted");
        assert_eq!(p.anchors.len(), 1);
        assert_eq!(p.images[0].off, 4);
        // a selection that ends where a picture stands leaves it
        let mut d = with_inline_pictures();
        d.splice_text(0, 3, "");
        assert_eq!(para0(&d).images.iter().map(|i| i.off).collect::<Vec<_>>(), vec![0, 4]);
    }

    /// Taking the paragraph mark away keeps what the second paragraph held: its pictures at
    /// their new places, its comments and the end of its section
    #[test]
    fn joining_two_paragraphs_keeps_what_the_second_one_holds() {
        let mut d = with_inline_pictures();
        let Block::Para(q) = &mut d.blocks[1] else { panic!() };
        q.images.push(InlineImage { shape: None, bytes: std::sync::Arc::new(vec![1]), w_mm: 30.0, h_mm: 30.0, tex: None, src: None, off: 2, fill: None, parts: Vec::new(), valign: Default::default() });
        q.anchors.push(inline_pic(1080000));
        q.comments.push(crate::Comment { author: "a".into(), text: "t".into(), date: None, initials: None, range: Some((0, 3)), para_ids: Vec::new() });
        q.sect = Some(Default::default());
        // from the middle of "one two" to the second letter of "three"
        d.splice_text(5, 10, "");
        let p = para0(&d);
        assert_eq!(p.text_len(), 5 + 3);
        assert_eq!(p.images.iter().map(|i| i.off).collect::<Vec<_>>(), vec![3, 5], "the picture at 7 went with its text, the one of the second paragraph is at the join");
        assert_eq!(p.anchors.len(), 2);
        assert_eq!(p.comments.len(), 1);
        assert!(p.sect.is_some(), "the end of the section stays");
        assert_eq!(d.blocks.len(), 1);
    }

    /// Enter in the middle of a paragraph: what stands after the caret goes to the second half
    #[test]
    fn enter_moves_the_pictures_after_the_caret_to_the_second_paragraph() {
        let mut d = with_inline_pictures();
        d.splice_text(5, 5, "\n");
        let p = para0(&d);
        assert_eq!(p.images.iter().map(|i| i.off).collect::<Vec<_>>(), vec![3]);
        let Block::Para(q) = &d.blocks[1] else { panic!() };
        assert_eq!(q.images.iter().map(|i| i.off).collect::<Vec<_>>(), vec![2]);
        assert_eq!(p.anchors.len() + q.anchors.len(), 2);
    }
}

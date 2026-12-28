//! SmartArt that Word has already laid out.
//!
//! A `w:drawing` whose `a:graphicData` is a diagram (ECMA-376 21.4) names its data part
//! with `dgm:relIds r:dm`. Word also saves the laid-out result as a drawing part
//! (`dsp:drawing`, [MS-ODRAWXML] 2.1.3, its schema in 5.6), which the data part points at with
//! `dsp:dataModelExt relId` and which the document part holds as a relationship of type
//! `http://schemas.microsoft.com/office/2007/relationships/diagramDrawing`.
//!
//! Nothing is laid out here. [`diagram_display`] turns the shapes of that drawing part into
//! the same shapes a `wpg:wgp` group of `wps:wsp` holds, so that the drawing code of the
//! paper draws them with the code it has for those (geometry, fill, line, text). The result
//! is a display copy only: the original `w:drawing` is what a save writes.

/// The graphic data uri of a diagram
const DIAGRAM_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";

/// The marker a display copy carries in the `name` of its group, followed by the `r:dm` id
pub const MARKER: &str = "jodiagram:";

/// One element: its tag name, the text of its opening tag, what is inside and the whole text
struct El<'a> {
    name: &'a str,
    head: &'a str,
    inner: &'a str,
    whole: &'a str,
}

/// The end of the tag that opens at `i` (just past its `>`), skipping quoted values
fn tag_close(s: &str, i: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut q: Option<u8> = None;
    let mut k = i;
    while k < b.len() {
        match (q, b[k]) {
            (Some(c), x) if x == c => q = None,
            (Some(_), _) => {}
            (None, b'"') | (None, b'\'') => q = Some(b[k]),
            (None, b'>') => return Some(k + 1),
            _ => {}
        }
        k += 1;
    }
    None
}

/// The direct children of the element text `s` (what is between its opening and closing tag)
fn children(s: &str) -> Vec<El<'_>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(i) = s[at..].find('<').map(|i| at + i) {
        if s[i..].starts_with("</") {
            break;
        }
        let Some(e) = tag_close(s, i) else { break };
        if s[i..].starts_with("<?") || s[i..].starts_with("<!") {
            at = e;
            continue;
        }
        let head = &s[i..e];
        let name = head[1..].split([' ', '/', '>', '\t', '\r', '\n']).next().unwrap_or("");
        if head.ends_with("/>") {
            out.push(El { name, head, inner: "", whole: head });
            at = e;
            continue;
        }
        // the matching close tag: count the tags of any name
        let mut depth = 1usize;
        let mut k = e;
        let mut end = None;
        while let Some(j) = s[k..].find('<').map(|j| k + j) {
            let Some(je) = tag_close(s, j) else { break };
            let t = &s[j..je];
            if t.starts_with("</") {
                depth -= 1;
                if depth == 0 {
                    end = Some((j, je));
                    break;
                }
            } else if !t.ends_with("/>") && !t.starts_with("<?") && !t.starts_with("<!") {
                depth += 1;
            }
            k = je;
        }
        let Some((cs, ce)) = end else { break };
        out.push(El { name, head, inner: &s[e..cs], whole: &s[i..ce] });
        at = ce;
    }
    out
}

/// The value of attribute `key` in the opening tag `head`
fn attr<'a>(head: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!(" {key}=\"");
    let i = head.find(&pat)? + pat.len();
    let e = head[i..].find('"')? + i;
    Some(&head[i..e])
}

fn num(head: &str, key: &str) -> Option<f64> {
    attr(head, key)?.trim().parse::<f64>().ok()
}

/// `r:dm` of a diagram drawing, or `None` when the drawing is not a diagram
pub fn diagram_data_id(raw: &str) -> Option<String> {
    if !raw.contains(DIAGRAM_URI) {
        return None;
    }
    let i = raw.find("<dgm:relIds")?;
    let e = tag_close(raw, i)?;
    attr(&raw[i..e], "r:dm").map(str::to_string)
}

/// Where the `a:graphic` of the diagram sits in `a`: (start, end)
fn graphic_span(a: &str) -> Option<(usize, usize)> {
    let mut at = 0usize;
    while let Some(i) = a[at..].find("<a:graphic>").or_else(|| a[at..].find("<a:graphic ")).map(|i| at + i) {
        let e = a[i..].find("</a:graphic>").map(|e| i + e + "</a:graphic>".len())?;
        if a[i..e].contains(DIAGRAM_URI) {
            return Some((i, e));
        }
        at = e;
    }
    None
}

/// The display copy of the diagram in `raw`, made from the drawing part `dsp` (the whole `w:drawing` with its `a:graphic`
/// replaced). `None` when `raw` is no diagram or the drawing part holds no shape that can be
/// drawn
pub fn diagram_display(raw: &str, dsp: &str) -> Option<String> {
    let dm = diagram_data_id(raw)?;
    let (gs, ge) = graphic_span(raw)?;
    let ei = raw.find("<wp:extent")?;
    let head = &raw[ei..tag_close(raw, ei)?];
    let (cx, cy) = (num(head, "cx")?, num(head, "cy")?);
    if cx <= 0.0 || cy <= 0.0 {
        return None;
    }
    let root = children(dsp).into_iter().find(|e| e.name == "dsp:drawing")?;
    let tree = children(root.inner).into_iter().find(|e| e.name == "dsp:spTree")?;
    let mut body = String::new();
    // the shapes are in the coordinates of the frame (EMU from its top left)
    walk(tree.inner, &Xf { ax: 1.0, bx: 0.0, ay: 1.0, by: 0.0 }, &mut body, 0);
    if body.is_empty() {
        return None;
    }
    let graphic = format!(
        concat!(
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup">"#,
            r#"<wpg:wgp><wpg:cNvPr id="0" name="{marker}{dm}"/><wpg:grpSpPr><a:xfrm>"#,
            r#"<a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/><a:chOff x="0" y="0"/><a:chExt cx="{cx}" cy="{cy}"/>"#,
            r#"</a:xfrm></wpg:grpSpPr>{body}</wpg:wgp></a:graphicData></a:graphic>"#
        ),
        marker = MARKER,
        dm = dm,
        cx = cx.round() as i64,
        cy = cy.round() as i64,
        body = body
    );
    Some(format!("{}{}{}", &raw[..gs], graphic, &raw[ge..]))
}

/// Puts the display copy's group in place of the diagram's graphic in `a` (a paragraph's
/// anchor text). `copies` are display copies made by [`diagram_display`]; the one with the
/// same `r:dm` is taken. `None` when `a` holds no diagram or no copy fits
pub fn diagram_swap(a: &str, copies: &[&str]) -> Option<String> {
    let dm = diagram_data_id(a)?;
    let mark = format!("name=\"{MARKER}{dm}\"");
    let copy = copies.iter().find(|c| c.contains(&mark))?;
    // the copy's graphic is the group of shapes, which names no diagram any more
    let cs = copy.find("<a:graphic>").or_else(|| copy.find("<a:graphic "))?;
    let ce = copy[cs..].find("</a:graphic>")? + cs + "</a:graphic>".len();
    let (gs, ge) = graphic_span(a)?;
    Some(format!("{}{}{}", &a[..gs], &copy[cs..ce], &a[ge..]))
}

/// `world = a * child + b` on each axis
struct Xf {
    ax: f64,
    bx: f64,
    ay: f64,
    by: f64,
}

fn walk(s: &str, xf: &Xf, out: &mut String, depth: usize) {
    if depth > 8 {
        return;
    }
    for el in children(s) {
        match el.name {
            "dsp:grpSp" => {
                let kids = children(el.inner);
                let Some(pr) = kids.iter().find(|k| k.name == "dsp:grpSpPr") else { continue };
                let Some(x) = children(pr.inner).into_iter().find(|k| k.name == "a:xfrm") else { continue };
                let get = |tag: &str, k: &str| {
                    children(x.inner).into_iter().find(|c| c.name == tag).and_then(|c| num(c.head, k))
                };
                let (ox, oy) = (get("a:off", "x").unwrap_or(0.0), get("a:off", "y").unwrap_or(0.0));
                let (w, h) = (get("a:ext", "cx").unwrap_or(0.0), get("a:ext", "cy").unwrap_or(0.0));
                let (cox, coy) = (get("a:chOff", "x").unwrap_or(0.0), get("a:chOff", "y").unwrap_or(0.0));
                let cw = get("a:chExt", "cx").filter(|v| *v > 0.0).unwrap_or(w.max(1.0));
                let ch = get("a:chExt", "cy").filter(|v| *v > 0.0).unwrap_or(h.max(1.0));
                let (sx, sy) = (if cw > 0.0 { w / cw } else { 1.0 }, if ch > 0.0 { h / ch } else { 1.0 });
                // the group's own place in the parent, then the child coordinates inside it
                let inner = Xf {
                    ax: xf.ax * sx,
                    bx: xf.ax * ox + xf.bx - cox * xf.ax * sx,
                    ay: xf.ay * sy,
                    by: xf.ay * oy + xf.by - coy * xf.ay * sy,
                };
                walk(el.inner, &inner, out, depth + 1);
            }
            "dsp:sp" => shape(&el, xf, out),
            _ => {}
        }
    }
}

/// One `dsp:sp` as a `wps:wsp`
fn shape(el: &El, xf: &Xf, out: &mut String) {
    let kids = children(el.inner);
    let Some(sp_pr) = kids.iter().find(|k| k.name == "dsp:spPr") else { return };
    let pr_kids = children(sp_pr.inner);
    let Some(x) = pr_kids.iter().find(|k| k.name == "a:xfrm") else { return };
    let xk = children(x.inner);
    let get = |tag: &str, k: &str| xk.iter().find(|c| c.name == tag).and_then(|c| num(c.head, k));
    let (Some(ox), Some(oy), Some(w), Some(h)) =
        (get("a:off", "x"), get("a:off", "y"), get("a:ext", "cx"), get("a:ext", "cy"))
    else {
        return;
    };
    let (px, py, pw, ph) = (xf.ax * ox + xf.bx, xf.ay * oy + xf.by, xf.ax * w, xf.ay * h);
    if pw <= 0.0 || ph <= 0.0 {
        return;
    }
    let mut xfrm = String::from("<a:xfrm");
    for k in ["rot", "flipH", "flipV"] {
        if let Some(v) = attr(x.head, k) {
            xfrm.push_str(&format!(" {k}=\"{v}\""));
        }
    }
    xfrm.push_str(&format!(
        "><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        px.round() as i64,
        py.round() as i64,
        pw.round() as i64,
        ph.round() as i64
    ));
    // geometry, fill and line as the shape wrote them
    let rest: String = pr_kids.iter().filter(|k| k.name != "a:xfrm").map(|k| k.whole).collect();
    let mut s = format!("<wps:wsp><wps:spPr>{xfrm}{rest}</wps:spPr>");
    if let Some(st) = kids.iter().find(|k| k.name == "dsp:style") {
        s.push_str(&format!("<wps:style>{}</wps:style>", st.inner));
    }
    if let Some(tb) = kids.iter().find(|k| k.name == "dsp:txBody") {
        let text = text_body(tb, kids.iter().find(|k| k.name == "dsp:txXfrm"), xf, (px, py, pw, ph), form_ins(&pr_kids, pw, ph));
        s.push_str(&text);
    }
    s.push_str("</wps:wsp>");
    out.push_str(&s);
}

/// How far inside its box the form of the shape puts its text by itself ([`book::spec_text_ins`])
fn form_ins(pr_kids: &[El], w: f64, h: f64) -> (f64, f64, f64, f64) {
    let Some(g) = pr_kids.iter().find(|k| k.name == "a:prstGeom") else { return (0.0, 0.0, 0.0, 0.0) };
    let mut adj: Vec<(String, f32)> = Vec::new();
    for av in children(g.inner).iter().filter(|k| k.name == "a:avLst") {
        for gd in children(av.inner) {
            let value = attr(gd.head, "fmla").and_then(|f| f.strip_prefix("val ")).and_then(|v| v.trim().parse().ok());
            if let (Some(name), Some(v)) = (attr(gd.head, "name"), value) {
                adj.push((name.to_string(), v));
            }
        }
    }
    let (l, r, t, b) = book::spec_text_ins(attr(g.head, "prst").unwrap_or(""), w as f32, h as f32, &adj);
    (l.into(), r.into(), t.into(), b.into())
}

/// The text of a shape: its paragraphs as `w:txbxContent`, and the insets of the text
/// rectangle (`dsp:txXfrm`, [MS-ODRAWXML] 5.6 schema) against the shape's own box
fn text_body(tb: &El, tx: Option<&El>, xf: &Xf, (px, py, pw, ph): (f64, f64, f64, f64), form: (f64, f64, f64, f64)) -> String {
    let kids = children(tb.inner);
    let body_head = kids.iter().find(|k| k.name == "a:bodyPr").map_or("", |k| k.head);
    let mut paras = String::new();
    let mut any = false;
    for p in kids.iter().filter(|k| k.name == "a:p") {
        let pk = children(p.inner);
        let mut para = String::from("<w:p>");
        if let Some(a) = pk.iter().find(|k| k.name == "a:pPr").and_then(|k| attr(k.head, "algn")) {
            let jc = match a {
                "ctr" => "center",
                "r" => "right",
                "just" | "justLow" => "both",
                "dist" | "thaiDist" => "distribute",
                _ => "left",
            };
            para.push_str(&format!("<w:pPr><w:jc w:val=\"{jc}\"/></w:pPr>"));
        }
        for r in pk.iter().filter(|k| k.name == "a:r" || k.name == "a:fld") {
            let rk = children(r.inner);
            let Some(t) = rk.iter().find(|k| k.name == "a:t") else { continue };
            if t.inner.is_empty() {
                continue;
            }
            any = true;
            para.push_str("<w:r>");
            if let Some(rp) = rk.iter().find(|k| k.name == "a:rPr") {
                para.push_str(&run_props(rp));
            }
            para.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t></w:r>", t.inner));
        }
        para.push_str("</w:p>");
        paras.push_str(&para);
    }
    let mut s = String::new();
    if any {
        s.push_str(&format!("<wps:txbx><w:txbxContent>{paras}</w:txbxContent></wps:txbx>"));
    }
    // the insets: the body's own, plus how far the text rectangle sits inside the shape
    let ins = |k: &str| num(body_head, k).unwrap_or(91440.0);
    let ins_y = |k: &str| num(body_head, k).unwrap_or(45720.0);
    let (mut l, mut t, mut r, mut b) = (ins("lIns"), ins_y("tIns"), ins("rIns"), ins_y("bIns"));
    if let Some(tx) = tx {
        // `dsp:txXfrm` is itself an `a:xfrm`: `a:off` and `a:ext` are its children
        let tk = children(tx.inner);
        let get2 = |tag: &str, k: &str| tk.iter().find(|c| c.name == tag).and_then(|c| num(c.head, k));
        if let (Some(ox), Some(oy), Some(w), Some(h)) =
            (get2("a:off", "x"), get2("a:off", "y"), get2("a:ext", "cx"), get2("a:ext", "cy"))
        {
            let (tx0, ty0, tw, th) = (xf.ax * ox + xf.bx, xf.ay * oy + xf.by, xf.ax * w, xf.ay * h);
            // (the rectangle of the file stands for the one of the form, which the drawing of the
            // shape adds)
            l += (tx0 - px).max(0.0) - form.0;
            r += (px + pw - tx0 - tw).max(0.0) - form.1;
            t += (ty0 - py).max(0.0) - form.2;
            b += (py + ph - ty0 - th).max(0.0) - form.3;
        }
    }
    // vertical anchoring of the text (ECMA-376 21.1.2.1.1 bodyPr/@anchor), as the shape wrote it
    let anchor = attr(body_head, "anchor").map_or(String::new(), |v| format!(" anchor=\"{v}\""));
    s.push_str(&format!(
        "<wps:bodyPr lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\"{anchor}/>",
        l.round() as i64,
        t.round() as i64,
        r.round() as i64,
        b.round() as i64
    ));
    s
}

/// `a:rPr` as `w:rPr`: size, bold, face and colour. The colour keeps its DrawingML form in a
/// private `jo:colour` element, which the reader of shapes resolves against the theme
fn run_props(rp: &El) -> String {
    let mut s = String::from("<w:rPr>");
    let rk = children(rp.inner);
    let face = |tag: &str| {
        rk.iter()
            .find(|k| k.name == tag)
            .and_then(|k| attr(k.head, "typeface"))
            .filter(|f| !f.is_empty() && !f.starts_with('+'))
    };
    let (latin, ea) = (face("a:latin"), face("a:ea"));
    if latin.is_some() || ea.is_some() {
        s.push_str("<w:rFonts");
        if let Some(f) = latin {
            s.push_str(&format!(" w:ascii=\"{f}\""));
        }
        if let Some(f) = ea.or(latin) {
            s.push_str(&format!(" w:eastAsia=\"{f}\""));
        }
        s.push_str("/>");
    }
    if matches!(attr(rp.head, "b"), Some("1") | Some("true")) {
        s.push_str("<w:b/>");
    }
    if let Some(f) = rk.iter().find(|k| k.name == "a:solidFill") {
        s.push_str(&format!("<jo:colour>{}</jo:colour>", f.inner));
    }
    if let Some(sz) = num(rp.head, "sz").filter(|v| *v > 0.0) {
        s.push_str(&format!("<w:sz w:val=\"{}\"/>", (sz / 50.0).round() as i64));
    }
    s.push_str("</w:rPr>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_part_becomes_a_group_of_shapes() {
        let raw = r#"<w:drawing><wp:inline><wp:extent cx="3600000" cy="1800000"/><wp:docPr id="1" name="d"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds r:dm="rId7" r:lo="rId8" r:qs="rId9" r:cs="rId10"/></a:graphicData></a:graphic></wp:inline></w:drawing>"#;
        let dsp = r#"<?xml version="1.0"?><dsp:drawing><dsp:spTree><dsp:nvGrpSpPr/><dsp:grpSpPr/><dsp:sp modelId="{1}"><dsp:nvSpPr/><dsp:spPr><a:xfrm><a:off x="100" y="200"/><a:ext cx="1000" cy="500"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></dsp:spPr><dsp:style><a:lnRef idx="2"><a:scrgbClr r="0" g="0" b="0"/></a:lnRef></dsp:style><dsp:txBody><a:bodyPr lIns="10"/><a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="1800" b="1"/><a:t>Hi</a:t></a:r></a:p></dsp:txBody><dsp:txXfrm><a:off x="150" y="250"/><a:ext cx="900" cy="400"/></dsp:txXfrm></dsp:sp></dsp:spTree></dsp:drawing>"#;
        let d = diagram_display(raw, dsp).expect("not made");
        assert!(d.contains("<wpg:wgp>") && d.contains("name=\"jodiagram:rId7\""), "{d}");
        assert!(d.contains("<a:off x=\"100\" y=\"200\"/><a:ext cx=\"1000\" cy=\"500\"/>"), "{d}");
        assert!(d.contains("<w:sz w:val=\"36\"/>") && d.contains(">Hi</w:t>") && d.contains("w:val=\"center\""), "{d}");
        // the text rectangle sits 50 inside on each side, 24 of which the round corners take anyway
        assert!(d.contains("lIns=\"36\"") && d.contains("tIns=\"45746\""), "{d}");
        assert!(!d.contains("dgm:relIds"), "{d}");
        assert_eq!(diagram_display(raw, "<dsp:drawing><dsp:spTree/></dsp:drawing>"), None);
    }

    /// The text rectangle of the file stands for the one of the form: an arrow whose file gives the
    /// text its whole box has the insets of the body alone once the form's own are added
    #[test]
    fn the_text_rectangle_of_the_file_wins_over_the_one_of_the_form() {
        let one = |tx: &str| {
            let el = format!("<dsp:txBody><a:bodyPr lIns=\"10\" rIns=\"20\" tIns=\"30\" bIns=\"40\"/><a:p><a:r><a:t>x</a:t></a:r></a:p></dsp:txBody>{tx}");
            let sp = format!("<dsp:drawing><dsp:spTree><dsp:sp><dsp:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1000000\" cy=\"400000\"/></a:xfrm><a:prstGeom prst=\"homePlate\"><a:avLst/></a:prstGeom></dsp:spPr>{el}</dsp:sp></dsp:spTree></dsp:drawing>");
            let raw = "<w:drawing><wp:inline><wp:extent cx=\"1000000\" cy=\"400000\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/diagram\"><dgm:relIds r:dm=\"rId1\"/></a:graphicData></a:graphic></wp:inline></w:drawing>";
            diagram_display(raw, &sp).unwrap()
        };
        let r_ins = |d: &str| d.split("rIns=\"").nth(1).unwrap().split('"').next().unwrap().parse::<f32>().unwrap();
        let form = book::spec_text_ins("homePlate", 1_000_000.0, 400_000.0, &[]).1;
        assert!(form > 1000.0);
        assert_eq!(r_ins(&one("")), 20.0);
        let whole = one("<dsp:txXfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1000000\" cy=\"400000\"/></dsp:txXfrm>");
        assert!((r_ins(&whole) + form - 20.0).abs() < 1.0, "{whole}");
    }

    const DSP: &str = r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/><dsp:sp modelId="{A}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1800000" cy="900000"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr anchor="ctr"/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="1800"/><a:t>Plan</a:t></a:r></a:p></dsp:txBody></dsp:sp><dsp:sp modelId="{B}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="1800000" y="0"/><a:ext cx="1800000" cy="900000"/></a:xfrm><a:prstGeom prst="rightArrow"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></dsp:spPr></dsp:sp></dsp:spTree></dsp:drawing>"#;

    fn docx(with_drawing: bool) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o: zip::write::FileOptions<'_, ()> = Default::default();
        let mut put = |n: &str, d: &[u8]| {
            zip.start_file(n, o).unwrap();
            zip.write_all(d).unwrap();
        };
        put("[Content_Types].xml", br#"<Types xmlns="ct"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
        put("_rels/.rels", br#"<Relationships xmlns="r"/>"#);
        put(
            "word/_rels/document.xml.rels",
            br#"<Relationships xmlns="r"><Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="diagrams/data1.xml"/><Relationship Id="rId11" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing" Target="diagrams/drawing1.xml"/></Relationships>"#,
        );
        put(
            "word/document.xml",
            br#"<w:document xmlns:w="w" xmlns:wp="wp" xmlns:a="a" xmlns:r="r" xmlns:dgm="dgm"><w:body><w:p><w:r><w:t>before</w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="3600000" cy="900000"/><wp:docPr id="1" name="d"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds r:dm="rId7" r:lo="rId8" r:qs="rId9" r:cs="rId10"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#,
        );
        put("word/styles.xml", br#"<w:styles xmlns:w="x"/>"#);
        put(
            "word/diagrams/data1.xml",
            br#"<dgm:dataModel xmlns:dgm="dgm"><dgm:extLst><a:ext xmlns:a="a" uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt xmlns:dsp="dsp" relId="rId11" minVer="http://schemas.openxmlformats.org/drawingml/2006/diagram"/></a:ext></dgm:extLst></dgm:dataModel>"#,
        );
        if with_drawing {
            put("word/diagrams/drawing1.xml", DSP.as_bytes());
        }
        zip.finish().unwrap().into_inner()
    }

    /// The reader keeps the SmartArt as it was and shows the shapes Word laid out; a save
    /// keeps both parts
    #[test]
    fn the_reader_shows_the_drawing_part_and_a_save_keeps_the_parts() {
        let src = docx(true);
        let (doc, _) = crate::read(std::io::Cursor::new(&src)).unwrap();
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.images.len(), 1, "no display copy");
        let shape = p.images[0].shape.as_deref().unwrap();
        assert!(shape.contains("<wpg:wgp>") && shape.contains("roundRect") && shape.contains("rightArrow"), "{shape}");
        assert!(shape.contains(">Plan</w:t>"), "{shape}");
        assert!(shape.contains(" anchor=\"ctr\"/>"), "the vertical anchor is not passed on: {shape}");
        assert!((p.images[0].w_mm - 100.0).abs() < 0.01 && p.images[0].off > 0);
        assert!(p.anchors.iter().any(|a| a.contains("dgm:relIds")), "the original drawing is not kept");
        let mut out = Vec::new();
        crate::write_with(&doc, Some(std::io::Cursor::new(&src)), std::io::Cursor::new(&mut out)).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&out)).unwrap();
        assert!(z.by_name("word/diagrams/drawing1.xml").is_ok() && z.by_name("word/diagrams/data1.xml").is_ok());
        let mut body = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut body).unwrap();
        assert!(body.contains("dgm:relIds") && !body.contains("jodiagram"), "{body}");
    }

    /// No drawing part: nothing is shown, as before
    #[test]
    fn a_smartart_without_a_drawing_part_shows_nothing() {
        let (doc, _) = crate::read(std::io::Cursor::new(docx(false))).unwrap();
        let p = doc.paragraphs().next().unwrap();
        assert!(p.images.is_empty());
        assert!(p.anchors.iter().any(|a| a.contains("dgm:relIds")));
    }
}

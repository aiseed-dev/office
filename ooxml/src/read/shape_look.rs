//! What a drawn shape looks like: its kind, its fill and outline, how it is turned, and the text
//! in it. The shape is read from its XML as text (`wps:wsp` with its `wps:spPr`, `wps:style` and
//! `wps:txbx`).
use super::*;
use crate::theme::dml_colour;

pub(super) fn shape_look_of(a: &str, palette: &[String], lines: &[f32]) -> Option<book::SheetShape> {
    let mut sp = book::SheetShape { alpha: 1.0, line_w: 1.5, ..Default::default() };
    // The name of a preset shape; a shape made of points has none
    sp.kind = match a.find("<a:prstGeom prst=\"") {
        Some(_) => quoted(a, "<a:prstGeom prst=\"")?.to_string(),
        None if a.contains("<a:custGeom") => "path".into(),
        None => return None,
    };
    if sp.kind == "path" {
        sp.points = book::freeform::points_of(a);
    } else {
        sp.adj = adjustments(a);
    }
    let look = Look::new(a, palette);
    look.fill(&mut sp);
    look.outline(&mut sp, lines);
    look.opacity(&mut sp);
    if let Some(xfrm) = open_tag(a, "<a:xfrm ") {
        sp.rot = attr_str(xfrm, "rot").parse::<f32>().unwrap_or(0.0) / 60_000.0;
    }
    sp.flip_h = a.contains("flipH=\"1\"");
    sp.flip_v = a.contains("flipV=\"1\"");
    sp.shadow = a.contains("<a:outerShdw");
    if let Some(inner) = between(a, "<w:txbxContent>", "</w:txbxContent>") {
        read_text(&mut sp, inner, palette);
        if let Some(tag) = open_tag(a, "<wps:bodyPr") {
            read_text_body(&mut sp.text_fmt, tag);
        }
    }
    Some(sp)
}

/// What stands behind the first `head`, up to the next quotation mark
fn quoted<'a>(a: &'a str, head: &str) -> Option<&'a str> {
    let rest = &a[a.find(head)? + head.len()..];
    rest.find('"').map(|e| &rest[..e])
}

/// What stands behind the first `head`, up to `tail` (or to the end when there is none)
fn between<'a>(a: &'a str, head: &str, tail: &str) -> Option<&'a str> {
    let rest = &a[a.find(head)? + head.len()..];
    Some(rest.find(tail).map_or(rest, |e| &rest[..e]))
}

/// The first start tag that begins with `head`, without its `>`
fn open_tag<'a>(a: &'a str, head: &str) -> Option<&'a str> {
    let rest = &a[a.find(head)?..];
    Some(rest.find('>').map_or(rest, |e| &rest[..e]))
}

/// The adjust values of a preset shape (`a:gd` in the `a:avLst` of `a:prstGeom`), such as how far
/// a bracket is bent. The guides of a `custGeom` stand in another list and are not these
fn adjustments(a: &str) -> Vec<(String, f32)> {
    let Some(list) = between(a, "<a:avLst>", "</a:avLst>") else { return Vec::new() };
    let mut out = Vec::new();
    let mut rest = list;
    while let Some(i) = rest.find("<a:gd name=\"") {
        rest = &rest[i + "<a:gd name=\"".len()..];
        let Some(e) = rest.find('"') else { break };
        let name = &rest[..e];
        rest = &rest[e..];
        if let Some(v) = quoted(rest, "fmla=\"val ").and_then(|v| v.trim().parse::<f32>().ok()) {
            out.push((name.to_string(), v));
        }
    }
    out
}

/// The fill and the outline of a shape. Only the first of each kind of element counts
struct Look<'a> {
    a: &'a str,
    palette: &'a [String],
    /// What stands before the outline: a fill in it is the one of the shape, and a fill in
    /// `a:ln` is the colour of the line
    before_line: &'a str,
    /// `a:ln` without its end tag
    line: Option<&'a str>,
    /// The shape does not say `a:noFill` for itself
    filled: bool,
    /// `a:ln` does not say `a:noFill`. (The style's `a:lnRef` must not bring a line back then)
    outlined: bool,
}

impl<'a> Look<'a> {
    fn new(a: &'a str, palette: &'a [String]) -> Look<'a> {
        // (`a:ln` may carry no attribute at all: a line of the theme's width)
        let at = a.find("<a:ln ").or_else(|| a.find("<a:ln>"));
        let before_line = &a[..at.unwrap_or(a.len())];
        let line = at.map(|i| a[i..].find("</a:ln>").map_or(&a[i..], |e| &a[i..i + e]));
        Look {
            a,
            palette,
            before_line,
            line,
            // (an empty element can be written with a space before its end)
            filled: !before_line.contains("<a:noFill/>") && !before_line.contains("<a:noFill />"),
            outlined: !line.is_some_and(|l| l.contains("<a:noFill")),
        }
    }

    /// The colour of the first `head`: an RGB value, or a colour of the theme with its changes
    /// (`a:lumMod` and others)
    fn colour(&self, head: &str, tail: &str) -> Option<String> {
        // (up to the end of the element: the colour of a shadow is not the one of the line)
        dml_colour(between(self.a, head, tail)?, self.palette)
    }

    /// The colour of the style's reference to the theme (`a:fillRef` 20.1.4.1.10, `a:lnRef`
    /// 20.1.4.1.20). `idx="0"` refers to nothing. Only the colour is taken, also when the entry of
    /// the theme is a gradient
    fn reference(&self, head: &str, tail: &str) -> Option<String> {
        let tag = open_tag(self.a, head)?;
        if quoted(tag, "idx=\"") == Some("0") {
            return None;
        }
        self.colour(head, tail)
    }

    /// The fill the shape states: one colour (20.1.8.54), a gradient (20.1.8.33) or a picture
    /// (20.1.8.14). What the style refers to counts only when the shape states none
    fn fill(&self, sp: &mut book::SheetShape) {
        if !self.filled {
            return;
        }
        if self.before_line.contains("<a:solidFill>") {
            sp.fill = self.colour("<a:solidFill>", "</a:solidFill>");
        }
        if sp.fill.is_some() {
            return;
        }
        if let Some(g) = gradient_fill(self.a, self.palette) {
            // (one colour for anything that does not draw the gradient)
            sp.fill = gradient_colour(&g);
            sp.fill_grad = Some(g);
        }
        if sp.fill.is_none() && !shape_has_picture_fill(self.a) {
            sp.fill = self.reference("<a:fillRef ", "</a:fillRef>");
        }
    }

    /// The colour, the width, the dashes and the ends of the outline. `lines` are the widths of
    /// the theme's `a:lnStyleLst` in pt
    fn outline(&self, sp: &mut book::SheetShape, lines: &[f32]) {
        let width = self.line.and_then(|l| attr_str(open_tag(l, "<a:ln")?, "w").parse::<f32>().ok());
        if self.outlined {
            sp.line = self
                .colour("<a:ln ", "</a:ln>")
                .or_else(|| self.colour("<a:ln>", "</a:ln>"))
                .or_else(|| self.reference("<a:lnRef ", "</a:lnRef>"));
            // The width comes from the entry of the theme the reference names, counted from 1,
            // also when `a:ln` states only the colour. Word does the same
            if let Some(w) = self.theme_width(lines).filter(|w| *w > 0.0 && sp.line.is_some()) {
                sp.line_w = w;
            }
            if let Some(l) = self.line {
                sp.ends = book::ends::from_xml(l);
            }
        }
        if let Some(w) = width {
            sp.line_w = w / 12_700.0;
        }
        sp.dash = quoted(self.a, "<a:prstDash val=\"").filter(|v| *v != "solid" && !v.is_empty()).map(String::from);
    }

    fn theme_width(&self, lines: &[f32]) -> Option<f32> {
        let idx = quoted(open_tag(self.a, "<a:lnRef ")?, "idx=\"")?.parse::<usize>().ok()?;
        lines.get(idx.checked_sub(1)?).copied()
    }

    /// The opacity of the shape is the one of its fill (`a:alpha` in the fill's colour). A
    /// gradient states its own for each stop (`Gradient::alphas`), so the one of a stop must not
    /// become the shape's. A shape with no fill takes the one of its line
    fn opacity(&self, sp: &mut book::SheetShape) {
        let alpha = |s: &str| -> Option<f32> {
            let v = quoted(s, "<a:alpha val=\"")?.parse::<f32>().ok()?;
            Some((v / 100_000.0).clamp(0.0, 1.0))
        };
        // (not in the `a:extLst` of the line: `a14:hiddenLine` is for programs that lack the
        // property)
        let of_line = self
            .line
            .filter(|_| self.outlined)
            .and_then(|l| alpha(l.find("<a:extLst").map_or(l, |e| &l[..e])));
        let of_fill = self
            .before_line
            .find("<a:solidFill>")
            .filter(|_| self.filled && sp.fill_grad.is_none())
            .and_then(|i| alpha(&self.before_line[i..]));
        sp.line_alpha = Some(of_line.unwrap_or(1.0));
        if let Some(v) = of_fill.or(of_line.filter(|_| sp.fill.is_none())) {
            sp.alpha = v;
        }
    }
}

/// The text in the shape with its look (`w:txbxContent`)
fn read_text(sp: &mut book::SheetShape, inner: &str, palette: &[String]) {
    let text = txbx_text(inner);
    // The paragraphs with their runs, when they spell the same text (21.1.2.2.6; 17.3.1.22,
    // 17.3.2.25). Each run then carries its own look and the look of the whole is left to the
    // paragraph style
    let paras = txbx_paras(inner, &text);
    let rich = paras.is_some();
    if !text.is_empty() {
        sp.text = Some(text);
    }
    if let Some(p) = paras {
        sp.set_paras(p);
    }
    if !rich {
        read_text_look(&mut sp.text_fmt, inner);
    }
    // A colour in DrawingML form (`jo:colour`, made for a SmartArt's text): the theme decides it
    if sp.text_fmt.color.is_none() {
        sp.text_fmt.color = between(inner, "<jo:colour>", "</jo:colour>").and_then(|c| dml_colour(c, palette));
    }
    // Character spacing is the first `w:spacing` that has a `w:val` (run properties)
    let spacing = inner.match_indices("<w:spacing ").filter_map(|(i, head)| open_tag(&inner[i..], head));
    if let Some(v) = spacing.clone().find_map(|tag| attr_str(tag, "w:val").parse::<f32>().ok()) {
        sp.text_fmt.char_pt = v / 20.0;
    }
    // The line height is the first `w:spacing`. `exact` and `atLeast` state it in twips (`auto`
    // is a multiple, and is not read here)
    if let Some(tag) = spacing.clone().next() {
        if matches!(attr_str(tag, "w:lineRule").as_str(), "exact" | "atLeast") {
            if let Some(v) = attr_str(tag, "w:line").parse::<f32>().ok().filter(|v| *v > 0.0) {
                sp.text_fmt.line_pt = Some(v / 20.0);
            }
        }
    }
}

/// One look for the whole text: the first size, colour, alignment and font that are stated.
/// What is not stated stays open, and the one who draws takes the default of the document
fn read_text_look(fmt: &mut book::TextFmt, inner: &str) {
    if let Some(half_points) = number_after(inner, "<w:sz w:val=\"") {
        fmt.size_pt = Some(half_points / 2.0);
    }
    if inner.contains("<w:b/>") || inner.contains("<w:b ") {
        fmt.bold = true;
    }
    if let Some(tag) = open_tag(inner, "<w:color ") {
        let v = attr_str(tag, "w:val");
        if v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()) {
            fmt.color = Some(v);
        }
    }
    if let Some(tag) = open_tag(inner, "<w:jc ") {
        fmt.align = match attr_str(tag, "w:val").as_str() {
            "center" => book::HAlign::Center,
            "right" | "end" => book::HAlign::Right,
            "both" => book::HAlign::Justify,
            "distribute" => book::HAlign::Distribute,
            _ => fmt.align,
        };
    }
    // (the line spacing and the baseline depend on the font)
    if let Some(tag) = open_tag(inner, "<w:rFonts ") {
        if let Some(v) = ["w:eastAsia", "w:ascii"].iter().map(|k| attr_str(tag, k)).find(|v| !v.is_empty()) {
            fmt.font = Some(v);
        }
    }
}

/// `wps:bodyPr`: the space between the frame and the text, and how the text stands in it
fn read_text_body(fmt: &mut book::TextFmt, tag: &str) {
    let emu = |k: &str, default: f32| attr_str(tag, k).parse::<f32>().map_or(default, |v| v / 36_000.0);
    let (l, r, t, b) = fmt.ins_mm;
    fmt.ins_mm = (emu("lIns", l), emu("rIns", r), emu("tIns", t), emu("bIns", b));
    // Vertical anchoring (ECMA-376 21.1.2.1.1 bodyPr/@anchor, ST_TextAnchoringType
    // 20.1.10.60): t (default), ctr, b. just and dist spread the lines over the
    // height, which is not drawn; they stay at the top.
    fmt.anchor = match attr_str(tag, "anchor").as_str() {
        "ctr" => book::TextAnchor::Middle,
        "b" => book::TextAnchor::Bottom,
        _ => book::TextAnchor::Top,
    };
    // Text direction (ECMA-376 20.1.10.83 ST_TextVerticalType): `eaVert` keeps East
    // Asian characters upright in columns from right to left. Other vertical values are
    // not read here (the DrawingML reader handles `vert` on its own).
    if attr_str(tag, "vert") == "eaVert" {
        fmt.upright = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(sp_pr: &str) -> book::SheetShape {
        let xml = format!(
            r#"<wps:wsp><wps:spPr>{sp_pr}</wps:spPr><wps:style><a:lnRef idx="1"><a:srgbClr val="0000FF"/></a:lnRef><a:fillRef idx="1"><a:srgbClr val="FF0000"/></a:fillRef></wps:style></wps:wsp>"#
        );
        shape_look_of(&xml, &[], &[0.5]).expect("a shape")
    }

    /// The order of attributes means nothing in XML. Other programs write `flipH` before `rot`,
    /// and `cap` before `w`
    #[test]
    fn attributes_are_read_in_any_order() {
        let s = look(r#"<a:xfrm flipH="1" rot="5400000"/><a:prstGeom prst="rect"/><a:ln cap="rnd" w="38100"/>"#);
        assert!(s.flip_h);
        assert_eq!((s.rot, s.line_w), (90.0, 3.0));
    }

    /// `a:noFill` of the shape and the one of its line are two things, however they are written
    #[test]
    fn a_shape_without_a_fill_does_not_take_the_one_of_its_style() {
        for (fill, line) in [("<a:noFill/>", "<a:noFill />"), ("<a:noFill />", "<a:noFill/>")] {
            let s = look(&format!(r#"<a:prstGeom prst="rect"/>{fill}<a:ln>{line}</a:ln>"#));
            assert_eq!((s.fill, s.line), (None, None));
            let s = look(&format!(r#"<a:prstGeom prst="rect"/><a:ln>{line}</a:ln>"#));
            assert_eq!((s.fill.as_deref(), s.line), (Some("FF0000"), None));
        }
    }
}

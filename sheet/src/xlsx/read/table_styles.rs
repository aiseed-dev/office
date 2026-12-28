//! Reads the table styles a workbook defines itself (`tableStyles` of styles.xml, ECMA-376 18.8.40)
use super::*;
use book::table_style::{Colour, Element, Frame, OwnStyle, Shade, Side};
use book::{BStyle, CondLook};
use std::sync::Arc;

/// The table styles of the workbook. `dxfs` are the looks of its `dxf`s, in the order of the file
pub(super) fn own(xml: &str, dxfs: &[CondLook], theme: &[String]) -> Styles {
    let parts = parts(xml, theme);
    let own = own_styles(xml, dxfs, &parts);
    Styles { own, parts }
}

/// The table styles of a workbook, and the borders of its `dxf`s, which its tables name too
#[derive(Default)]
pub(super) struct Styles {
    own: Vec<Arc<OwnStyle>>,
    parts: Vec<Parts>,
}

impl Styles {
    /// Gives a table that was read from `xml` its style and its own lines
    pub fn dress(&self, xml: &str, t: &mut book::TableDef) {
        t.own_style = self.own.iter().find(|s| t.style.as_ref() == Some(&s.name)).cloned();
        let head = xml.find("<table ").map_or("", |i| &xml[i..]);
        let attrs = tag_attrs(head.split('>').next().unwrap_or(""));
        let sides = |k: &str| {
            let id = attrs.iter().find(|a| a.0 == k).and_then(|a| a.1.parse::<usize>().ok());
            id.and_then(|i| self.parts.get(i)).map(|p| p.0.clone()).unwrap_or_default()
        };
        let f = Frame { table: sides("tableBorderDxfId"), header: sides("headerRowBorderDxfId"), total: sides("totalsRowBorderDxfId") };
        t.frame = (f != Frame::default()).then(|| Arc::new(f));
    }
}

fn own_styles(xml: &str, dxfs: &[CondLook], parts: &[Parts]) -> Vec<Arc<OwnStyle>> {
    let Some(part) = xml.find("<tableStyles").map(|i| &xml[i..]) else { return Vec::new() };
    let mut out = Vec::new();
    let mut now: Option<OwnStyle> = None;
    let mut r = Reader::from_str(part);
    loop {
        match r.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) if local(e.name().as_ref()) == b"tableStyle" => {
                now = attr_un(&e, "name").map(|name| OwnStyle { name, elements: Vec::new() });
            }
            Ok(Event::Start(e) | Event::Empty(e)) if local(e.name().as_ref()) == b"tableStyleElement" => {
                let id = attr(&e, "dxfId").and_then(|v| v.parse::<usize>().ok());
                if let (Some(s), Some(kind), Some(look)) = (&mut now, attr(&e, "type"), id.and_then(|i| dxfs.get(i))) {
                    let (sides, shade) = id.and_then(|i| parts.get(i).cloned()).unwrap_or_default();
                    let element = Element {
                        size: attr(&e, "size").and_then(|v| v.parse().ok()).unwrap_or(1).max(1),
                        fill: from_look(&look.fill, look.fill_theme),
                        font: from_look(&look.color, look.color_theme),
                        bold: look.bold,
                        shade,
                        sides,
                    };
                    s.elements.push((kind, element));
                }
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"tableStyle" => out.extend(now.take().map(Arc::new)),
                b"tableStyles" => break,
                _ => {}
            },
            _ => {}
        }
    }
    out
}

fn from_look(rgb: &Option<String>, theme: Option<(u8, i32)>) -> Option<Colour> {
    let theme = theme.map(|(i, t)| Colour::Theme(i, t as f32 / 1000.0));
    theme.or_else(|| rgb.clone().map(Colour::Rgb))
}

/// What a [`CondLook`] does not hold of a `dxf`: the borders (top, bottom, left, right, vertical,
/// horizontal; 18.8.4) and the gradient (18.8.24)
type Parts = ([Option<Side>; 6], Option<Shade>);

fn parts(xml: &str, theme: &[String]) -> Vec<Parts> {
    let Some(part) = xml.find("<dxfs").map(|i| &xml[i..]) else { return Vec::new() };
    let mut out: Vec<Parts> = Vec::new();
    let (mut in_border, mut at, mut stop) = (false, None, None);
    let mut r = Reader::from_str(part);
    loop {
        let ev = r.read_event();
        let empty = matches!(ev, Ok(Event::Empty(_)));
        match ev {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e) | Event::Empty(e)) => match local(e.name().as_ref()) {
                b"dxf" => out.push(Default::default()),
                b"border" => in_border = !empty,
                b"gradientFill" => {
                    let g = crate::xlsx::styles::gradient_head(&e);
                    if let Some(last) = out.last_mut() {
                        last.1 = Some(Shade { degree_c: g.degree_c, path: g.path, center: g.center, stops: Vec::new() });
                    }
                }
                b"stop" => stop = Some(crate::xlsx::styles::stop_place(&e)),
                b"color" if stop.is_some() => {
                    let shade = out.last_mut().and_then(|l| l.1.as_mut());
                    let colour = crate::xlsx::styles::colour(&e, theme).and_then(|(rgb, t)| from_look(&Some(rgb), t));
                    if let (Some(g), Some(place), Some(c)) = (shade, stop, colour) {
                        g.stops.push((place, c));
                    }
                }
                b"color" => {
                    let side = at.and_then(|k: usize| out.last_mut()?.0[k].as_mut());
                    if let (Some(s), Some((rgb, t))) = (side, crate::xlsx::styles::colour(&e, theme)) {
                        s.1 = from_look(&Some(rgb), t);
                    }
                }
                n if in_border => {
                    let k = side_no(n);
                    let style = attr(&e, "style").filter(|s| s != "none");
                    if let (Some(k), Some(style), Some(last)) = (k, style, out.last_mut()) {
                        last.0[k] = Some((BStyle::from_xlsx(&style), None));
                    }
                    at = k.filter(|_| !empty);
                }
                _ => {}
            },
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"dxfs" => break,
                b"stop" => stop = None,
                b"border" => (in_border, at) = (false, None),
                n if side_no(n).is_some() => at = None,
                _ => {}
            },
            _ => {}
        }
    }
    out
}

fn side_no(n: &[u8]) -> Option<usize> {
    let names: [&[u8]; 6] = [b"top", b"bottom", b"left", b"right", b"vertical", b"horizontal"];
    names.iter().position(|s| *s == n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use book::{Pos, TableDef};

    /// A workbook's own style is drawn as a built-in one: its colours follow the theme, a border's
    /// inner lines are apart from its outer ones, and a stripe can be more than one row
    #[test]
    fn a_table_is_drawn_with_the_style_of_its_workbook() {
        let xml = r##"<styleSheet><dxfs count="5"><dxf/>
            <dxf><font><b/><color theme="0"/></font><fill><patternFill patternType="solid"><fgColor theme="4"/><bgColor theme="5"/></patternFill></fill></dxf>
            <dxf><font><color rgb="FF112233"/></font><border><left/><right style="none"/><top style="thick"><color theme="4" tint="-0.25"/></top><bottom style="thin"><color rgb="FF445566"/></bottom><horizontal style="dotted"><color auto="1"/></horizontal></border></dxf>
            <dxf><fill><patternFill><bgColor indexed="22"/></patternFill></fill></dxf>
            <dxf><fill><gradientFill degree="90"><stop position="0"><color theme="5"/></stop><stop position="1"><color rgb="FF010203"/></stop></gradientFill></fill></dxf></dxfs>
            <tableStyles count="1"><tableStyle name="A &amp; B" pivot="0" count="4">
            <tableStyleElement type="wholeTable" dxfId="2"/><tableStyleElement type="headerRow" dxfId="1"/>
            <tableStyleElement type="secondRowStripe" size="2" dxfId="3"/><tableStyleElement type="totalRow" dxfId="4"/></tableStyle></tableStyles></styleSheet>"##;
        let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
        let styles = own(xml, &parse_dxfs(xml, &theme), &theme);
        assert_eq!(styles.own.len(), 1);
        let mut t = TableDef { style: Some("A & B".into()), a: Pos::new(0, 0), b: Pos::new(6, 2), own_style: Some(styles.own[0].clone()), ..Default::default() };
        let look = |t: &TableDef, th: &[String], r| book::table_style::table_look(t, th, Pos::new(r, 1));
        let head = look(&t, &theme, 0).unwrap();
        assert_eq!((head.fill.as_ref(), head.color.as_ref(), head.bold), (Some(&theme[5]), Some(&theme[0]), Some(true)));
        let top = u32::from_str_radix(&book::theme::resolve(&theme, 4, -0.25), 16).ok();
        assert_eq!(head.top, Some(book::Edge::line(BStyle::Thick, top)));
        assert_eq!((head.left, head.bottom), (None, Some(book::Edge::line(BStyle::Dotted, None))));
        let fills: Vec<_> = (1..=6).map(|r| look(&t, &theme, r).unwrap().fill).collect();
        let g = Some("C0C0C0".to_string());
        assert_eq!(fills, [None, None, g.clone(), g, None, None]);
        assert_eq!(look(&t, &theme, 6).unwrap().bottom, Some(book::Edge::line(BStyle::Thin, Some(0x445566))));
        assert_eq!(look(&t, &theme, 6).unwrap().color.as_deref(), Some("112233"));
        let mut other = theme.clone();
        other[5] = "ABCDEF".into();
        assert_eq!(look(&t, &other, 0).unwrap().fill.as_deref(), Some("ABCDEF"));
        t.totals = true;
        let total = look(&t, &other, 6).unwrap();
        let stops = vec![(0, "ABCDEF".to_string()), (1000, "010203".to_string())];
        assert_eq!((total.fill, total.shade.map(|g| (g.degree_c, g.stops))), (None, Some((9000, stops))));
        // Another style is chosen: the own one is not used any more
        t.style = Some("TableStyleLight1".into());
        assert_ne!(look(&t, &theme, 0).unwrap().fill.as_deref(), Some(theme[5].as_str()));
    }

    /// The lines a table has of its own lie over those of its style
    #[test]
    fn the_lines_of_a_table_lie_over_its_style() {
        let xml = r#"<styleSheet><dxfs count="1"><dxf><border><left style="medium"><color rgb="FFFF0000"/></left><top/></border></dxf></dxfs></styleSheet>"#;
        let styles = own(xml, &[], &[]);
        for style in ["TableStyleMedium1", ""] {
            let mut t = TableDef { style: Some(style.into()), a: Pos::new(0, 0), b: Pos::new(3, 2), ..Default::default() };
            styles.dress(r#"<table id="1" ref="A1:C4" tableBorderDxfId="0"><tableColumns/></table>"#, &mut t);
            let look = book::table_style::table_look(&t, &[], Pos::new(1, 0)).unwrap();
            assert_eq!(look.left.map(|e| (e.style, e.color)), Some((BStyle::Medium, Some(0xFF0000))), "{style}");
        }
    }
}

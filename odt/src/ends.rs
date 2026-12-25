//! The ends of lines: `draw:marker` of an odt and `a:headEnd`/`a:tailEnd` of DrawingML

use crate::xml::Node;
use book::ends::{EndKind, LineEnd, THINNEST_MM};

/// The names LibreOffice gives the markers of a docx, `msArrowStealthEnd 5`: the number says the
/// width and the length
const NAMES: [(&str, EndKind); 5] = [
    ("msArrowEnd", EndKind::Triangle),
    ("msArrowOpenEnd", EndKind::Arrow),
    ("msArrowStealthEnd", EndKind::Stealth),
    ("msArrowDiamondEnd", EndKind::Diamond),
    ("msArrowOvalEnd", EndKind::Oval),
];

/// The end that comes nearest to a marker `width_mm` wide on a line of `line_mm`: the kind from its
/// name (those of LibreOffice), or from whether it stands with its middle on the end of the line
pub(crate) fn end_of(marker: &Node, width_mm: f32, centred: bool, line_mm: f32) -> LineEnd {
    let name = marker.attr("draw:display-name").or_else(|| marker.attr("draw:name")).unwrap_or_default();
    if let Some((n, kind)) = NAMES.iter().find(|(n, _)| name.starts_with(n)) {
        let number = name[n.len()..].split(|c: char| !c.is_ascii_digit()).find_map(|p| p.parse::<u8>().ok()).filter(|k| (1..=9).contains(k));
        if let Some(k) = number {
            return LineEnd { kind: *kind, w: (k - 1) / 3, len: (k - 1) % 3 };
        }
    }
    let low = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    let kind = if has(&["concave", "stealth"]) {
        EndKind::Stealth
    } else if has(&["circle", "oval"]) {
        EndKind::Oval
    } else if has(&["diamond", "square"]) {
        EndKind::Diamond
    } else if has(&["line", "open"]) {
        EndKind::Arrow
    } else if centred {
        EndKind::Oval
    } else {
        EndKind::Triangle
    };
    let size = |f: f32| if f < 2.45 { 0 } else if f < 3.9 { 1 } else { 2 };
    let wide = width_mm / line_mm.max(THINNEST_MM);
    // (the box says how much longer than wide it is)
    let sides: Vec<f32> = marker.attr("svg:viewBox").unwrap_or_default().split_whitespace().filter_map(|v| v.parse().ok()).collect();
    let long = match sides[..] {
        [_, _, w, h] if w > 0.0 && h > 0.0 => wide * h / w,
        _ => wide,
    };
    LineEnd { kind, w: size(wide), len: size(long) }
}

/// The marker of an end under the bare name `msArrow`, as LibreOffice writes the one of a docx, its
/// width in mm, and whether its middle stands on the end of the line
pub(crate) fn definition(end: &LineEnd, line_mm: f32) -> (String, f32, bool) {
    let unit = line_mm.max(THINNEST_MM);
    let (fw, fl) = end.factors();
    let (w, h) = ((fw * 100.0) as i32, (fl * 100.0) as i32);
    let name = NAMES.iter().find(|n| n.1 == end.kind).map_or("msArrowEnd", |n| n.0);
    let (mut size, mut wide) = ((w, h), fw * unit);
    // (the paths of the straight ones as LibreOffice writes them, so that they are known as the same)
    let path = match end.kind {
        EndKind::Triangle => format!("M{} 0l{} {h}h-{w}z", w / 2, w / 2),
        EndKind::Stealth => format!("M{0} 0l{0} {h}-{0}-{1}-{0} {1}z", w / 2, h * 2 / 5),
        EndKind::Diamond => format!("M{0} 0l{0} {1}-{0} {1}-{0}-{1}z", w / 2, h / 2),
        _ => {
            let pts = end.outline(w as f32, h as f32, 100.0 * line_mm / unit);
            let min = |f: fn(&(f32, f32)) -> f32| pts.iter().map(f).fold(f32::MAX, f32::min);
            let max = |f: fn(&(f32, f32)) -> f32| pts.iter().map(f).fold(f32::MIN, f32::max);
            let (x0, y0) = (min(|p| p.0), min(|p| p.1));
            size = ((max(|p| p.0) - x0).round() as i32, (max(|p| p.1) - y0).round() as i32);
            wide = size.0 as f32 / 100.0 * unit;
            let p: Vec<String> = pts.iter().map(|(x, y)| format!("{} {}", (x - x0).round() as i32, (y - y0).round() as i32)).collect();
            format!("M{}z", p.join("L"))
        }
    };
    // The strokes of an open one depend on the line, whose width (1/100 mm) LibreOffice puts in the
    // name: it takes two markers of one name for the same
    let thick = if end.kind == EndKind::Arrow { format!(" {}", (line_mm * 100.0).round() as i32) } else { String::new() };
    let xml = format!(
        r#"<draw:marker draw:name="msArrow" draw:display-name="{name} {}{thick}" svg:viewBox="0 0 {} {}" svg:d="{path}"/>"#,
        end.w * 3 + end.len + 1,
        size.0,
        size.1
    );
    (xml, wide, end.centred())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_comes_back_as_the_end_it_was() {
        for (_, kind) in NAMES {
            for k in 0..9 {
                let end = LineEnd { kind, w: k / 3, len: k % 3 };
                let (xml, wide, centred) = definition(&end, 1.0);
                let tree = crate::xml::parse(&xml);
                assert_eq!(end_of(tree.nodes().next().unwrap(), wide, centred, 1.0), end, "{xml}");
            }
        }
        // As LibreOffice 26.8.3.1 writes the ones of a docx
        assert!(definition(&LineEnd { kind: EndKind::Triangle, w: 1, len: 1 }, 1.0).0.contains(r#"svg:d="M150 0l150 300h-300z""#));
        assert!(definition(&LineEnd { kind: EndKind::Stealth, w: 2, len: 0 }, 1.0).0.contains(r#"svg:d="M250 0l250 200-250-80-250 80z""#));
        assert!(definition(&LineEnd { kind: EndKind::Diamond, w: 1, len: 1 }, 1.0).0.contains(r#"svg:d="M150 0l150 150-150 150-150-150z""#));
    }

    #[test]
    fn a_marker_of_libreoffice_is_known_by_its_name_and_its_size() {
        let read = |x: &str, w: f32, c: bool| {
            let tree = crate::xml::parse(x);
            let end = end_of(tree.nodes().next().unwrap(), w, c, 1.0);
            end.names()
        };
        assert_eq!(read(r#"<draw:marker draw:name="Arrow" svg:viewBox="0 0 20 30"/>"#, 3.0, false), ("triangle", "med", "lg"));
        assert_eq!(read(r#"<draw:marker draw:name="Concave_20_short" draw:display-name="Concave short" svg:viewBox="0 0 1131 1131"/>"#, 2.0, false), ("stealth", "sm", "sm"));
        assert_eq!(read(r#"<draw:marker draw:name="x1" svg:viewBox="0 0 10 10"/>"#, 3.0, true), ("oval", "med", "med"));
    }
}

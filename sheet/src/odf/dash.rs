//! The dashes of lines: `draw:stroke-dash` of an odt and the preset dashes of DrawingML
//! (`a:prstDash`, ECMA-376 20.1.10.49), in lengths of the line's width

use super::xml::Node;

/// The presets as (name, long, long dashes, short dashes, gap)
const PRESETS: [(&str, f32, u32, u32, f32); 10] = [
    ("dash", 4.0, 1, 0, 3.0),
    ("dot", 1.0, 1, 0, 3.0),
    ("lgDash", 8.0, 1, 0, 3.0),
    ("sysDash", 3.0, 1, 0, 1.0),
    ("sysDot", 1.0, 1, 0, 1.0),
    ("dashDot", 4.0, 1, 1, 3.0),
    ("lgDashDot", 8.0, 1, 1, 3.0),
    ("sysDashDot", 3.0, 1, 1, 1.0),
    ("lgDashDotDot", 8.0, 1, 2, 3.0),
    ("sysDashDotDot", 3.0, 1, 2, 1.0),
];

/// The preset that comes nearest to a `draw:stroke-dash` on a line of `width_pt`: the number of
/// long and short dashes, then their lengths and the gap. A length is a share of the width
/// (`400%`) or a measure; one that is not said is a dot. LibreOffice writes round ends
/// (`draw:style="round"`) with one width taken from the dash and given to the gap
pub fn preset_of(n: &Node, width_pt: f32) -> &'static str {
    let len = |k: &str| -> Option<f32> {
        let v = n.attr(k)?.trim();
        match v.strip_suffix('%') {
            Some(p) => p.trim().parse::<f32>().ok().map(|p| p / 100.0),
            None => crate::ods::read::length_mm(v).map(|mm| mm * 72.0 / 25.4 / width_pt.max(0.25)),
        }
    };
    let count = |k: &str| n.attr(k).and_then(|v| v.parse::<u32>().ok());
    let round = if n.attr("draw:style") == Some("round") { 1.0 } else { 0.0 };
    let one = (count("draw:dots1").unwrap_or(1), len("draw:dots1-length").unwrap_or(1.0 - round) + round);
    let two = (count("draw:dots2").unwrap_or(0), len("draw:dots2-length").unwrap_or(1.0 - round) + round);
    let gap = (len("draw:distance").unwrap_or(1.0 + round) - round).max(0.1);
    let (long, short) = match (one.0, two.0) {
        (0, _) => (two, (0, 1.0)),
        (_, 0) => (one, (0, 1.0)),
        _ if one.1 >= two.1 => (one, two),
        _ => (two, one),
    };
    let shorts = short.0.min(2);
    let far = |a: f32, b: f32| (a.max(0.1) / b).ln().abs();
    PRESETS
        .iter()
        .filter(|p| p.3 == shorts)
        .min_by(|a, b| {
            let d = |p: &(&str, f32, u32, u32, f32)| far(long.1, p.1) + far(gap, p.4);
            d(a).total_cmp(&d(b))
        })
        .map_or("dash", |p| p.0)
}

/// The definition of a preset dash under the bare name `OwDash`, as LibreOffice writes the one
/// of a docx. A name that is no preset is a `dash`
pub fn definition(name: &str) -> String {
    let p = PRESETS.iter().find(|p| p.0 == name).unwrap_or(&PRESETS[0]);
    let short = if p.3 > 0 { format!(r#" draw:dots2="{}" draw:dots2-length="100%""#, p.3) } else { String::new() };
    format!(
        r#"<draw:stroke-dash draw:name="OwDash" draw:style="rect" draw:dots1="{}" draw:dots1-length="{}%"{short} draw:distance="{}%"/>"#,
        p.2,
        p.1 * 100.0,
        p.4 * 100.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(x: &str) -> &'static str {
        preset_of(crate::odf::xml::parse(x).nodes().next().unwrap(), 2.0)
    }

    #[test]
    fn every_preset_comes_back_from_its_definition() {
        for p in PRESETS {
            assert_eq!(read(&definition(p.0)), p.0);
        }
    }

    #[test]
    fn round_ends_and_lengths_in_measures_are_understood() {
        assert_eq!(read(r#"<draw:stroke-dash draw:style="round" draw:dots1="1" draw:dots1-length="301%" draw:distance="399%"/>"#), "dash");
        assert_eq!(read(r#"<draw:stroke-dash draw:style="round" draw:dots1="1" draw:dots1-length="1%" draw:distance="199%"/>"#), "sysDot");
        // 8pt on, 6pt off on a line of 2pt
        assert_eq!(read(r#"<draw:stroke-dash draw:style="rect" draw:dots1="1" draw:dots1-length="8pt" draw:distance="6pt"/>"#), "dash");
    }
}

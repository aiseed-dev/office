//! The definitions of the lists of a docx (`word/numbering.xml`, ECMA-376 Part 1, 17.9).
//!
//! A paragraph names a `w:num` and a level (`w:numPr`), the `w:num` names a `w:abstractNum`, which
//! has the levels. A `w:num` may replace levels of it (`w:lvlOverride`, 17.9.8).

use super::read::{attr_str, unesc, PRESET_KEY};
use std::collections::BTreeMap;
use typeset::{ListDef, ListLevelDef, ListNumFmt, Suff};

/// How a level draws its mark: the colour and size its `w:rPr` gives
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MarkLook {
    pub color: Option<String>,
    pub size_pt: Option<f32>,
    /// `w:lvlJc` (17.9.7) as [`typeset::Paragraph::list_jc`]
    pub jc: f32,
}

/// The mark of each level of each `w:num`: the text, whether it is a number, its look, the format
pub(crate) type Marks = BTreeMap<(u32, u8), (String, bool, MarkLook, ListNumFmt)>;

/// The elements `tag` of `xml`, each from its start tag to its end tag
fn elements<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag} "), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = xml[at..].find(&open).map(|i| at + i) {
        let end = xml[i..].find(&close).map_or(xml.len(), |e| i + e);
        out.push(&xml[i..end]);
        at = end.max(i + open.len());
    }
    out
}

/// The attribute `key` of the first element `tag` in `seg`
fn value(seg: &str, tag: &str, key: &str) -> Option<String> {
    let i = [" ", "/", ">"].iter().filter_map(|e| seg.find(&format!("<{tag}{e}"))).min()?;
    let one = &seg[i..i + seg[i..].find('>')?];
    one.contains(&format!("{key}=\"")).then(|| unesc(&attr_str(one, key)))
}

fn number<T: std::str::FromStr>(seg: &str, tag: &str) -> Option<T> {
    value(seg, tag, "w:val")?.parse().ok()
}

/// The start tag of `seg` has the attribute `key`
fn own<T: std::str::FromStr>(seg: &str, key: &str) -> Option<T> {
    attr_str(&seg[..seg.find('>')?], key).parse().ok()
}

fn on(seg: &str, tag: &str) -> bool {
    seg.contains(&format!("<{tag}")) && !matches!(value(seg, tag, "w:val").as_deref(), Some("0" | "false" | "off"))
}

/// One `w:num` with the `w:abstractNum` it names
struct Num<'a> {
    id: u32,
    shared: u32,
    /// The `w:lvl` elements: those of the `w:abstractNum`, then those that replace them
    levels: Vec<(u8, &'a str)>,
    /// `w:startOverride` by level
    starts: Vec<(u8, i32)>,
    /// `w:name` of the `w:abstractNum` (17.9.12)
    name: Option<String>,
}

fn nums(xml: &str) -> Vec<Num<'_>> {
    let levels = |blk| elements(blk, "w:lvl").into_iter().filter_map(|l| Some((own::<u8>(l, "w:ilvl")?.min(8), l))).collect::<Vec<_>>();
    let shared: BTreeMap<u32, &str> = elements(xml, "w:abstractNum").into_iter().filter_map(|b| Some((own(b, "w:abstractNumId")?, b))).collect();
    let mut out = Vec::new();
    for b in elements(xml, "w:num") {
        let (Some(id), Some(a)) = (own(b, "w:numId"), number(b, "w:abstractNumId")) else { continue };
        let Some(def) = shared.get(&a) else { continue };
        let mut n = Num { id, shared: a, levels: levels(def), starts: Vec::new(), name: value(def.split("<w:lvl ").next().unwrap_or(""), "w:name", "w:val") };
        for o in elements(b, "w:lvlOverride") {
            n.levels.extend(levels(o));
            if let (Some(l), Some(v)) = (own::<u8>(o, "w:ilvl"), number(o, "w:startOverride")) {
                n.starts.push((l.min(8), v));
            }
        }
        out.push(n);
    }
    out
}

/// The mark of a level. A bullet of a symbol face is a private-use code, and is replaced by the
/// character it looks like: the text is set in the face of the document
fn text_of(lvl: &str) -> String {
    let face = lvl.find("<w:rFonts ").and_then(|k| value(&lvl[k..], "w:rFonts", "w:ascii")).unwrap_or_default();
    typeset::symbol_marks(&value(lvl, "w:lvlText", "w:val").unwrap_or_default(), &face)
}

/// The left indent and that of the first line of a level (`w:lvl/w:pPr/w:ind`), in twips
fn ind_of(lvl: &str) -> Option<(i32, i32)> {
    if !lvl.contains("<w:ind ") {
        return None;
    }
    let twips = |key| value(lvl, "w:ind", key).and_then(|v| v.parse::<f32>().ok()).map(|v| v as i32);
    let left = twips("w:left").or_else(|| twips("w:start")).unwrap_or(0);
    let first = twips("w:hanging").map(|v| -v).or_else(|| twips("w:firstLine")).unwrap_or(0);
    Some((left, first))
}

/// The colour, the size and the place of the mark of a level
fn look_of(lvl: &str) -> MarkLook {
    let rpr = lvl.find("<w:rPr>").map_or("", |i| &lvl[i..]);
    MarkLook {
        color: value(rpr, "w:color", "w:val").filter(|v| !v.is_empty() && v != "auto"),
        size_pt: number::<f32>(rpr, "w:sz").map(|h| h / 2.0),
        jc: match value(lvl, "w:lvlJc", "w:val").as_deref() {
            Some("right" | "end") => 1.0,
            Some("center") => 0.5,
            _ => 0.0,
        },
    }
}

/// Without `w:numFmt` the numbers are decimal (17.9.17)
fn format_of(lvl: &str) -> String {
    value(lvl, "w:numFmt", "w:val").unwrap_or_else(|| "decimal".into())
}

/// **The indents of each level** (`w:lvl/w:pPr/w:ind`): left, hanging (negative for a first line
/// indent), and whether no tab stands after the mark (`w:suff`, 17.9.28). A paragraph has them when
/// neither it nor its style states its own
pub(crate) fn num_indents(xml: &str) -> BTreeMap<(u32, u8), (i32, i32, bool)> {
    let mut out = BTreeMap::new();
    for n in nums(xml) {
        for (k, l) in n.levels {
            let Some((left, first)) = ind_of(l) else { continue };
            let hang = -first;
            let no_tab = matches!(value(l, "w:suff", "w:val").as_deref(), Some("space" | "nothing"));
            out.insert((n.id, k), (left, hang, no_tab));
        }
    }
    out
}

/// **The mark of each level.** A level that shows none has an empty text
pub(crate) fn num_markers(xml: &str) -> Marks {
    let mut out = BTreeMap::new();
    for n in nums(xml) {
        for (k, l) in &n.levels {
            let fmt = format_of(l);
            let look = look_of(l);
            out.insert((n.id, *k), (text_of(l), fmt != "bullet", look, ListNumFmt::of(&fmt)));
        }
        // A list of ours that came from the gallery (`preset_abstract_xml` of the writer)
        if let Some(p) = n.name.as_deref().and_then(|v| v.strip_prefix("aiseed-preset-")) {
            out.insert((n.id, PRESET_KEY), (p.to_string(), false, MarkLook::default(), ListNumFmt::Decimal));
        }
    }
    out
}

/// **How the lists count** ([`typeset::ListCounts`])
pub(crate) fn list_defs(xml: &str) -> BTreeMap<u32, ListDef> {
    nums(xml)
        .into_iter()
        .map(|n| {
            let mut d = ListDef { shared: n.shared, ..Default::default() };
            for (k, l) in n.levels {
                let (fmt, look) = (format_of(l), look_of(l));
                d.levels[k as usize] = ListLevelDef {
                    start: number(l, "w:start").unwrap_or(0),
                    fmt: ListNumFmt::of(&fmt),
                    bullet: fmt == "bullet",
                    text: text_of(l),
                    restart: number(l, "w:lvlRestart"),
                    legal: on(l, "w:isLgl"),
                    start_override: None,
                    suff: match value(l, "w:suff", "w:val").as_deref() {
                        Some("space") => Suff::Space,
                        Some("nothing") => Suff::Nothing,
                        _ => Suff::Tab,
                    },
                    ind: ind_of(l),
                    color: look.color,
                    size_pt: look.size_pt,
                    jc: look.jc,
                };
            }
            for (k, v) in n.starts {
                d.levels[k as usize].start_override = Some(v);
            }
            (n.id, d)
        })
        .collect()
}

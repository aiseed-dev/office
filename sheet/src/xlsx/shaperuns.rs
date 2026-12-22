//! The paragraphs and runs of a shape's text read from a drawing (ECMA-376 21.1.2.2.6 `a:p`,
//! 21.1.2.2.7 `a:pPr`, 21.1.2.3.8 `a:r`, 21.1.2.3.9 `a:rPr`).
//!
//! The reader collects every paragraph and run as the file says it (a property the file does not
//! name stays None). `resolve` then takes the look of the longest run and the first paragraph as the
//! look of the whole shape (`TextFmt`) and keeps in each run only what differs from it.

use book::{HAlign, RichRun, RunPosition, ShapePara, TextFmt};
use quick_xml::events::BytesStart;

use super::read::attr;

#[derive(Debug, Clone, Default)]
pub(super) struct RawRun {
    pub text: String,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub size_pt: Option<f32>,
    pub color: Option<String>,
    pub font: Option<String>,
    pub font_ea: bool,
    pub baseline: Option<i32>,
    /// The `a:fld` element as the file wrote it, when the run is a field
    pub field: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct RawPara {
    pub align: Option<HAlign>,
    pub bullet: Option<Option<bool>>,
    pub runs: Vec<RawRun>,
}

fn flag(e: &BytesStart, k: &str) -> Option<bool> {
    attr(e, k).map(|v| v == "1" || v == "true")
}

/// `a:pPr` and the bullet elements
pub(super) fn para_attr(e: &BytesStart, p: &mut RawPara) {
    match super::read::local(e.name().as_ref()) {
        b"pPr" => {
            p.align = Some(match attr(e, "algn").as_deref() {
                Some("ctr") => HAlign::Center,
                Some("r") => HAlign::Right,
                Some("just") => HAlign::Justify,
                _ => HAlign::General,
            });
        }
        b"buChar" => p.bullet = Some(Some(false)),
        b"buAutoNum" => p.bullet = Some(Some(true)),
        b"buNone" => p.bullet = Some(None),
        _ => {}
    }
}

/// `a:rPr`
pub(super) fn run_attr(e: &BytesStart, r: &mut RawRun) {
    r.bold = flag(e, "b");
    r.italic = flag(e, "i");
    r.underline = attr(e, "u").map(|v| v != "none");
    r.strike = attr(e, "strike").map(|v| v != "noStrike");
    r.size_pt = attr(e, "sz").and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100.0);
    r.baseline = attr(e, "baseline").and_then(|v| v.parse().ok());
}

/// The look of a run with the file's own base under it
fn first_look(base: &TextFmt, r: &RawRun) -> TextFmt {
    let mut t = base.clone();
    t.bold = r.bold.unwrap_or(false);
    t.strike = r.strike.unwrap_or(false);
    if r.size_pt.is_some() {
        t.size_pt = r.size_pt.filter(|v| (*v - 11.0).abs() > 0.01);
    }
    if let Some(c) = &r.color {
        t.color = Some(c.clone());
    }
    if let Some(f) = &r.font {
        t.font = Some(f.clone());
    }
    let b = r.baseline.unwrap_or(0);
    t.sup = b > 0;
    t.sub = b < 0;
    t
}

/// Puts the runs read together. `tf` holds the format the file's style gave before the first run;
/// it becomes the format of the whole text. Returns the paragraphs when a run or paragraph differs
/// from it, and None when the text is plain.
pub(super) fn resolve(tf: &mut TextFmt, raw: Vec<RawPara>) -> Option<Vec<ShapePara>> {
    // The look of the whole: for each property the value most letters have (the first of equals),
    // so that a word in bold is an exception and not the rule. A colour or a typeface is the whole's
    // only when every run has it, since a run cannot go back to "none" once the whole has one
    let looks: Vec<(usize, TextFmt)> = raw
        .iter()
        .flat_map(|p| p.runs.iter())
        .map(|r| (r.text.chars().count().max(1), first_look(tf, r)))
        .collect();
    if looks.is_empty() {
        return None;
    }
    fn pick<T: PartialEq + Clone>(looks: &[(usize, TextFmt)], f: impl Fn(&TextFmt) -> T) -> T {
        let mut best: Option<(usize, T)> = None;
        for (_, l) in looks {
            let v = f(l);
            let w: usize = looks.iter().filter(|(_, m)| f(m) == v).map(|(n, _)| *n).sum();
            if best.as_ref().is_none_or(|(bw, _)| w > *bw) {
                best = Some((w, v));
            }
        }
        best.unwrap().1
    }
    let mut whole = tf.clone();
    whole.bold = pick(&looks, |l| l.bold);
    whole.strike = pick(&looks, |l| l.strike);
    whole.size_pt = pick(&looks, |l| l.size_pt.map(|v| (v * 100.0).round() as i32)).map(|v| v as f32 / 100.0);
    let sp = pick(&looks, |l| (l.sup, l.sub));
    (whole.sup, whole.sub) = sp;
    if looks.iter().all(|(_, l)| l.color == looks[0].1.color) {
        whole.color = looks[0].1.color.clone();
    }
    if looks.iter().all(|(_, l)| l.font == looks[0].1.font) {
        whole.font = looks[0].1.font.clone();
    }
    let first_align = raw.first().and_then(|p| p.align).unwrap_or(tf.align);
    let first_bullet = raw.first().and_then(|p| p.bullet).unwrap_or(tf.bullet);
    let mut out: Vec<ShapePara> = Vec::new();
    for p in &raw {
        let mut sp = ShapePara::default();
        if let Some(a) = p.align {
            if a != first_align {
                sp.align = Some(a);
            }
        }
        if let Some(b) = p.bullet {
            if b != first_bullet {
                sp.bullet = Some(b);
            }
        }
        for r in &p.runs {
            let l = first_look(tf, r);
            let mut rr = RichRun { text: r.text.clone(), ..Default::default() };
            if l.bold != whole.bold {
                rr.bold = Some(l.bold);
            }
            if r.italic == Some(true) {
                rr.italic = Some(true);
            }
            if r.underline == Some(true) {
                rr.underline = Some(true);
            }
            if l.strike != whole.strike {
                rr.strike = Some(l.strike);
            }
            if l.size_pt != whole.size_pt {
                rr.size_pt = Some(l.size_pt.unwrap_or(11.0));
            }
            if l.color != whole.color {
                rr.color = l.color.clone();
            }
            if l.font != whole.font {
                rr.font = l.font.clone();
            }
            if (l.sup, l.sub) != (whole.sup, whole.sub) {
                rr.vert = Some(if l.sup {
                    RunPosition::Superscript
                } else if l.sub {
                    RunPosition::Subscript
                } else {
                    RunPosition::Baseline
                });
            }
            if let Some(xml) = &r.field {
                let at = sp.runs.iter().map(|x| x.text.len()).sum();
                sp.fields.push(book::ParaField { at, len: r.text.len(), xml: xml.clone() });
            }
            // Two runs of the same look are one run
            match sp.runs.last_mut() {
                Some(prev) if RichRun { text: String::new(), ..prev.clone() } == RichRun { text: String::new(), ..rr.clone() } => {
                    prev.text.push_str(&rr.text)
                }
                _ => sp.runs.push(rr),
            }
        }
        out.push(sp);
    }
    *tf = whole;
    tf.align = first_align;
    tf.bullet = first_bullet;
    let plain = out.iter().all(|p| {
        p.align.is_none() && p.bullet.is_none() && p.fields.is_empty() && p.runs.iter().all(|r| RichRun { text: String::new(), ..r.clone() } == RichRun::default())
    });
    (!plain).then_some(out)
}

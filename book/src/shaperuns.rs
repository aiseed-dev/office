//! The text of a shape or text box as paragraphs with runs (ECMA-376 20.5.2.33 `xdr:txBody`,
//! 21.1.2.2.6 `a:p`, 21.1.2.2.7 `a:pPr`, 21.1.2.3.8 `a:r`, 21.1.2.3.9 `a:rPr`).
//!
//! `SheetShape::text` stays the plain text (one line for each paragraph) and `text_fmt` the
//! format of the whole text, so whatever reads or sets those goes on working. `paras` holds
//! what differs inside the text: a run that names a property has it, one that does not follows
//! `text_fmt`. A list of paragraphs that no longer spells `text` is ignored, as the runs of a
//! cell are.

use crate::{HAlign, RichRun, SheetShape, TextFmt};

/// One paragraph of the text of a shape
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShapePara {
    pub runs: Vec<RichRun>,
    /// `a:pPr@algn`; None follows the shape's `text_fmt.align`
    pub align: Option<HAlign>,
    /// The bullet of the paragraph (`a:buChar` false, `a:buAutoNum` true, `a:buNone` Some(None));
    /// None follows the shape's `text_fmt.bullet`
    pub bullet: Option<Option<bool>>,
    /// Fields (`a:fld`) inside the paragraph, by place in its text, sorted. The text of the
    /// runs holds the value the field showed when the file was written; the field itself is
    /// kept as the file wrote it and is one unit when the text is edited
    pub fields: Vec<ParaField>,
}

/// A field of a paragraph (ECMA-376 21.1.2.2.4 `a:fld`)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParaField {
    /// Where its text starts in the text of the paragraph, and how many bytes it has
    pub at: usize,
    pub len: usize,
    /// The element as the file wrote it
    pub xml: String,
}

/// The line break inside a paragraph (`a:br`, 21.1.2.2.1) as a character of the text
pub const LINE_BREAK: char = '\u{b}';

impl ShapePara {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// What a run looks like after the shape's format and the run's own values are put together
#[derive(Debug, Clone, PartialEq)]
pub struct RunLook {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub size_pt: f32,
    pub color: Option<String>,
    pub font: Option<String>,
    pub sup: bool,
    pub sub: bool,
}

impl RunLook {
    /// The size the letters are drawn at, and how far above the line they stand, both in pt: a
    /// raised or lowered run is smaller
    pub fn drawn(&self) -> (f32, f32) {
        use crate::RunPosition::*;
        let (k, rise) = (if self.sup { Superscript } else if self.sub { Subscript } else { Baseline }).size_and_rise();
        (self.size_pt * k, self.size_pt * rise)
    }

    pub fn of(tf: &TextFmt, r: &RichRun) -> RunLook {
        use crate::RunPosition::*;
        let (sup, sub) = match r.vert {
            Some(Superscript) => (true, false),
            Some(Subscript) => (false, true),
            Some(Baseline) => (false, false),
            None => (tf.sup, tf.sub),
        };
        RunLook {
            bold: r.bold.unwrap_or(tf.bold),
            italic: r.italic.unwrap_or(false),
            underline: r.underline.unwrap_or(false),
            strike: r.strike.unwrap_or(tf.strike),
            size_pt: r.size_pt.or(tf.size_pt).unwrap_or(11.0),
            color: r.color.clone().or_else(|| tf.color.clone()),
            font: r.font.clone().or_else(|| tf.font.clone()),
            sup,
            sub,
        }
    }
}

/// The text cut into paragraphs with no run of its own look
pub fn plain_paras(text: &str) -> Vec<ShapePara> {
    text.split('\n')
        .map(|l| ShapePara {
            runs: if l.is_empty() { Vec::new() } else { vec![RichRun { text: l.to_string(), ..Default::default() }] },
            ..Default::default()
        })
        .collect()
}

/// The text the paragraphs spell, one line for each
pub fn paras_text(p: &[ShapePara]) -> String {
    p.iter().map(ShapePara::text).collect::<Vec<_>>().join("\n")
}

impl SheetShape {
    /// The paragraphs of the text, when they spell `text`; None for a shape with no text or
    /// whose paragraphs are out of step with it
    pub fn rich(&self) -> Option<&[ShapePara]> {
        let (p, t) = (self.paras.as_deref()?, self.text.as_deref()?);
        (paras_text(p) == t).then_some(p)
    }

    /// The paragraphs to draw or to edit: the ones held, or the plain text cut into lines
    pub fn paras_or_plain(&self) -> Vec<ShapePara> {
        match self.rich() {
            Some(p) => p.to_vec(),
            None => plain_paras(self.text.as_deref().unwrap_or("")),
        }
    }

    /// Sets the text from paragraphs. `text` follows them; a list with nothing that differs from
    /// the whole shape's format is not kept.
    pub fn set_paras(&mut self, paras: Vec<ShapePara>) {
        let text = paras_text(&paras);
        let plain = paras.iter().all(|p| {
            p.align.is_none()
                && p.bullet.is_none()
                && p.fields.is_empty()
                && p.runs.iter().all(|r| RichRun { text: String::new(), ..r.clone() } == RichRun::default())
        });
        self.text = (!text.is_empty()).then_some(text);
        self.paras = (!plain && self.text.is_some()).then_some(paras);
    }

    /// Where a paragraph ends up on the page: its alignment and bullet with the shape's behind them
    pub fn para_look(&self, p: &ShapePara) -> (HAlign, Option<bool>) {
        (p.align.unwrap_or(self.text_fmt.align), p.bullet.unwrap_or(self.text_fmt.bullet))
    }
}

// ---- A single string for the paragraphs (the adoc table of a shape) ----

fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if matches!(c, '%' | '|' | ';' | ',' | '=' | '\n' | '\u{1e}') {
            o.push_str(&format!("%{:02X}", c as u32));
        } else {
            o.push(c);
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 3 <= b.len() && s.is_char_boundary(i + 1) && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn align_name(a: HAlign) -> &'static str {
    match a {
        HAlign::Left => "left",
        HAlign::Center => "center",
        HAlign::Right => "right",
        HAlign::Justify => "justify",
        _ => "general",
    }
}

/// `left;1|b=1,sz=12,c=FF0000:text|:more` for each paragraph, joined with a newline marker. Only
/// meant to be read back by [`decode_paras`].
pub fn encode_paras(p: &[ShapePara]) -> String {
    p.iter()
        .map(|para| {
            let mut head = String::new();
            if let Some(a) = para.align {
                head.push_str(&format!("a={}", align_name(a)));
            }
            if let Some(b) = para.bullet {
                let v = match b {
                    Some(true) => "1",
                    Some(false) => "0",
                    None => "n",
                };
                head.push_str(&format!("{}u={v}", if head.is_empty() { "" } else { "," }));
            }
            let runs: Vec<String> = para
                .runs
                .iter()
                .map(|r| {
                    let mut f: Vec<String> = Vec::new();
                    for (k, v) in [("b", r.bold), ("i", r.italic), ("u", r.underline), ("s", r.strike)] {
                        if let Some(v) = v {
                            f.push(format!("{k}={}", v as u8));
                        }
                    }
                    if let Some(v) = r.size_pt {
                        f.push(format!("sz={v}"));
                    }
                    if let Some(v) = &r.color {
                        f.push(format!("c={v}"));
                    }
                    if let Some(v) = &r.font {
                        f.push(format!("f={}", esc(v)));
                    }
                    match r.vert {
                        Some(crate::RunPosition::Superscript) => f.push("v=sup".into()),
                        Some(crate::RunPosition::Subscript) => f.push("v=sub".into()),
                        Some(crate::RunPosition::Baseline) => f.push("v=base".into()),
                        None => {}
                    }
                    format!("{}:{}", f.join(","), esc(&r.text))
                })
                .collect();
            let fields: Vec<String> =
                para.fields.iter().map(|f| format!("{},{},{}", f.at, f.len, esc(&f.xml))).collect();
            if fields.is_empty() {
                format!("{head};{}", runs.join("|"))
            } else {
                format!("{head};{}\u{1d}{}", runs.join("|"), fields.join("|"))
            }
        })
        .collect::<Vec<_>>()
        .join("\u{1e}")
}

/// The reverse of [`encode_paras`]; None for text that is not one
pub fn decode_paras(s: &str) -> Option<Vec<ShapePara>> {
    let mut out = Vec::new();
    for para in s.split('\u{1e}') {
        let (head, runs) = para.split_once(';')?;
        let (runs, fields) = runs.split_once('\u{1d}').unwrap_or((runs, ""));
        let mut p = ShapePara::default();
        for f in fields.split('|').filter(|x| !x.is_empty()) {
            let mut it = f.splitn(3, ',');
            let (at, len, xml) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?);
            p.fields.push(ParaField { at, len, xml: unesc(xml) });
        }
        for kv in head.split(',').filter(|x| !x.is_empty()) {
            let (k, v) = kv.split_once('=')?;
            match k {
                "a" => {
                    p.align = Some(match v {
                        "left" => HAlign::Left,
                        "center" => HAlign::Center,
                        "right" => HAlign::Right,
                        "justify" => HAlign::Justify,
                        _ => HAlign::General,
                    })
                }
                "u" => p.bullet = Some(match v { "1" => Some(true), "0" => Some(false), _ => None }),
                _ => {}
            }
        }
        for run in runs.split('|').filter(|x| !x.is_empty()) {
            let (f, t) = run.split_once(':')?;
            let mut r = RichRun { text: unesc(t), ..Default::default() };
            for kv in f.split(',').filter(|x| !x.is_empty()) {
                let (k, v) = kv.split_once('=')?;
                match k {
                    "b" => r.bold = Some(v == "1"),
                    "i" => r.italic = Some(v == "1"),
                    "u" => r.underline = Some(v == "1"),
                    "s" => r.strike = Some(v == "1"),
                    "sz" => r.size_pt = v.parse().ok(),
                    "c" => r.color = Some(v.to_string()),
                    "f" => r.font = Some(unesc(v)),
                    "v" => {
                        r.vert = Some(match v {
                            "sup" => crate::RunPosition::Superscript,
                            "sub" => crate::RunPosition::Subscript,
                            _ => crate::RunPosition::Baseline,
                        })
                    }
                    _ => {}
                }
            }
            p.runs.push(r);
        }
        out.push(p);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_survive_the_string_form() {
        let p = vec![
            ShapePara {
                runs: vec![
                    RichRun { text: "a,b|c=d%".into(), bold: Some(true), color: Some("FF0000".into()), ..Default::default() },
                    RichRun { text: "あ".into(), italic: Some(true), size_pt: Some(14.5), font: Some("MS Mincho".into()), ..Default::default() },
                ],
                align: Some(HAlign::Center),
                bullet: Some(None),
                fields: vec![ParaField { at: 1, len: 2, xml: "<a:fld id=\"{1}\" type=\"x\"><a:t>ab</a:t></a:fld>".into() }],
            },
            ShapePara::default(),
        ];
        assert_eq!(decode_paras(&encode_paras(&p)), Some(p));
    }

    #[test]
    fn paragraphs_out_of_step_with_the_text_are_ignored() {
        let mut sp = SheetShape { text: Some("ab\ncd".into()), ..Default::default() };
        sp.set_paras(vec![
            ShapePara { runs: vec![RichRun { text: "ab".into(), bold: Some(true), ..Default::default() }], ..Default::default() },
            ShapePara { runs: vec![RichRun { text: "cd".into(), ..Default::default() }], ..Default::default() },
        ]);
        assert!(sp.rich().is_some());
        sp.text = Some("xy\ncd".into());
        assert!(sp.rich().is_none());
        assert_eq!(sp.paras_or_plain().len(), 2);
    }
}

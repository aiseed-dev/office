//! **文書をブロックの番号で読み書きする。**
//!
//! エージェント・Python・MCP の3つの入り口が同じ言葉で文書を触るための
//! 語彙です(docs/design/agent.ja.adoc「writer にも同じパネル」。2026-09-04)。
//! 本文の丸ごとではなく、`Document.blocks` の添字で範囲を指し、中身は
//! AsciiDoc の字で受け渡します。長い文書でも、触る所だけ読めば済みます。
//!
//! 読んだ時の字には**照合の字**(短いハッシュ)を付けます。書き替えの時に
//! それを添えれば、読んだ後に文書が変わっていた時に断れます(表のセルの
//! 控えと同じ考え)。

use crate::{adoc, Block, Document, ParaStyle};
use std::hash::{DefaultHasher, Hash, Hasher};

/// 見出しの1行(文書の地図)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// ブロックの番号(`Document.blocks` の添字)
    pub index: usize,
    /// 題は 0、`== 見出し` は 1、`=== ` は 2 …
    pub level: u8,
    pub text: String,
}

/// 読んだブロック1つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub index: usize,
    /// 照合の字(8桁の16進)。書き替えの時に添える
    pub stamp: String,
    /// そのブロックの AsciiDoc の字(末尾は改行1つ)
    pub adoc: String,
}

/// 見出しの一覧。長い文書はまずこれで地図を見る
pub fn outline(doc: &Document) -> Vec<Heading> {
    doc.blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b {
            Block::Para(p) => {
                let level = match p.style {
                    ParaStyle::Title => 0,
                    ParaStyle::Heading(n) => n,
                    _ => return None,
                };
                Some(Heading { index: i, level, text: para_text(p) })
            }
            Block::Table(_) => None,
        })
        .collect()
}

/// ブロックの字(印なし)。段落は run の字、表はセルの字を空白と改行で繋ぐ
pub fn text_of(block: &Block) -> String {
    match block {
        Block::Para(p) => para_text(p),
        Block::Table(t) => t
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|c| c.paragraphs.iter().map(para_text).collect::<Vec<_>>().join(" "))
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn para_text(p: &crate::Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// 範囲(両端を含む)のブロックを AsciiDoc の字で書く。頭(題名や属性)は書かない
pub fn write_range(doc: &Document, from: usize, to: usize) -> Result<String, String> {
    check_range(doc, from, to)?;
    // 頭を空にした写しに、その範囲だけを入れて書く。書き方は文書全体と同じ
    // 関数なので、表の控えや節の用紙もそのまま効く
    let mut part = doc.clone();
    part.blocks = doc.blocks[from..=to].to_vec();
    part.attrs.clear();
    part.template = None;
    part.props.title.clear();
    Ok(adoc::write(&part))
}

/// 範囲(両端を含む)のブロックを1つずつ読む。番号と照合の字つき
pub fn read(doc: &Document, from: usize, to: usize) -> Result<Vec<Read>, String> {
    check_range(doc, from, to)?;
    (from..=to)
        .map(|i| {
            let adoc = write_range(doc, i, i)?;
            Ok(Read { index: i, stamp: stamp(&adoc), adoc })
        })
        .collect()
}

/// 照合の字。同じ字なら同じ8桁
pub fn stamp(adoc: &str) -> String {
    let mut h = DefaultHasher::new();
    adoc.hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}

/// AsciiDoc の断片をブロックの並びに読む。頭の属性(`:名前: 値`)は断片には
/// 書けない(文書の頭に属する物なので)
pub fn parse_fragment(src: &str) -> Result<Vec<Block>, String> {
    let (d, _notes) = adoc::parse_full(src)?;
    if !d.attrs.is_empty() {
        return Err("断片に属性の行(:名前: 値)は書けません。文書の頭の物です".into());
    }
    Ok(d.blocks)
}

/// 範囲(両端を含む)を断片で書き替える。`expect` に読んだ時の照合の字を渡すと、
/// その間に文書が変わっていたら断る。返りは入れたブロックの数
pub fn replace(
    doc: &mut Document,
    from: usize,
    to: usize,
    src: &str,
    expect: Option<&[String]>,
) -> Result<usize, String> {
    check_range(doc, from, to)?;
    check_stamps(doc, from, to, expect)?;
    let new = parse_fragment(src)?;
    let n = new.len();
    doc.splice_blocks(from..to + 1, new);
    Ok(n)
}

/// `at` の前に断片を差し込む。`at` がブロックの数と同じなら末尾に足す
pub fn insert(doc: &mut Document, at: usize, src: &str) -> Result<usize, String> {
    if at > doc.blocks.len() {
        return Err(format!("at={at} は範囲の外です(ブロックは {} 個。末尾に足すなら {})", doc.blocks.len(), doc.blocks.len()));
    }
    let new = parse_fragment(src)?;
    let n = new.len();
    doc.splice_blocks(at..at, new);
    Ok(n)
}

/// 範囲(両端を含む)を消す。返りは消した数
pub fn delete(doc: &mut Document, from: usize, to: usize, expect: Option<&[String]>) -> Result<usize, String> {
    check_range(doc, from, to)?;
    check_stamps(doc, from, to, expect)?;
    doc.splice_blocks(from..to + 1, Vec::new());
    Ok(to - from + 1)
}

/// 字を含むブロックを探す。返りは番号と、その字の周り(前後 20 字)
pub fn find(doc: &Document, needle: &str) -> Vec<(usize, String)> {
    if needle.is_empty() {
        return Vec::new();
    }
    doc.blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            let t = text_of(b);
            let at = t.find(needle)?;
            let chars: Vec<char> = t.chars().collect();
            let pos = t[..at].chars().count();
            let s = pos.saturating_sub(20);
            let e = (pos + needle.chars().count() + 20).min(chars.len());
            Some((i, chars[s..e].iter().collect()))
        })
        .collect()
}

fn check_range(doc: &Document, from: usize, to: usize) -> Result<(), String> {
    let n = doc.blocks.len();
    if n == 0 {
        return Err("文書にブロックがありません".into());
    }
    if from > to {
        return Err(format!("from={from} が to={to} より後です"));
    }
    if to >= n {
        return Err(format!("to={to} は範囲の外です(ブロックは 0〜{})", n - 1));
    }
    Ok(())
}

fn check_stamps(doc: &Document, from: usize, to: usize, expect: Option<&[String]>) -> Result<(), String> {
    let Some(expect) = expect else { return Ok(()) };
    if expect.len() != to - from + 1 {
        return Err(format!("照合の字が {} 個ですが、範囲は {} 個です", expect.len(), to - from + 1));
    }
    for (k, i) in (from..=to).enumerate() {
        let now = stamp(&write_range(doc, i, i)?);
        if now != expect[k] {
            return Err(format!("ブロック {i} は読んだ後に変わっています。読み直してください"));
        }
    }
    Ok(())
}

// ----------------------------------------------------------------------
// The look of a block that AsciiDoc cannot say
// ----------------------------------------------------------------------

/// The names `format` takes. Bold, italic, underline, strike-through and highlight are
/// in the AsciiDoc of a block already; they are here too so that one call can give a block
/// its whole look, as the Home tab does.
pub const FORMAT_KEYS: [&str; 12] = [
    "bold", "italic", "underline", "strike", "highlight", "color", "font", "size", "align", "line_spacing", "space_before",
    "space_after",
];

fn align_word(a: crate::Align) -> &'static str {
    match a {
        crate::Align::Left => "left",
        crate::Align::Center => "center",
        crate::Align::Right => "right",
        crate::Align::Justify => "justify",
        crate::Align::Distribute => "distribute",
    }
}

/// Give the blocks `from..=to` a look: every run of every paragraph (the cells of a table
/// too) and the paragraphs themselves. `props` are `(name, value)` of [`FORMAT_KEYS`]; an
/// empty value takes the setting away (the look of the style or the document shows).
/// Returns the number of blocks formatted. Nothing changes when a name or a value is refused.
pub fn format(doc: &mut Document, from: usize, to: usize, props: &[(String, String)]) -> Result<usize, String> {
    check_range(doc, from, to)?;
    let num = |k: &str, v: &str, lo: f32, hi: f32| -> Result<f32, String> {
        v.trim().parse::<f32>().ok().filter(|x| (lo..=hi).contains(x)).ok_or_else(|| format!("{k} は {lo}〜{hi}: {v:?}"))
    };
    let tri = |k: &str, v: &str| -> Result<Option<bool>, String> {
        match v {
            "" => Ok(None),
            "true" | "True" | "1" => Ok(Some(true)),
            "false" | "False" | "0" => Ok(Some(false)),
            _ => Err(format!("{k} は True / False / None: {v:?}")),
        }
    };
    // Check everything first, then write
    enum Step {
        Tri(&'static str, Option<bool>),
        Highlight(Option<String>),
        Color(Option<String>),
        Font(Option<String>),
        Size(Option<f32>),
        Align(crate::Align),
        Line(f32),
        Before(f32),
        After(f32),
    }
    let mut steps = Vec::new();
    for (k, v) in props {
        steps.push(match k.as_str() {
            "bold" => Step::Tri("bold", tri(k, v)?),
            "italic" => Step::Tri("italic", tri(k, v)?),
            "underline" => Step::Tri("underline", tri(k, v)?),
            "strike" => Step::Tri("strike", tri(k, v)?),
            "highlight" => Step::Highlight((!v.is_empty()).then(|| v.clone())),
            "color" => {
                let c = v.trim_start_matches('#').to_ascii_uppercase();
                if !c.is_empty() && !(c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit())) {
                    return Err(format!("color は RRGGBB(例 FF0000): {v:?}"));
                }
                Step::Color((!c.is_empty()).then_some(c))
            }
            "font" => Step::Font((!v.is_empty()).then(|| v.clone())),
            "size" => Step::Size(if v.is_empty() { None } else { Some(num(k, v, 1.0, 400.0)?) }),
            "align" => Step::Align(match v.as_str() {
                "left" => crate::Align::Left,
                "center" => crate::Align::Center,
                "right" => crate::Align::Right,
                "justify" => crate::Align::Justify,
                "distribute" => crate::Align::Distribute,
                _ => return Err(format!("align は left / center / right / justify / distribute: {v:?}")),
            }),
            "line_spacing" => Step::Line(num(k, v, 0.5, 5.0)?),
            "space_before" => Step::Before(num(k, v, 0.0, 200.0)?),
            "space_after" => Step::After(num(k, v, 0.0, 200.0)?),
            _ => return Err(format!("{k:?} という書式はありません(使えるのは {})", FORMAT_KEYS.join(", "))),
        });
    }
    let apply = |p: &mut crate::Paragraph| {
        for s in &steps {
            match s {
                Step::Align(a) => {
                    p.align = *a;
                    p.align_explicit = true;
                }
                Step::Line(x) => p.line_spacing = *x,
                Step::Before(x) => p.space_before_pt = *x,
                Step::After(x) => p.space_after_pt = *x,
                _ => {
                    for r in &mut p.runs {
                        match s {
                            Step::Tri("bold", v) => {
                                r.fmt.bold = v.unwrap_or(false);
                                r.fmt.explicit.bold = v.is_some();
                            }
                            Step::Tri("italic", v) => {
                                r.fmt.italic = v.unwrap_or(false);
                                r.fmt.explicit.italic = v.is_some();
                            }
                            Step::Tri("underline", v) => {
                                r.fmt.underline = v.unwrap_or(false);
                                r.fmt.explicit.underline = v.is_some();
                            }
                            Step::Tri(_, v) => {
                                r.fmt.strike = v.unwrap_or(false);
                                r.fmt.explicit.strike = v.is_some();
                            }
                            Step::Highlight(h) => r.fmt.highlight = h.clone(),
                            Step::Color(c) => r.fmt.color = c.clone(),
                            Step::Font(f) => r.font = f.clone(),
                            Step::Size(z) => r.size_pt = *z,
                            _ => {}
                        }
                    }
                }
            }
        }
    };
    for b in &mut doc.blocks[from..=to] {
        match b {
            Block::Para(p) => apply(p),
            Block::Table(t) => t.for_each_paragraph_mut(&mut |p| apply(p)),
        }
    }
    Ok(to - from + 1)
}

/// The look of a paragraph block that the AsciiDoc of the block does not say, as
/// `(name, value)` of [`FORMAT_KEYS`]: the colour, the size and the face when every run
/// has the same, the alignment and the spacing. `mixed` is the runs' looks as they follow
/// one another when they are not all the same (a part of a paragraph in another colour):
/// `format` cannot give that.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    pub props: Vec<(&'static str, String)>,
    pub mixed: Option<Vec<(Option<String>, Option<f32>, Option<String>)>>,
}

/// The [`Look`] of block `i`; `None` for a table
pub fn look_of(doc: &Document, i: usize) -> Option<Look> {
    let Some(Block::Para(p)) = doc.blocks.get(i) else { return None };
    let mut look = Look::default();
    let mut seq: Vec<(Option<String>, Option<f32>, Option<String>)> = Vec::new();
    for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
        let one = (r.fmt.color.clone(), r.size_pt, r.font.clone());
        if seq.last() != Some(&one) {
            seq.push(one);
        }
    }
    if seq.len() == 1 {
        let (c, z, f) = &seq[0];
        if let Some(c) = c {
            look.props.push(("color", c.clone()));
        }
        if let Some(z) = z {
            look.props.push(("size", format!("{z}")));
        }
        if let Some(f) = f {
            look.props.push(("font", f.clone()));
        }
    } else if seq.len() > 1 {
        look.mixed = Some(seq);
    }
    if p.align_explicit || p.align != crate::Align::Left {
        look.props.push(("align", align_word(p.align).to_string()));
    }
    if p.line_spacing > 0.0 && p.line_spacing != 1.0 {
        look.props.push(("line_spacing", format!("{}", p.line_spacing)));
    }
    if p.space_before_pt != 0.0 {
        look.props.push(("space_before", format!("{}", p.space_before_pt)));
    }
    if p.space_after_pt != 0.0 {
        look.props.push(("space_after", format!("{}", p.space_after_pt)));
    }
    Some(look)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "= 報告\n\n== 概況\n\n受注は3件。\n見積は5件。\n\n|===\n|件名 |金額\n|外壁 |640,200\n|===\n\n== 予定\n\n8月に着手。\n";

    #[test]
    fn the_outline_lists_the_title_and_headings_with_their_index() {
        let d = adoc::parse(SRC).unwrap();
        let o = outline(&d);
        let got: Vec<(usize, u8, &str)> = o.iter().map(|h| (h.index, h.level, h.text.as_str())).collect();
        assert_eq!(got, vec![(0, 0, "報告"), (1, 1, "概況"), (4, 1, "予定")]);
    }

    #[test]
    fn reading_a_range_gives_each_block_as_asciidoc_with_a_stamp() {
        let d = adoc::parse(SRC).unwrap();
        let r = read(&d, 2, 3).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].adoc, "受注は3件。\n見積は5件。\n");
        assert_eq!(r[1].adoc, "|===\n|件名 |金額\n|外壁 |640,200\n|===\n");
        assert_eq!(r[0].stamp.len(), 8);
        assert_ne!(r[0].stamp, r[1].stamp);
        // 頭(題名)は範囲の字に入らない。題そのものを読めば `= ` で返る
        assert_eq!(read(&d, 0, 0).unwrap()[0].adoc, "= 報告\n");
        assert!(read(&d, 3, 9).is_err(), "範囲の外を断らない");
    }

    #[test]
    fn replacing_a_range_splices_the_fragment_and_the_whole_document_still_writes() {
        let mut d = adoc::parse(SRC).unwrap();
        let n = replace(&mut d, 2, 2, "受注は4件。\n\n* 外壁\n* 屋根\n", None).unwrap();
        assert_eq!(n, 3);
        let back = adoc::write(&d);
        assert_eq!(back, "= 報告\n\n== 概況\n\n受注は4件。\n\n* 外壁\n* 屋根\n\n|===\n|件名 |金額\n|外壁 |640,200\n|===\n\n== 予定\n\n8月に着手。\n");
    }

    #[test]
    fn a_stale_stamp_is_refused_and_a_fresh_one_passes() {
        let mut d = adoc::parse(SRC).unwrap();
        let st = read(&d, 2, 2).unwrap()[0].stamp.clone();
        replace(&mut d, 2, 2, "受注は4件。\n", None).unwrap();
        let e = replace(&mut d, 2, 2, "受注は5件。\n", Some(&[st])).unwrap_err();
        assert!(e.contains("変わっています"), "{e}");
        let st2 = read(&d, 2, 2).unwrap()[0].stamp.clone();
        replace(&mut d, 2, 2, "受注は5件。\n", Some(&[st2])).unwrap();
        assert_eq!(text_of(&d.blocks[2]), "受注は5件。");
    }

    #[test]
    fn insert_and_delete_move_the_neighbours() {
        let mut d = adoc::parse(SRC).unwrap();
        insert(&mut d, 5, "NOTE: 早めに。\n").unwrap();
        assert_eq!(outline(&d)[2].index, 4, "見出しの番号がずれた");
        assert_eq!(read(&d, 5, 5).unwrap()[0].adoc, "NOTE: 早めに。\n");
        let end = d.blocks.len();
        insert(&mut d, end, "終わり。\n").unwrap();
        assert_eq!(text_of(d.blocks.last().unwrap()), "終わり。");
        delete(&mut d, 1, 3, None).unwrap();
        assert_eq!(outline(&d).iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), vec!["報告", "予定"]);
        assert!(insert(&mut d, 99, "x\n").is_err());
    }

    #[test]
    fn a_fragment_may_not_carry_head_attributes() {
        let mut d = adoc::parse(SRC).unwrap();
        let e = replace(&mut d, 2, 2, ":author: 誰か\n本文。\n", None).unwrap_err();
        assert!(e.contains("属性"), "{e}");
    }

    #[test]
    fn find_returns_block_numbers_with_context() {
        let d = adoc::parse(SRC).unwrap();
        let hits = find(&d, "640,200");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, 3);
        assert!(hits[0].1.contains("外壁"));
        assert!(find(&d, "").is_empty());
        assert_eq!(find(&d, "件").len(), 2, "段落と表の両方に「件」がある");
    }
}

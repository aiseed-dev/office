//! **docx を読む。** 解釈できなかった要素は捨てずに `Report` へ。

use std::io::{Read, Seek};

use typeset::{Align, Block, Cellbox, CharFormat, Comment, Document, ListKind, ParaStyle,
              Paragraph, RefField, Run, Stroke, Table, VMerge, PAGES_MARK, PAGE_MARK};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::write::*;

/// 読み書きで落ちた・触れなかったものの記録。
/// 「読めたつもり」を防ぐための帳簿。
#[derive(Debug, Default, Clone)]
pub struct Report {
    /// 未対応で無視した要素(w:tbl など)と回数
    pub unsupported: Vec<(String, usize)>,
    /// 段落数・ラン数
    pub paragraphs: usize,
    pub runs: usize,
    /// The parts that are not well-formed XML ([`read_damaged`] only; [`read`] refuses such a
    /// file). The document holds what could be read of them
    pub broken: Vec<String>,
    /// The package the document was read from, when it is not the bytes given: faulty parts
    /// mended, or UTF-16 parts converted (`book::package`). A save that carries parts over
    /// from the original takes them from here
    pub repaired: Option<Vec<u8>>,
}

impl Report {
    fn note(&mut self, name: &str) {
        if let Some(e) = self.unsupported.iter_mut().find(|(n, _)| n == name) {
            e.1 += 1;
        } else {
            self.unsupported.push((name.to_string(), 1));
        }
    }
    pub fn is_lossless(&self) -> bool {
        self.unsupported.is_empty()
    }
}

/// A language of `w:lang` (ST_Lang, ECMA-376 22.9.2.6) as a tag such as `ja-JP`: the language
/// in lower case, the country in upper case. `zxx` (no linguistic content) and an empty value
/// say nothing. A hexadecimal language code (`0411`) is turned into the tag it stands for
pub(crate) fn lang_tag(v: &str) -> Option<String> {
    let v = v.trim();
    if v.len() == 4 && v.chars().all(|c| c.is_ascii_hexdigit()) {
        let tag = match v.to_ascii_lowercase().as_str() {
            "0411" => "ja-JP",
            "0409" => "en-US",
            "0809" => "en-GB",
            "0412" => "ko-KR",
            "0804" => "zh-CN",
            "0404" => "zh-TW",
            _ => return None,
        };
        return Some(tag.to_string());
    }
    let (l, c) = match v.split_once('-') {
        Some((l, c)) => (l.to_ascii_lowercase(), Some(c.to_ascii_uppercase())),
        None => (v.to_ascii_lowercase(), None),
    };
    match (l.as_str(), c) {
        ("" | "zxx", _) => None,
        (l, Some(c)) => Some(format!("{l}-{c}")),
        (l, None) => Some(l.to_string()),
    }
}

/// `<w:b/>` は付ける、`<w:b w:val="0"/>` は付けない。
/// 有無だけで見ると「太字を解除した文書」を太字にしてしまう。
pub(super) fn on(e: &quick_xml::events::BytesStart) -> bool {
    // ST_OnOff (ECMA-376 22.9.2.7): true, false, on, off, 0, 1
    !matches!(attr(e, "val").as_deref(), Some("0") | Some("false") | Some("off") | Some("none"))
}

/// A boolean property written as an element in a block of XML text (a style):
/// `None` when the element is not there, else whether it is on. `tag` has its
/// prefix (`w:kinsoku`); an element whose name only starts with it (`w:bidi`
/// and `w:bidiVisual`) is not taken
fn flag_in(body: &str, tag: &str) -> Option<bool> {
    let t = format!("<{tag}");
    let mut at = 0;
    while let Some(n) = body[at..].find(&t) {
        let i = at + n;
        if matches!(body[i + t.len()..].chars().next(), Some(' ') | Some('/') | Some('>')) {
            let e = body[i..].find('>').map(|e| i + e).unwrap_or(body.len());
            let head = &body[i..e];
            let v = head.find("w:val=\"").and_then(|k| {
                let k = k + 7;
                head[k..].find('"').map(|q| &head[k..k + q])
            });
            return Some(!matches!(v, Some("0") | Some("false") | Some("off")));
        }
        at = i + t.len();
    }
    None
}

/// The paragraph flags of a block of XML text: the `w:pPr` of a style or of
/// `w:pPrDefault`
fn flags_in(body: &str) -> typeset::ParaFlags {
    typeset::ParaFlags {
        kinsoku: flag_in(body, "w:kinsoku"),
        word_wrap: flag_in(body, "w:wordWrap"),
        overflow_punct: flag_in(body, "w:overflowPunct"),
        top_line_punct: flag_in(body, "w:topLinePunct"),
        bidi: flag_in(body, "w:bidi"),
        text_dir: None,
        // Not read from styles: they are kept for the paragraphs that state them
        adjust_right_ind: None,
        suppress_hyphens: None,
        suppress_line_numbers: None,
        from_file: false,
        outline_own: false,
        text_align: None,
    }
}

/// **Paragraph flags and run properties that come in the same way from a
/// start tag and from an empty tag**, kept out of the two copies of the
/// reader's `match`: `w:kinsoku` 17.3.1.16, `w:wordWrap` 17.3.1.45,
/// `w:overflowPunct` 17.3.1.21, `w:topLinePunct` 17.3.1.43, `w:bidi` 17.3.1.6
/// of a paragraph; `w:rtl` 17.3.2.30, `w:fitText` 17.3.2.14 and
/// `w:eastAsianLayout` 17.3.2.10 of a run
fn para_run_extras(e: &BytesStart, name: &[u8], flags: &mut typeset::ParaFlags, fmt: &mut CharFormat,
                   in_ppr: bool, in_rpr: bool) {
    if in_ppr && !in_rpr {
        match name {
            b"kinsoku" => flags.kinsoku = Some(on(e)),
            b"wordWrap" => flags.word_wrap = Some(on(e)),
            b"overflowPunct" => flags.overflow_punct = Some(on(e)),
            b"topLinePunct" => flags.top_line_punct = Some(on(e)),
            b"bidi" => flags.bidi = Some(on(e)),
            b"textDirection" => flags.text_dir = attr(e, "val").and_then(|v| typeset::TextDir::from_docx(&v)),
            b"adjustRightInd" => flags.adjust_right_ind = Some(on(e)),
            b"suppressAutoHyphens" => flags.suppress_hyphens = Some(on(e)),
            b"suppressLineNumbers" => flags.suppress_line_numbers = Some(on(e)),
            b"outlineLvl" => flags.outline_own = true,
            b"textAlignment" => flags.text_align = attr(e, "val").and_then(|v| typeset::TextAlign::from_docx(&v)),
            _ => {}
        }
    }
    if in_rpr {
        match name {
            b"rtl" => fmt.rtl = on(e),
            // The run's own shading (17.3.2.32); the paragraph mark's is kept with the mark
            b"shd" if !in_ppr => fmt.shd = Some(element_as_written(e).into()),
            // The complex script size and weight (17.3.2.39, 17.3.2.2, 17.3.2.17)
            b"szCs" => {
                if let Some(h) = attr(e, "val").and_then(|v| v.parse::<u32>().ok()) {
                    fmt.cs.get_or_insert_with(Default::default).size_half = Some(h);
                }
            }
            b"bCs" => fmt.cs.get_or_insert_with(Default::default).bold = Some(on(e)),
            b"iCs" => fmt.cs.get_or_insert_with(Default::default).italic = Some(on(e)),
            // The language of the run's Latin text (`w:lang w:val`, 17.3.2.20). American English
            // is kept too: it overrides the default language of the document or of a style
            b"lang" => {
                fmt.lang = attr(e, "val").and_then(|v| lang_tag(&v));
                // The East Asian and the complex script languages are not used by the layout;
                // they are written again as they were
                fmt.lang_kept = kept_attrs(e, &["val", "eastAsia", "bidi"], None);
            }
            b"fitText" => {
                // `w:val` is the width in twips; without it there is nothing to fit to
                if let Some(w) = attr(e, "val").and_then(|v| v.parse::<f32>().ok()) {
                    fmt.fit_text = Some(typeset::FitText {
                        width_twips: w.round() as i32,
                        id: attr(e, "id").and_then(|v| v.parse().ok()),
                    });
                }
            }
            b"eastAsianLayout" => {
                let onoff = |k: &str| attr(e, k).map(|v| !matches!(v.as_str(), "0" | "false" | "off" | "none"));
                fmt.east_asian = Some(typeset::EastAsianLayout {
                    id: attr(e, "id").and_then(|v| v.parse().ok()),
                    // The attribute values of ST_OnOff; an unknown word such as
                    // `lines` that a file may carry counts as on
                    combine: onoff("combine"),
                    combine_brackets: attr(e, "combineBrackets"),
                    vert: onoff("vert"),
                    vert_compress: onoff("vertCompress"),
                });
            }
            _ => {}
        }
    }
}

/// 属性の値が「入」か(`1` / `true` / `on`)
pub(super) fn on_str(v: &str) -> bool {
    matches!(v, "1" | "true" | "on")
}

pub(super) fn local(name: &[u8]) -> &[u8] {
    match name.iter().position(|b| *b == b':') {
        Some(i) => &name[i + 1..],
        None => name,
    }
}

pub(super) fn attr(e: &BytesStart, want: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        if local(a.key.as_ref()) == want.as_bytes() {
            // The value without its entities (`&amp;`): the writer puts them in again
            Some(unesc(&String::from_utf8_lossy(&a.value)))
        } else {
            None
        }
    })
}

/// The pen of a border element (CT_Border, ECMA-376 17.18.2): `w:val`, `w:sz`,
/// `w:space` and `w:color`
pub(super) fn border_pen(e: &BytesStart) -> Option<typeset::BorderPen> {
    typeset::BorderPen::parse_theme(
        &attr(e, "val")?, attr(e, "sz").as_deref(), attr(e, "space").as_deref(), attr(e, "color").as_deref(),
        attr(e, "themeColor").as_deref(), attr(e, "themeTint").as_deref(), attr(e, "themeShade").as_deref())
}

/// The same for a block of XML text, from the start of the element to the `>`
fn border_pen_in(seg: &str) -> Option<typeset::BorderPen> {
    let get = |k: &str| {
        let pat = format!("{k}=\"");
        seg.find(&pat).and_then(|i| {
            let s = i + pat.len();
            seg[s..].find('"').map(|e| seg[s..s + e].to_string())
        })
    };
    typeset::BorderPen::parse_theme(
        &get("w:val")?, get("w:sz").as_deref(), get("w:space").as_deref(), get("w:color").as_deref(),
        get("w:themeColor").as_deref(), get("w:themeTint").as_deref(), get("w:themeShade").as_deref())
}

// ---------- 読む ----------

/// **A part's pictures are named by that part's own relationships.**
///
/// `r:embed` and `r:id` are relationship ids resolved against the part that
/// holds them (ECMA-376 Part 2, 9.3), so `word/header11.xml` looks its
/// picture up in `word/_rels/header11.xml.rels`. We looked every id up in
/// the document's relationships, where the same `rId1` names something
/// else, and the full-page background of Word's ATS resume template was
/// dropped (2026-09-21).
///
/// The document's map stays as the fallback for a part with no
/// relationships of its own.
fn part_media<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    part: &str,
    moto: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
) -> std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>> {
    let mut out = moto.clone();
    let (dir, name) = part.rsplit_once('/').unwrap_or(("", part));
    let rels_path = if dir.is_empty() {
        format!("_rels/{name}.rels")
    } else {
        format!("{dir}/_rels/{name}.rels")
    };
    let mut rels = String::new();
    match zip.by_name(&rels_path) {
        Ok(mut f) => {
            let _ = f.read_to_string(&mut rels);
        }
        Err(_) => return out,
    }
    let mut mato: Vec<(String, String)> = Vec::new();
    for r in rels.split("<Relationship").skip(1) {
        let r = &r[..r.find('>').unwrap_or(r.len())];
        let hiku = |k: &str| -> Option<String> {
            let i = r.find(k)? + k.len();
            let e = r[i..].find('"')? + i;
            Some(r[i..e].to_string())
        };
        let (Some(id), Some(t)) = (hiku("Id=\""), hiku("Target=\"")) else { continue };
        // absolute ("/word/media/image1.png") and relative ("media/image1.png")
        // both name the same part
        let rel = t.trim_start_matches('/');
        let rel = rel.strip_prefix("word/").unwrap_or(rel);
        if rel.starts_with("media/") {
            mato.push((id, format!("word/{rel}")));
        }
    }
    for (id, path) in mato {
        if let Ok(mut mf) = zip.by_name(&path) {
            let mut buf = Vec::new();
            if mf.read_to_end(&mut buf).is_ok() {
                out.insert(id, std::sync::Arc::new(buf));
            }
        }
    }
    out
}

/// The elements of tracked changes (ECMA-376 Part 1, 17.13.5 "Revisions";
/// `numberingChange` is in the Transitional schema, in `CT_NumPr` and
/// `CT_FldChar`). All of them are in the WordprocessingML namespace.
const REVISION_ELEMENTS: &[&[u8]] = &[
    b"ins", b"del", b"moveFrom", b"moveTo",
    b"moveFromRangeStart", b"moveFromRangeEnd", b"moveToRangeStart", b"moveToRangeEnd",
    b"cellIns", b"cellDel", b"cellMerge",
    b"customXmlInsRangeStart", b"customXmlInsRangeEnd",
    b"customXmlDelRangeStart", b"customXmlDelRangeEnd",
    b"customXmlMoveFromRangeStart", b"customXmlMoveFromRangeEnd",
    b"customXmlMoveToRangeStart", b"customXmlMoveToRangeEnd",
    b"pPrChange", b"rPrChange", b"sectPrChange", b"tblGridChange", b"tblPrChange",
    b"tblPrExChange", b"tcPrChange", b"trPrChange", b"numberingChange",
];

/// Whether one XML part holds an element of a tracked change. The element is
/// told by its namespace, not by its prefix.
pub fn xml_has_tracked_changes(xml: &str) -> bool {
    use quick_xml::name::ResolveResult;
    use quick_xml::reader::NsReader;
    const NS: [&[u8]; 2] = [
        b"http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        b"http://purl.oclc.org/ooxml/wordprocessingml/main",
    ];
    // Most parts have none: do not parse what cannot hold one
    if !REVISION_ELEMENTS.iter().any(|n| {
        let n = std::str::from_utf8(n).unwrap_or("");
        xml.contains(&format!(":{n}")) || xml.contains(&format!("<{n}"))
    }) {
        return false;
    }
    let mut r = NsReader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match r.read_resolved_event_into(&mut buf) {
            Ok((ResolveResult::Bound(ns), Event::Start(e) | Event::Empty(e))) => {
                if NS.contains(&ns.as_ref()) && REVISION_ELEMENTS.contains(&e.local_name().as_ref()) {
                    return true;
                }
            }
            Ok((_, Event::Eof)) | Err(_) => return false,
            _ => {}
        }
        buf.clear();
    }
}

/// Whether any part of the package that holds WordprocessingML has tracked
/// changes: the body, headers, footers, footnotes, endnotes, comments, the
/// numbering and the styles (2026-10-21). Parts are told by their place,
/// `word/*.xml`; a part in another namespace (a theme, a chart) is passed
/// over by [`xml_has_tracked_changes`].
fn package_has_tracked_changes<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> bool {
    let names: Vec<String> = zip
        .file_names()
        .filter(|n| n.starts_with("word/") && n.ends_with(".xml"))
        .map(str::to_string)
        .collect();
    for n in names {
        let mut xml = String::new();
        if let Ok(mut f) = zip.by_name(&n) {
            if f.read_to_string(&mut xml).is_err() {
                continue;
            }
        }
        if xml_has_tracked_changes(&xml) {
            return true;
        }
    }
    false
}

/// The attributes of a `w:tblpPr` (ECMA-376 17.4.57) as the file states them.
/// A value the schema does not know (ST_VAnchor, ST_HAnchor, ST_XAlign,
/// ST_YAlign) is taken as not stated.
fn float_pos_of(e: &BytesStart) -> typeset::FloatPos {
    let tw = |k: &str| attr(e, k).and_then(|v| v.trim().parse::<i32>().ok());
    let one_of = |k: &str, ok: &[&str]| attr(e, k).filter(|v| ok.contains(&v.as_str()));
    typeset::FloatPos {
        left_from_text: tw("leftFromText"),
        right_from_text: tw("rightFromText"),
        top_from_text: tw("topFromText"),
        bottom_from_text: tw("bottomFromText"),
        vert_anchor: one_of("vertAnchor", &["text", "margin", "page"]),
        horz_anchor: one_of("horzAnchor", &["text", "margin", "page"]),
        x_spec: one_of("tblpXSpec", &["left", "center", "right", "inside", "outside"]),
        x: tw("tblpX"),
        y_spec: one_of("tblpYSpec", &["inline", "top", "center", "bottom", "inside", "outside"]),
        y: tw("tblpY"),
        no_overlap: false,
    }
}

/// docx を読む。返るのは文書と、読めなかったものの帳簿。
///
/// A file with a part that is not well-formed XML is refused, naming the part: what could be
/// read of it is shorter than the file, and must not be taken for the whole. [`read_damaged`]
/// reads such a file.
pub fn read<R: Read + Seek>(src: R) -> Result<(Document, Report), String> {
    let (doc, rep) = read_damaged(src)?;
    if !rep.broken.is_empty() {
        return Err(book::package::message(&rep.broken));
    }
    Ok((doc, rep))
}

/// Reads a docx, also one with faulty parts: [`Report::broken`] names them. The caller must
/// say so, and must not write what was read over the file.
pub fn read_damaged<R: Read + Seek>(mut src: R) -> Result<(Document, Report), String> {
    let mut bytes = Vec::new();
    src.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let checked = book::package::read_checked(&bytes, |b| read_parts(std::io::Cursor::new(b)));
    let (doc, mut rep) = match checked.result {
        Ok(r) => r,
        Err(e) if checked.broken.is_empty() => return Err(e),
        Err(_) => return Err(book::package::message(&checked.broken)),
    };
    rep.broken = checked.broken;
    rep.repaired = checked.repaired;
    Ok((doc, rep))
}

fn read_parts<R: Read + Seek>(src: R) -> Result<(Document, Report), String> {
    super::revision::reset_authors();
    let mut zip = zip::ZipArchive::new(src).map_err(|e| format!("zipを開けません: {e}"))?;
    // A file that expands past the limit is refused before any part is read
    crate::zipguard::zip_guard(&mut zip)?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .map_err(|_| "word/document.xml がありません(docxではない可能性)".to_string())?
        .read_to_string(&mut xml)
        .map_err(|e| format!("document.xml を読めません: {e}"))?;

    // 関係ID → 部品名 を先に引いておく。
    // rels: <Relationship Id="rId5" Target="media/image1.png"/>。
    // 画像の実体のほか、ヘッダー・フッターの部品名もここから引く
    let mut rels = String::new();
    if let Ok(mut f) = zip.by_name("word/_rels/document.xml.rels") {
        let _ = f.read_to_string(&mut rels);
    }
    // **属性の並び順を当てにしません**(2026-08-31 発注者)。前は `Id="` を
    // 見つけてから**その後ろ**で `Target="` を探していました。内閣府の様式
    // (document_4.docx)は `Type` `Target` `Id` の順に書いてあるので、次の
    // 関係の `Target` を拾って対応がずれ、**絵が3枚とも消えていました**。
    // すぐ下の `bui` は最初から要素ごとに区切って読んでいます
    let mut targets: std::collections::BTreeMap<String, String> = Default::default();
    for r in rels.split("<Relationship").skip(1) {
        // 1つの要素の中だけを見ます
        let r = &r[..r.find('>').unwrap_or(r.len())];
        let hiku = |k: &str| -> Option<String> {
            let i = r.find(k)? + k.len();
            let e = r[i..].find('"')? + i;
            Some(r[i..e].to_string())
        };
        if let (Some(id), Some(t)) = (hiku("Id=\""), hiku("Target=\"")) {
            targets.insert(id, t);
        }
    }
    // **部品の在り処は関係で引きます。** `word/styles.xml` は慣習で、
    // 決まりではありません。内閣府の様式(document_4.docx)は
    // `word/styles2.xml` `word/settings2.xml` `word/theme/theme11.xml` を
    // 使っていて、名前で探していたスタイル・設定・テーマが**1つも
    // 読めていません**でした(2026-08-30)
    let bui = |kind: &str, kisoku: &str| -> String {
        let mata = format!("/{kind}\"");
        for r in rels.split("<Relationship").skip(1) {
            let Some(ti) = r.find("Type=\"") else { continue };
            let Some(te) = r[ti + 6..].find('"') else { continue };
            if !r[ti + 6..ti + 6 + te].ends_with(&mata[1..mata.len() - 1]) {
                continue;
            }
            let Some(gi) = r.find("Target=\"") else { continue };
            let Some(ge) = r[gi + 8..].find('"') else { continue };
            let t = &r[gi + 8..gi + 8 + ge];
            // `/word/styles.xml` のような絶対の書き方も来ます
            return if let Some(x) = t.strip_prefix('/') {
                x.to_string()
            } else {
                format!("word/{t}")
            };
        }
        kisoku.to_string()
    };
    let mut media: std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>> =
        Default::default();
    for (id, target) in &targets {
        // Word's own templates write the target as "/word/media/image1.jpeg"
        // (absolute); documents saved by Word write "media/image1.jpeg"
        // (relative to word/). Both name the same part (2026-09-19)
        let rel = target.trim_start_matches('/');
        let rel = rel.strip_prefix("word/").unwrap_or(rel);
        if rel.starts_with("media/") {
            let path = format!("word/{rel}");
            if let Ok(mut mf) = zip.by_name(&path) {
                let mut buf = Vec::new();
                if mf.read_to_end(&mut buf).is_ok() {
                    media.insert(id.clone(), std::sync::Arc::new(buf));
                }
            }
        }
    }
    // The drawing part of each SmartArt Word laid out ([MS-ODRAWXML] 2.1.3): the data part's
    // `dsp:dataModelExt relId` names it among the document's relationships. It is kept in
    // `media` under the id of the data part (`r:dm`), which no picture uses
    for r in rels.split("<Relationship").skip(1) {
        let r = &r[..r.find('>').unwrap_or(r.len())];
        let (Some(id), Some(ty), Some(t)) = (attr_str_opt(r, "Id"), attr_str_opt(r, "Type"), attr_str_opt(r, "Target")) else { continue };
        if !ty.ends_with("/diagramData") {
            continue;
        }
        let path = |t: &str| match t.strip_prefix('/') {
            Some(x) => x.to_string(),
            None => format!("word/{t}"),
        };
        let mut data = String::new();
        if zip.by_name(&path(&t)).ok().and_then(|mut f| f.read_to_string(&mut data).ok()).is_none() {
            continue;
        }
        let Some(i) = data.find("<dsp:dataModelExt") else { continue };
        let head = &data[i..data[i..].find('>').map_or(data.len(), |e| i + e)];
        let Some(drel) = attr_str_opt(head, "relId") else { continue };
        let Some(target) = targets.get(&drel) else { continue };
        let mut buf = Vec::new();
        if zip.by_name(&path(target)).ok().and_then(|mut f| f.read_to_end(&mut buf).ok()).is_some() {
            media.insert(id, std::sync::Arc::new(buf));
        }
    }
    // 文書の情報(docProps/core.xml)。作成者・タイトルなど
    let mut pxml = String::new();
    if let Ok(mut f) = zip.by_name("docProps/core.xml") {
        let _ = f.read_to_string(&mut pxml);
    }

    // スタイル定義の名乗り(styles.xml の id・名前・種類)。
    // 定義の本体は保存で原本ごと持ち越す — ここは一覧を見せる写し
    // (2026-08-12 発注者確定「スタイル定義は持たない主義では無理」)
    let mut styxml = String::new();
    if let Ok(mut f) = zip.by_name(&bui("styles", "word/styles.xml")) {
        let _ = f.read_to_string(&mut styxml);
    }

    // **箇条書きの印**(numbering.xml)。`numId` と段から `w:lvlText` を引きます。
    // 前は「numId 1 は行頭文字、2 は番号」の決め打ちで、文書が決めた印を
    // 見ていませんでした(2026-08-31。内閣府の調査票の `○` が9か所)
    let mut numxml = String::new();
    if let Ok(mut f) = zip.by_name(&bui("numbering", "word/numbering.xml")) {
        let _ = f.read_to_string(&mut numxml);
    }
    let numxml = with_linked_levels(numxml);
    let shirushi = num_markers(&numxml);

    // 設定(settings.xml)。欧文ハイフネーションの旗を読む
    let mut sxml = String::new();
    if let Ok(mut f) = zip.by_name(&bui("settings", "word/settings.xml")) {
        let _ = f.read_to_string(&mut sxml);
    }
    // Which `<a:font script="…">` of the theme an East Asian reference takes
    let script = theme_script(&sxml);

    // 脚注・文末脚注の中身。**紙面に出すためだけに読む** —
    // 保存は部品を原本のまま持ち越すので、ここを書き戻しには使わない
    let mut notes: Vec<typeset::Footnote> = Vec::new();
    let mut note_ids: Vec<(String, bool)> = Vec::new();
    for (part, endnote) in [(bui("footnotes", "word/footnotes.xml"), false), (bui("endnotes", "word/endnotes.xml"), true)] {
        let mut nxml = String::new();
        if let Ok(mut f) = zip.by_name(&part) {
            if f.read_to_string(&mut nxml).is_ok() && !nxml.is_empty() {
                let (ns, taken) = parse_notes(&nxml, endnote, &media);
                notes.extend(ns);
                note_ids.extend(taken.into_iter().map(|id| (id, endnote)));
            }
        }
    }
    // コメント(comments.xml)。id → 本文。本文の参照より先に読む
    let mut cxml = String::new();
    if let Ok(mut f) = zip.by_name(&bui("comments", "word/comments.xml")) {
        let _ = f.read_to_string(&mut cxml);
    }
    let cmap = parse_comments(&cxml);
    let sagari = num_indents(&numxml);
    let (mut doc, mut rep) = parse_document_rels_num(&xml, &media, &cmap, &targets, &shirushi, &sagari);
    // このアプリのペン(joink)は原文控えから筆へ読み戻す
    extract_ink(&mut doc);
    extract_shapes(&mut doc);
    // Every part is looked at, not only the body: a change kept in a footnote
    // or a header is lost just the same (2026-10-21)
    doc.tracked_changes = package_has_tracked_changes(&mut zip);
    if !styxml.is_empty() {
        doc.styles = parse_styles_num(&styxml, &shirushi, &sagari);
        hyou_no_kei(&mut doc, &styxml);
        // (2026-09-09 の註)Normal の書体・大きさを文書の既定に写す直しは戻した。
        // Normal に基づかないスタイルの段落まで Normal の値を受けてしまい、288 枚の
        // 比較で頁数の一致が 187 → 148 に落ちた。Word の重ね順は docDefaults <
        // スタイルで、Normal は「pStyle の無い段落のスタイル」にすぎない。
        // 書体の無い run は paper の `resolve_run_fonts` が段落のスタイルの書体を当て、
        // 文字グリッドの升の基準は組む側が `style_pt(None)` を引く
    }
    tblind_wo_naosu(&mut doc, &sxml);
    if !pxml.is_empty() {
        let field = |tag: &str| -> String {
            let open = format!("<{tag}");
            let close = format!("</{tag}>");
            let Some(i) = pxml.find(&open) else { return String::new() };
            let Some(g) = pxml[i..].find('>') else { return String::new() };
            if pxml[i..i + g].ends_with('/') {
                return String::new(); // <tag/> = 空
            }
            let s0 = i + g + 1;
            let Some(e) = pxml[s0..].find(&close) else { return String::new() };
            unesc(&pxml[s0..s0 + e])
        };
        doc.props = typeset::CoreProps {
            creator: field("dc:creator"),
            title: field("dc:title"),
            keywords: field("cp:keywords"),
            subject: field("dc:subject"),
            description: field("dc:description"),
        };
    }
    doc.footnotes = notes;
    doc.note_ids_taken = note_ids;
    // 注の番号の書式(settings.xml)。**docx の既定はここが知っている** —
    // 黙っていれば脚注は算用数字、**文末脚注はローマ数字の小文字**
    // (Word も LibreOffice もそうする。模型側の既定は算用数字なので、
    //  文末脚注ぶんはここで入れ直す)
    doc.footnote_fmt = note_num_fmt(&sxml, "footnotePr")
        .unwrap_or(typeset::NoteNumFmt::Decimal);
    doc.endnote_fmt = note_num_fmt(&sxml, "endnotePr")
        .unwrap_or(typeset::NoteNumFmt::LowerRoman);
    if let Some(i) = sxml.find("<w:autoHyphenation") {
        let head = &sxml[i..(i + 60).min(sxml.len())];
        doc.hyphenate = !(head.contains("w:val=\"0\"") || head.contains("w:val=\"false\""));
    }
    // 行末の空白を折り返す設定(無ければ Word は紙の端を越えても置く)
    doc.wrap_trail_spaces = sxml.contains("<w:wrapTrailSpaces");
    doc.kinsoku_rules = kinsoku_rules_in(&sxml);
    doc.balance_sbcs = sxml.contains("<w:balanceSingleByteDoubleByteWidth");
    // 段落の「自動」の空きを 5pt にする設定(無ければ HTML 流の 14pt)
    if let Some(i) = sxml.find("<w:doNotUseHTMLParagraphAutoSpacing") {
        let head = &sxml[i..(i + 80).min(sxml.len())];
        let e = head.find('>').unwrap_or(head.len());
        let head = &head[..e];
        doc.no_html_auto_space =
            !(head.contains("w:val=\"0\"") || head.contains("w:val=\"false\""));
    }
    // 句読点の詰め(`w:characterSpacingControl`)。無ければ Word の既定
    // (doNotCompress)。日本語の Word は compressPunctuation を書きます
    if let Some(i) = sxml.find("<w:characterSpacingControl") {
        let head = &sxml[i..(i + 80).min(sxml.len())];
        doc.compress_punct = head.contains("compressPunctuation");
    }
    // 縦書き(sectPr の textDirection=tbRl)
    if doc.sect_raw.as_deref().is_some_and(|t| {
        t.contains("textDirection") && t.contains("tbRl")
    }) {
        doc.vertical = true;
    }
    // Recording of changes (17.15.1.90 `w:trackRevisions`, a CT_OnOff: on unless its value is false)
    if let Some(i) = sxml.find("<w:trackRevisions") {
        let head = &sxml[i..];
        let e = head.find('>').unwrap_or(head.len());
        let head = &head[..e];
        doc.docx_settings.track_revisions = !(head.contains("w:val=\"0\"") || head.contains("w:val=\"false\"") || head.contains("w:val=\"off\""));
    }
    // 文書の保護(readOnly 等)。enforcement が切られていれば保護ではない。
    // Its other attributes (17.15.1.29: the algorithm, the hash and the salt of the password,
    // the spin count) are kept, so that saving does not drop the password
    if let Some(i) = sxml.find("<w:documentProtection") {
        let head = &sxml[i..];
        let e = head.find('>').unwrap_or(head.len());
        let head = &head[..e];
        let off = head.contains("w:enforcement=\"0\"")
            || head.contains("w:enforcement=\"false\"");
        if !off {
            let mut edit = None;
            let mut rest = Vec::new();
            let mut t = head.trim_start_matches("<w:documentProtection");
            while let Some(eq) = t.find("=\"") {
                let name = t[..eq].trim().to_string();
                let v0 = eq + 2;
                let Some(v1) = t[v0..].find('"').map(|j| j + v0) else { break };
                let val = t[v0..v1].to_string();
                t = &t[v1 + 1..];
                match name.as_str() {
                    "w:edit" => edit = Some(val),
                    "w:enforcement" => {}
                    _ => rest.push((name, val)),
                }
            }
            if let Some(edit) = edit {
                doc.protection = Some(edit);
                doc.docx_settings.protection_pw = rest;
            }
        }
    }
    // ヘッダー・フッター(全ページ同じもの = type="default")を部品から読む。
    // 表など、まだ持てないものが入っていたら**編集の対象にしない** —
    // paragraphs を空のまま残せば、保存で原文の部品がそのまま生きる
    if let Some(sect) = doc.sect_raw.clone() {
        for (tag, footer) in [("headerReference", false), ("footerReference", true)] {
            let Some(rid) = hf_ref(&sect, tag) else { continue };
            let Some(target) = targets.get(&rid) else { continue };
            let part = format!("word/{}", target.trim_start_matches('/').trim_start_matches("word/"));
            let mut hxml = String::new();
            match zip.by_name(&part) {
                Ok(mut f) => { let _ = f.read_to_string(&mut hxml); }
                Err(_) => continue,
            }
            let hmedia = part_media(&mut zip, &part, &media);
            let (hdoc, hrep) = parse_document_with(&hxml, &hmedia);
            let which = if footer { "フッター" } else { "ヘッダー" };
            let hf = if footer { &mut doc.footer } else { &mut doc.header };
            hf.part = Some(part);
            // **この部品の図形も運びます**(2026-09-01)。紙の飾り枠は
            // ヘッダーに置かれます。段落の控えから集めます
            (hf.anchors, hf.anchor_para) = hf_anchors_of(&hdoc);
            if hdoc.tables().next().is_some() {
                rep.note(&format!("{which}の表(編集できないが保存では残る)"));
                // It is printed all the same, laid out from its blocks as the
                // first-page and section parts are. Word's business report
                // has its page number box and its black footer band in such
                // tables, and they were missing from every page but the
                // first (2026-10-16)
                hf.blocks = hdoc.blocks.clone();
            } else {
                hf.paragraphs = hdoc.paragraphs().cloned().collect();
                if hf.paragraphs.is_empty() {
                    // 段落の無い部品でも、空の段落を1つ置けば編集できる
                    hf.paragraphs.push(Paragraph::default());
                }
            }
            for (n, k) in hrep.unsupported {
                for _ in 0..k {
                    rep.note(&format!("{which}: {n}"));
                }
            }
        }
        // **節ごとのヘッダー・フッターと、先頭頁だけ別の物**(2026-09-09)。
        // 部品を読む手順は上と同じなので、閉包にまとめて使い回す
        let mut yomu = |rid: &str, rep: &mut Report| -> Option<typeset::HeadFoot> {
            let target = targets.get(rid)?;
            let part = format!("word/{}", target.trim_start_matches('/').trim_start_matches("word/"));
            let mut hxml = String::new();
            zip.by_name(&part).ok()?.read_to_string(&mut hxml).ok()?;
            let hmedia = part_media(&mut zip, &part, &media);
            let (hdoc, hrep) = parse_document_with(&hxml, &hmedia);
            let mut hf = typeset::HeadFoot { part: Some(part), ..Default::default() };
            (hf.anchors, hf.anchor_para) = hf_anchors_of(&hdoc);
            hf.paragraphs = hdoc.paragraphs().cloned().collect();
            if hf.paragraphs.is_empty() {
                hf.paragraphs.push(Paragraph::default());
            }
            // **A header or footer keeps its blocks** so it is laid out the
            // way the body is: the cells of a table land where Word puts
            // them, and every paragraph gets the line height its style
            // asks for (ECMA-376 17.7.2). Until 2026-09-21 only a part
            // holding a table kept them, and the rest were laid out with
            // one fixed line height at the document's size, so the footer
            // of Word's business report 7e53ee0d was 2.6pt short of Word's
            // 19.65pt line (`w:spacing w:line="276"` from `w:docDefaults`)
            hf.blocks = hdoc.blocks.clone();
            if hf.blocks.is_empty() {
                hf.blocks.push(typeset::Block::Para(Paragraph::default()));
            }
            for (n, k) in hrep.unsupported {
                for _ in 0..k {
                    rep.note(&format!("ヘッダー・フッター: {n}"));
                }
            }
            Some(hf)
        };
        doc.title_pg = sect.contains("<w:titlePg");
        doc.page_start = page_start_of(&sect);
        // Different odd and even page headers are a setting of the whole document (17.15.1.35)
        doc.even_odd = even_and_odd_headers(&sxml);
        if doc.even_odd {
            doc.even_header = hf_ref_of(&sect, "headerReference", "even").and_then(|r| yomu(&r, &mut rep));
            doc.even_footer = hf_ref_of(&sect, "footerReference", "even").and_then(|r| yomu(&r, &mut rep));
        }
        if doc.title_pg {
            doc.first_header = hf_ref_of(&sect, "headerReference", "first").and_then(|r| yomu(&r, &mut rep));
            doc.first_footer = hf_ref_of(&sect, "footerReference", "first").and_then(|r| yomu(&r, &mut rep));
        }
        let owari: Vec<(usize, String)> = doc
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(j, b)| match b {
                Block::Para(p) => p.sect.as_ref().map(|s| (j, s.raw.clone())),
                _ => None,
            })
            .collect();
        for (j, raw) in owari {
            let mut hf = typeset::SectionHf {
                title_pg: raw.contains("<w:titlePg"),
                page_start: page_start_of(&raw),
                ..Default::default()
            };
            if let Some(h) = hf_ref(&raw, "headerReference").and_then(|r| yomu(&r, &mut rep)) {
                hf.header = h;
            }
            if let Some(f) = hf_ref(&raw, "footerReference").and_then(|r| yomu(&r, &mut rep)) {
                hf.footer = f;
            }
            if hf.title_pg {
                hf.first_header = hf_ref_of(&raw, "headerReference", "first").and_then(|r| yomu(&r, &mut rep));
                hf.first_footer = hf_ref_of(&raw, "footerReference", "first").and_then(|r| yomu(&r, &mut rep));
            }
            hf.even_odd = doc.even_odd;
            if hf.even_odd {
                hf.even_header = hf_ref_of(&raw, "headerReference", "even").and_then(|r| yomu(&r, &mut rep));
                hf.even_footer = hf_ref_of(&raw, "footerReference", "even").and_then(|r| yomu(&r, &mut rep));
            }
            doc.sect_hf.insert(j, hf);
            if let Block::Para(typeset::Paragraph { sect: Some(s), .. }) = &mut doc.blocks[j] {
                s.hf = typeset::HfKey(Some(j));
            }
        }
        // **A section that names no header or footer uses the one before
        // it** (ECMA-376 17.10.5; Word calls it "Link to Previous"). Word's
        // business report 15d030a7 gives its first section a footer and its
        // last section none, and page 2 came out with no footer at all
        // (2026-09-21). The document's own `header`/`footer` belong to the
        // last section, so they come at the end of the chain.
        //
        // The first page's own parts follow the same chain. Word's business
        // plan template 8989d4b5 gives its first section a
        // `w:type="first"` header and its next two sections `w:titlePg`
        // with no reference of their own, and pages 2 and 3 came out with
        // no header at all (2026-09-21).
        {
            let mut mae_h: Option<typeset::HeadFoot> = None;
            let mut mae_f: Option<typeset::HeadFoot> = None;
            let mut mae_fh: Option<typeset::HeadFoot> = None;
            let mut mae_ff: Option<typeset::HeadFoot> = None;
            let mut mae_eh: Option<typeset::HeadFoot> = None;
            let mut mae_ef: Option<typeset::HeadFoot> = None;
            for hf in doc.sect_hf.values_mut() {
                // The even page parts follow the same chain (17.10.5, 17.10.2)
                match (&hf.even_header, mae_eh.clone()) {
                    (None, Some(h)) if hf.even_odd => hf.even_header = Some(h),
                    (Some(h), _) => mae_eh = Some(h.clone()),
                    _ => {}
                }
                match (&hf.even_footer, mae_ef.clone()) {
                    (None, Some(f)) if hf.even_odd => hf.even_footer = Some(f),
                    (Some(f), _) => mae_ef = Some(f.clone()),
                    _ => {}
                }
                match (hf.header.part.is_none(), mae_h.clone()) {
                    (true, Some(h)) => hf.header = h,
                    _ => mae_h = Some(hf.header.clone()),
                }
                match (hf.footer.part.is_none(), mae_f.clone()) {
                    (true, Some(f)) => hf.footer = f,
                    _ => mae_f = Some(hf.footer.clone()),
                }
                match (&hf.first_header, mae_fh.clone()) {
                    (None, Some(h)) if hf.title_pg => hf.first_header = Some(h),
                    (Some(h), _) => mae_fh = Some(h.clone()),
                    _ => {}
                }
                match (&hf.first_footer, mae_ff.clone()) {
                    (None, Some(f)) if hf.title_pg => hf.first_footer = Some(f),
                    (Some(f), _) => mae_ff = Some(f.clone()),
                    _ => {}
                }
            }
            if doc.header.part.is_none() {
                if let Some(h) = mae_h {
                    doc.header = h;
                }
            }
            if doc.footer.part.is_none() {
                if let Some(f) = mae_f {
                    doc.footer = f;
                }
            }
            if doc.even_odd {
                if doc.even_header.is_none() {
                    doc.even_header = mae_eh;
                }
                if doc.even_footer.is_none() {
                    doc.even_footer = mae_ef;
                }
            }
            if doc.title_pg {
                if doc.first_header.is_none() {
                    doc.first_header = mae_fh;
                }
                if doc.first_footer.is_none() {
                    doc.first_footer = mae_ff;
                }
            }
        }
        // 透かし(ヘッダーの中の VML)。原文控えからモデルへ引き上げる
        // (保存はモデルから作り直すので、控えは外す — 二重になるため)
        for p in &mut doc.header.paragraphs {
            let mut i = 0;
            while i < p.anchors.len() {
                let a = &p.anchors[i];
                if a.contains("v:textpath") {
                    if let Some(j) = a.find("string=\"") {
                        let s0 = j + 8;
                        if let Some(e) = a[s0..].find('"') {
                            let raw = &a[s0..s0 + e];
                            doc.watermark = Some(raw
                                .replace("&quot;", "\"")
                                .replace("&lt;", "<")
                                .replace("&gt;", ">")
                                .replace("&amp;", "&"));
                            p.anchors.remove(i);
                            continue;
                        }
                    }
                }
                i += 1;
            }
        }
    }
    // 文書の既定書体(styles.xml の docDefaults)。読まないと
    // 明朝の書類がこちらの既定(ゴシック)で表示される
    let mut styles = String::new();
    if let Ok(mut f) = zip.by_name(&bui("styles", "word/styles.xml")) {
        let _ = f.read_to_string(&mut styles);
    }
    // **docx を読むときの層0の既定。**
    //
    // 規格(ECMA-376 §17.7.2)の層の並びに「アプリの既定」はありません。
    // どこにも書いていないときに読み手が使う値です。LibreOffice は
    // 10pt を置き、**言語では変えません**(`StyleSheetTable` の作りはじめと、
    // tdf#87533「LibreOffice の既定は言語で変わるので、決められた値で読む」)。
    // うちも同じにします。`DEFAULT_PT`(10.5)は自分で作る文書の既定で、
    // docx を読む道では使いません(2026-09-03 発注者)
    doc.size_pt = Some(10.0);
    // **テーマの配色。** 図形の色はここの名前で書いてあります
    {
        let mut th = String::new();
        if let Ok(mut f) = zip.by_name(&bui("theme", "word/theme/theme1.xml")) {
            let _ = f.read_to_string(&mut th);
        }
        doc.theme_colors = crate::theme::clr_scheme(&th);
        doc.theme_line_pt = crate::theme::ln_style_lst(&th);
        // Styles that name their fonts through the theme
        for s in doc.styles.iter_mut() {
            let major = |t: &Option<String>| t.as_deref().is_some_and(|t| t.starts_with("major"));
            if s.look.font_latin.is_none() && s.look.font_theme.is_some() {
                s.look.font_latin = theme_face(&th, major(&s.look.font_theme), None, false);
            }
            // A style that names only a Latin theme font leaves the East
            // Asian font to the style it is based on (ECMA-376 17.3.2.26:
            // an attribute that is not present keeps the previous level's
            // value). Taking the Latin face here set the name of Word's
            // letterhead in Arial, measured at half an em a character, and
            // its underline stopped under the first two characters
            // (2026-09-29)
            if s.look.font.is_none() {
                if let Some(t) = s.look.font_theme_ea.clone() {
                    s.look.font = theme_ref_face(&th, &t, script);
                }
            }
        }
    }
    if let Some(i) = styles.find("docDefaults") {
        // **層1。** この節が言うことは、スタイルより下・層0より上です。
        // 字の大きさ・段落後の空き・行間を読みます。python-docx の型紙は
        // 11pt・段落後 10pt・行間 1.15 を書きます
        if let Some(e) = styles[i..].find("</w:docDefaults>").map(|e| i + e) {
            let naka = &styles[i..e];
            let tag = |from: &str, name: &str| -> Option<String> {
                let n = from.find(name)?;
                let k = n + from[n..].find('>')?;
                Some(from[n..k].to_string())
            };
            // 札の中の属性を引く(この節だけの小さな道具)
            let zoku = |t: &str, key: &str| -> Option<String> {
                let pat = format!("{key}=\"");
                let i = t.find(&pat)? + pat.len();
                let e = t[i..].find('"')? + i;
                Some(t[i..e].to_string())
            };
            // 字の大きさは `w:rPrDefault` の中の `w:sz`(2分の1 pt)
            if let Some(rp) = naka.find("<w:rPrDefault").and_then(|n| {
                naka[n..].find("</w:rPrDefault>").map(|e| &naka[n..n + e])
            }) {
                if let Some(t) = tag(rp, "<w:sz ") {
                    if let Some(Ok(h)) = zoku(&t, "w:val").map(|v| v.parse::<f32>()) {
                        doc.size_pt = Some(h / 2.0);
                    }
                }
                // **The document's own text colour** (`w:color`, ECMA-376
                // 17.3.2.6). It reaches a run that no style gives a colour.
                // Word's executive summary template says `595959` here, and
                // its body text came out black (2026-09-21)
                if let Some(t) = tag(rp, "<w:color ") {
                    doc.color = zoku(&t, "w:val").filter(|v| !v.is_empty() && v != "auto");
                }
                // Font kerning from this size up (`w:kern`, half-points,
                // ECMA-376 17.3.2.19). Recent Word templates say 2 here
                if let Some(t) = tag(rp, "<w:kern ") {
                    doc.kern = zoku(&t, "w:val").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0);
                }
                // The default languages (`w:lang`, 17.3.2.20): Latin text, East Asian text and
                // complex script text
                if let Some(t) = tag(rp, "<w:lang ") {
                    let get = |k: &str| zoku(&t, k).and_then(|v| lang_tag(&v));
                    doc.lang_default = typeset::DocLang {
                        val: get("w:val"),
                        east_asia: get("w:eastAsia"),
                        bidi: get("w:bidi"),
                    };
                }
            }
            // 段落の空きと行間は `w:pPrDefault` の中の `w:spacing`
            if let Some(pp) = naka.find("<w:pPrDefault").and_then(|n| {
                naka[n..].find("</w:pPrDefault>").map(|e| &naka[n..n + e])
            }) {
                if let Some(t) = tag(pp, "<w:spacing") {
                    // twip の 20 分の1が pt
                    if let Some(Ok(v)) = zoku(&t, "w:after").map(|v| v.parse::<f32>()) {
                        doc.space_after_pt = Some(v / 20.0);
                    }
                    // 240 が1行(docx の決め)。`w:lineRule` が auto のときだけ倍率
                    if zoku(&t, "w:lineRule").as_deref() == Some("auto") {
                        if let Some(Ok(v)) = zoku(&t, "w:line").map(|v| v.parse::<f32>()) {
                            doc.line_spacing = Some(v / 240.0);
                        }
                    }
                }
                // The default indents (`w:ind`, ECMA-376 17.3.1.12)
                if let Some(t) = tag(pp, "<w:ind") {
                    let v = |k: &str| zoku(&t, k).and_then(|v| v.parse::<i32>().ok());
                    doc.ind_default = typeset::StyleParaLook {
                        left_twips: v("w:left").or_else(|| v("w:start")),
                        right_twips: v("w:right").or_else(|| v("w:end")),
                        first_line_twips: v("w:firstLine").or_else(|| v("w:hanging").map(|h| -h)),
                        ..Default::default()
                    };
                }
                // The line breaking rules and the direction of the default
                // paragraph (`w:kinsoku`, `w:wordWrap`, `w:overflowPunct`, ...)
                let fl = flags_in(pp);
                if fl != typeset::ParaFlags::default() {
                    doc.ind_default.flags = fl;
                }
                // 揃え(`w:jc`)。Word の入場券の型紙は中央寄せと言います
                if let Some(t) = tag(pp, "<w:jc ") {
                    doc.align = match zoku(&t, "w:val").as_deref() {
                        Some("center") => Some(typeset::Align::Center),
                        Some("right") | Some("end") => Some(typeset::Align::Right),
                        Some("both") => Some(typeset::Align::Justify),
                        Some("distribute") => Some(typeset::Align::Distribute),
                        _ => None,
                    };
                }
            }
        }
        let head = &styles[i..(i + 600).min(styles.len())];
        // **書体は <w:rFonts> の中だけから読む。** docDefaults には
        // <w:lang w:val="en-US" w:eastAsia="en-US"/> のような**言語**の指定も
        // 並んでいて、頭からの文字列検索だと言語の札を書体として拾う
        // (python-docx の既定の styles.xml で実際に踏んだ — 画面に
        // 「書体『en-US』が無い」と出ていた)
        let rfonts = head
            .find("<w:rFonts")
            .and_then(|j| head[j..].find('>').map(|e| &head[j..j + e]));
        if let Some(tag) = rfonts {
            for key in ["w:eastAsia=\"", "w:ascii=\""] {
                if let Some(j) = tag.find(key) {
                    let s = j + key.len();
                    if let Some(e) = tag[s..].find('"') {
                        doc.font = Some(tag[s..s + e].to_string());
                        doc.font_east_stated = key.starts_with("w:eastAsia");
                        break;
                    }
                }
            }
            if tag.contains("w:eastAsiaTheme=\"") {
                doc.font_east_stated = true;
            }
            // 欧文の既定(`w:ascii`)は別に持つ
            if let Some(j) = tag.find("w:ascii=\"") {
                let s = j + "w:ascii=\"".len();
                if let Some(e) = tag[s..].find('"') {
                    if e > 0 {
                        doc.font_latin = Some(tag[s..s + e].to_string());
                    }
                }
            }
            // 名前が直に無く、テーマ名(minorEastAsia など)で書いてある docx は
            // theme1.xml の fontScheme を引いて名前にする。python-docx の既定が
            // この形(w:asciiTheme="minorHAnsi")
            // `w:ascii`/`w:asciiTheme` and `w:eastAsia`/`w:eastAsiaTheme`
            // name two faces, not one (ECMA-376 17.3.2.26), so the Latin
            // face is looked up even when the East Asian one is already
            // known. The invoice template 449fdde7 writes
            // `w:eastAsia="Times New Roman" w:asciiTheme="minorHAnsi"`,
            // and taking only the first meant 401 of its 545 characters
            // were drawn in Times New Roman where Word draws Century
            // Gothic (2026-09-21)
            if (doc.font.is_none() || doc.font_latin.is_none()) && tag.contains("Theme=\"") {
                let mut theme = String::new();
                if let Ok(mut f) = zip.by_name(&bui("theme", "word/theme/theme1.xml")) {
                    let _ = f.read_to_string(&mut theme);
                }
                // The East Asian default follows the value of
                // `w:eastAsiaTheme`, which may name the Latin face
                // (see [`theme_ref_face`]). Without that attribute the
                // East Asian face of the same set is taken: `<a:ea>`
                // first, else the `<a:font script="…">` entry that
                // `w:themeFontLang w:eastAsia` names (see [`theme_script`]),
                // else `<a:latin>`
                let ea_ref = {
                    let k = "w:eastAsiaTheme=\"";
                    tag.find(k).map(|j| j + k.len()).and_then(|s| {
                        tag[s..].find('"').map(|e| tag[s..s + e].to_string())
                    })
                };
                if doc.font.is_none() {
                    doc.font = match ea_ref.as_deref().filter(|t| !t.is_empty()) {
                        Some(t) => theme_ref_face(&theme, t, script),
                        None => theme_face(&theme, tag.contains("Theme=\"major"), script, true),
                    };
                }
                // The Latin face of the same theme set, for ASCII runs that
                // name no font. With only `doc.font` (the East Asian face,
                // ＭＳ Ｐゴシック from the Jpan entry of an English theme)
                // the lines of Word's memo template were 15% too tall:
                // Garamond is 1.125 em, ＭＳ Ｐゴシック 1.292 (2026-09-19)
                if doc.font_latin.is_none() && tag.contains("asciiTheme=\"") {
                    let major = tag.contains("asciiTheme=\"major");
                    doc.font_latin = theme_face(&theme, major, None, false);
                }
            }
        }
        // 既定の大きさも同じ場所(w:sz)。読まないと、無指定の run を
        // 画面・紙に写すときの基準が文書の言い分とずれる
        if let Some(j) = head.find("<w:sz ") {
            if let Some(k) = head[j..].find("w:val=\"") {
                let s = j + k + 7;
                if let Some(e) = head[s..].find('"') {
                    if let Ok(h) = head[s..s + e].parse::<f32>() {
                        doc.size_pt = Some(h / 2.0);
                    }
                }
            }
        }
    }
    // **The content of the text boxes** as paragraphs and tables, read the way the body is
    // (ECMA-376 17.3.1, 17.4): the page draws and edits these; the raw anchor stays the
    // source of a save
    {
        let head = xml.find('>').map(|e| &xml[..e + 1]).unwrap_or("");
        let decls = head.find(char::is_whitespace).map(|i| &head[i..head.len() - 1]).unwrap_or("").trim_end_matches('/');
        let (decls, media_c, cmap_c, targets_c, shirushi_c, sagari_c) =
            (decls.to_string(), media.clone(), cmap.clone(), targets.clone(), shirushi.clone(), sagari.clone());
        doc.box_reader = typeset::BoxReader(Some(std::sync::Arc::new(move |c: &str| {
            text_box_blocks(c, &decls, &media_c, &cmap_c, &targets_c, &shirushi_c, &sagari_c)
        })));
        doc.sync_text_boxes();
    }
    // A VBA project is never run, and a save does not write it
    {
        let mut ct = String::new();
        if let Ok(mut f) = zip.by_name("[Content_Types].xml") {
            let _ = f.read_to_string(&mut ct);
        }
        let names: Vec<String> = zip.file_names().map(str::to_string).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        doc.macro_parts = book::macros::ooxml(&names, &ct);
        if !doc.macro_parts.is_empty() {
            rep.note("マクロ(VBA。実行しない。保存でも書かない)");
        }
    }
    // The paragraphs and tables that a save may write again as they were are taken as they are now
    typeset::verbatim::seal(&mut doc.blocks);
    // **読みでは run を繋ぎません**(2026-09-01)。原文の分かれ目は
    // 原文の情報です。繋ぐのは編集の側([`typeset::Document::heal_runs`])。
    Ok((doc, rep))
}

/// 組み立て中の表。表は入れ子になりうるのでスタックで持つ。
#[derive(Default)]
pub(super) struct TblBuild {
    /// Where the `w:tbl` begins in the part
    src_start: usize,
    rows: Vec<Vec<Cellbox>>,
    row: Vec<Cellbox>,
    cell: Vec<Paragraph>,
    /// 列幅(mm)。w:gridCol から
    col_mm: Vec<f32>,
    /// 表のスタイルの名前(w:tblStyle)。定義は持たない — 名前を運ぶだけ
    style: Option<String>,
    /// 表スタイルのどの条件を効かせるか(`w:tblLook`)
    look: typeset::TblLook,
    /// セルの中の余白(`w:tblCellMar`。mm。上右下左)
    cell_mar_mm: Option<[f32; 4]>,
    cell_mar_sides: u8,
    /// 表の置き方(tblPr の w:jc)
    align: Option<Align>,
    /// `w:tblPr/w:shd` as written, and the `w:trPr/w:jc` of each row (`Table::row_jc`)
    shd_raw: Option<String>,
    row_jc: Vec<Option<Align>>,
    row_hrule: Vec<u8>,
    row_pr_ex: Vec<String>,
    row_pr_raw: Vec<String>,
    /// 列幅の固定(w:tblLayout type="fixed")
    fixed_layout: bool,
    /// 行の高さ(mm)。w:trPr の w:trHeight から
    row_mm: Vec<f32>,
    /// 行の高さが固定か(`w:hRule="exact"`)。`row_mm` と同じ並び
    row_exact: Vec<bool>,
    /// 行を頁の境で割らない(`w:cantSplit`)。`row_mm` と同じ並び
    row_keep: Vec<bool>,
    /// 罫線の指定(w:tblBorders)。**書いてなければ None** で、
    /// そのときは今までどおり四方に引きます
    borders: Option<typeset::TableBorders>,
    /// The edges `w:tblBorders` names, one bit for each
    border_edges: u8,
    /// 表の幅を本文の幅の割合で言うとき(`w:tblW w:type="pct"`)の%
    width_pct: Option<f32>,
    /// The width `w:tblW w:type="dxa"` asks for (mm)
    width_mm: Option<f32>,
    /// 表の左のインデント(`w:tblInd`)の twip。**原文のまま**持ちます。
    /// セルの余白を引く補正は、設定(compatibilityMode)を読める所でします
    ind_twips: Option<f32>,
    /// 浮かぶ表(`w:tblpPr`)の縦のずれ(mm)。無ければ普通の表
    float_y: Option<f32>,
    float_x: Option<typeset::FloatX>,
    /// The attributes of `w:tblpPr` as stated, and `w:tblOverlap`
    float_pos: Option<typeset::FloatPos>,
    /// `w:tblOverlap w:val="never"` (it may come before or after `w:tblpPr`)
    overlap_never: bool,
    /// 見出しの行(`w:trPr/w:tblHeader`)が最初の行に付いていたか
    header_row: bool,
    /// `w:tblW` as stated (17.4.63)
    width_stated: Option<typeset::StatedWidth>,
    /// `w:tblCaption` (17.4.40) and `w:tblDescription` (17.4.46)
    alt_title: Option<String>,
    alt_descr: Option<String>,
    /// `w:bidiVisual` (17.4.1)
    bidi_visual: bool,
    /// The properties of the cell being read that the model keeps beside the
    /// reader's own variables. They live in the table being built, so a
    /// nested table does not disturb the cell of the table around it
    cell_x: CellX,
    /// The same for the row being read
    row_x: RowX,
    /// The bookmark marks that sit in the table outside every paragraph
    marks: Vec<typeset::TableMark>,
    /// Tracked changes of the table, its rows and cells (17.13.5)
    revs: Vec<typeset::TableRev>,
    /// How many `w:tc` of the row being read have begun, and the number of
    /// the one being read (among the `w:tc` of its row)
    tc_no: usize,
    cell_no: usize,
    /// Inside a `w:tr`, and inside a `w:tc` of it: tells where a bookmark
    /// that sits outside every paragraph belongs
    in_row: bool,
    in_cell: bool,
    /// **入れ子の表を読む間、外側のセルと行の読みかけ**(2026-09-09)。
    /// セルの結合(gridSpan)や行の高さは読み手の変数1組で持っているので、
    /// 中の表を読むとその変数が上書きされ、外側の結合が消えていた。
    /// 岐阜労働局の認定申請書は 7 列の結合が 1 列になり、段落が 5 字ずつ
    /// 折れて 54 頁になっていた(Word は 11 頁。Opus Mac が切り分けた)
    saved: Option<SavedCell>,
}

/// Cell properties read by [`table_extras`]
#[derive(Default)]
pub(super) struct CellX {
    text_dir: Option<typeset::TextDir>,
    hide_mark: bool,
    no_wrap: Option<bool>,
    w: Option<typeset::StatedWidth>,
    cnf_style: Option<String>,
}

/// Row properties read by [`table_extras`]
#[derive(Default)]
pub(super) struct RowX {
    jc: Option<Align>,
    /// `w:tblPrEx` as written (see `Table::row_pr_ex`), and where it started in the text
    pr_ex: String,
    pr_ex_at: Option<usize>,
    /// `w:cnfStyle` and `w:cantSplit w:val="0"` as written (see `Table::row_pr_raw`)
    raw: String,
    /// See `Table::row_hrule`
    hrule: u8,
    w_before: Option<typeset::StatedWidth>,
    w_after: Option<typeset::StatedWidth>,
}

/// **Table properties that come in the same way from a start tag and from an
/// empty tag**, kept out of the two copies of the long `match` of the reader:
/// `w:tblCaption` 17.4.40, `w:tblDescription` 17.4.46, `w:bidiVisual` 17.4.1,
/// `w:tblW` 17.4.63 as stated, `w:wBefore` 17.4.86, `w:wAfter` 17.4.85,
/// `w:hideMark` 17.4.21, `w:noWrap` 17.4.29 and `w:textDirection` 17.4.72 of a cell
fn table_extras(e: &BytesStart, name: &[u8], b: &mut TblBuild, in_tblpr: bool, in_tcpr: bool, in_trpr: bool) {
    match name {
        // The table's own shading (17.4.33) and the alignment of a row (17.4.79), kept as written
        b"shd" if in_tblpr => b.shd_raw = Some(element_as_written(e)),
        b"jc" if in_trpr => b.row_x.jc = attr(e, "val").map(|v| Align::from_docx(&v)),
        b"trHeight" if in_trpr => {
            b.row_x.hrule = match attr(e, "hRule").as_deref() {
                None => 1,
                Some("auto") => 2,
                _ => 0,
            };
        }
        b"tblCaption" if in_tblpr => b.alt_title = attr(e, "val"),
        b"tblDescription" if in_tblpr => b.alt_descr = attr(e, "val"),
        b"bidiVisual" if in_tblpr => b.bidi_visual = on(e),
        b"tblW" if in_tblpr => {
            b.width_stated = Some(typeset::StatedWidth::from_docx(
                attr(e, "type").as_deref(), attr(e, "w").as_deref()));
        }
        b"wBefore" => b.row_x.w_before = Some(typeset::StatedWidth::from_docx(
            attr(e, "type").as_deref(), attr(e, "w").as_deref())),
        b"wAfter" => b.row_x.w_after = Some(typeset::StatedWidth::from_docx(
            attr(e, "type").as_deref(), attr(e, "w").as_deref())),
        b"tcW" if in_tcpr => b.cell_x.w = Some(typeset::StatedWidth::from_docx(
            attr(e, "type").as_deref(), attr(e, "w").as_deref())),
        b"cnfStyle" if in_trpr => b.row_x.raw.push_str(&element_as_written(e)),
        b"cnfStyle" if in_tcpr => b.cell_x.cnf_style = Some(element_as_written(e)),
        // An explicit "no" overrides the table style's (17.7.2); a plain `w:cantSplit` is `row_keep`
        b"cantSplit" if in_trpr && !on(e) => b.row_x.raw.push_str(&element_as_written(e)),
        b"hideMark" if in_tcpr => b.cell_x.hide_mark = on(e),
        b"noWrap" if in_tcpr => b.cell_x.no_wrap = Some(on(e)),
        b"textDirection" if in_tcpr => {
            b.cell_x.text_dir = attr(e, "val").and_then(|v| typeset::TextDir::from_docx(&v));
        }
        _ => {}
    }
}

/// The attributes of a `w:hyperlink` other than the relationship
/// (ECMA-376 17.16.22): `w:anchor`, `w:docLocation`, `w:tooltip`, `w:history`,
/// `w:tgtFrame`. `None` when it states none of them
fn link_attrs(e: &BytesStart) -> Option<Box<typeset::LinkAttrs>> {
    let a = typeset::LinkAttrs {
        anchor: attr(e, "anchor"),
        doc_location: attr(e, "docLocation"),
        tooltip: attr(e, "tooltip"),
        history: attr(e, "history").map(|v| !matches!(v.as_str(), "0" | "false" | "off")),
        tgt_frame: attr(e, "tgtFrame"),
    };
    (!a.is_empty()).then(|| Box::new(a))
}

/// The bookmark mark an element makes (`w:bookmarkStart` 17.13.6.2 and
/// `w:bookmarkEnd` 17.13.6.1), not placed yet. A start without a name is
/// left out (the name is required)
fn bookmark_mark(e: &BytesStart, start: bool) -> Option<typeset::BookmarkMark> {
    let name = if start { attr(e, "name").filter(|n| !n.is_empty())? } else { String::new() };
    Some(typeset::BookmarkMark {
        start,
        id: attr(e, "id").unwrap_or_default(),
        name,
        off: 0,
        place: typeset::MarkPlace::In,
        col_first: if start { attr(e, "colFirst").and_then(|v| v.parse().ok()) } else { None },
        col_last: if start { attr(e, "colLast").and_then(|v| v.parse().ok()) } else { None },
        displaced: attr(e, "displacedByCustomXml").and_then(|v| typeset::Displaced::from_docx(&v)),
        kind: typeset::RangeKind::Bookmark,
    })
}

/// The range mark of a tracked change an element makes (`w:moveFromRangeStart`
/// and the others of ECMA-376 17.13.5.4 to 17.13.5.12): a mark that stands in
/// the text as a bookmark's does. `None` for any other element
fn range_mark(e: &BytesStart, name: &[u8]) -> Option<typeset::BookmarkMark> {
    const TAGS: [&str; 6] = [
        "moveFromRange", "moveToRange", "customXmlInsRange", "customXmlDelRange",
        "customXmlMoveFromRange", "customXmlMoveToRange",
    ];
    let name = std::str::from_utf8(name).ok()?;
    let (tag, start) = match (name.strip_suffix("RangeStart"), name.strip_suffix("RangeEnd")) {
        (Some(t), _) => (t, true),
        (_, Some(t)) => (t, false),
        _ => return None,
    };
    let tag = format!("{tag}Range");
    if !TAGS.contains(&tag.as_str()) {
        return None;
    }
    Some(typeset::BookmarkMark {
        start,
        id: format!("{tag}:{}", attr(e, "id").unwrap_or_default()),
        name: if start { attr(e, "name").unwrap_or_default() } else { String::new() },
        off: 0,
        place: typeset::MarkPlace::In,
        col_first: if start { attr(e, "colFirst").and_then(|v| v.parse().ok()) } else { None },
        col_last: if start { attr(e, "colLast").and_then(|v| v.parse().ok()) } else { None },
        displaced: attr(e, "displacedByCustomXml").and_then(|v| typeset::Displaced::from_docx(&v)),
        kind: typeset::RangeKind::Revision {
            tag,
            author: if start { attr(e, "author").unwrap_or_default() } else { String::new() },
            date: if start { attr(e, "date") } else { None },
        },
    })
}

/// Where a revision element that holds no runs belongs (ECMA-376 17.13.5):
/// the paragraph mark (`w:pPr/w:rPr`), the numbering (`w:numPr`), a row
/// (`w:trPr`) or a cell (`w:tcPr`). The old properties of a change of
/// properties go with the character format, the paragraph, or the table that is
/// being read
fn put_revision(
    rev: typeset::Revision,
    in_ppr: bool,
    in_rpr: bool,
    in_numpr: bool,
    in_trpr: bool,
    fmt: &mut CharFormat,
    para_rev: &mut typeset::ParaRev,
    stack: &mut [TblBuild],
) {
    use typeset::{RevKind as K, TableRev, TableRevAt as At};
    let row = stack.last().map_or(0, |b| b.rows.len());
    let cell = stack.last().map_or(0, |b| b.cell_no);
    let at = match rev.kind {
        K::RPrChange if in_ppr => {
            para_rev.mark_rpr_change = Some(rev);
            return;
        }
        K::RPrChange => {
            fmt.rpr_change = Some(std::sync::Arc::new(rev));
            return;
        }
        K::PPrChange => {
            para_rev.ppr_change = Some(rev);
            return;
        }
        K::NumberingChange => {
            para_rev.num.push(rev);
            return;
        }
        K::Ins | K::Del | K::MoveFrom | K::MoveTo if in_ppr && in_rpr => {
            para_rev.mark.push(rev);
            return;
        }
        K::Ins | K::Del | K::MoveFrom | K::MoveTo if in_numpr => {
            para_rev.num.push(rev);
            return;
        }
        K::Ins | K::Del if in_trpr => At::Row(row),
        K::TrPrChange => At::Row(row),
        K::TblPrExChange => At::RowEx(row),
        K::TblPrChange | K::SectPrChange => At::Table,
        K::TblGridChange => At::Grid,
        K::CellIns | K::CellDel | K::CellMerge | K::TcPrChange => At::Cell(row, cell),
        _ => return,
    };
    if let Some(b) = stack.last_mut() {
        b.revs.push(TableRev { at, rev });
    }
}

/// **Put a bookmark mark where it was in the file.** Inside a paragraph it
/// goes into the paragraph at the length of the text so far. Outside, in a
/// table between rows or cells it goes to the table, and between blocks it
/// waits (`pending`) for the block that follows: a paragraph takes it as a
/// mark before it, a table likewise; at the end of a cell or the document
/// it goes after the last block ([`pending_to_last`]).
fn place_mark(
    mut m: typeset::BookmarkMark,
    para: &Option<Vec<Run>>,
    para_marks: &mut Vec<typeset::BookmarkMark>,
    pending: &mut Vec<typeset::BookmarkMark>,
    stack: &mut [TblBuild],
) {
    if let Some(runs) = para {
        m.off = runs.iter().map(|r| r.text.len()).sum();
        m.place = typeset::MarkPlace::In;
        para_marks.push(m);
        return;
    }
    if let Some(b) = stack.last_mut() {
        if b.in_row && !b.in_cell {
            b.marks.push(typeset::TableMark { at: typeset::TableAt::Cell(b.rows.len(), b.row.len()), mark: m });
            return;
        }
        if !b.in_row {
            b.marks.push(typeset::TableMark { at: typeset::TableAt::Row(b.rows.len()), mark: m });
            return;
        }
    }
    m.place = typeset::MarkPlace::Before;
    pending.push(m);
}

/// The marks that waited at the end of a run of blocks go after its last
/// paragraph. When there is none the marks cannot be kept (a cell with no
/// paragraph is not valid)
fn pending_to_last(paras: &mut [Paragraph], pending: &mut Vec<typeset::BookmarkMark>) {
    let Some(p) = paras.last_mut() else {
        pending.clear();
        return;
    };
    let len = p.text_len();
    for mut m in pending.drain(..) {
        m.place = typeset::MarkPlace::After;
        m.off = len;
        p.bookmarks.push(m);
    }
    p.sort_marks();
}

/// 入れ子の表に入る前の、外側のセルと行の読みかけ
#[derive(Default)]
pub(super) struct SavedCell {
    span: u8,
    vmerge: VMerge,
    valign: Option<book::VAlign>,
    shade: Option<Option<String>>,
    shade_kept: Option<Box<typeset::KeptAttrs>>,
    borders: typeset::CellBorders,
    mar: Option<[f32; 4]>,
    fit: bool,
    tate: bool,
    grid_before: u8,
    grid_after: u8,
    row_twips: Option<u32>,
    row_exact: bool,
    row_keep: bool,
    row_header: bool,
}

/// **run の書体を、字の種類で選ぶ。** Word は和文(全角)を `w:eastAsia` の書体、
/// 欧文(半角)を `w:ascii` / `w:hAnsi` の書体で組みます。模型は run に書体を
/// 1つしか持てないので、**和文を含む run は和文の書体**(言っていなければ
/// `None` = 文書の既定の和文の書体)、半角だけの run は欧文の書体にします。
/// `w:hint="eastAsia"` の run は半角も和文の書体です
pub(super) fn erabu_font(text: &str, ea: &Option<String>, latin: &Option<String>, hint_ea: bool) -> Option<String> {
    let wabun = hint_ea || typeset::font::east_asian_text(text, hint_ea);
    if wabun {
        ea.clone()
    } else {
        latin.clone().or_else(|| ea.clone())
    }
}

/// **run の字を、和文と欧文の塊に切る。** 返りは (字, 和文か)。欧文の書体が無い、
/// `w:hint="eastAsia"`、全部同じ種類、のときは 1 つのまま。空白は前の塊に付ける
/// (Word も空白は前後の字の書体に従う)
pub(super) fn kiru_moji(text: &str, ea: &Option<String>, latin: &Option<String>, hint_ea: bool) -> Vec<(String, bool)> {
    // Which face a character takes follows the block it is in, not whether
    // it is ASCII (ECMA-376 17.3.2.26). EN DASH is a High ANSI character,
    // so ` – December` stays in one Latin piece (2026-09-21)
    let wa_of = |c: char| typeset::font::east_asian_slot(c, hint_ea);
    // The hint only moves the ambiguous characters to the East Asian slot; ASCII stays in the
    // ASCII slot (17.3.2.26), so a run with `w:hint="eastAsia"` and no `w:eastAsia` keeps its
    // Latin face for its Latin text
    let wabun_all = latin.is_none() || latin == ea;
    let hitotsu = text.chars().all(wa_of) || !text.chars().any(wa_of);
    if wabun_all || hitotsu {
        return vec![(text.to_string(), text.chars().any(wa_of))];
    }
    typeset::font::split_by_slot(text, hint_ea)
}

/// twip → mm(1twip = 1/20pt)
pub(super) fn twip_mm(v: f32) -> f32 {
    v * 25.4 / (20.0 * 72.0)
}

/// The tags of an XML fragment, each from its `<` to its `>` (quotes in
/// attribute values are respected). Text, comments and processing
/// instructions are left out.
fn xml_tags(raw: &str) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let s = i;
        let mut q: Option<u8> = None;
        i += 1;
        while i < bytes.len() {
            match (q, bytes[i]) {
                (None, b'"') | (None, b'\'') => q = Some(bytes[i]),
                (Some(c), b) if c == b => q = None,
                (None, b'>') => break,
                _ => {}
            }
            i += 1;
        }
        let end = (i + 1).min(raw.len());
        let t = &raw[s..end];
        if !t.starts_with("<!") && !t.starts_with("<?") {
            out.push(t);
        }
        i += 1;
    }
    out
}


/// 原文が使う接頭辞の宣言を ` xmlns:…="…"` の並びとして作る。
/// 解決できない接頭辞があれば None(壊れた XML を書かないため)。
///
/// `skip_self` を立てると、**原文の根の要素が自分で宣言している接頭辞を
/// 出さない**。LibreOffice の書き出す `<m:oMath xmlns:m="…">` がこれで、
/// 重ねて付けると属性が二重になって XML が壊れる(Word は開けない)
pub(super) fn ns_attrs(
    raw: &str,
    decls: &std::collections::BTreeMap<String, String>,
    skip_self: bool,
) -> Option<String> {
    // 既定で分かっているもの(原本に宣言が無くても標準の URI)
    const KNOWN: &[(&str, &str)] = &[
        ("w", "http://schemas.openxmlformats.org/wordprocessingml/2006/main"),
        ("m", "http://schemas.openxmlformats.org/officeDocument/2006/math"),
        ("r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships"),
        ("wp", "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"),
        ("a", "http://schemas.openxmlformats.org/drawingml/2006/main"),
        ("pic", "http://schemas.openxmlformats.org/drawingml/2006/picture"),
        ("v", "urn:schemas-microsoft-com:vml"),
        ("o", "urn:schemas-microsoft-com:office:office"),
        ("w10", "urn:schemas-microsoft-com:office:word"),
        ("mc", "http://schemas.openxmlformats.org/markup-compatibility/2006"),
        ("wp14", "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing"),
        ("w14", "http://schemas.microsoft.com/office/word/2010/wordml"),
        ("w15", "http://schemas.microsoft.com/office/word/2012/wordml"),
        ("wps", "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"),
        ("wpg", "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"),
        ("a14", "http://schemas.microsoft.com/office/drawing/2010/main"),
    ];
    // The prefixes the fragment uses, from its element and attribute names.
    // Only the inside of a tag counts: text and attribute values are skipped
    // (an odt's attributes carried as escaped text in `a:ext`, such as
    // ` text:anchor-type="paragraph"`, looked like prefixes `text` and `draw`
    // that cannot be resolved, and the whole shape of an odt saved as a docx
    // was dropped when the docx was read again, 2026-11-04)
    let is_name = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let tags = xml_tags(raw);
    let mut used: Vec<std::collections::BTreeSet<String>> = Vec::new();
    for t in &tags {
        let mut here: std::collections::BTreeSet<String> = Default::default();
        let bytes = t.as_bytes();
        let mut i = 1;
        // The element name, then each attribute name before its `=`
        let mut first = true;
        while i < bytes.len() {
            if bytes[i] == b'"' || bytes[i] == b'\'' {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                i += 1;
                continue;
            }
            if is_name(bytes[i]) || bytes[i] == b'/' && first && i == 1 {
                let mut j = i;
                if bytes[j] == b'/' {
                    j += 1;
                }
                let s = j;
                while j < bytes.len() && (is_name(bytes[j]) || bytes[j] == b':') {
                    j += 1;
                }
                let name = &t[s..j];
                if let Some(c) = name.find(':') {
                    let after_eq = t[j..].trim_start().starts_with('=');
                    if first || after_eq {
                        here.insert(name[..c].to_string());
                    }
                }
                first = false;
                i = j.max(i + 1);
                continue;
            }
            i += 1;
        }
        // The prefixes `mc:Choice` lists in `Requires` have to be in scope (ECMA-376 Part 3, 10.1.2.1)
        if t.starts_with("<mc:Choice") {
            if let Some(i) = t.find("Requires=\"") {
                let v = &t[i + "Requires=\"".len()..];
                for q in v[..v.find('"').unwrap_or(v.len())].split_whitespace() {
                    here.insert(q.to_string());
                }
            }
        }
        used.push(here);
    }
    // 原文の根の要素が自分で宣言している分は出さない(二重宣言を作らない)
    let decls_in = |t: &str| -> Vec<String> {
        t.match_indices("xmlns:")
            .filter(|(at, _)| *at > 0 && t.as_bytes()[at - 1].is_ascii_whitespace())
            .map(|(at, _)| {
                let s = at + "xmlns:".len();
                let n: usize = t[s..].bytes().take_while(|c| is_name(*c)).count();
                t[s..s + n].to_string()
            })
            .collect()
    };
    let self_decls: std::collections::BTreeSet<String> = if skip_self {
        tags.first().map(|t| decls_in(t)).unwrap_or_default().into_iter().collect()
    } else {
        Default::default()
    };
    // A prefix declared on an element inside the fragment (Word writes
    // `xmlns:adec` on the decorative marker of a group) needs nothing from
    // us where it is in scope. Until 2026-09-19 such a fragment was dropped as
    // unresolvable, and with it the page-high band of Word's resume template.
    // A declaration covers the element it is on and what is inside it: a
    // prefix used elsewhere in the fragment is still ours to declare (2026-12-19,
    // an `mc:AlternateContent` whose Choice declares `v` and `o` on an inner
    // element and whose Fallback uses them)
    let mut prefixes: std::collections::BTreeSet<String> = Default::default();
    let mut scope: Vec<Vec<String>> = Vec::new();
    for (t, u) in tags.iter().zip(&used) {
        if t.starts_with("</") {
            scope.pop();
            continue;
        }
        let own = decls_in(t);
        for p in u {
            if !own.contains(p) && !scope.iter().any(|d| d.contains(p)) {
                prefixes.insert(p.clone());
            }
        }
        if !t.ends_with("/>") {
            scope.push(own);
        }
    }
    prefixes.remove("xmlns");
    let mut out = String::new();
    for p in &prefixes {
        // `xml:` は XML の定めで**最初から結びついている**。宣言してはいけないし、
        // 解決できない接頭辞として数えてもいけない。
        // LibreOffice の数式は `<m:t xml:space="preserve">` を書くので、
        // ここで弾いていた頃は数式が丸ごと落ちていた(2026-08-10、実物で判明)
        if p == "w" || p == "xml" || self_decls.contains(p) {
            continue; // root で宣言済み / XML の既定 / 原文が自分で宣言している
        }
        let uri = decls
            .get(p)
            .map(|s| s.as_str())
            .or_else(|| KNOWN.iter().find(|(k, _)| k == p).map(|(_, v)| *v))?;
        out.push_str(&format!(" xmlns:{p}=\"{uri}\""));
    }
    Some(out)
}

/// The character-unit indents of a `w:ind` (ECMA-376 17.3.1.12: `leftChars`, `rightChars`,
/// `firstLineChars`, `hangingChars`, in hundredths of a character) as the file wrote them, with
/// the twips the reader made of the element, or `None` when the element has none of them
fn ind_chars_of(e: &quick_xml::events::BytesStart, left: i32, right: i32, first: i32) -> Option<Box<typeset::IndChars>> {
    let get = |n: &str| attr(e, n).and_then(|v| v.parse::<i32>().ok());
    let c = typeset::IndChars {
        left: get("leftChars"),
        right: get("rightChars"),
        first_line: get("firstLineChars"),
        hanging: get("hangingChars"),
        zero: [
            attr(e, "left").is_some_and(|v| v == "0"),
            attr(e, "right").is_some_and(|v| v == "0"),
            attr(e, "firstLine").is_some_and(|v| v == "0") || attr(e, "hanging").is_some_and(|v| v == "0"),
        ],
        bare: e.attributes().next().is_none(),
        at: [left, right, first],
    };
    (c.left.is_some() || c.right.is_some() || c.first_line.is_some() || c.hanging.is_some() || c.zero.contains(&true) || c.bare)
        .then(|| Box::new(c))
}

/// An empty element as the file wrote it, `<w:framePr w:x="1"/>`, from its start tag
fn element_as_written(e: &quick_xml::events::BytesStart) -> String {
    let mut out = format!("<{}", String::from_utf8_lossy(e.name().as_ref()));
    for a in e.attributes().flatten() {
        out.push_str(&format!(" {}=\"{}\"", String::from_utf8_lossy(a.key.as_ref()), String::from_utf8_lossy(&a.value)));
    }
    out.push_str("/>");
    out
}

/// The attributes of `e` named in `names` (local names, ECMA-376 17.3.2.6, 17.18.78), with the
/// colour the element stated (`at`), when there is any to keep
/// True when a `w:ind` says anything. An empty `<w:ind/>` says nothing (ECMA-376 17.3.1.12: every
/// attribute is optional and an absent one leaves the style's value), so the paragraph keeps the
/// indent of its style instead of an explicit zero
fn ind_states_something(e: &BytesStart) -> bool {
    e.attributes().flatten().any(|a| {
        let k = String::from_utf8_lossy(a.key.as_ref()).to_string();
        matches!(k.rsplit(':').next().unwrap_or(""),
            "left" | "leftChars" | "start" | "startChars" | "right" | "rightChars" | "end" | "endChars"
            | "firstLine" | "firstLineChars" | "hanging" | "hangingChars")
    })
}

/// Every slot of `w:rFonts` (ECMA-376 17.3.2.26): the four font names, their theme names and the hint
const RFONTS_ATTRS: &[&str] = &["hint", "ascii", "hAnsi", "eastAsia", "cs", "asciiTheme", "hAnsiTheme", "eastAsiaTheme", "cstheme"];

/// Run properties kept as written (see [`typeset::CharFormat::rpr_raw`]): the ones the model has no
/// field for, and an explicit off value, which overrides a style's (ECMA-376 17.7.2)
fn rpr_raw_wanted(e: &BytesStart) -> bool {
    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
    let val = attr(e, "val");
    let off = matches!(val.as_deref(), Some("0" | "false" | "off"));
    match name.as_str() {
        "w:position" | "w:bdr" | "w:smallCaps" | "w:dstrike" | "w:outline" | "w:shadow" | "w:emboss"
        | "w:imprint" | "w:effect" | "w:em" | "w:cs" => true,
        "w:noProof" | "w:caps" => off,
        "w:spacing" => val.as_deref().and_then(|v| v.parse::<f32>().ok()) == Some(0.0),
        "w:highlight" => val.as_deref() == Some("none"),
        "w14:ligatures" | "w14:numForm" | "w14:numSpacing" | "w14:cntxtAlts" => true,
        _ => w14_text_effect(&name),
    }
}

/// The text effects of `w:rPr` that Word 2010 added (MS-DOCX 2.6.2.x, `w14:` namespace): an outline,
/// a fill, a shadow, a reflection, a glow, a 3-D scene and 3-D properties. They have children, so
/// they are kept as the whole element
fn w14_text_effect(qname: &str) -> bool {
    matches!(qname, "w14:textOutline" | "w14:textFill" | "w14:shadow" | "w14:reflection" | "w14:glow"
        | "w14:scene3d" | "w14:props3d")
}

fn keep_rpr_raw(fmt: &mut typeset::CharFormat, e: &BytesStart) {
    let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
    keep_rpr_raw_text(fmt, name, element_as_written(e));
}

fn keep_rpr_raw_text(fmt: &mut typeset::CharFormat, name: String, text: String) {
    let list = std::sync::Arc::make_mut(fmt.rpr_raw.get_or_insert_with(Default::default));
    list.retain(|(n, _)| *n != name);
    list.push((name, text));
}

fn kept_attrs(e: &BytesStart, names: &[&str], at: Option<String>) -> Option<Box<typeset::KeptAttrs>> {
    let attrs: Vec<(String, String)> = e.attributes().flatten()
        .filter_map(|a| {
            let k = String::from_utf8_lossy(a.key.as_ref()).to_string();
            let l = k.rsplit(':').next().unwrap_or(&k).to_string();
            names.contains(&l.as_str()).then(|| (format!("w:{l}"), unesc(&String::from_utf8_lossy(&a.value))))
        })
        .collect();
    (!attrs.is_empty()).then(|| Box::new(typeset::KeptAttrs { attrs, at }))
}

/// The key a paragraph's `w:beforeLines` and `w:afterLines` are kept with: the space before and after
/// in twips. They are written again only while the space is still what it was when the file was read
pub(super) fn spacing_key(before_pt: f32, after_pt: f32) -> String {
    format!("{}:{}", (before_pt * 20.0).round() as i64, (after_pt * 20.0).round() as i64)
}

/// What of a `w:shd` is kept besides its fill: all but `w:fill` when the element is not the plain
/// `w:val="clear" w:color="auto"` (a theme fill, a pattern)
fn kept_shd(e: &BytesStart, at: Option<String>) -> Option<Box<typeset::KeptAttrs>> {
    let mut k = kept_attrs(e, &["val", "color", "themeColor", "themeFill", "themeTint", "themeShade", "themeFillTint", "themeFillShade"], at)?;
    let plain = k.attrs.iter().all(|(n, v)| matches!((n.as_str(), v.as_str()), ("w:val", "clear") | ("w:color", "auto")));
    if plain { None } else { k.attrs.sort_by_key(|(n, _)| n != "w:val"); Some(k) }
}

/// A child of the paragraph mark's `w:rPr` (`w:pPr/w:rPr`) is kept as the file wrote it, except the
/// tracked changes of the mark (`w:ins`, `w:del`, `w:moveFrom`, `w:moveTo`: they have their own place,
/// 17.13.5.16) and what is not in the `w:` namespace
fn keep_mark_rpr(e: &BytesStart, name: &[u8], rev: &mut typeset::ParaRev) {
    // `w14:` effects are kept by name (a start tag with children is kept whole, where it is read)
    let binding = e.name();
    let q = String::from_utf8_lossy(binding.as_ref());
    let w14_flat = q.starts_with("w14:") && !w14_text_effect(&q);
    if matches!(name, b"ins" | b"del" | b"moveFrom" | b"moveTo" | b"rPrChange" | b"rPr") || !(q.starts_with("w:") || w14_flat) {
        return;
    }
    rev.mark_rpr.get_or_insert_with(Default::default).xml.push_str(&element_as_written(e));
}

/// What a content control that is open has written so far (see [`typeset::SdtRaw`])
#[derive(Default)]
struct SdtFrame {
    /// Where the `w:sdt` starts in the text
    start: usize,
    /// A control that holds whole paragraphs: carried by the paragraphs (`Paragraph::sdt_open`);
    /// whether a paragraph has taken its start
    block: Option<std::sync::Arc<typeset::SdtRaw>>,
    taken: bool,
    /// What the control showed the app (`sdt_cur`) once its content started
    cur: Option<Box<typeset::Sdt>>,
    pr: Option<String>,
    end_pr: Option<String>,
    raw: Option<std::sync::Arc<typeset::SdtRaw>>,
}

/// The innermost content control kept for the file among the open ones
fn cur_sdt_raw(frames: &[SdtFrame]) -> Option<std::sync::Arc<typeset::SdtRaw>> {
    frames.iter().rev().find_map(|f| f.raw.clone())
}

/// A drawing kept as an anchor (a whole run) goes back inside the content controls of the file it
/// was in, as a picture control holds one (ECMA-376 17.5.2.28, `w:picture`)
fn sdt_around(run: String, frames: &[SdtFrame]) -> String {
    let mut chain = Vec::new();
    let mut at = cur_sdt_raw(frames);
    while let Some(r) = at {
        at = r.outer.clone();
        if !r.block {
            chain.push(r);
        }
    }
    if chain.is_empty() {
        return run;
    }
    chain.reverse();
    let mut out = String::new();
    for r in &chain {
        out.push_str(&format!("<w:sdt>{}{}<w:sdtContent>", r.pr, r.end_pr.as_deref().unwrap_or("")));
    }
    out.push_str(&run);
    for _ in &chain {
        out.push_str("</w:sdtContent></w:sdt>");
    }
    out
}

/// The element that starts at `start` in `xml` (a start tag named as `e`), up to its end tag.
/// For an element that cannot hold itself
fn element_text<'a>(xml: &'a str, start: usize, e: &quick_xml::events::BytesStart) -> Option<&'a str> {
    let close = format!("</{}>", String::from_utf8_lossy(e.name().as_ref()));
    let i = xml.get(start..)?.find(&close)?;
    xml.get(start..start + i + close.len())
}

/// Does the content control that starts `xml` hold only whole paragraphs (the content of a
/// block-level `w:sdt`, ECMA-376 17.5.2.34), at least one? Anything else (a table, a row, a cell)
/// is not carried by the paragraphs
fn block_sdt_of_paragraphs(xml: &str) -> bool {
    let mut r = Reader::from_str(xml);
    let mut stack: Vec<Vec<u8>> = Vec::new();
    let mut paragraphs = 0usize;
    loop {
        match r.read_event() {
            Ok(ev @ (Event::Start(_) | Event::Empty(_))) => {
                let (Event::Start(e) | Event::Empty(e)) = &ev else { return false };
                let ln = e.local_name().as_ref().to_vec();
                // Only the children of the control's own content count: a control inside a paragraph
                // holds runs
                if stack.len() == 2 && stack.last().is_some_and(|p| p == b"sdtContent") {
                    if !matches!(ln.as_slice(), b"p" | b"sdt" | b"bookmarkStart" | b"bookmarkEnd" | b"proofErr") {
                        return false;
                    }
                    if ln == b"p" {
                        paragraphs += 1;
                    }
                }
                if matches!(ev, Event::Start(_)) {
                    stack.push(ln);
                }
            }
            Ok(Event::End(_)) => {
                stack.pop();
                if stack.is_empty() {
                    return paragraphs > 0;
                }
            }
            Ok(Event::Eof) | Err(_) => return false,
            _ => {}
        }
    }
}

/// A picture kept in two forms: `mc:AlternateContent` (ECMA-376 Part 3, 10.1) whose `mc:Choice`
/// and `mc:Fallback` each hold exactly one `w:drawing`, `w:pict` or `w:object`. `xml` starts at the
/// opening tag. Returns the length of the whole element, the inside of the first Choice and the
/// inside of the first Fallback; `None` for any other content (text runs, properties), which the
/// reader goes on to read as it always did
fn picture_alt_parts(xml: &str) -> Option<(usize, String, Option<String>)> {
    let mut r = Reader::from_str(xml);
    let mut depth = 0usize;
    let mut kids = 0usize;
    let mut inner_start = 0usize;
    let mut is_choice = false;
    let (mut choice, mut fallback) = (None::<String>, None::<String>);
    loop {
        let before = r.buffer_position() as usize;
        match r.read_event().ok()? {
            Event::Start(e) => {
                let ln = e.local_name();
                match depth {
                    0 if ln.as_ref() != b"AlternateContent" => return None,
                    1 => {
                        is_choice = match ln.as_ref() {
                            b"Choice" => true,
                            b"Fallback" => false,
                            _ => return None,
                        };
                        inner_start = r.buffer_position() as usize;
                        kids = 0;
                    }
                    2 => {
                        kids += 1;
                        if kids > 1 || !matches!(ln.as_ref(), b"drawing" | b"pict" | b"object") {
                            return None;
                        }
                    }
                    _ => {}
                }
                depth += 1;
            }
            Event::Empty(_) if (1..=2).contains(&depth) => return None,
            Event::Text(t) if depth == 2 && !t.iter().all(|b| b.is_ascii_whitespace()) => return None,
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 1 {
                    let inner = xml[inner_start..before].trim().to_string();
                    if kids != 1 {
                        return None;
                    }
                    if is_choice {
                        choice.get_or_insert(inner);
                    } else {
                        fallback.get_or_insert(inner);
                    }
                } else if depth == 0 {
                    return Some((r.buffer_position() as usize, choice?, fallback));
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// 原文が使う接頭辞(`wp14:` など)の宣言を付けた `<w:r>` に包む。
/// 解決できない接頭辞があれば None(壊れた XML を書かないため)。
pub(super) fn wrap_with_ns(raw: &str, decls: &std::collections::BTreeMap<String, String>) -> Option<String> {
    // 包む `<w:r>` は新しく建てる外側の要素なので、原文の自前宣言は内側に残る。
    // よって skip_self は立てない(内と外で同じ接頭辞を宣言しても壊れない)
    let attrs = ns_attrs(raw, decls, false)?;
    Some(format!("<w:r{attrs}>{raw}</w:r>"))
}

/// The drawings of a header or footer part with the index of the paragraph that holds each.
fn hf_anchors_of(hdoc: &typeset::Document) -> (Vec<String>, Vec<usize>) {
    let (mut anchors, mut paras) = (Vec::new(), Vec::new());
    for (k, p) in hdoc.paragraphs().enumerate() {
        for a in p.anchors.iter().filter(|a| a.contains("<w:drawing") || a.contains("<w:pict")) {
            anchors.push(a.clone());
            paras.push(k);
        }
    }
    (anchors, paras)
}

/// 数式(OMML)の原文を、段落の控え(anchors)に置ける形にする。
///
/// **`<w:r>` に包んではいけない。** `m:oMath` と `m:oMathPara` は
/// 型の定めの上で run の中身ではなく、`w:p` の直下に run と**並ぶ**物なので、
/// run に入れると Word が開けない XML になる。だから包まずに、
/// 足りない接頭辞の宣言を**元の開き札そのものへ**差し込む。
pub(super) fn carry_math(raw: &str, decls: &std::collections::BTreeMap<String, String>) -> Option<String> {
    let attrs = ns_attrs(raw, decls, true)?;
    if attrs.is_empty() {
        return Some(raw.to_string());
    }
    // 開き札の名前の直後(`<m:oMath` の後ろ)に差し込む
    let at = raw.find([' ', '>', '/'])?;
    Some(format!("{}{}{}", &raw[..at], attrs, &raw[at..]))
}

/// 数式の画像の代替テキストに付ける印。**この印で始まるものだけ**を原文と
/// 見なす — 人が書いた説明文を式と読み違えない。読み書きの両側で使う
pub(super) const TEX_SIRUSI: &str = "officework:tex:";

/// The pictures a floating group (`wpg:wgp`) holds, one entry per
/// `pic:pic`, each keeping the `pic:pic` element as its mark.
///
/// A group draws its own children, so the whole anchor is one drawing with
/// several pictures in it. The paper side opens the group into one anchor
/// per child and finds the bytes again by that mark. Word's ticket template
/// draws a plum branch and a scroll banner this way, and neither appeared
/// (2026-09-20).
///
/// An SVG picture (`asvg:svgBlip`) keeps the PNG of `a:blip r:embed`, which
/// is the first relationship in the element and the one we can draw.
///
/// A `wps:wsp` whose `wps:spPr` holds an `a:blipFill` (ECMA-376 20.1.8.14)
/// is a shape filled with a picture, and it draws that picture over its own
/// box. Word's restaurant brochure fills a panel of the fold with a photo
/// that way (2026-09-21).
pub(super) fn group_pictures(
    raw: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
) -> Vec<typeset::InlineImage> {
    let mut out = Vec::new();
    if !raw.contains("<wpg:wgp") || !raw.contains("<wp:anchor") || !raw.contains("<wp:wrapNone") {
        return out;
    }
    let mut at = 0usize;
    loop {
        let next = [("<pic:pic", "</pic:pic>"), ("<wps:wsp", "</wps:wsp>")]
            .into_iter()
            .filter_map(|(o, c)| raw[at..].find(o).map(|i| (at + i, c)))
            .min_by_key(|(i, _)| *i);
        let Some((s, close)) = next else { break };
        let Some(e) = raw[s..].find(close).map(|i| s + i + close.len()) else {
            break;
        };
        let ko = &raw[s..e];
        at = e;
        if ko.starts_with("<wps:wsp") && !shape_has_picture_fill(ko) {
            continue;
        }
        let bytes = ko
            .find("r:embed=\"")
            .map(|i| i + 9)
            .and_then(|i| ko[i..].find('"').map(|x| &ko[i..i + x]))
            .and_then(|rid| media.get(rid).cloned());
        let Some(bytes) = bytes else { continue };
        let emu = |key: &str| -> f32 {
            ko.find("<a:ext ")
                .and_then(|i| {
                    let e = ko[i..].find('>')? + i;
                    let k = format!("{key}=\"");
                    let j = ko[i..e].find(&k)? + i + k.len();
                    ko[j..e].find('"').and_then(|x| ko[j..j + x].parse::<f32>().ok())
                })
                .unwrap_or(0.0)
        };
        out.push(typeset::InlineImage {
            bytes,
            w_mm: emu("cx") / 36000.0,
            h_mm: emu("cy") / 36000.0,
            tex: None,
            src: None,
            off: usize::MAX,
            shape: Some(ko.to_string()),
            fill: None,
            parts: Vec::new(),
            valign: Default::default(),
        });
    }
    out
}

/// The pictures (`pic:pic`) of an inline group, each with its box as
/// fractions of the group's box: a child's `a:off` / `a:ext` are in the
/// group's `a:chOff` / `a:chExt` coordinates (ECMA-376 20.1.7.6). A picture
/// in a group nested inside is taken in the outer group's coordinates
fn inline_group_pictures(
    raw: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
) -> Vec<(std::sync::Arc<Vec<u8>>, [f32; 4])> {
    let num = |seg: &str, tag: &str, key: &str| -> Option<f32> {
        let i = seg.find(tag)?;
        let e = seg[i..].find('>')? + i;
        let k = format!("{key}=\"");
        let j = seg[i..e].find(&k)? + i + k.len();
        seg[j..e].find('"').and_then(|x| seg[j..j + x].parse::<f32>().ok())
    };
    let Some(gi) = raw.find("<wpg:grpSpPr") else { return Vec::new() };
    let gp = &raw[gi..raw[gi..].find("</wpg:grpSpPr>").map_or(raw.len(), |e| gi + e)];
    let (ox, oy) = (num(gp, "<a:chOff", "x").unwrap_or(0.0), num(gp, "<a:chOff", "y").unwrap_or(0.0));
    let (cw, ch) = match (num(gp, "<a:chExt", "cx"), num(gp, "<a:chExt", "cy")) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => (w, h),
        _ => match (num(gp, "<a:ext", "cx"), num(gp, "<a:ext", "cy")) {
            (Some(w), Some(h)) if w > 0.0 && h > 0.0 => (w, h),
            _ => return Vec::new(),
        },
    };
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(s) = raw[at..].find("<pic:pic").map(|i| at + i) {
        let Some(e) = raw[s..].find("</pic:pic>").map(|i| s + i) else { break };
        let ko = &raw[s..e];
        at = e;
        let bytes = ko
            .find("r:embed=\"")
            .map(|i| i + 9)
            .and_then(|i| ko[i..].find('"').map(|x| &ko[i..i + x]))
            .and_then(|rid| media.get(rid).cloned());
        let sp = ko.find("<pic:spPr").map_or(ko, |i| &ko[i..]);
        let (Some(bytes), Some(x), Some(y), Some(w), Some(h)) = (
            bytes,
            num(sp, "<a:off", "x"),
            num(sp, "<a:off", "y"),
            num(sp, "<a:ext", "cx"),
            num(sp, "<a:ext", "cy"),
        ) else {
            continue;
        };
        out.push((bytes, [(x - ox) / cw, (y - oy) / ch, w / cw, h / ch]));
    }
    out
}

/// The display image of a SmartArt whose drawing part was read (kept in `media` under its
/// `r:dm`, see `read`): an inline one stands in the line, a floating one is placed by its
/// anchor on the paper side (`off == usize::MAX`, no bytes). `None` for any other drawing
/// The vertical `wp:effectExtent` of an inline drawing (ECMA-376 20.4.2.6) as the way it
/// stands in its line; the default when it has none or the drawing floats
pub(super) fn effect_valign(raw: &str) -> typeset::ImgVAlign {
    if !raw.contains("<wp:inline") {
        return Default::default();
    }
    let Some(i) = raw.find("<wp:effectExtent") else { return Default::default() };
    let head = &raw[i..i + raw[i..].find('>').unwrap_or(0)];
    let emu = |k: &str| attr_str_opt(head, k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0).max(0.0) / 36000.0;
    let (top_mm, bottom_mm) = (emu("t"), emu("b"));
    if top_mm > 0.0 || bottom_mm > 0.0 {
        typeset::ImgVAlign::Effect { top_mm, bottom_mm }
    } else {
        Default::default()
    }
}

pub(super) fn diagram_image(
    raw: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
) -> Option<typeset::InlineImage> {
    let dm = super::diagram::diagram_data_id(raw)?;
    let dsp = String::from_utf8(media.get(&dm)?.to_vec()).ok()?;
    let disp = super::diagram::diagram_display(raw, &dsp)?;
    let i = raw.find("<wp:extent")?;
    let head = &raw[i..i + raw[i..].find('>')?];
    let emu = |k: &str| attr_str_opt(head, k).and_then(|v| v.parse::<f32>().ok());
    let (w_mm, h_mm) = (emu("cx")? / 36000.0, emu("cy")? / 36000.0);
    let floating = raw.contains("<wp:anchor");
    Some(typeset::InlineImage {
        bytes: std::sync::Arc::new(Vec::new()),
        w_mm,
        h_mm,
        tex: None,
        src: None,
        off: if floating { usize::MAX } else { 0 },
        shape: Some(disp),
        fill: None,
        parts: Vec::new(),
        valign: effect_valign(raw),
    })
}

/// Does the drawing wrap text around itself (`wp:wrapSquare`, `wp:wrapTight`, `wp:wrapThrough`
/// or `wp:wrapTopAndBottom`, ECMA-376 20.4.2.17 to 20.4.2.20)?
pub(super) fn wraps_text(raw: &str) -> bool {
    ["<wp:wrapSquare", "<wp:wrapTight", "<wp:wrapThrough", "<wp:wrapTopAndBottom"].iter().any(|w| raw.contains(w))
}

/// 原文から表示用の画像を引く。EMU(914400/inch)→ mm は ÷36000。
#[cfg(test)]
pub(super) fn image_of(
    raw: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
) -> Option<typeset::InlineImage> {
    image_of_in(raw, media, true)
}

/// [`image_of`]; `in_body` is false inside a table cell, where a picture that wraps text still
/// stands in its line (the lines of a cell are not wrapped around floating drawings)
pub(super) fn image_of_in(
    raw: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    in_body: bool,
) -> Option<typeset::InlineImage> {
    let grab = |pat: &str| -> Option<String> {
        let i = raw.find(pat)? + pat.len();
        let end = raw[i..].find('"')? + i;
        Some(raw[i..end].to_string())
    };
    // **埋め込みの物(`w:object` の Excel など)と VML の絵**は `v:imagedata` の
    // `r:id` で実体を、`v:shape` の `style` の width/height(pt)で大きさを持つ
    // (2026-09-09)。実体は EMF/WMF で描けないことが多いが、大きさが分かれば
    // 同じ高さの場所を空けられるので、頁割りが Word と揃う(厚労省の収支
    // 決算書は 422pt の Excel の表がこれで、前は 1 頁少なかった)
    let vml = raw.contains("<v:imagedata");
    // A VML shape with `position:absolute` floats: Word draws it behind or
    // beside the text and it takes no room in the flow. Word's own resume
    // template puts a page-sized group of shapes in a table cell this way,
    // and laying it out pushed the whole first page down (2026-09-19).
    // An embedded object (`w:object`, the Excel sheets of the corpus) has no
    // `position`, so it still takes its own room
    if vml && raw.contains("position:absolute") {
        return None;
    }
    // The same for DrawingML: `wp:anchor` with `wp:wrapNone` floats over or
    // behind the text (ECMA-376 20.4.2.3). Word's resume template puts a
    // page-sized background picture in a cell that way
    //
    // A picture that wraps text (`wrapSquare`, `wrapTight`, `wrapThrough`, `wrapTopAndBottom`)
    // floats in the body too: the layout wraps the lines around it ([`typeset::wrap`]) and the
    // paper side places it by its anchor. In a table cell it stays in the line as before
    if raw.contains("<wp:anchor") && (raw.contains("<wp:wrapNone") || (in_body && wraps_text(raw))) {
        // A floating picture keeps its bytes and its anchor XML; the paper
        // side places it by the anchor, outside the text flow (2026-09-20:
        // the flowers of Word's menu template, the photos of its reports)
        //
        // A group holds a picture of its own, in the group's coordinates and
        // often more than one; [`group_pictures`] takes those.
        //
        // A shape filled with a picture (`a:blipFill` in `wps:spPr`, ECMA-376
        // 20.1.8.14) is one too. Word's event brochure has a page-sized
        // rectangle filled with its dark background picture behind the
        // text, alone in its anchor, and it was not drawn: the white text on
        // it was not visible (2026-10-16)
        if (raw.contains("<pic:pic") || shape_has_picture_fill(raw)) && !raw.contains("<wpg:wgp") {
            let rid = grab("r:embed=\"")?;
            let bytes = media.get(&rid)?.clone();
            let cx: f32 = grab("cx=\"")?.parse().ok()?;
            let cy: f32 = grab("cy=\"")?.parse().ok()?;
            return Some(typeset::InlineImage {
                bytes,
                w_mm: cx / 36000.0,
                h_mm: cy / 36000.0,
                tex: None,
                src: None,
                off: usize::MAX,
                shape: Some(raw.to_string()),
                fill: None,
                parts: Vec::new(),
                valign: Default::default(),
            });
        }
        return None;
    }
    // An inline group is a drawn shape: its shapes are drawn from the XML,
    // and the pictures in it are carried with their boxes in the group
    if raw.contains("<wp:inline") && raw.contains("<wpg:wgp") {
        let cx: f32 = grab("cx=\"")?.parse().ok()?;
        let cy: f32 = grab("cy=\"")?.parse().ok()?;
        return Some(typeset::InlineImage {
            bytes: std::sync::Arc::new(Vec::new()),
            w_mm: cx / 36000.0,
            h_mm: cy / 36000.0,
            tex: None,
            src: None,
            off: 0,
            shape: Some(raw.to_string()),
            fill: None,
            parts: inline_group_pictures(raw, media),
            valign: effect_valign(raw),
        });
    }
    let rid = grab("r:embed=\"").or_else(|| if vml { grab("<v:imagedata r:id=\"") } else { None });
    let bytes = match rid.and_then(|r| media.get(&r).cloned()) {
        Some(b) => b,
        None => {
            // A drawn shape in the line (a rule under a heading): no
            // picture, a preset geometry, and the size in wp:extent. It is
            // carried as an image with the XML in `shape` (2026-09-19)
            let kaku = raw.contains("<wp:inline")
                && raw.contains("<wps:wsp")
                && (raw.contains("<a:prstGeom") || raw.contains("<a:custGeom"));
            if !kaku {
                return None;
            }
            let cx: f32 = grab("cx=\"")?.parse().ok()?;
            let cy: f32 = grab("cy=\"")?.parse().ok()?;
            return Some(typeset::InlineImage {
                bytes: std::sync::Arc::new(Vec::new()),
                w_mm: cx / 36000.0,
                h_mm: cy / 36000.0,
                tex: None,
                src: None,
                off: 0,
                shape: Some(raw.to_string()),
                fill: None,
                parts: Vec::new(),
                valign: effect_valign(raw),
            });
        }
    };
    // wp:extent cx/cy(EMU)。無ければ表示しない(大きさを勝手に決めない)
    let pt_of = |key: &str| -> Option<f32> {
        // 頭に空白を付けて探す(`joinstyle="miter"` を拾わないため)
        let st = grab(" style=\"")?;
        let i = st.find(key)? + key.len();
        let v: String = st[i..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let n: f32 = v.parse().ok()?;
        // 単位は pt が普通。in / cm も一応
        let rest = &st[i + v.len()..];
        Some(if rest.starts_with("in") { n * 72.0 } else if rest.starts_with("cm") { n * 72.0 / 2.54 } else { n })
    };
    let (cx, cy): (f32, f32) = match (grab("cx=\"").and_then(|v| v.parse().ok()), grab("cy=\"").and_then(|v| v.parse().ok())) {
        (Some(cx), Some(cy)) => (cx, cy),
        _ => {
            let w = pt_of("width:")?;
            let h = pt_of("height:")?;
            (w * 12700.0, h * 12700.0)
        }
    };
    // **数式なら原文(LaTeX)が代替テキストに積んである。** 拾わないと、
    // こちらで書いた数式を開き直したとき絵のままで直せない
    let tex = grab("descr=\"")
        .filter(|d| d.starts_with(TEX_SIRUSI))
        .map(|d| unesc(&d[TEX_SIRUSI.len()..]));
    Some(typeset::InlineImage { bytes, w_mm: cx / 36000.0, h_mm: cy / 36000.0, tex, src: None,
        off: 0, shape: None, fill: fill_rect_of(raw), parts: Vec::new(), valign: effect_valign(raw) })
}

/// The fill rectangle of a stretched picture (`a:stretch/a:fillRect`, ECMA-376
/// 20.1.8.30) as the offsets (l, t, r, b) of each edge from the box, fractions
/// of its size (ST_Percentage, 100000 is the whole); `None` when all are 0
pub fn fill_rect_of(raw: &str) -> Option<[f32; 4]> {
    edge_shares(raw, "<a:fillRect")
}

/// **The part of a picture that is shown** (`a:srcRect`, ECMA-376
/// 20.1.8.55): how much is cut from each edge (l, t, r, b) as a fraction of
/// the picture's width or height; a negative value pads it. Word's business
/// card template cuts 3.7% from the left and right of its yellow half circle
/// (2026-10-16)
pub fn src_rect_of(raw: &str) -> Option<[f32; 4]> {
    edge_shares(raw, "<a:srcRect")
}

/// The l, t, r, b of the first `tag` in `raw`, in 1/100000ths
fn edge_shares(raw: &str, tag_name: &str) -> Option<[f32; 4]> {
    let i = raw.find(tag_name)?;
    let e = raw[i..].find('>').map_or(raw.len(), |e| i + e);
    let tag = &raw[i..e];
    let v = |name: &str| -> f32 {
        let pat = format!(" {name}=\"");
        tag.find(&pat)
            .and_then(|k| {
                let s = k + pat.len();
                tag[s..].find('"').and_then(|q| tag[s..s + q].parse::<f32>().ok())
            })
            .map_or(0.0, |n| n / 100_000.0)
    };
    let f = [v("l"), v("t"), v("r"), v("b")];
    (f != [0.0; 4]).then_some(f)
}

/// sectPr から用紙の寸法を読む(twip → mm)。
pub(super) fn parse_sect(raw: &str) -> typeset::PageSetup {
    let g = |el: &str, at: &str| -> Option<f32> {
        let i = raw.find(el)?;
        let head = &raw[i..(i + 200).min(raw.len())];
        let k = format!("{at}=\"");
        let s = head.find(&k)? + k.len();
        let e = head[s..].find('"')? + s;
        head[s..e].parse::<f32>().ok().map(twip_mm)
    };
    let d = typeset::PageSetup::default();
    // The columns (`w:cols`, ECMA-376 17.6.4): their number, space, line and own widths
    let (cols, col_spec) = typeset::PageSetup::columns_of(raw);
    // 負の余白は「紙の端からその距離で固定」(絶対値で持ち、印を立てる)
    let top = g("<w:pgMar", "w:top").unwrap_or(d.top_mm);
    let bottom = g("<w:pgMar", "w:bottom").unwrap_or(d.bottom_mm);
    typeset::PageSetup {
        w_mm: g("<w:pgSz", "w:w").unwrap_or(d.w_mm),
        h_mm: g("<w:pgSz", "w:h").unwrap_or(d.h_mm),
        left_mm: g("<w:pgMar", "w:left").unwrap_or(d.left_mm),
        right_mm: g("<w:pgMar", "w:right").unwrap_or(d.right_mm),
        top_mm: top.abs(),
        bottom_mm: bottom.abs(),
        columns: cols.clamp(1, 8),
        line_pitch_pt: grid_pitch_pt(raw),
        header_mm: g("<w:pgMar", "w:header").unwrap_or(d.header_mm),
        footer_mm: g("<w:pgMar", "w:footer").unwrap_or(d.footer_mm),
        // `snapToChars` snaps the characters to the grid as well (ECMA-376 17.18.14)
        char_grid: matches!(grid_type(raw).as_str(), "linesAndChars" | "snapToChars"),
        char_space_pt: grid_char_space_pt(raw),
        top_fixed: top < 0.0,
        bottom_fixed: bottom < 0.0,
        first_top_mm: None,
        first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None,
        page_fmt: page_fmt_of(raw),
        header_gap_mm: 0.0,
        footer_gap_mm: 0.0,
        borders: page_borders_of(raw),
        col_spec,
        line_num: typeset::LineNum::of(raw),
    }
}

/// **The page borders** (`w:pgBorders`, ECMA-376 17.6.10): the four sides with `w:val`,
/// `w:sz` (eighths of a point; points for an art border), `w:space` (points), `w:color`,
/// `w:shadow` and `w:frame`, and `w:offsetFrom`, `w:zOrder` and `w:display` of the element
fn page_borders_of(sect: &str) -> Option<typeset::PageBorders> {
    let i = sect.find("<w:pgBorders")?;
    let end = sect[i..].find("</w:pgBorders>").map_or(sect.len(), |e| i + e);
    let body = &sect[i..end];
    let attr = |tag: &str, name: &str| -> Option<String> {
        let k = format!(" {name}=\"");
        let s = tag.find(&k)? + k.len();
        let e = tag[s..].find('"')? + s;
        Some(tag[s..e].to_string())
    };
    let head = &body[..body.find('>').unwrap_or(body.len())];
    let mut out = typeset::PageBorders {
        from_text: attr(head, "w:offsetFrom").as_deref() == Some("text"),
        back: attr(head, "w:zOrder").as_deref() == Some("back"),
        display: match attr(head, "w:display").as_deref() {
            Some("firstPage") => typeset::BorderDisplay::FirstPage,
            Some("notFirstPage") => typeset::BorderDisplay::NotFirstPage,
            _ => typeset::BorderDisplay::AllPages,
        },
        ..Default::default()
    };
    for (n, name) in ["top", "left", "bottom", "right"].iter().enumerate() {
        let open = format!("<w:{name} ");
        let Some(k) = body.find(&open) else { continue };
        let tag = &body[k..k + body[k..].find('>').unwrap_or(body.len() - k)];
        let val = attr(tag, "w:val").unwrap_or_default();
        if val.is_empty() || val == "nil" || val == "none" {
            continue;
        }
        let (kind, art) = border_kind(&val);
        let sz = attr(tag, "w:sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        out.sides[n] = Some(typeset::PageBorder {
            kind,
            art,
            width_pt: if art { sz } else { sz / 8.0 }.max(0.25),
            space_pt: attr(tag, "w:space").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0),
            rgb: attr(tag, "w:color").and_then(|c| {
                (c.len() == 6).then(|| {
                    let h = |i: usize| u8::from_str_radix(&c[i..i + 2], 16).ok();
                    Some((h(0)?, h(2)?, h(4)?))
                })?
            }),
            shadow: matches!(attr(tag, "w:shadow").as_deref(), Some("1" | "true" | "on")),
            frame: matches!(attr(tag, "w:frame").as_deref(), Some("1" | "true" | "on")),
        });
    }
    out.sides.iter().any(|s| s.is_some()).then_some(out)
}

/// The line kind of a border's `w:val` (ECMA-376 17.18.2) and whether it is an art border
/// (a picture name). The kinds that are not one plain line are drawn as the nearest plain one
fn border_kind(val: &str) -> (typeset::BorderKind, bool) {
    use typeset::BorderKind as K;
    match val {
        "single" | "thick" | "wave" | "doubleWave" | "inset" | "outset" | "threeDEmboss"
        | "threeDEngrave" => (K::Solid, false),
        "double" | "triple" | "thinThickSmallGap" | "thickThinSmallGap" | "thinThickThinSmallGap"
        | "thinThickMediumGap" | "thickThinMediumGap" | "thinThickThinMediumGap"
        | "thinThickLargeGap" | "thickThinLargeGap" | "thinThickThinLargeGap" => (K::Double, false),
        "dotted" => (K::Dotted, false),
        "dashed" => (K::Dashed, false),
        "dashSmallGap" => (K::DashSmall, false),
        "dotDash" => (K::DotDash, false),
        "dotDotDash" => (K::DotDotDash, false),
        _ => (K::Solid, true),
    }
}

/// **The format of the section's page numbers** (`w:pgNumType w:fmt`,
/// ECMA-376 17.6.12). Without it they are decimal
fn page_fmt_of(sect: &str) -> typeset::NoteNumFmt {
    let Some(i) = sect.find("<w:pgNumType") else { return typeset::NoteNumFmt::Decimal };
    let Some(e) = sect[i..].find('>').map(|e| i + e) else { return typeset::NoteNumFmt::Decimal };
    let tag = &sect[i..e];
    match tag.find("w:fmt=\"").map(|k| k + 7) {
        Some(k) => match tag[k..].find('"') {
            Some(q) => typeset::NoteNumFmt::from_docx(&tag[k..k + q]),
            None => typeset::NoteNumFmt::Decimal,
        },
        None => typeset::NoteNumFmt::Decimal,
    }
}

/// `w:docGrid` の `w:type`(無ければ空)
fn grid_type(raw: &str) -> String {
    let Some(i) = raw.find("<w:docGrid") else { return String::new() };
    let head = &raw[i..(i + 200).min(raw.len())];
    let head = &head[..head.find('>').unwrap_or(head.len())];
    attr_str(head, "w:type")
}

/// `w:docGrid` の `w:charSpace`(1/4096 pt)を pt で。無ければ 0
fn grid_char_space_pt(raw: &str) -> f32 {
    let Some(i) = raw.find("<w:docGrid") else { return 0.0 };
    let head = &raw[i..(i + 200).min(raw.len())];
    let head = &head[..head.find('>').unwrap_or(head.len())];
    attr_str(head, "w:charSpace").parse::<f32>().map(|v| v / 4096.0).unwrap_or(0.0)
}

/// The line pitch (pt) of the section's `w:docGrid`. It applies for `w:type` `lines` and
/// `linesAndChars` (`default` draws no grid). `snapToChars` snaps the characters, and in a
/// vertical (`tbRl`) section its `w:linePitch` is the column pitch too: Word's PDF of a
/// Tochigi prefecture form sets its columns 33.55 pt apart, the `w:linePitch` of 671 twips.
/// A horizontal `snapToChars` section is not measured, so it keeps ignoring the line grid.
/// `w:linePitch` is in twips
fn grid_pitch_pt(raw: &str) -> f32 {
    let Some(i) = raw.find("<w:docGrid") else { return 0.0 };
    let head = &raw[i..(i + 200).min(raw.len())];
    let head = &head[..head.find('>').unwrap_or(head.len())];
    let at = |k: &str| -> Option<&str> {
        let s = head.find(&format!("{k}=\"")).map(|p| p + k.len() + 2)?;
        let e = head[s..].find('"')? + s;
        Some(&head[s..e])
    };
    match at("w:type") {
        Some("snapToChars") if !(raw.contains("textDirection") && raw.contains("tbRl")) => 0.0,
        Some("lines") | Some("linesAndChars") | Some("snapToChars") => {
            at("w:linePitch").and_then(|v| v.parse::<f32>().ok()).map(|v| v / 20.0).unwrap_or(0.0)
        }
        _ => 0.0,
    }
}

/// `settings.xml` の `w:footnotePr` / `w:endnotePr` から番号の書式を引く。
/// **その札の中の** `w:numFmt` だけを見る — 文書には他にも `w:numFmt` が
/// あるので、札の範囲を切らずに探すと隣の設定を拾う
fn note_num_fmt(sxml: &str, tag: &str) -> Option<typeset::NoteNumFmt> {
    let open = format!("<w:{tag}>");
    let close = format!("</w:{tag}>");
    let s0 = sxml.find(&open)? + open.len();
    let e0 = sxml[s0..].find(&close)? + s0;
    let seg = &sxml[s0..e0];
    let k = "<w:numFmt w:val=\"";
    let v0 = seg.find(k)? + k.len();
    let v1 = seg[v0..].find('"')? + v0;
    Some(typeset::NoteNumFmt::from_docx(&seg[v0..v1]))
}

/// `word/footnotes.xml`(`endnotes.xml`)から脚注の中身を読む。
///
/// 根は `w:footnotes`、その下に `w:footnote` が並ぶ。**`w:type` の付いたものは
/// 本物の脚注ではない**(仕切り線 `separator` と、続きの仕切り
/// `continuationSeparator`)ので飛ばす — 数に入れると番号が2つずれる。
///
/// 中の段落は本文とまったく同じ形なので、**本文の読み手を借りる** —
/// 一つぶんを `w:body` に包み直して通す(根の名前空間の宣言も持ち越す)。
pub(super) fn parse_notes(
    xml: &str,
    endnote: bool,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
) -> (Vec<typeset::Footnote>, Vec<String>) {
    let mut out = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    // 根の開き札(名前空間の宣言つき)。包み直すときにそのまま使う
    let Some(head_end) = xml.find('>') else { return (out, taken) };
    let root = &xml[..head_end + 1];
    let decls = root
        .find(char::is_whitespace)
        .map(|i| &root[i..root.len() - 1])
        .unwrap_or("")
        .trim_end_matches('/');

    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        let start_pos = r.buffer_position() as usize;
        match r.read_event_into(&mut buf) {
            Err(_) | Ok(Event::Eof) => break,
            Ok(Event::Start(e)) if local(e.name().as_ref()) == b"footnote"
                || local(e.name().as_ref()) == b"endnote" =>
            {
                let id = attr(&e, "id").unwrap_or_default();
                // 仕切り線の定義は脚注ではない
                let kind = attr(&e, "type").unwrap_or_default();
                // **id は種類に関わらず取られている。** 仕切りの id を
                // 控えておかないと、新しい注に同じ番号を選んでしまう
                if !id.is_empty() {
                    taken.push(id.clone());
                }
                let name = e.name().to_owned();
                if r.read_to_end_into(name, &mut Vec::new()).is_err() {
                    break;
                }
                if !kind.is_empty() || id.is_empty() {
                    continue;
                }
                let end = r.buffer_position() as usize;
                let raw = &xml[start_pos..end];
                // 中身だけ取り出して w:body に包み直す
                let Some(inner0) = raw.find('>') else { continue };
                let Some(inner1) = raw.rfind("</") else { continue };
                let inner = &raw[inner0 + 1..inner1];
                let wrapped = format!(
                    "<w:document{decls}><w:body>{inner}</w:body></w:document>");
                let (d, _) = parse_document_with(&wrapped, media);
                out.push(typeset::Footnote {
                    id,
                    endnote,
                    paragraphs: d.paragraphs().cloned().collect(),
                    added: false,
                });
            }
            _ => {}
        }
        buf.clear();
    }
    (out, taken)
}

/// 脚注・文末脚注の印を run として置く。
///
/// **印の run は字を持たない**(`<w:r><w:footnoteReference w:id="2"/></w:r>`)。
/// 読み手は `</w:t>` で run を積むので、ここで積まないと印は消える。
/// 脚注の**文章**は `word/footnotes.xml` にあり、そこは保存で原本のまま
/// 持ち越される — **落ちていたのは本文の印だけ**で、印が消えると
/// 文章は残ったまま指す物を失う(開くと脚注が消えて見える)。
pub(super) fn note_mark(
    e: &BytesStart,
    n: &[u8],
    para: &mut Option<Vec<Run>>,
    size_pt: Option<f32>,
    font: &Option<String>,
    fmt: &CharFormat,
    rep: &mut Report,
) {
    let endnote = n == b"endnoteReference";
    let Some(id) = attr(e, "id") else {
        // id の無い印は指す先が引けない。作り話をせず、落として報告する
        rep.note("脚注・文末脚注の印(id が無く、保存で失われる)");
        return;
    };
    match para.as_mut() {
        Some(p) => {
            let mut f = fmt.clone();
            f.footnote = Some(typeset::FootnoteRef { id, endnote });
            p.push(Run { text: String::new(), size_pt, font: font.clone(), fmt: f });
            rep.note("脚注・文末脚注の印(本文には出ないが、保存で残る)");
        }
        // 段落の外に印は置けない(置き場が無い)
        None => rep.note("脚注・文末脚注の印(段落の外。保存で失われる)"),
    }
}

/// sectPr の `w:type`(`<w:type w:val="continuous"/>` の val)。無ければ docx の
/// 既定 `nextPage`。この値は、その sectPr で終わる節の始め方です。
pub(super) fn sect_type(raw: &str) -> String {
    let Some(i) = raw.find("<w:type") else { return "nextPage".into() };
    let head = &raw[i..(i + 120).min(raw.len())];
    let k = "w:val=\"";
    let Some(s0) = head.find(k) else { return "nextPage".into() };
    let s0 = s0 + k.len();
    match head[s0..].find('"') {
        Some(e) => head[s0..s0 + e].to_string(),
        None => "nextPage".into(),
    }
}

/// sectPr の中から、全ページ同じヘッダー(フッター)の参照 r:id を引く。
/// `<w:headerReference w:type="default" r:id="rId8"/>`。type 無しは default 扱い。
pub(super) fn hf_ref(sect: &str, tag: &str) -> Option<String> {
    hf_ref_of(sect, tag, "default")
}

/// **The number the section's first page carries** (`w:pgNumType w:start`,
/// ECMA-376 17.6.12). Without the attribute the numbering runs on from the
/// section before, so this returns None
pub(super) fn page_start_of(sect: &str) -> Option<i32> {
    let i = sect.find("<w:pgNumType")?;
    let e = sect[i..].find('>').map(|e| i + e)?;
    let tag = &sect[i..e];
    let k = tag.find("w:start=\"")? + 9;
    let v = &tag[k..];
    let e2 = v.find('"')?;
    v[..e2].parse().ok()
}

/// 種類(`default` / `first` / `even`)を指定して参照を引く
/// Whether the settings ask for different odd and even page headers: `w:evenAndOddHeaders`
/// (ECMA-376 17.15.1.35) that is present and not switched off with `w:val`
pub(super) fn even_and_odd_headers(settings: &str) -> bool {
    let Some(i) = settings.find("<w:evenAndOddHeaders") else { return false };
    let e = settings[i..].find('>').map_or(settings.len(), |e| i + e);
    let tag = &settings[i..e];
    !(tag.contains("w:val=\"0\"") || tag.contains("w:val=\"false\"") || tag.contains("w:val=\"off\""))
}

pub(super) fn hf_ref_of(sect: &str, tag: &str, kind: &str) -> Option<String> {
    let needle = format!("<w:{tag}");
    let want = format!("w:type=\"{kind}\"");
    let mut at = 0usize;
    while let Some(i) = sect[at..].find(&needle) {
        let s = at + i;
        let e = sect[s..].find('>')? + s;
        let head = &sect[s..e];
        if (kind == "default" && !head.contains("w:type=")) || head.contains(&want) {
            if let Some(j) = head.find("r:id=\"") {
                let js = j + 6;
                if let Some(je) = head[js..].find('"') {
                    return Some(head[js..js + je].to_string());
                }
            }
        }
        at = e;
    }
    None
}

/// フィールドの命令を印(1字)へ。PAGE(いまのページの番号)と
/// NUMPAGES(総頁)だけを持つ。それ以外は None(報告して落とす)。
pub(super) fn field_mark(instr: &str) -> Option<char> {
    // Field type names are case-insensitive (ECMA-376 17.16.1)
    match instr.split_whitespace().next().map(str::to_ascii_uppercase).as_deref() {
        Some("PAGE") => Some(PAGE_MARK),
        Some("NUMPAGES") => Some(PAGES_MARK),
        _ => None,
    }
}

/// The data item a mail merge field takes (`MERGEFIELD 氏名 \* MERGEFORMAT`,
/// ECMA-376 Part 1 17.16.5.35): the name, with its quotes taken off when
/// it has spaces, and the switches left out
pub(crate) fn merge_instr(instr: &str) -> Option<String> {
    // `w:fldSimple/@w:instr` comes with its entities as written
    let instr = instr.replace("&quot;", "\"").replace("&amp;", "&");
    let t = instr.trim_start();
    if !t.get(..10).is_some_and(|h| h.eq_ignore_ascii_case("MERGEFIELD")) {
        return None;
    }
    let rest = t[10..].trim_start();
    let name = if let Some(q) = rest.strip_prefix('"') {
        q.split('"').next()?.to_string()
    } else {
        rest.split_whitespace().next()?.to_string()
    };
    (!name.is_empty() && !name.starts_with('\\')).then_some(name)
}

/// 相互参照の命令(REF / PAGEREF しおり名)。
pub(super) fn ref_instr(instr: &str) -> Option<RefField> {
    let mut it = instr.split_whitespace();
    let kind = it.next()?.to_ascii_uppercase();
    let name = it.next()?.to_string();
    match kind.as_str() {
        "REF" => Some(RefField { name, page: false }),
        "PAGEREF" => Some(RefField { name, page: true }),
        _ => None,
    }
}

/// 部分木の原文から、w:t の中の文字を繋いで返す(フィールドの見えている値)。
pub(super) fn inner_texts(raw: &str) -> String {
    let mut out = String::new();
    let mut at = 0usize;
    while let Some(i) = raw[at..].find("<w:t") {
        let s = at + i;
        let Some(gt) = raw[s..].find('>') else { break };
        // <w:tab/> 等に引っ掛からない(<w:t か <w:t␣ だけ)
        let head = &raw[s..s + gt];
        if !(head == "<w:t" || head.starts_with("<w:t ")) {
            at = s + 4;
            continue;
        }
        let ts = s + gt + 1;
        let Some(te) = raw[ts..].find("</w:t>") else { break };
        out.push_str(
            &raw[ts..ts + te]
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&amp;", "&"),
        );
        at = ts + te;
    }
    out
}

/// comments.xml を読む。id → コメント(書いた人・本文)。
pub(super) fn parse_comments(xml: &str) -> std::collections::BTreeMap<String, Comment> {
    let mut out: std::collections::BTreeMap<String, Comment> = Default::default();
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut cur: Option<(String, Comment)> = None;
    let mut in_t = false;
    loop {
        match r.read_event_into(&mut buf) {
            Err(_) | Ok(Event::Eof) => break,
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                b"comment" => {
                    let id = attr(&e, "id").unwrap_or_default();
                    let author = attr(&e, "author").unwrap_or_default();
                    let date = attr(&e, "date").filter(|d| !d.is_empty());
                    let initials = attr(&e, "initials").filter(|d| !d.is_empty());
                    cur = Some((id, Comment { author, text: String::new(), date, initials, ..Default::default() }));
                }
                b"p" => {
                    if let Some((_, c)) = cur.as_mut() {
                        if !c.text.is_empty() {
                            c.text.push('\n');
                        }
                        // The ids of Word's extension parts (17.13.4.2 neighbours: `w14:paraId`)
                        c.para_ids.push(attr(&e, "paraId").unwrap_or_default());
                    }
                }
                b"t" => in_t = true,
                _ => {}
            },
            Ok(Event::Text(t)) if in_t => {
                if let Some((_, c)) = cur.as_mut() {
                    c.text.push_str(&t.unescape().unwrap_or_default());
                }
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"t" => in_t = false,
                b"comment" => {
                    if let Some((id, c)) = cur.take() {
                        out.insert(id, c);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    out
}

/// XML の属性・本文に入れる文字を逃がす。
/// esc の逆(core.xml など小さな部品の中身を戻す)
pub(super) fn unesc(s: &str) -> String {
    crate::patch::unesc(s)
}

pub(super) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A comment date as Word writes it: a value with no zone gets a `Z`
/// (Word's `Z` value is the local wall clock). A value that has a zone is kept.
fn comment_date_out(d: &str) -> String {
    let has_zone = d.ends_with('Z') || d.get(16..).is_some_and(|t| t.contains('+') || t.contains('-'));
    if has_zone {
        return d.to_string();
    }
    // Drop the fraction (ODF writes nanoseconds): xsd:dateTime allows it, Word does not
    let base = match d.find('.') {
        Some(i) => &d[..i],
        None => d,
    };
    format!("{base}Z")
}

/// comments.xml を作る。id は 1 から(document.xml 側の参照と同じ振り方)。
pub(super) fn comments_xml(cmts: &[Comment]) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    // `w14:paraId` of the paragraphs (the parts that belong to the comments point at them) is
    // written again when the file had it
    let ids = cmts.iter().any(|c| c.para_ids.iter().any(|i| !i.is_empty()));
    if ids {
        out.push_str(&format!("<w:comments xmlns:w=\"{W_NS}\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" mc:Ignorable=\"w14\">"));
    } else {
        out.push_str(&format!("<w:comments xmlns:w=\"{W_NS}\">"));
    }
    for (i, c) in cmts.iter().enumerate() {
        out.push_str(&format!(
            r#"<w:comment w:id="{}" w:author="{}""#, i + 1, esc(&c.author)));
        if let Some(d) = c.date.as_deref().filter(|d| !d.is_empty()) {
            out.push_str(&format!(r#" w:date="{}""#, esc(&comment_date_out(d))));
        }
        if let Some(n) = c.initials.as_deref().filter(|d| !d.is_empty()) {
            out.push_str(&format!(r#" w:initials="{}""#, esc(n)));
        }
        out.push('>');
        for (k, line) in c.text.split('\n').enumerate() {
            match c.para_ids.get(k).filter(|i| !i.is_empty()) {
                Some(i) => out.push_str(&format!("<w:p w14:paraId=\"{}\"><w:r><w:t xml:space=\"preserve\">", esc(i))),
                None => out.push_str("<w:p><w:r><w:t xml:space=\"preserve\">"),
            }
            out.push_str(&esc(line));
            out.push_str("</w:t></w:r></w:p>");
        }
        out.push_str("</w:comment>");
    }
    out.push_str("</w:comments>");
    out
}

/// 透かしの図形(VML)。Word が透かしに使う形(WordArt t136)に合わせる。
/// shapetype(字形の定義)ごと1つの w:pict に入れる。
pub(super) fn watermark_vml(text: &str) -> String {
    format!(
        concat!(
            r#"<w:pict><v:shapetype id="_x0000_t136" coordsize="21600,21600" o:spt="136" adj="10800" path="m@7,l@8,m@5,21600l@6,21600e">"#,
            r#"<v:formulas><v:f eqn="sum #0 0 10800"/><v:f eqn="prod #0 2 1"/><v:f eqn="sum 21600 0 @1"/><v:f eqn="sum 0 0 @2"/><v:f eqn="sum 21600 0 @3"/><v:f eqn="if @0 @3 0"/><v:f eqn="if @0 21600 @1"/><v:f eqn="if @0 0 @2"/><v:f eqn="if @0 @4 21600"/><v:f eqn="mid @5 @6"/><v:f eqn="mid @8 @5"/><v:f eqn="mid @7 @8"/><v:f eqn="mid @6 @7"/><v:f eqn="sum @6 0 @5"/></v:formulas>"#,
            r#"<v:path textpathok="t" o:connecttype="custom" o:connectlocs="@9,0;@10,10800;@11,21600;@12,10800" o:connectangles="270,180,90,0"/>"#,
            r#"<v:textpath on="t" fitshape="t"/>"#,
            r##"<v:handles><v:h position="#0,bottommost" xrange="6629,14971"/></v:handles>"##,
            r#"<o:lock v:ext="edit" text="t" shapetype="t"/></v:shapetype>"#,
            r##"<v:shape id="jowatermark" type="#_x0000_t136" style="position:absolute;margin-left:0;margin-top:0;width:460pt;height:230pt;rotation:315;z-index:-251654144;mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin" o:allowincell="f" fillcolor="#d8d8d8" stroked="f">"##,
            r#"<v:fill opacity=".5"/><v:textpath style="font-family:&quot;游明朝&quot;" string="{}"/></v:shape></w:pict>"#
        ),
        esc(text)
    )
}

/// mm → EMU(914400/インチ)
pub(super) fn emu(mm: f32) -> i64 {
    (mm * 36000.0).round() as i64
}

/// 手描きの1筆を、ページ固定の自由曲線(DrawingML)にする。
/// 名前 `joink…p{page}` が読み戻しの鍵(ページ番号も名前で持つ —
/// XML の座標はページの中の位置しか持てないため)。
/// アプリ(writer)が、そのページにある段落の anchors に差し込む。
pub fn ink_anchor_xml(st: &Stroke, id: usize) -> String {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in &st.points {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }
    let (w, h) = ((x1 - x0).max(0.5), (y1 - y0).max(0.5));
    let mut path = String::new();
    for (i, (x, y)) in st.points.iter().enumerate() {
        let tag = if i == 0 { "moveTo" } else { "lnTo" };
        path.push_str(&format!(
            r#"<a:{tag}><a:pt x="{}" y="{}"/></a:{tag}>"#,
            emu(x - x0),
            emu(y - y0)
        ));
    }
    // 蛍光ペンは太く・薄く・文字の下(behindDoc)。ペンは細く・濃く・上
    let (line_w, color, alpha, behind) = if st.highlighter {
        (emu(3.0), "FFE45C", r#"<a:alpha val="45000"/>"#, "1")
    } else {
        (emu(0.45), "1B3A52", "", "0")
    };
    format!(
        concat!(
            r#"<w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" "#,
            r#"relativeHeight="251658240" behindDoc="{behind}" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>{px}</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="page"><wp:posOffset>{py}</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="{cx}" cy="{cy}"/><wp:wrapNone/>"#,
            r#"<wp:docPr id="{id}" name="joink{id}p{page}"/>"#,
            r#"<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">"#,
            r#"<wps:wsp><wps:cNvSpPr/><wps:spPr>"#,
            r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>"#,
            r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/>"#,
            r#"<a:rect l="0" t="0" r="{cx}" b="{cy}"/>"#,
            r#"<a:pathLst><a:path w="{cx}" h="{cy}">{path}</a:path></a:pathLst></a:custGeom>"#,
            r#"<a:noFill/>"#,
            r#"<a:ln w="{lw}" cap="rnd"><a:solidFill><a:srgbClr val="{color}">{alpha}</a:srgbClr></a:solidFill><a:round/></a:ln>"#,
            r#"</wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing>"#
        ),
        behind = behind,
        px = emu(x0),
        py = emu(y0),
        cx = emu(w),
        cy = emu(h),
        id = id,
        page = st.page,
        path = path,
        lw = line_w,
        color = color,
        alpha = alpha,
    )
}

/// [`ink_anchor_xml`] を、段落の控え(anchors)にそのまま置ける形
/// (名前空間の宣言つきの `<w:r>`)で返す。writer はこれを差し込む。
pub fn ink_anchor_run(st: &Stroke, id: usize) -> String {
    let inner = ink_anchor_xml(st, id);
    wrap_with_ns(&inner, &Default::default()).unwrap_or(inner)
}

/// 原文控え(anchors)の中の joink(手描きの線)を筆に読み戻す。
/// 読めたら控えから外す(保存はモデルから作り直す)。
pub(super) fn extract_ink(doc: &mut Document) {
    let grab = |s: &str, pat: &str| -> Option<f32> {
        let i = s.find(pat)? + pat.len();
        let e = s[i..].find('<')? + i;
        s[i..e].parse::<f32>().ok()
    };
    let mut ink: Vec<Stroke> = Vec::new();
    for b in &mut doc.blocks {
        let Block::Para(p) = b else { continue };
        let mut i = 0;
        while i < p.anchors.len() {
            let a = &p.anchors[i];
            let Some(ni) = a.find("name=\"joink") else {
                i += 1;
                continue;
            };
            // 名前からページ番号(joink{id}p{page})
            let page = a[ni..]
                .find('p')
                .and_then(|pi| {
                    let s2 = &a[ni + pi + 1..];
                    let e = s2.find('"')?;
                    s2[..e].parse::<usize>().ok()
                })
                .unwrap_or(0);
            let x0 = grab(a, "<wp:positionH relativeFrom=\"page\"><wp:posOffset>")
                .map(|v| v / 36000.0);
            let y0 = grab(a, "<wp:positionV relativeFrom=\"page\"><wp:posOffset>")
                .map(|v| v / 36000.0);
            let (Some(x0), Some(y0)) = (x0, y0) else {
                i += 1;
                continue;
            };
            // a:pt を順に拾う
            let mut points: Vec<(f32, f32)> = Vec::new();
            let mut at = 0usize;
            while let Some(j) = a[at..].find("<a:pt x=\"") {
                let s2 = at + j + 9;
                let Some(xe) = a[s2..].find('"') else { break };
                let Some(yj) = a[s2 + xe..].find("y=\"") else { break };
                let ys = s2 + xe + yj + 3;
                let Some(ye) = a[ys..].find('"') else { break };
                if let (Ok(x), Ok(y)) =
                    (a[s2..s2 + xe].parse::<f32>(), a[ys..ys + ye].parse::<f32>())
                {
                    points.push((x0 + x / 36000.0, y0 + y / 36000.0));
                }
                at = ys + ye;
            }
            if points.is_empty() {
                i += 1;
                continue;
            }
            let highlighter = a.contains("<a:alpha");
            ink.push(Stroke { page, highlighter, points });
            p.anchors.remove(i);
        }
    }
    doc.ink.extend(ink);
}

/// styles.xml から スタイルの名乗り(id・名前・種類)を写す。
/// 浅い読み(core.xml と同じ流儀)— 定義の本体は理解せず、原本が持ち越す。
/// A face of the theme's font scheme (theme1.xml). `major` picks the
/// heading fonts, `japanese` the East Asian face (`a:ea`, else the
/// `script="Jpan"` entry, else the Latin face)
/// **A theme reference names which face of the scheme to take.**
///
/// `w:asciiTheme`, `w:eastAsiaTheme`, `w:hAnsiTheme` and `w:cstheme` all
/// hold an `ST_Theme` value such as `minorHAnsi` or `majorEastAsia`
/// (ECMA-376 17.3.2.26, ST_Theme in 17.18.87). The prefix picks the major
/// or the minor set, and the suffix picks the face: `EastAsia` the `a:ea`
/// one, `Ascii` and `HAnsi` the `a:latin` one.
///
/// The East Asian slot took the East Asian face whatever the value said,
/// so `w:eastAsiaTheme="minorHAnsi"` in Word's ATS resume template gave
/// 游明朝 where Word draws Aptos (2026-09-21). A `Bidi` value falls to the
/// Latin face, which is what we drew before.
pub(super) fn theme_ref_face(theme: &str, name: &str, script: Option<&str>) -> Option<String> {
    let ea = name.ends_with("EastAsia");
    theme_face(theme, name.starts_with("major"), script, ea)
}

/// **The script of the East Asian theme font** (`w:themeFontLang w:eastAsia`
/// of settings.xml, ECMA-376 17.15.1.88), as the ISO 15924 code the theme's
/// `<a:font script="…">` entries are keyed by.
///
/// The `<a:ea>` of an English theme is empty, and the scheme carries one
/// `a:font` per script beside it. Which of them a theme reference resolves to
/// is this document setting, not the text: Word's booklet template
/// `22568a97` writes `<w:themeFontLang w:val="en-US" w:bidi="ar-SA"/>` with no
/// `w:eastAsia` at all, and Word draws it in Calibri throughout, while the
/// 288 document corpus writes `w:eastAsia="ja-JP"` and takes the
/// `script="Jpan"` entry (2026-09-21).
pub(super) fn theme_script(settings: &str) -> Option<&'static str> {
    let i = settings.find("<w:themeFontLang")?;
    let e = settings[i..].find('>').map(|e| i + e).unwrap_or(settings.len());
    let tag = &settings[i..e];
    let k = "w:eastAsia=\"";
    let lang = tag
        .find(k)
        .map(|j| j + k.len())
        .and_then(|b| tag[b..].find('"').map(|n| tag[b..b + n].to_ascii_lowercase()))
        .unwrap_or_default();
    // ISO 15924 codes, as the `a:font` entries of Word's own themes spell them
    if lang.starts_with("ja") {
        Some("Jpan")
    } else if lang.starts_with("ko") {
        Some("Hang")
    } else if lang.starts_with("zh") {
        let hant = ["zh-tw", "zh-hk", "zh-mo"].contains(&lang.as_str()) || lang.contains("hant");
        Some(if hant { "Hant" } else { "Hans" })
    } else {
        None
    }
}

/// `script` is the ISO 15924 code of [`theme_script`], for an East Asian
/// reference whose `<a:ea>` is empty. `east_asian` says the reference asked
/// for the East Asian face at all
pub(super) fn theme_face(theme: &str, major: bool, script: Option<&str>, east_asian: bool) -> Option<String> {
    let (open, close) = if major {
        ("<a:majorFont>", "</a:majorFont>")
    } else {
        ("<a:minorFont>", "</a:minorFont>")
    };
    let g = theme.find(open)?;
    let sect = &theme[g..theme[g..].find(close).map(|e| g + e).unwrap_or(theme.len())];
    let per_script = script.map(|sc| format!("<a:font script=\"{sc}\" typeface=\""));
    let mut keys: Vec<&str> = Vec::new();
    if east_asian {
        keys.push("<a:ea typeface=\"");
        if let Some(k) = per_script.as_deref() {
            keys.push(k);
        }
    }
    keys.push("<a:latin typeface=\"");
    for key in keys {
        if let Some(j) = sect.find(key) {
            let s = j + key.len();
            if let Some(e) = sect[s..].find('"') {
                if e > 0 {
                    return Some(sect[s..s + e].to_string());
                }
            }
        }
    }
    None
}

pub(super) fn parse_styles(xml: &str) -> Vec<typeset::StyleInfo> {
    parse_styles_num(xml, &Default::default(), &Default::default())
}

/// **箇条書きの印の表つき。** スタイルの `w:numPr/w:numId` を
/// `numbering.xml` で引いて、行頭文字か番号かと印の字にします。
///
/// python-docx の `add_paragraph(style="List Bullet")` は本文に `w:numPr` を
/// 書かないので、これを読まないと箇条書きがただの段落になります(2026-09-03)
pub(super) fn parse_styles_num(
    xml: &str,
    shirushi: &std::collections::BTreeMap<(u32, u8), (String, bool, MarkLook, typeset::ListNumFmt)>,
    // The indent of every numbering level ([`num_indents`]), for a style that
    // names a `w:numPr` and no `w:ind` of its own
    sagari: &std::collections::BTreeMap<(u32, u8), (i32, i32, bool)>,
) -> Vec<typeset::StyleInfo> {
    /// スタイルの `w:rPr` と `w:pPr` から見た目を読む。**読むだけ**です。
/// スタイルの段落の見た目(`w:pPr` の中)。読めない物は「言わない」のまま
fn style_para(
    body: &str,
    shirushi: &std::collections::BTreeMap<(u32, u8), (String, bool, MarkLook, typeset::ListNumFmt)>,
    sagari: &std::collections::BTreeMap<(u32, u8), (i32, i32, bool)>,
) -> typeset::StyleParaLook {
    let val = |tag: &str| -> Option<String> {
        let t = format!("<{tag}");
        body.find(&t).map(|n| {
            let e = body[n..].find('>').map(|e| n + e).unwrap_or(body.len());
            attr_of(&body[n..e], "w:val")
        })
    };
    let spacing = |key: &str| -> Option<f32> {
        let n = body.find("<w:spacing")?;
        let e = body[n..].find('>').map(|e| n + e)?;
        let v = attr_of(&body[n..e], key);
        // twip の 20 分の1が pt
        v.parse::<f32>().ok().map(|t| t / 20.0)
    };
    let gyou = {
        let line = body
            .find("<w:spacing")
            .and_then(|n| body[n..].find('>').map(|e| (n, n + e)))
            .map(|(n, e)| (attr_of(&body[n..e], "w:line"), attr_of(&body[n..e], "w:lineRule")));
        match line {
            Some((l, rule)) => {
                let (bai, pt) = gyou_bairitsu(l.parse::<f32>().ok(), Some(rule));
                ((bai > 0.0).then_some(bai), pt)
            }
            None => (None, None),
        }
    };
    // 「自動」の空きの旗。書いてあれば入・切、無ければ「言わない」
    let spacing_flag = |key: &str| -> Option<bool> {
        let n = body.find("<w:spacing")?;
        let e = body[n..].find('>').map(|e| n + e)?;
        let v = attr_of(&body[n..e], key);
        if v.is_empty() { None } else { Some(v == "1" || v == "true" || v == "on") }
    };
    // **The indent of the numbering level the style names** (`w:numPr/w:numId`
    // into `w:lvl/w:pPr/w:ind`, ECMA-376 17.9.6). It sits below the style's
    // own `w:ind` in the order of ECMA-376 17.7.2, so only a style that names
    // no indent takes it.
    //
    // Word's booklet template 22568a97 puts `w:numPr` in the `List Bullet`
    // style and `w:ind w:left="432" w:hanging="288"` in the level. The body
    // paragraphs carry neither, so Word draws the bullet 7.2pt in and the text
    // 21.6pt in, and we drew both at the cell's left edge (2026-09-21)
    let (dan_left, dan_hang, dan_no_tab) = match num_of(body).and_then(|n| sagari.get(&(n, 0))) {
        Some((left, hang, no_tab)) => (Some(*left as f32), Some(-*hang as f32), Some(*no_tab)),
        None => (None, None, None),
    };
    // The `w:pPr` block on its own. `w:shd` is a run property as well
    // (ECMA-376 17.3.2.32), and that one paints behind the characters, not
    // behind the paragraph
    let ppr = body
        .find("<w:pPr>")
        .map(|n| {
            let e = body[n..].find("</w:pPr>").map(|e| n + e).unwrap_or(body.len());
            &body[n..e]
        })
        .unwrap_or("");
    typeset::StyleParaLook {
        align: val("w:jc").as_deref().and_then(align_of),
        space_before_pt: spacing("w:before"),
        space_after_pt: spacing("w:after"),
        auto_before: spacing_flag("w:beforeAutospacing"),
        auto_after: spacing_flag("w:afterAutospacing"),
        // 行間は 240 が1行(docx の決め)。`exact` / `atLeast` は pt で持つ
        line_spacing: gyou.0,
        line_pt: gyou.1,
        indent: ind(body, "w:left").map(|t| (t / 480.0).round().clamp(0.0, 9.0) as u8),
        // `w:left` is twips (ECMA-376 17.3.1.12); the step count above
        // cannot hold it exactly
        left_twips: ind(body, "w:left").map(|t| t as i32),
        // `w:right` shortens the line (ECMA-376 17.3.1.12)
        right_twips: ind(body, "w:right").map(|t| t as i32),
        first_line_twips: ind(body, "w:firstLine")
            .or_else(|| ind(body, "w:hanging").map(|v| -v))
            .map(|v| v as i32),
        // The numbering level's indent, apart from the style's own
        list_left_twips: dan_left.map(|t| t as i32),
        list_first_twips: dan_hang.map(|v| v as i32),
        list_indent: dan_left.map(|t| (t / 480.0).round().clamp(0.0, 9.0) as u8),
        // Tab stops (`w:pPr/w:tabs/w:tab w:pos`, ECMA-376 17.3.1.38).
        // Only the stops inside `w:tabs` count; a `w:tab` elsewhere is
        // the tab character itself
        tab_stops: tabs_of(body),
        tabs_stated: false,
        // **箇条書き。** `w:numPr` の `w:numId` を印の表で引きます
        list: num_of(body).map(|n| {
            match shirushi.get(&(n, 0)) {
                Some((_, kazu, _, _)) => if *kazu { typeset::ListKind::Number } else { typeset::ListKind::Bullet },
                // 表が無い docx は numId の決め打ち(本文の側と同じ約束)
                None => if n == 2 { typeset::ListKind::Number } else { typeset::ListKind::Bullet },
            }
        }),
        list_text: num_of(body).and_then(|n| shirushi.get(&(n, 0)).map(|(t, _, _, _)| t.clone())),
        // The colour of the mark alone (`w:lvl/w:rPr/w:color`)
        list_color: num_of(body).and_then(|n| shirushi.get(&(n, 0)).and_then(|(_, _, c, _)| c.color.clone())),
        list_size_pt: num_of(body).and_then(|n| shirushi.get(&(n, 0)).and_then(|(_, _, c, _)| c.size_pt)),
        // 番号の形(`w:numFmt`)と、どの番号付けか(`w:numId`)
        list_fmt: num_of(body).and_then(|n| shirushi.get(&(n, 0)).map(|(_, _, _, f)| *f)),
        list_id: num_of(body).filter(|n| *n > 0),
        // What the level puts between the mark and the text (`w:suff`,
        // ECMA-376 17.9.28)
        list_no_tab: dan_no_tab,
        // **段落の罫線。** 本文の `w:pBdr` と同じ辺を読みます
        border: pbdr_of(body),
        // **The paragraph's band** (`w:pPr/w:shd w:fill`, ECMA-376 17.3.1.31).
        // Only when the fill names a colour
        shade: ppr
            .find("<w:shd")
            .map(|n| {
                let e = ppr[n..].find('>').map(|e| n + e).unwrap_or(ppr.len());
                attr_of(&ppr[n..e], "w:fill")
            })
            .filter(|v| !v.is_empty() && v != "auto"),
        // 同じスタイルが続く間は空きを入れない
        contextual_spacing: flag_in(body, "w:contextualSpacing"),
        // `w:keepNext` と `w:widowControl`。どちらも頁の割り方を変えます
        keep_next: flag_in(body, "w:keepNext"),
        keep_lines: flag_in(body, "w:keepLines"),
        widow_control: flag_in(body, "w:widowControl"),
        // 行グリッドに合わせない(`w:val="0"` のときだけ)
        no_grid: val("w:snapToGrid").map(|v| v == "0" || v == "false" || v == "off"),
        // Line breaking rules and direction (ECMA-376 17.3.1.16, 17.3.1.45,
        // 17.3.1.21, 17.3.1.43, 17.3.1.6)
        flags: flags_in(ppr),
        // ECMA-376 17.3.1.2 and 17.3.1.3 (an element without `w:val` is on)
        auto_space_de: body.contains("<w:autoSpaceDE").then(|| val("w:autoSpaceDE")
            .is_none_or(|v| !matches!(v.as_str(), "0" | "false" | "off"))),
        auto_space_dn: body.contains("<w:autoSpaceDN").then(|| val("w:autoSpaceDN")
            .is_none_or(|v| !matches!(v.as_str(), "0" | "false" | "off"))),
    }
}

/// **表のスタイルが言う書式を読む**(docx の `w:type="table"` のスタイル)。
///
/// python-docx の `add_table(style=…)` は本文に色も罫線も書きません。
/// 全部ここにあります。`w:tblStylePr` が条件ごとの書式で、`w:type` が
/// `firstRow`(見出し行)・`band1Horz`(1行おきの帯)などです(2026-09-03)。
fn table_style(body: &str) -> typeset::TableStyleLook {
    let mut t = typeset::TableStyleLook::default();
    // 条件つきの塊を先に切り分けます。残りが表全体の分です
    let mut zentai = String::new();
    let mut at = 0usize;
    let mut jouken: Vec<(String, &str)> = Vec::new();
    while let Some(k) = body[at..].find("<w:tblStylePr ") {
        let i = at + k;
        zentai.push_str(&body[at..i]);
        let e = body[i..]
            .find("</w:tblStylePr>")
            .map(|e| i + e + 15)
            .unwrap_or(body.len());
        let atama = body[i..].find('>').map(|q| i + q).unwrap_or(i);
        let na = attr_of(&body[i..atama], "w:type");
        jouken.push((na, &body[i..e]));
        at = e;
    }
    zentai.push_str(&body[at..]);
    t.base = table_cond(&zentai);
    for (na, blk) in jouken {
        let c = table_cond(blk);
        match na.as_str() {
            "firstRow" => t.first_row = c,
            "lastRow" => t.last_row = c,
            "firstCol" => t.first_col = c,
            "lastCol" => t.last_col = c,
            "band1Horz" => t.band1_h = c,
            "band2Horz" => t.band2_h = c,
            "band1Vert" => t.band1_v = c,
            "band2Vert" => t.band2_v = c,
            // 四隅(nwCell など)は、行と列の条件で決まるので持ちません
            _ => {}
        }
    }
    let kazu = |na: &str| -> u8 {
        // **その札の中だけ**を見ます。頭から探すと、手前の別の札の
        // `w:val` を拾います
        zentai
            .find(na)
            .and_then(|k| zentai[k..].find('>').map(|e| (k, k + e)))
            .map(|(k, e)| attr_of(&zentai[k..e], "w:val"))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    t.row_band = kazu("<w:tblStyleRowBandSize");
    t.col_band = kazu("<w:tblStyleColBandSize");
    t.cell_mar_mm = cell_mar(&zentai);
    t.borders = tbl_borders(&zentai);
    t
}

/// 条件1つ分の書式(塗り・太字・字の色)
fn table_cond(blk: &str) -> typeset::TableCond {
    let mut c = typeset::TableCond::default();
    // 段落の書式。`w:pPr` の中だけを見ます
    if let Some(k) = blk.find("<w:pPr>") {
        let e = blk[k..].find("</w:pPr>").map(|e| k + e).unwrap_or(blk.len());
        c.para = style_para(&blk[k..e], &Default::default(), &Default::default());
    }
    // 塗りは `w:tcPr` の中の `w:shd w:fill`
    if let Some(k) = blk.find("<w:shd ") {
        let e = blk[k..].find('>').map(|e| k + e).unwrap_or(blk.len());
        let v = attr_of(&blk[k..e], "w:fill");
        if !v.is_empty() && v != "auto" {
            c.shade = Some(v);
        }
    }
    // 字は `w:rPr` の中
    if let Some(k) = blk.find("<w:rPr>") {
        let e = blk[k..].find("</w:rPr>").map(|e| k + e).unwrap_or(blk.len());
        let rpr = &blk[k..e];
        let look = style_look(rpr);
        c.bold = look.bold;
        c.caps = look.caps;
        c.color = look.color;
        c.size_pt = look.size_pt;
    }
    // **Where the band puts the text in its cells** (`w:tcPr/w:vAlign`,
    // ECMA-376 17.4.84)
    if let Some(k) = blk.find("<w:vAlign ") {
        let e = blk[k..].find('>').map(|e| k + e).unwrap_or(blk.len());
        c.v_align = match attr_of(&blk[k..e], "w:val").as_str() {
            "center" => Some(book::VAlign::Middle),
            "bottom" => Some(book::VAlign::Bottom),
            "top" => Some(book::VAlign::Top),
            _ => None,
        };
    }
    // **The rules the band draws** (`w:tcPr/w:tcBorders`, ECMA-376 17.4.67).
    // `w:sz` counts eighths of a point for the line itself, and a `double`
    // takes three of those and a `triple` five, the same as the body side
    // reads them (ECMA-376 17.3.4)
    if let Some(k) = blk.find("<w:tcBorders>") {
        let e = blk[k..].find("</w:tcBorders>").map(|e| k + e).unwrap_or(blk.len());
        let naka = &blk[k..e];
        let mut b = typeset::CellBorders::default();
        let mut atta = false;
        for (na, set) in [("top", 0usize), ("left", 1), ("bottom", 2), ("right", 3)] {
            let pat = format!("<w:{na} ");
            let Some(i) = naka.find(&pat) else { continue };
            let j = naka[i..].find('>').map(|q| i + q).unwrap_or(naka.len());
            let seg = &naka[i..j];
            let val = attr_of(seg, "w:val");
            let hiku = !matches!(val.as_str(), "nil" | "none");
            let sz = attr_of(seg, "w:sz").parse::<f32>().unwrap_or(0.0);
            let hon: u8 = match val.as_str() {
                "double" => 2,
                "triple" => 3,
                _ => 1,
            };
            let pt = sz / 8.0 * (2 * hon - 1) as f32;
            let iro = Some(attr_of(seg, "w:color"))
                .filter(|v| v != "auto")
                .and_then(|v| typeset::hex3(&v));
            atta = true;
            b.pens[set] = border_pen_in(seg);
            match set {
                0 => { b.top = Some(hiku); b.top_pt = if hiku { pt } else { 0.0 }; b.top_lines = hon; b.top_rgb = iro; }
                1 => { b.left = Some(hiku); b.left_pt = if hiku { pt } else { 0.0 }; b.left_lines = hon; b.left_rgb = iro; }
                2 => { b.bottom = Some(hiku); b.bottom_pt = if hiku { pt } else { 0.0 }; b.bottom_lines = hon; b.bottom_rgb = iro; }
                _ => { b.right = Some(hiku); b.right_pt = if hiku { pt } else { 0.0 }; b.right_lines = hon; b.right_rgb = iro; }
            }
        }
        if atta {
            c.cell_borders = Some(b);
        }
    }
    c
}

/// `w:tblCellMar` を mm(上右下左)で
fn cell_mar(body: &str) -> Option<[f32; 4]> {
    let k = body.find("<w:tblCellMar>")?;
    let e = body[k..].find("</w:tblCellMar>").map(|e| k + e)?;
    let naka = &body[k..e];
    let hen = |na: &str| -> f32 {
        // **その辺の札の中だけ**を見ます(上の `kazu` と同じ理由)
        naka.find(na)
            .and_then(|p| naka[p..].find('>').map(|q| (p, p + q)))
            .map(|(p, q)| attr_of(&naka[p..q], "w:w"))
            .and_then(|v| v.parse::<f32>().ok())
            // twip → mm
            .map(|v| v * 25.4 / 1440.0)
            .unwrap_or(0.0)
    };
    Some([hen("<w:top"), hen("<w:right"), hen("<w:bottom"), hen("<w:left")])
}

/// スタイルの `w:tblBorders`(辺だけ)
fn tbl_borders(body: &str) -> Option<typeset::TableBorders> {
    let k = body.find("<w:tblBorders>")?;
    let e = body[k..].find("</w:tblBorders>").map(|e| k + e)?;
    let naka = &body[k..e];
    let mut b = typeset::TableBorders::nashi();
    for (tag, at) in [
        ("<w:top", 0u8), ("<w:left", 1), ("<w:bottom", 2), ("<w:right", 3),
        ("<w:insideH", 4), ("<w:insideV", 5),
    ] {
        let Some(p) = naka.find(tag) else { continue };
        let q = naka[p..].find('>').map(|q| p + q).unwrap_or(naka.len());
        let seg = &naka[p..q];
        if !matches!(seg.as_bytes().get(tag.len()), Some(b' ') | Some(b'/') | Some(b'>')) {
            continue;
        }
        let v = attr_of(seg, "w:val");
        if v == "nil" || v == "none" {
            continue;
        }
        match at {
            0 => b.top = true,
            1 => b.left = true,
            2 => b.bottom = true,
            3 => b.right = true,
            4 => b.inside_h = true,
            _ => b.inside_v = true,
        }
    }
    Some(b)
}

/// スタイルの `w:pPr/w:numPr/w:numId` の値
fn num_of(body: &str) -> Option<u32> {
    let n = body.find("<w:numPr")?;
    let k = n + body[n..].find("<w:numId")?;
    let e = k + body[k..].find('>')?;
    attr_of(&body[k..e], "w:val").parse().ok()
}

/// **スタイルの `w:pBdr` を読む。** 本文の側は読み手の流れの中で組み立てますが、
/// スタイルは字の並びしか無いので、こちらで同じ辺を拾います。
///
/// python-docx の既定の型紙は、題(`Title`)の下の線をここに書きます
/// (本文には1文字もありません)。2026-09-03。
/// The tab stops a style's `w:pPr/w:tabs` lists, in twips from the left
/// text margin (ECMA-376 17.3.1.38, `w:tab w:pos`). A stop at or before
/// the margin is dropped, as it is on the body side.
///
/// Only the left stops are taken. `w:val` names the kind (ECMA-376
/// 17.3.1.37, ST_TabJc), and a centre, right, decimal or bar stop places
/// the text around the position instead of starting it there, which the
/// layout does not do yet. Reading them as left stops pushed the page
/// numbers of a table of contents to the right and added a page to seven
/// JST documents (2026-09-21). `clear` removes a stop and is skipped too.
fn tabs_of(body: &str) -> Vec<typeset::TabStop> {
    let Some(n) = body.find("<w:tabs") else { return Vec::new() };
    let owari = body[n..].find("</w:tabs>").map(|e| n + e).unwrap_or(body.len());
    let naka = &body[n..owari];
    let mut out: Vec<typeset::TabStop> = Vec::new();
    let mut i = 0;
    while let Some(k) = naka[i..].find("<w:tab ") {
        let s = i + k;
        let e = naka[s..].find('>').map(|e| s + e).unwrap_or(naka.len());
        let val = attr_of(&naka[s..e], "w:val");
        // **A stop that is not a left one is kept as well** (ECMA-376
        // 17.3.1.37). They were dropped, so the page number of Word's
        // business plan template 8989d4b5, which the `Footer` style sends
        // to a right stop at 9360 twips, sat right after the company name
        // (2026-09-21). `w:val="clear"` removes a stop and is not one
        if val != "clear" {
            if let Ok(v) = attr_of(&naka[s..e], "w:pos").parse::<i32>() {
                if v > 0 && !out.iter().any(|t| t.twips == v) {
                    out.push(typeset::TabStop {
                        twips: v,
                        kind: typeset::TabStop::kind_of(&val),
                        leader: typeset::TabStop::leader_of(&attr_of(&naka[s..e], "w:leader")),
                    });
                }
            }
        }
        i = e;
    }
    out.sort_unstable_by_key(|t| t.twips);
    out
}

fn pbdr_of(body: &str) -> Option<typeset::ParaBorder> {
    let n = body.find("<w:pBdr")?;
    let owari = body[n..].find("</w:pBdr>").map(|e| n + e).unwrap_or(body.len());
    let naka = &body[n..owari];
    let mut b = typeset::ParaBorder::default();
    for (tag, at) in [
        ("<w:top", 0u8), ("<w:bottom", 1), ("<w:left", 2), ("<w:right", 3), ("<w:between", 4),
    ] {
        let Some(k) = naka.find(tag) else { continue };
        let e = naka[k..].find('>').map(|e| k + e).unwrap_or(naka.len());
        let seg = &naka[k..e];
        // 同じ字で始まる別の名前(`<w:topLinePunct` など)を拾わない
        if !matches!(seg.as_bytes().get(tag.len()), Some(b' ') | Some(b'/') | Some(b'>')) {
            continue;
        }
        // The pen as stated, `none` included, in the order top, left, bottom,
        // right, between
        b.pens[[0usize, 2, 1, 3, 4][at as usize]] = border_pen_in(seg);
        let v = attr_of(seg, "w:val");
        if v == "none" || v == "nil" {
            continue;
        }
        if let Ok(x) = attr_of(seg, "w:space").parse::<f32>() {
            b.space_pt = b.space_pt.max(x);
        }
        if let Ok(x) = attr_of(seg, "w:sz").parse::<f32>() {
            b.w_pt = b.w_pt.max(x / 8.0);
        }
        match at {
            0 => b.top = true,
            1 => b.bottom = true,
            2 => b.left = true,
            3 => b.right = true,
            _ => b.between = true,
        }
    }
    // **A `w:pBdr` whose every edge says `none` turns the inherited
    // borders off** (ECMA-376 17.3.1.24, and 17.3.1.7 for the edges), so
    // it is an answer, not silence. Word's business plan template bases
    // TOC Heading on Heading 1 and writes `<w:pBdr><w:bottom
    // w:val="none"/></w:pBdr>`; we returned None there, inherited
    // Heading 1's rule and drew a line under "Table of contents" that
    // Word does not draw (2026-09-21)
    Some(b)
}

/// `w:ind` の値(twip)
fn ind(body: &str, key: &str) -> Option<f32> {
    let n = body.find("<w:ind")?;
    let e = body[n..].find('>').map(|e| n + e)?;
    attr_of(&body[n..e], key).parse().ok()
}

/// `w:jc` の値を揃えへ
fn align_of(v: &str) -> Option<typeset::Align> {
    Some(match v {
        "left" | "start" => typeset::Align::Left,
        "center" => typeset::Align::Center,
        "right" | "end" => typeset::Align::Right,
        "both" | "distribute" => typeset::Align::Justify,
        _ => return None,
    })
}

fn style_look(body: &str) -> typeset::StyleLook {
    let mut l = typeset::StyleLook::default();
    // 三択を守ります。`<w:b/>` は入、`<w:b w:val="0"/>` は切、無ければ言わない
    //
    // **同じ字で始まる別の名前を飛ばして、次を探します**(2026-09-03)。
    // `<w:b` は `<w:basedOn` にも、`<w:u` は `<w:uiPriority` にも当たります。
    // 前は最初に当たった所で打ち切っていたので、`w:basedOn` を持つスタイルの
    // 太字が1つも読めていませんでした。内閣府の面談の記録
    // (document_4.docx)の「議論項目」は heading 2 で、その定義は
    // `<w:basedOn w:val="a1"/>` の後ろに `<w:b/>` を書いています。
    // 色と大きさは別の名前で引くので効いていて、太字だけが落ちていました
    let flag = |tag: &str| -> Option<bool> {
        let open = format!("<w:{tag}");
        let mut from = 0usize;
        while let Some(k) = body[from..].find(&open) {
            let i = from + k;
            let end = body[i..].find('>').map(|e| i + e + 1)?;
            let seg = &body[i..end];
            match seg.as_bytes().get(open.len()) {
                Some(b'/') | Some(b'>') | Some(b' ') => {
                    return Some(!matches!(
                        attr_of(seg, "w:val").as_str(),
                        "0" | "false" | "none"
                    ));
                }
                _ => from = i + open.len(),
            }
        }
        None
    };
    l.bold = flag("b");
    l.italic = flag("i");
    l.strike = flag("strike");
    l.underline = flag("u");
    l.caps = flag("caps");
    // Character spacing lives in `w:rPr/w:spacing w:val` (twentieths of a
    // point). The paragraph's `w:pPr/w:spacing` has no `w:val`, so only a
    // `w:spacing` inside `w:rPr` counts
    l.spacing_pt = body
        .find("<w:rPr>")
        .map(|i| &body[i..body[i..].find("</w:rPr>").map(|e| i + e).unwrap_or(body.len())])
        .and_then(|rpr| {
            let i = rpr.find("<w:spacing ")?;
            let seg = &rpr[i..rpr[i..].find('>').map(|e| i + e + 1)?];
            attr_of(seg, "w:val").parse::<f32>().ok().map(|v| v / 20.0)
        });
    let val_of = |tag: &str| -> Option<String> {
        let open = format!("<w:{tag} ");
        let i = body.find(&open)?;
        let seg = &body[i..body[i..].find('>').map(|e| i + e + 1)?];
        let v = attr_of(seg, "w:val");
        (!v.is_empty()).then_some(v)
    };
    l.color = val_of("color");
    l.color_auto = l.color.as_deref() == Some("auto");
    if l.color_auto {
        l.color = None;
    }
    l.fill = body
        .find("<w:shd ")
        .and_then(|i| body[i..].find('>').map(|e| &body[i..i + e + 1]))
        .map(|seg| attr_of(seg, "w:fill"))
        .filter(|c| !c.is_empty() && c != "auto");
    l.size_pt = val_of("sz").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0);
    l.kern = val_of("kern").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0);
    // The language of Latin text (`w:lang w:val`, 17.3.2.20)
    l.lang = body
        .find("<w:lang ")
        .and_then(|i| body[i..].find('>').map(|e| &body[i..i + e + 1]))
        .and_then(|seg| lang_tag(&attr_of(seg, "w:val")));
    // 和文は `w:eastAsia`、無ければ `w:ascii`。欧文は `w:ascii` を別に持つ
    let rfonts = body
        .find("<w:rFonts ")
        .and_then(|i| body[i..].find('>').map(|e| &body[i..i + e + 1]));
    l.font = rfonts
        .map(|seg| {
            let ea = attr_of(seg, "w:eastAsia");
            if ea.is_empty() { attr_of(seg, "w:ascii") } else { ea }
        })
        .filter(|f| !f.is_empty());
    l.font_latin = rfonts.map(|seg| attr_of(seg, "w:ascii")).filter(|f| !f.is_empty());
    // Theme font names ("majorHAnsi" and the like). Word's own templates
    // name every heading font this way; `read` resolves them once the
    // theme part is in hand (2026-09-19)
    l.font_theme = rfonts.map(|seg| attr_of(seg, "w:asciiTheme")).filter(|f| !f.is_empty());
    l.font_theme_ea = rfonts.map(|seg| attr_of(seg, "w:eastAsiaTheme")).filter(|f| !f.is_empty());
    l
}

fn attr_of(hay: &str, key: &str) -> String {
        let pat = format!("{key}=\"");
        hay.find(&pat)
            .and_then(|s| {
                let s = s + pat.len();
                hay[s..].find('"').map(|e| unesc(&hay[s..s + e]))
            })
            .unwrap_or_default()
    }
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = xml[from..].find("<w:style ").map(|i| i + from) {
        let head_end = match xml[i..].find('>') {
            Some(e) => i + e,
            None => break,
        };
        let head = &xml[i..head_end];
        // <w:style …/> と <w:style …>…</w:style> の両方を受ける
        let end = if head.ends_with('/') {
            head_end
        } else {
            xml[head_end..].find("</w:style>").map(|e| head_end + e).unwrap_or(xml.len())
        };
        let id = attr_of(head, "w:styleId");
        let kind = attr_of(head, "w:type");
        let body = &xml[head_end..end];
        let name = body
            .find("<w:name ")
            .map(|n| {
                let seg = &body[n..body[n..].find('>').map(|e| n + e).unwrap_or(body.len())];
                attr_of(seg, "w:val")
            })
            .unwrap_or_default();
        if !id.is_empty() {
            // **見た目は読むだけ**です(2026-08-27)。保存では原本の
            // styles.xml を据え置くので、ここで読んだ物は書き戻しません。
            // 読むのは「設定したのに開き直すと None」を無くすためです —
            // ファイルには残っているのに見えないと、失われたように見えます
            // 定義の性質(元になるスタイル・一覧への出し方・順)も読みます。
            // **読むだけでは足りません** — 触った物は保存で書き戻します
            // (2026-08-28。連載の第3回がここを題材にしています)
            let val = |tag: &str| -> Option<String> {
                let t = format!("<{tag}");
                body.find(&t).map(|n| {
                    let e = body[n..].find('>').map(|e| n + e).unwrap_or(body.len());
                    attr_of(&body[n..e], "w:val")
                })
            };
            // `<w:semiHidden/>` のように val を書かない形は「入」です
            let flag = |tag: &str| -> bool {
                match val(tag) {
                    None => false,
                    Some(v) => !matches!(v.as_str(), "0" | "false"),
                }
            };
            out.push(typeset::StyleInfo {
                id,
                name,
                kind,
                look: style_look(body),
                based_on: val("w:basedOn").filter(|v| !v.is_empty()),
                hidden: flag("w:semiHidden"),
                unhide_when_used: flag("w:unhideWhenUsed"),
                locked: flag("w:locked"),
                quick_style: flag("w:qFormat"),
                default: matches!(attr_of(head, "w:default").as_str(), "1" | "true"),
                priority: val("w:uiPriority").and_then(|v| v.parse().ok()),
                para: style_para(body, shirushi, sagari),
                table: table_style(body),
                next: val("w:next").filter(|v| !v.is_empty()),
                outline: val("w:outlineLvl").and_then(|v| v.parse::<u8>().ok()).map(|v| v + 1).filter(|v| *v <= 9),
                odf: None,
            });
        }
        from = end.max(i + 1);
    }
    out
}

/// `w:pStyle` の val を段落の役割へ。見出しと目次の行だけを見る
/// (それ以外のスタイルは今まで通り持たない)。
/// 見出しの style id は日本語版 Word が「1」、英語版が「Heading1」。
pub(super) fn style_of(val: &str) -> ParaStyle {
    let v = val.to_ascii_lowercase().replace(' ', "");
    match v.as_str() {
        "1" | "heading1" | "見出し1" => ParaStyle::Heading(1),
        "2" | "heading2" | "見出し2" => ParaStyle::Heading(2),
        "3" | "heading3" | "見出し3" => ParaStyle::Heading(3),
        "4" | "heading4" | "見出し4" => ParaStyle::Heading(4),
        "5" | "heading5" | "見出し5" => ParaStyle::Heading(5),
        "6" | "heading6" | "見出し6" => ParaStyle::Heading(6),
        "tableoffigures" => ParaStyle::Tof,
        "toc1" => ParaStyle::Toc(1),
        "toc2" => ParaStyle::Toc(2),
        "toc3" => ParaStyle::Toc(3),
        "quote" | "blockquote" | "引用" | "引用文" => ParaStyle::Quote,
        "title" | "表題" => ParaStyle::Title,
        _ => ParaStyle::Body,
    }
}

pub fn parse_document_xml(xml: &str) -> (Document, Report) {
    parse_document_with(xml, &Default::default())
}

/// media は 関係ID(rId5)→ 画像の実体。`read` が rels と media から作る。
pub fn parse_document_with(
    xml: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
) -> (Document, Report) {
    parse_document_full(xml, media, &Default::default())
}

/// cmts は comments.xml の中身(id → コメント)。参照をここで解決する。
/// w:sdtPr の子要素を読んで記入欄の設定を組み立てる。返り値: 処理したか。
/// **Start でも Empty でも同じ**(docx は空要素で書くのが普通)
pub(super) fn sdt_pr_elem(
    name: &[u8],
    e: &quick_xml::events::BytesStart,
    sd: &mut Option<typeset::Sdt>,
) -> bool {
    use typeset::SdtKind as K;
    match name {
        b"alias" => {
            if let Some(v) = attr(e, "val") {
                sd.get_or_insert_with(Default::default).alias = v;
            }
        }
        b"tag" => {
            if let Some(v) = attr(e, "val") {
                let s = sd.get_or_insert_with(Default::default);
                // 「jo:email:連絡先」= うちだけの種類の印+名前(名前ボタン)。
                // 解いてモデルの tag には名前だけを持つ(書く側が組み直す)
                if let Some((k, name)) = K::split_tag(&v) {
                    s.kind = k;
                    s.tag = name;
                } else {
                    s.tag = v;
                }
            }
        }
        b"comboBox" => sd.get_or_insert_with(Default::default).kind = K::Combo,
        b"dropDownList" => sd.get_or_insert_with(Default::default).kind = K::Dropdown,
        b"listItem" => {
            // The text shown is `w:displayText`; when the file gives none it is the value (17.5.2.21)
            if let Some(v) = attr(e, "displayText").or_else(|| attr(e, "value")) {
                sd.get_or_insert_with(Default::default).items.push(v);
            }
        }
        // w14:checkbox。tag の jo:radio が先に読めていればラジオのまま残す
        b"checkbox" => {
            let s = sd.get_or_insert_with(Default::default);
            if s.kind != K::Radio {
                s.kind = K::Checkbox;
            }
        }
        b"picture" => sd.get_or_insert_with(Default::default).kind = K::Picture,
        b"date" => sd.get_or_insert_with(Default::default).kind = K::Date,
        // 素の記入欄。種類が決まっていなければ Text
        b"text" => {
            sd.get_or_insert_with(Default::default);
        }
        _ => return false,
    }
    true
}

pub(super) fn parse_document_full(
    xml: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    cmts: &std::collections::BTreeMap<String, Comment>,
) -> (Document, Report) {
    parse_document_num(xml, media, cmts, &Default::default())
}

/// `shirushi` は `numbering.xml` の印の表([`num_markers`])。
/// 空なら今までどおり `numId` の決め打ちで箇条書きの種類を決めます
pub(super) fn parse_document_num(
    xml: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    cmts: &std::collections::BTreeMap<String, Comment>,
    shirushi: &std::collections::BTreeMap<(u32, u8), (String, bool, MarkLook, typeset::ListNumFmt)>,
) -> (Document, Report) {
    parse_document_rels_num(xml, media, cmts, &Default::default(), shirushi, &Default::default())
}

/// 関係と、箇条書きの印の表([`num_markers`])つき。ここが本体です
/// The bytes of a `w:p` or a `w:tbl` that a save may write again as they were
/// ([`typeset::verbatim`]). Not kept when the element holds something that the save numbers or
/// decides again for the whole package: bookmarks, comments, notes and tracked changes.
/// Also not kept when the start and the end the reader saw are not one element.
fn verbatim_src(xml: &str, from: usize, to: usize, tag: &str, pkg: u64) -> Option<typeset::SrcXml> {
    let raw = xml.get(from..to)?;
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    if !raw.starts_with(&open) || !raw.ends_with(&close) {
        return None;
    }
    let opens = raw.match_indices(&open).filter(|(i, _)| matches!(raw.as_bytes().get(i + open.len()), Some(b' ' | b'>' | b'\n' | b'\r' | b'\t'))).count();
    if opens != raw.matches(&close).count() {
        return None;
    }
    const RENUMBERED: &[&str] = &[
        "<w:bookmarkStart", "<w:bookmarkEnd", "<w:commentRange", "<w:commentReference",
        "<w:footnoteReference", "<w:endnoteReference", "<w:footnoteRef", "<w:endnoteRef", "<w:ins ", "<w:ins>",
        "<w:del ", "<w:del>", "<w:moveFrom", "<w:moveTo", "<w:moveFromRangeStart", "PrChange", "<w:cellIns", "<w:cellDel",
        "<w:cellMerge", "<w:numberingChange", "<w:customXml",
    ];
    if RENUMBERED.iter().any(|t| raw.contains(t)) {
        return None;
    }
    Some(typeset::SrcXml { raw: raw.into(), pkg, fp: 0 })
}

pub(super) fn parse_document_rels_num(
    xml: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    cmts: &std::collections::BTreeMap<String, Comment>,
    targets: &std::collections::BTreeMap<String, String>,
    shirushi: &std::collections::BTreeMap<(u32, u8), (String, bool, MarkLook, typeset::ListNumFmt)>,
    sagari: &std::collections::BTreeMap<(u32, u8), (i32, i32, bool)>,
) -> (Document, Report) {
    // **BOM をここで外します。** quick-xml は位置を BOM の後ろから数えるのに、
    // こちらの文字列には残っているので、原文を切り出すと3バイトずれます。
    // 内閣府の document_4 は BOM 付きで、絵を控える所が `</w:drawi` で
    // 切れ、開いて保存しただけで壊れた XML になっていました(2026-09-01)。
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);

    let mut doc = Document::default();
    let mut rep = Report::default();
    let mut stack: Vec<TblBuild> = Vec::new();
    // Where the `w:p` being read begins, and the hash of the part ([`verbatim_src`])
    let mut p_src_start: Option<usize> = None;
    let pkg = typeset::verbatim::hash_of(xml);

    let mut para: Option<Vec<Run>> = None;
    // 行の頭と尻の空の格子(w:trPr の gridBefore / gridAfter)
    let mut row_grid_before: u8 = 0;
    let mut row_grid_after: u8 = 0;
    // いま読んでいるセルの結合(w:tcPr の gridSpan / vMerge)
    let mut cell_span = 0u8;
    let mut cell_vmerge = VMerge::None;
    // セルの縦位置。**docx の既定は上揃え**(表計算の既定の下揃えとは違う)
    // `None` until the cell states `w:vAlign`, so a table style's band can
    // give it one (ECMA-376 17.7.6)
    let mut cell_valign: Option<book::VAlign> = None;
    // **セルの塗り**(`w:tcPr` の中の `w:shd w:fill`)。段落の塗りとは別です
    // The cell's own `w:tcPr/w:shd`: `None` when it states none, `Some(None)`
    // when it states no fill (`w:fill="auto"`), which a table style's band
    // must not paint over (ECMA-376 17.4.33, 17.7.2)
    let mut cell_shade: Option<Option<String>> = None;
    let mut cell_shade_kept: Option<Box<typeset::KeptAttrs>> = None;
    let mut in_tcpr = false;
    // **罫線の辺の名前は余白にも出ます**(w:tcMar の w:top など)。
    // どの囲みの中に居るかを覚えてから読みます(2026-08-30)
    let mut in_tbl_borders = false;
    let mut in_tc_borders = false;
    let mut cell_borders = typeset::CellBorders::default();
    // **セルだけの余白**(`w:tcPr/w:tcMar`。mm。上右下左)。
    // 罫線と同じ辺の名前で来るので、どの囲みの中かを覚えて読みます
    let mut in_tc_mar = false;
    let mut in_tbl_cell_mar = false;
    let mut cell_mar: Option<[f32; 4]> = None;
    // セルの幅いっぱいに字を配るか(`w:tcPr/w:tcFitText`)
    let mut cell_fit = false;
    let mut cell_tate = false; // w:tcPr の w:textDirection(縦書きのセル)
    // 行の高さ(twip)。w:trPr の w:trHeight
    let mut row_twips: Option<u32> = None;
    let mut row_exact = false; // w:trHeight の hRule="exact"
    let mut row_keep = false; // w:trPr の w:cantSplit
    // その行が見出しの行か(`w:trPr/w:tblHeader`)
    let mut row_header = false;
    // **無指定は None のまま持つ。** ここで数を入れると、往復で
    // 「10.5pt 指定」が焼き付く(2026-08-13、本家 python-docx で発覚)
    let mut size_pt: Option<f32> = None;
    // Run properties of the paragraph mark (`w:pPr/w:rPr`): the height of
    // an empty paragraph comes from them (ECMA-376 17.3.1.29)
    #[allow(unused_mut, unused_variables)]
    let mut mark_pt: Option<f32> = None;
    #[allow(unused_mut, unused_variables)]
    let mut mark_font: Option<String> = None;
    // **書体は文書の設定**。docx が w:rFonts で持っているものを捨てない
    let mut font: Option<String> = None;
    // 和文の書体・欧文の書体・「半角も和文で」の印(rFonts)
    let mut font_ea: Option<String> = None;
    let mut font_latin: Option<String> = None;
    let mut hint_ea = false;
    // 文字の書式(w:rPr)と段落の揃え(w:jc)。読んで捨てると開き直したとき消える
    let mut fmt = CharFormat::default();
    let mut align = Align::default();
    let mut align_itta = false;
    let mut tab_stops: Vec<typeset::TabStop> = Vec::new();
    let mut tab_clears: Vec<i32> = Vec::new();
    let mut frame_pr: Option<String> = None;
    // `w:pPr/w:cnfStyle` as written (17.3.1.8)
    let mut cnf_style: Option<String> = None;
    // A text effect of the run properties that is open (`w14:textOutline` ...): where it began
    let mut w14_open: Option<(usize, String)> = None;
    let mut ind_chars: Option<Box<typeset::IndChars>> = None;
    // 箇条書き・インデント・行間(w:numPr / w:ind / w:spacing)
    let mut list = ListKind::default();
    // 文書が決めた箇条書きの印(numbering.xml の w:lvlText)
    let mut list_text: Option<String> = None;
    let mut indent = 0u8;
    let mut first_line = 0i32; // w:ind の firstLine(正)/ hanging(負)。twip のまま持つ
    let mut first_line_chars: Option<f32> = None;
    let mut left_twips = 0i32; // w:ind の left。段数と違って丸めない(2026-08-30)
    let mut right_twips = 0i32; // w:ind の right
    let mut list_id: Option<u32> = None; // w:numPr の numId(番号の続き具合を決める)
    // `w:numId w:val="0"`: the paragraph removes its style's numbering
    let mut list_off = false;
    let mut list_no_tab = false; // w:lvl の w:suff が space か nothing
    let mut list_color: Option<String> = None; // w:lvl の w:rPr の w:color(印だけの色)
    let mut list_size_pt: Option<f32> = None; // and its w:sz
    let mut list_fmt: Option<typeset::ListNumFmt> = None; // w:numFmt(番号の形)
    let mut line_spacing = 0.0f32;
    let mut line_itta = false;
    let mut line_pt: Option<(f32, bool)> = None;
    let mut no_grid: Option<bool> = None; // w:pPr's w:snapToGrid: Some(true) for w:val="0"
    // w:pPr's w:autoSpaceDE / w:autoSpaceDN (None: not said)
    let (mut auto_space_de, mut auto_space_dn): (Option<bool>, Option<bool>) = (None, None);
    // w:pPr's w:kinsoku, w:wordWrap, w:overflowPunct, w:topLinePunct and w:bidi
    let mut pflags = typeset::ParaFlags::default();
    let mut ind_itta = false; // 段落自身が w:ind を言ったか
    let mut space_before_pt = 0.0f32;
    let mut space_after_pt = 0.0f32;
    let mut auto_before: Option<bool> = None;
    let mut auto_after: Option<bool> = None;
    let mut before_itta = false;
    let mut after_itta = false;
    let mut page_break_before = false;
    // A column break (`w:br w:type="column"`): at the head of a paragraph it starts that paragraph
    // in the next column; later in a paragraph it starts the next one there
    let mut column_break_before = false;
    let mut column_break_next = false;
    let mut keep_next: Option<bool> = None;
    let mut keep_lines: Option<bool> = None;
    let mut contextual: Option<bool> = None;
    let mut widow_control: Option<bool> = None;
    // 次の段落を新しい紙から始めるか(run の中の `<w:br w:type="page"/>`)
    let mut tsugi_kaipeji = false;
    // この段落の頭の `w:br` で改ページを立てたか(段落が空のままなら次へ回す)
    let mut br_kara = false;
    // 段落の背景色(w:shd)と囲み枠(w:pBdr)
    let mut shade: Option<String> = None;
    let mut boxed = false;
    let mut in_pbdr = false;
    let mut para_border = typeset::ParaBorder::default();
    // 段落の役割(w:pStyle / w:outlineLvl)
    let mut pstyle = ParaStyle::Body;
    let mut pstyle_id: Option<String> = None;
    // リストの深さ(w:ilvl)。w:ind が無い文書ではこれがインデントになる
    let mut ilvl = 0u8;
    // The paragraph states `w:numPr/w:ilvl`
    let mut ilvl_seen = false;
    // この段落に付いたコメント(commentReference を解決したもの)
    let mut para_comments: Vec<Comment> = Vec::new();
    // The ids of `para_comments`: the comments of a paragraph keep the order of comments.xml, not
    // the order of their references (a reply that is nested in its parent is referenced first)
    let mut para_cmt_ids: Vec<(u64, usize)> = Vec::new();
    // Where the ranges of the comments that start and end in this paragraph do (bytes of its text)
    let mut cmt_starts: std::collections::HashMap<String, usize> = Default::default();
    let mut cmt_ends: std::collections::HashMap<String, usize> = Default::default();
    // The bookmark marks of this paragraph, and the ones that sit between blocks
    // and wait for the block after them ([`place_mark`])
    let mut para_marks: Vec<typeset::BookmarkMark> = Vec::new();
    let mut pending_marks: Vec<typeset::BookmarkMark> = Vec::new();
    // The marks of the paragraph that holds a drop cap, until it joins the next one
    let mut pending_cap_marks: Vec<typeset::BookmarkMark> = Vec::new();
    // ドロップキャップ。Word は「枠の段落(頭の1字)+本文の段落」に割るので、
    // 枠の段落を控えて次の段落の頭に合流させる
    let mut dropcap = false;
    let mut pending_cap: Option<Vec<Run>> = None;
    // 読めなかった要素の原文(画像など)。段落ごとに集めて持ち越す
    let mut anchors: Vec<String> = Vec::new();
    let mut anchor_offs: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    // この段落で終わる節(w:pPr の中の w:sectPr)。段落を閉じるとき渡す
    let mut para_sect: Option<typeset::SectionBreak> = None;
    // 表示できる画像(r:embed と wp:extent が読めたもの)
    let mut images: Vec<typeset::InlineImage> = Vec::new();
    // 原本の root が宣言している名前空間。持ち越す原文の接頭辞をこれで包む
    let mut ns_decls: std::collections::BTreeMap<String, String> = Default::default();
    let mut in_ppr = false;
    let mut in_tblpr = false;
    // 記入欄(w:sdt)。sdtPr を読んで控え、sdtContent の中の run に付ける
    let mut sdt_depth = 0usize;
    let mut in_sdtpr = false;
    let mut sdt_now: Option<typeset::Sdt> = None;
    let mut sdt_cur: Option<Box<typeset::Sdt>> = None;
    // The content controls that are open, outermost first, with what each one wrote in its
    // `w:sdtPr` and `w:sdtEndPr`, and the control kept for the file once its content starts
    // (a control inside a paragraph only)
    let mut sdt_frames: Vec<SdtFrame> = Vec::new();
    let mut sdt_uid = 0u32;
    // The content controls that hold whole paragraphs and wait for the next paragraph to carry them
    let mut pending_sdt_open: Vec<std::sync::Arc<typeset::SdtRaw>> = Vec::new();
    // The controls of whole cells and rows that wait for the next cell
    let mut pending_cell_sdt: Vec<std::sync::Arc<typeset::SdtRaw>> = Vec::new();
    let mut in_text = false;
    let mut in_rpr = false;
    // The run's own `w:rPr` as written (ECMA-376 17.3.2.28), put back around a drawing the run holds
    let mut rpr_from = 0usize;
    let mut rpr_depth = 0usize;
    let mut run_rpr_xml = String::new();
    // Inside a `w:rPrChange` or `w:pPrChange` of a paragraph: its inner properties are not the mark's
    let mut in_mark_chg = false;
    // Tracked changes (ECMA-376 17.13.5). The insertion (`w:ins`, `w:moveTo`)
    // the runs being read are in; what came before it, for each open element
    // (`None` for an element that holds no runs); the changes of the
    // paragraph that are not in its runs; and the contexts that tell where a
    // revision element belongs
    let mut cur_ins: Option<std::sync::Arc<typeset::Revision>> = None;
    let mut ins_stack: Vec<Option<Option<std::sync::Arc<typeset::Revision>>>> = Vec::new();
    let mut para_rev = typeset::ParaRev::default();
    let mut in_numpr = false;
    let mut in_trpr = false;
    let mut cur_link: Option<String> = None;
    // The rest of the enclosing `w:hyperlink` (ECMA-376 17.16.22)
    let mut cur_link_attrs: Option<Box<typeset::LinkAttrs>> = None;
    let mut cur = String::new();
    // フィールド(w:fldChar / w:instrText)。PAGE は印、REF は参照の run になる
    let mut in_instr = false;
    // The fields (ECMA-376 17.16.18, 17.16.19): the ones that are open, and
    // the marks of the paragraph being read. **Inside a `TOC` field's result**
    // (17.16.5.68) Word works the field out again when it prints, so the
    // paragraphs in there are marked and the character style their runs name
    // is left out of the layout ([`typeset::Paragraph::toc`])
    let mut fr = super::fieldread::FieldReader::default();
    let mut para_fields: Vec<typeset::FieldMark> = Vec::new();
    let mut pending_cap_fields: Vec<typeset::FieldMark> = Vec::new();

    let mut buf = Vec::new();
    // 直前のイベントの終わり位置(原文の切り出しに使う)
    let mut last_pos = r.buffer_position() as usize;
    loop {
        let ev = r.read_event_into(&mut buf);
        let start_pos = last_pos;
        last_pos = r.buffer_position() as usize;
        match ev {
            Err(e) => { rep.note(&format!("XML解析エラー: {e}")); break }
            Ok(Event::Eof) => {
                // 枠の段落だけで終わった文書。段落として残す(黙って捨てない)
                if let Some(cap) = pending_cap.take() {
                    doc.push_para(Paragraph {
                        dropcap: true,
                        line_spacing: 1.0,
                        runs: cap,
                        bookmarks: std::mem::take(&mut pending_cap_marks),
                        ..Default::default()
                    });
                }
                // Marks left between blocks at the end go after the last block
                if !pending_marks.is_empty() {
                    match doc.blocks.last_mut() {
                        Some(Block::Para(p)) => {
                            pending_to_last(std::slice::from_mut(p), &mut pending_marks)
                        }
                        Some(Block::Table(t)) => {
                            t.marks.extend(pending_marks.drain(..).map(|mark| typeset::TableMark {
                                at: typeset::TableAt::After,
                                mark,
                            }));
                        }
                        None => pending_marks.clear(),
                    }
                }
                break;
            }
            Ok(Event::Start(e)) => {
                let n = local(e.name().as_ref()).to_vec();
                if in_rpr && !in_mark_chg && w14_open.is_none() {
                    let q = String::from_utf8_lossy(e.name().as_ref()).to_string();
                    if w14_text_effect(&q) {
                        w14_open = Some((start_pos, q));
                    }
                }
                if let Some(b) = stack.last_mut() {
                    table_extras(&e, &n, b, in_tblpr, in_tcpr, in_trpr);
                }
                para_run_extras(&e, &n, &mut pflags, &mut fmt, in_ppr, in_rpr);
                if in_ppr && !in_rpr && !in_mark_chg && n.as_slice() == b"cnfStyle" {
                    cnf_style = Some(element_as_written(&e));
                }
                if in_ppr && matches!(n.as_slice(), b"rPrChange" | b"pPrChange") {
                    in_mark_chg = true;
                }
                if in_ppr && in_rpr && !in_mark_chg && w14_open.is_none() {
                    keep_mark_rpr(&e, &n, &mut para_rev);
                }
                match n.as_slice() {
                    // hdr / ftr はヘッダー・フッターの部品を読むときの root
                    b"document" | b"hdr" | b"ftr" => {
                        // root の xmlns:* を控える(画像の原文の接頭辞に要る)
                        for a in e.attributes().flatten() {
                            let k = String::from_utf8_lossy(a.key.as_ref()).to_string();
                            if let Some(pfx) = k.strip_prefix("xmlns:") {
                                if let Ok(v) = a.unescape_value() {
                                    ns_decls.insert(pfx.to_string(), v.to_string());
                                }
                            }
                        }
                    }
                    b"tbl" => {
                        // 入れ子なら、外側のセルと行の読みかけを外側の表に預ける
                        if let Some(outer) = stack.last_mut() {
                            outer.saved = Some(SavedCell {
                                span: cell_span,
                                vmerge: cell_vmerge,
                                valign: cell_valign,
                                shade: cell_shade.clone(),
                                shade_kept: cell_shade_kept.clone(),
                                borders: cell_borders,
                                mar: cell_mar,
                                fit: cell_fit,
                                tate: cell_tate,
                                grid_before: row_grid_before,
                                grid_after: row_grid_after,
                                row_twips,
                                row_exact,
                                row_keep,
                                row_header,
                            });
                            // **中の表は白紙の状態から読む**(2026-09-09)。外側の行の
                            // `w:trHeight` やセルの `w:gridSpan` は読み手の変数に
                            // 残っているので、消さないと中の表の最初の行がそれを
                            // 受け継ぐ。省力化の事業計画書は、外側の行の高さ 7222
                            // twip(127mm)を中の表の見出しの行が受け継いで、
                            // その見出しだけで 1 頁を使っていた
                            row_twips = None;
                            row_exact = false;
                            row_keep = false;
                            row_header = false;
                            row_grid_before = 0;
                            row_grid_after = 0;
                            cell_span = 0;
                            cell_vmerge = VMerge::None;
                            cell_valign = None;
                            cell_shade = None;
                            cell_shade_kept = None;
                            cell_borders = typeset::CellBorders::default();
                            cell_mar = None;
                            cell_fit = false;
                            cell_tate = false;
                        }
                        let mut nb = TblBuild::default();
                        nb.src_start = start_pos;
                        nb.marks.extend(pending_marks.drain(..).map(|mark| typeset::TableMark {
                            at: typeset::TableAt::Before,
                            mark,
                        }));
                        stack.push(nb)
                    }
                    b"tblBorders" => {
                        in_tbl_borders = true;
                    }
                    b"tcPr" => in_tcpr = true,
                    b"tcBorders" => in_tc_borders = true,
                    // **余白の子は罫線と同じ辺の名前**(`w:top` など)なので、
                    // どの囲みの中に居るかを覚えます(2026-09-03)
                    b"tcMar" => in_tc_mar = true,
                    b"tblCellMar" if in_tblpr => in_tbl_cell_mar = true,
                    // **セルの塗り。** 段落の `w:shd` と名前が同じなので、
                    // `w:tcPr` の中に居るかどうかで見分けます(2026-09-03)
                    b"shd" if in_tcpr => {
                        cell_shade = Some(attr(&e, "fill")
                            .filter(|v| !v.is_empty() && v != "auto"));
                        cell_shade_kept = kept_shd(&e, cell_shade.clone().flatten());
                    }
                    b"gridCol" => if let Some(b) = stack.last_mut() {
                        // ECMA-376 Part 1, 17.4.16: an omitted `w` is a width
                        // of zero. Skipping it lost the whole grid, and an
                        // autofit table spread over the page instead of
                        // taking its content's width (the circular's name
                        // table, 2026-10-15)
                        match attr(&e, "w") {
                            None => b.col_mm.push(0.0),
                            Some(v) => if let Ok(w) = v.parse::<f32>() {
                                b.col_mm.push(twip_mm(w));
                            },
                        }
                    },
                    b"tr" => if let Some(b) = stack.last_mut() {
                        b.row.clear();
                        b.tc_no = 0;
                        b.in_row = true;
                        b.row_x = RowX::default();
                        row_grid_before = 0;
                        row_grid_after = 0;
                    },
                    b"tc" => if let Some(b) = stack.last_mut() {
                        b.cell.clear();
                        b.cell_no = b.tc_no;
                        b.tc_no += 1;
                        b.in_cell = true;
                        b.cell_x = CellX::default();
                        cell_span = 0;
                        cell_vmerge = VMerge::None;
                    },
                    b"p" => { p_src_start = Some(start_pos); para = Some(Vec::new()); para_fields.clear(); size_pt = None; font = None; mark_pt = None; mark_font = None;
                              // **The faces a run names are the run's own.**
                              // `w:pPr/w:rPr/w:rFonts` describes the
                              // paragraph mark (ECMA-376 17.3.1.29), so it
                              // must not reach the next paragraph. The second
                              // ticket of Word's "Scroll banner every day
                              // card" names `w:eastAsia="Bookman Old Style"`
                              // on its Title mark, and every paragraph after
                              // it drew in Bookman where Word uses Cambria
                              // (2026-09-20)
                              font_ea = None; font_latin = None; hint_ea = false;
                              fmt = CharFormat::default(); align = Align::default();
                              align_itta = false;
                              tab_stops.clear();
                              tab_clears.clear();
                              frame_pr = None;
                              ind_chars = None;
                              first_line_chars = None;
                              list = ListKind::default(); indent = 0; first_line = 0;
                              // **左の字下げ(twip)も段落ごとに戻します。** 戻さないと、
                              // `w:ind` の無い次の段落まで同じ字下げが付いたままに
                              // なります(2026-09-08、Word と並べて見つけた。
                              // 「以上」と問い合わせの行が 20mm 右へずれていた)
                              left_twips = 0;
                              right_twips = 0;
                              list_id = None;
                              list_off = false;
                              list_no_tab = false;
                              list_color = None;
                              list_size_pt = None;
                              line_spacing = 0.0;
                              line_itta = false;
                              line_pt = None;
                              no_grid = None;
                              (auto_space_de, auto_space_dn) = (None, None);
                              pflags = typeset::ParaFlags::default();
                              ind_itta = false;
                              space_before_pt = 0.0;
                              space_after_pt = 0.0;
                              auto_before = None;
                              auto_after = None;
                              before_itta = false;
                              after_itta = false;
                              page_break_before = std::mem::take(&mut tsugi_kaipeji);
                              // `w:keepNext` and `w:widowControl` belong to the paragraph
                              // that states them (ECMA-376 17.3.1.15, 17.3.1.44). They
                              // were not reset here, so every paragraph after one that
                              // had them read as having them too; found when saving
                              // started to write them (2026-10-21)
                              keep_next = None;
                              keep_lines = None;
                              contextual = None;
                              widow_control = None;
                              shade = None; boxed = false;
                              para_border = typeset::ParaBorder::default();
                              pstyle = ParaStyle::Body; pstyle_id = None; ilvl = 0; ilvl_seen = false;
                              para_comments.clear();
                              para_cmt_ids.clear();
                              cmt_starts.clear();
                              cmt_ends.clear();
                              para_rev = typeset::ParaRev::default();
                              // The marks that waited between blocks sit before this paragraph
                              para_marks = std::mem::take(&mut pending_marks);
                              dropcap = false; }
                    b"rPr" => {
                        if !in_ppr {
                            if rpr_depth == 0 {
                                rpr_from = start_pos;
                            }
                            rpr_depth += 1;
                        }
                        in_rpr = true;
                        fmt = CharFormat {
                            sdt: sdt_cur.clone(),
                            sdt_raw: cur_sdt_raw(&sdt_frames),
                            link: cur_link.clone(),
                            link_attrs: cur_link_attrs.clone(),
                            rev: cur_ins.clone(),
                            ..Default::default()
                        };
                    }
                    b"pPr" => in_ppr = true,
                    b"numPr" => in_numpr = true,
                    b"trPr" => in_trpr = true,
                    b"tblPr" => in_tblpr = true,
                    // リンク。**外部の的(URL)は関係から解く** — 解けない
                    // 内部リンク(しおりへ)は今は持たない(字は残る)
                    b"hyperlink" => {
                        cur_link = attr(&e, "id").and_then(|id| targets.get(&id).cloned());
                        cur_link_attrs = link_attrs(&e);
                    }
                    // A bookmark written as a start tag and an end tag
                    b"bookmarkStart" | b"bookmarkEnd" => {
                        if let Some(m) = bookmark_mark(&e, n.as_slice() == b"bookmarkStart") {
                            place_mark(m, &para, &mut para_marks, &mut pending_marks, &mut stack);
                        }
                    }
                    // A non-breaking hyphen is an element (ECMA-376 17.3.3.18), read as U+2011
                    // A symbol of a font (`w:sym`, 17.3.3.30): the character `w:char` in the font `w:font`
                    b"sym" if !in_ppr && !in_rpr => if let Some(p) = para.as_mut() {
                        let ch = attr(&e, "char").and_then(|h| u32::from_str_radix(h.trim(), 16).ok()).and_then(char::from_u32);
                        if let (Some(ch), Some(face)) = (ch, attr(&e, "font").filter(|f| !f.is_empty())) {
                            let mut f = fmt.clone();
                            f.sym_font = Some(face.clone());
                            p.push(Run { text: ch.to_string(), size_pt, font: Some(face), fmt: f });
                        }
                    },
                    b"noBreakHyphen" if !in_ppr && !in_rpr => if let Some(p) = para.as_mut() {
                        p.push(Run { text: "\u{2011}".into(), size_pt, font: font.clone(), fmt: fmt.clone() }) },
                    b"sz" if in_rpr => {
                        if let Some(v) = attr(&e, "val") {
                            if let Ok(h) = v.parse::<f32>() {
                                size_pt = Some(h / 2.0);
                                // the paragraph mark's own size (`w:pPr/w:rPr`)
                                if in_ppr { mark_pt = size_pt; }
                            }
                        }
                    }
                    // 日本語の書体は eastAsia に入る。ascii しか見ないと明朝が消える
                    b"rFonts" if in_rpr => {
                        // **和文の書体と欧文の書体は別です**(2026-09-09)。前は
                        // eastAsia → ascii → hAnsi の順に1つ取っていたので、
                        // `w:hAnsi="Times New Roman"` だけの run の和文を Times で
                        // 測り、全角空白が半分の幅になっていた(岐阜労働局の様式)。
                        // `w:hint="eastAsia"` は「半角も和文の書体で」の印
                        font_ea = attr(&e, "eastAsia").filter(|s| !s.is_empty());
                        font_latin = attr(&e, "ascii")
                            .or_else(|| attr(&e, "hAnsi"))
                            .filter(|s| !s.is_empty());
                        hint_ea = attr(&e, "hint").as_deref() == Some("eastAsia");
                        // ASCII text takes `w:ascii` only (17.3.2.26); a run with the hint and with
                        // `w:hAnsi` alone has no face of its own for it
                        if hint_ea && font_ea.is_none() && attr(&e, "ascii").filter(|s| !s.is_empty()).is_none() {
                            font_latin = None;
                        }
                        fmt.hint_ea = hint_ea;
                        fmt.fonts_kept = kept_attrs(&e, RFONTS_ATTRS, None);
                        if let Some(c) = attr(&e, "cs").filter(|s| !s.is_empty()) {
                            fmt.cs.get_or_insert_with(Default::default).font = Some(c);
                        }
                        font = erabu_font("", &font_ea, &font_latin, hint_ea);
                        if in_ppr { mark_font = font.clone(); }
                    }
                    // w:val="0"/"false" は「付けない」の意味なので、有無だけで判定しない。
                    // **要素が在ったこと自体も覚えます**(2026-09-01)。
                    // 「言わない」と「切ると言った」は別で、前者はスタイルから
                    // 受け継ぎ、後者はスタイルを打ち消します
                    b"b" if in_rpr => { fmt.bold = on(&e); fmt.itta.bold = true }
                    b"i" if in_rpr => { fmt.italic = on(&e); fmt.itta.italic = true }
                    b"u" if in_rpr => {
                        fmt.underline = attr(&e, "val").as_deref() != Some("none");
                        fmt.itta.underline = true;
                        // A plain single line is what the model writes by itself
                        fmt.u_kept = kept_attrs(&e, &["val", "color", "themeColor", "themeTint", "themeShade"], None)
                            .filter(|k| k.attrs.iter().any(|(n, v)| !(n == "w:val" && v == "single")));
                    }
                    b"strike" if in_rpr => { fmt.strike = on(&e); fmt.itta.strike = true }
                    b"caps" if in_rpr => fmt.caps = on(&e),
                    b"snapToGrid" if in_rpr && !in_ppr => fmt.no_snap = !on(&e),
                    b"noProof" if in_rpr && !in_ppr => fmt.no_proof = on(&e),
                    b"webHidden" if in_rpr && !in_ppr => fmt.web_hidden = on(&e),
                    // **字間**(`w:rPr` の `w:spacing`。1/20 pt)。段落の
                    // `w:spacing`(行の高さ)とは別物なので、`in_rpr` で分けます
                    b"spacing" if in_rpr => {
                        fmt.spacing_pt = attr(&e, "val")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v / 20.0)
                            .unwrap_or(0.0);
                    }
                    // **文字の横倍率**(`w:rPr` の `w:w`。%)
                    b"w" if in_rpr => {
                        fmt.w_pct = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    }
                    b"color" if in_rpr => {
                        fmt.color = attr(&e, "val").filter(|v| !v.is_empty() && v != "auto");
                        fmt.itta.color = true;
                        fmt.color_kept = kept_attrs(&e, &["themeColor", "themeTint", "themeShade"], fmt.color.clone());
                    }
                    // Font kerning from this size up (half-points, 17.3.2.19)
                    b"kern" if in_rpr => {
                        fmt.kern = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0);
                    }
                    b"vertAlign" if in_rpr => {
                        match attr(&e, "val").as_deref() {
                            Some("superscript") => fmt.superscript = true,
                            Some("subscript") => fmt.subscript = true,
                            _ => {}
                        }
                    }
                    b"highlight" if in_rpr => {
                        fmt.highlight = attr(&e, "val").filter(|v| v != "none");
                    }

                    // 箇条書きは numId で決まる。1 を行頭文字、2 を段落番号として扱う
                    // (numbering.xml を持たないので、往復できる最小の約束にしてある)
                    b"ilvl" if in_ppr => {
                        ilvl_seen = true;
                        ilvl = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0).min(8);
                    }
                    b"numId" if in_ppr => {
                        let n: Option<u32> = attr(&e, "val").and_then(|v| v.parse().ok());
                        list_id = n.filter(|n| *n > 0);
                        list_off = n == Some(0);
                        // 段の字下げ(numbering.xml の `w:ind`)を既定として当てる。
                        // 段落自身の `w:ind` は後に来るので、あれば上書きされる
                        if let Some((left, hang, no_tab)) = n.and_then(|n| sagari.get(&(n, ilvl)).copied()) {
                            left_twips = left;
                            first_line = -hang;
                            list_no_tab = no_tab;
                        }
                        // **文書が決めた印を先に引きます**(2026-08-31)。
                        // 無い docx は今までどおり numId の決め打ちです
                        list_text = n.and_then(|n| shirushi.get(&(n, ilvl)).cloned()).map(
                            |(t, kazu, iro, katachi)| {
                                list = if kazu { ListKind::Number } else { ListKind::Bullet };
                                list_color = iro.color;
                                list_size_pt = iro.size_pt;
                                list_fmt = Some(katachi);
                                t
                            },
                        );
                        // A list of ours that came from a multilevel tile of the gallery is
                        // that preset again (its levels count and look as the gallery shows)
                        if let Some((pid, ..)) = n.and_then(|n| shirushi.get(&(n, PRESET_KEY))) {
                            list_id = n.zip(pid.parse::<u8>().ok()).map(|(n, id)| typeset::preset_list_id(id, n));
                        }
                        if list_text.is_none() {
                            list = match n {
                                Some(2) => ListKind::Number,
                                Some(0) | None => ListKind::None,
                                _ => ListKind::Bullet,
                            };
                        }
                    }
                    // 段落のスタイル。見出しと目次の行だけを持つ
                    b"pStyle" if in_ppr => {
                        if let Some(v) = attr(&e, "val") {
                            pstyle = style_of(&v);
                            // 役割を知らないスタイル名も**捨てない** — 原文のまま運ぶ
                            pstyle_id = Some(typeset::canonical_style_name(&v).to_string());
                        }
                    }
                    // 文字スタイル。名前を運んで返すだけ(定義は styles.xml)
                    b"rStyle" if in_rpr => {
                        fmt.style_id = attr(&e, "val").filter(|v| !v.is_empty());
                    }
                    // **`w:outlineLvl` は見出しにしません**(2026-09-09)。前は
                    // スタイル名で見出しと分からなくても outlineLvl があれば見出しに
                    // していたが、Word では outlineLvl は目次の段階を言うだけで
                    // 書式は変えない。見出しにすると見出しの既定の空き(前 9.5pt)と
                    // 大きさが付き、法務局の契約書の例は「一 甲は…」の段落が 1 つ
                    // ごとに 14pt 開いて 8 頁が 9 頁になっていた。保存でも
                    // `w:pStyle` が見出しに書き替わるので、読まない
                    b"outlineLvl" if in_ppr => {}
                    b"framePr" if in_ppr => {
                        dropcap = matches!(attr(&e, "dropCap").as_deref(),
                            Some("drop") | Some("margin"));
                        frame_pr = (!dropcap).then(|| element_as_written(&e));
                    }
                    // **次の段落と同じ頁に置く**(`w:keepNext`)と
                    // **1 行だけを境に残さない**(`w:widowControl`)。
                    // どちらも頁の割り方を変えます
                    b"keepNext" if in_ppr && !in_rpr => { keep_next = Some(on(&e)); }
                    b"keepLines" if in_ppr && !in_rpr => { keep_lines = Some(on(&e)); }
                    b"contextualSpacing" if in_ppr && !in_rpr => { contextual = Some(on(&e)); }
                    b"widowControl" if in_ppr => { widow_control = Some(on(&e)); }
                    b"pageBreakBefore" if in_ppr => {
                        page_break_before = on(&e);
                    }
                    b"ind" if in_ppr => {
                        ind_itta = ind_states_something(&e);
                        // twip。1段 = 全角2文字 = 10.5pt×2 ≒ 420twip
                        indent = attr(&e, "left")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| (v / 420.0).round().clamp(0.0, 20.0) as u8)
                            .unwrap_or(0);
                        // **段数とは別に、twip をそのまま持ちます**(2026-08-30)。
                        // 段数は 420 twip きざみなので、1文字(210)の字下げが
                        // 2文字になり、3文字が4文字になっていました。内閣府の
                        // 告知書で 123 か所ずれていました。
                        //
                        // `w:leftChars` は文字数(100 = 1文字)での指定で、日本語の
                        // Word がよく使います。**両方あれば twip を採ります**
                        // (2026-09-09)。Word は文字数から自分の決まり(文字グリッドの
                        // 送りなど)で解いた twip を書き置くので、そちらが Word の
                        // 置いた位置そのもの。北陸地方整備局の注記表は leftChars=200
                        // / left=777 で、Word の位置は 777 twip の方だった。文字数だけ
                        // の docx(python-docx の出力など)は 10.5pt で解く
                        left_twips = attr(&e, "left")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v as i32)
                            .or_else(|| {
                                attr(&e, "leftChars")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .map(|v| (v / 100.0 * 210.0) as i32)
                            })
                            .unwrap_or(0);
                        // 右のインデント(`w:right` / `w:rightChars`)。行長を縮める
                        right_twips = attr(&e, "right")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v as i32)
                            .or_else(|| {
                                attr(&e, "rightChars")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .map(|v| (v / 100.0 * 210.0) as i32)
                            })
                            .unwrap_or(0);
                        // 1行目の字下げは twip のまま(段落を触っても落とさない —
                        // 2026-08-13 に「黙って消える」を実測で踏んだ)
                        // 文字数の指定(`w:firstLineChars` / `w:hangingChars`)を
                        // 先に見ます。上の `w:leftChars` と同じ理由です
                        let ji = |na: &str| {
                            attr(&e, na)
                                .and_then(|v| v.parse::<f32>().ok())
                                .map(|v| (v / 100.0 * 210.0) as i32)
                        };
                        // 文字数の指定は、そのまま覚えておきます。組むときは
                        // その段落の字の大きさで解き直します
                        // twip が書いてあれば文字数は見ない(上の `w:left` と同じ理由)
                        let twip_ari = attr(&e, "firstLine").is_some() || attr(&e, "hanging").is_some();
                        first_line_chars = if twip_ari {
                            None
                        } else {
                            attr(&e, "firstLineChars")
                                .and_then(|v| v.parse::<f32>().ok())
                                .or_else(|| {
                                    attr(&e, "hangingChars")
                                        .and_then(|v| v.parse::<f32>().ok())
                                        .map(|v| -v)
                                })
                        };
                        // **twip は原文のまま持ちます。** Word が書き置いた
                        // `w:firstLine` はその段落の字の大きさで解いた値で、
                        // python-docx が返すのもこれです。組むときは上で
                        // 覚えた文字数から解き直します
                        first_line = attr(&e, "firstLine")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v as i32)
                            .or_else(|| {
                                attr(&e, "hanging")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .map(|v| -(v as i32))
                            })
                            .or_else(|| ji("firstLineChars"))
                            .or_else(|| ji("hangingChars").map(|v| -v))
                            .unwrap_or(0);
                        ind_chars = ind_chars_of(&e, left_twips, right_twips, first_line);
                    }
                    // **行グリッドに合わせない**(`w:pPr` の `w:snapToGrid`。
                    // `w:rPr` の中の同名は字の格子の話なので分ける)
                    b"snapToGrid" if in_ppr && !in_rpr => no_grid = Some(!on(&e)),
                    b"autoSpaceDE" if in_ppr && !in_rpr => auto_space_de = Some(on(&e)),
                    b"autoSpaceDN" if in_ppr && !in_rpr => auto_space_dn = Some(on(&e)),
                    b"spacing" if in_ppr => {
                        (line_spacing, line_pt) = gyou_bairitsu(
                            attr(&e, "line").and_then(|v| v.parse::<f32>().ok()),
                            attr(&e, "lineRule"),
                        );
                        // A multiple of the line the paragraph states itself,
                        // a single line included (17.3.1.33)
                        line_itta = line_spacing > 0.0;
                        // **段落の前後の空き**(twips = pt × 20)。
                        // 前は読んでいなかったので、開いて保存すると消えていた
                        let twips = |n: &str| {
                            attr(&e, n).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 20.0)
                        };
                        space_before_pt = twips("before").unwrap_or(0.0).max(0.0);
                        space_after_pt = twips("after").unwrap_or(0.0).max(0.0);
                        // 「自動」の空き。値は Word が決める(段落の側の `w:before`
                        // は使われない)。typeset::Paragraph::auto_before を見てください
                        auto_before = attr(&e, "beforeAutospacing").map(|v| on_str(&v));
                        auto_after = attr(&e, "afterAutospacing").map(|v| on_str(&v));
                        before_itta = attr(&e, "before").is_some();
                        after_itta = attr(&e, "after").is_some();
                        // `w:beforeLines` and `w:afterLines` (17.3.1.33), kept for the save
                        para_rev.spacing_lines = kept_attrs(&e, &["beforeLines", "afterLines"], Some(spacing_key(space_before_pt, space_after_pt)));
                    }
                    b"jc" if in_ppr => {
                        align_itta = true;
                        if let Some(v) = attr(&e, "val") { align = Align::from_docx(&v); }
                    }
                    // 表の置き方・スタイル名・列幅の固定(w:tblPr の中)
                    b"jc" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.align = attr(&e, "val").map(|v| Align::from_docx(&v));
                    },
                    b"tblStyle" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.style = attr(&e, "val").filter(|v| !v.is_empty());
                    },
                    // **表スタイルのどの条件を効かせるか**(`w:tblLook`)。
                    // 見出し行や帯を出すかは表ごとに選べます(2026-09-03)
                    b"tblLook" if in_tblpr => if let Some(b) = stack.last_mut() {
                        let on = |k: &str| attr(&e, k).as_deref() == Some("1");
                        b.look = typeset::TblLook {
                            first_row: on("firstRow"),
                            last_row: on("lastRow"),
                            first_col: on("firstColumn"),
                            last_col: on("lastColumn"),
                            no_h_band: on("noHBand"),
                            no_v_band: on("noVBand"),
                        };
                    },
                    b"tblLayout" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.fixed_layout = attr(&e, "type").as_deref() == Some("fixed");
                    },
                    // **浮かぶ表**(`w:tblpPr`)。縦のずれ(`w:tblpY`。twip)を持つ。
                    // 用紙や余白に対する位置(`vertAnchor` が page / margin)はまだ
                    // 解かないので、ずれ 0 の浮かぶ表として扱う
                    b"tblOverlap" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.overlap_never = attr(&e, "val").as_deref() == Some("never");
                    },
                    b"tblpPr" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.float_pos = Some(float_pos_of(&e));
                        let text = !matches!(attr(&e, "vertAnchor").as_deref(), Some("page") | Some("margin"));
                        let y = attr(&e, "tblpY").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                        b.float_y = Some(if text { twip_mm(y) } else { 0.0 });
                        // 横の位置。`tblpXSpec`(左・中央・右)か `tblpX`(twip)
                        b.float_x = match attr(&e, "tblpXSpec").as_deref() {
                            Some("center") => Some(typeset::FloatX::Center),
                            Some("right") | Some("outside") => Some(typeset::FloatX::Right),
                            Some("left") | Some("inside") => Some(typeset::FloatX::Left),
                            _ => attr(&e, "tblpX")
                                .and_then(|v| v.parse::<f32>().ok())
                                .map(|x| typeset::FloatX::At(twip_mm(x).max(0.0))),
                        };
                    },
                    // **The table's preferred width** (`w:tblW`, ECMA-376
                    // 17.4.63). `pct` is in fiftieths of a percent, so
                    // 5000 is 100%. `dxa` is twips, and it is the width
                    // the author asked for even when it is wider than the
                    // text area: Word's business plan template starts with
                    // a 12600 twip table on a 504pt text area and lets it
                    // run past both margins (2026-09-21)
                    b"tblW" if in_tblpr => if let Some(b) = stack.last_mut() {
                        match attr(&e, "type").as_deref() {
                            Some("pct") => {
                                b.width_pct = attr(&e, "w")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .map(|v| v / 50.0)
                                    .filter(|v| *v > 0.0);
                            }
                            Some("dxa") => {
                                b.width_mm = attr(&e, "w")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .filter(|v| *v > 0.0)
                                    .map(twip_mm);
                            }
                            _ => {}
                        }
                    },
                    // **表の左のインデント**(`w:tblInd`)。原文のまま持ちます
                    b"tblInd" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.ind_twips = attr(&e, "w").and_then(|v| v.parse::<f32>().ok());
                    },
                    // **見出しの行**(`w:tblHeader`)。この行は紙をまたぐたびに
                    // 繰り返します。`w:val="0"` は「繰り返さない」です
                    b"tblHeader" => if stack.last().is_some() {
                        row_header = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
                    },
                    // 行を頁の境で割らない(`w:cantSplit`)
                    b"cantSplit" => if stack.last().is_some() {
                        row_keep = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
                    },
                    // **セルの幅いっぱいに字を配る**(`w:tcFitText`)
                    b"tcFitText" if in_tcpr => {
                        cell_fit = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
                    }
                    // **セルの縦書き**(`w:textDirection` が tbRl / tbRlV)
                    b"textDirection" if in_tcpr => {
                        cell_tate = attr(&e, "val").and_then(|v| typeset::TextDir::from_docx(&v)).is_some_and(|d| d.is_tate());
                    }
                    // **セルの斜線**(`w:tl2br` は左上から右下、`w:tr2bl` は
                    // 左下から右上)。記入しない欄に引きます
                    b"tl2br" | b"tr2bl" if in_tc_borders => {
                        let hiku = !matches!(attr(&e, "val").as_deref(), Some("none") | Some("nil"));
                        if n.as_slice() == b"tl2br" {
                            cell_borders.diag_down = hiku;
                            cell_borders.pens[4] = border_pen(&e);
                        } else {
                            cell_borders.diag_up = hiku;
                            cell_borders.pens[5] = border_pen(&e);
                        }
                    }
                    // 段落の背景色。fill が色(auto 以外)のときだけ
                    b"shd" if in_ppr && !in_rpr => {
                        shade = attr(&e, "fill")
                            .filter(|v| !v.is_empty() && v != "auto");
                        para_rev.shd_kept = kept_shd(&e, shade.clone());
                    }
                    // 段落の囲み枠。辺の別は持たない(あれば囲みとみなす)
                    // **囲みは辺が1つでも引かれて初めて囲みです。** 空の
                    // `<w:pBdr></w:pBdr>` は ONLYOFFICE が全部の段落に書くので、
                    // 要素があるだけで囲むと文書中の段落が全部枠に入ります
                    // (2026-09-08、発注者の文書で)
                    b"pBdr" if in_ppr => in_pbdr = true,
                    // **どの辺を引くか。** `w:tcBorders`(セルの罫線)にも
                    // 同じ名前の子が並ぶので、`in_pbdr` で見分けます
                    b"top" | b"bottom" | b"left" | b"right" | b"between" if in_pbdr => {
                        // The pen of the side as stated, `none` included (CT_PBdr order:
                        // top, left, bottom, right, between)
                        let at = match n.as_slice() {
                            b"top" => 0,
                            b"left" => 1,
                            b"bottom" => 2,
                            b"right" => 3,
                            _ => 4,
                        };
                        para_border.pens[at] = border_pen(&e);
                        if !matches!(attr(&e, "val").as_deref(), Some("none") | Some("nil")) {
                            boxed = true;
                            let b = &mut para_border;
                            // `w:space` は pt そのもの、`w:sz` は 1/8 pt
                            if let Some(v) = attr(&e, "space").and_then(|v| v.parse::<f32>().ok()) {
                                b.space_pt = b.space_pt.max(v);
                            }
                            if let Some(v) = attr(&e, "sz").and_then(|v| v.parse::<f32>().ok()) {
                                b.w_pt = b.w_pt.max(v / 8.0);
                            }
                            match local(e.name().as_ref()) {
                                b"top" => b.top = true,
                                b"bottom" => b.bottom = true,
                                b"left" => b.left = true,
                                b"right" => b.right = true,
                                _ => b.between = true,
                            }
                        }
                    }
                    b"r" => {
                        // **A run's direct formatting is its own `w:rPr`**
                        // (ECMA-376 17.3.2). Only the size was put back at
                        // each run, so a run with no `w:rPr` kept the one
                        // before it: the paragraph under EXECUTIVE SUMMARY
                        // in Word's business plan template 8989d4b5 gives
                        // `<w:rStyle w:val="Bold"/>` to its first run
                        // alone, and we drew the whole paragraph bold
                        // (2026-09-21 発注者)
                        run_rpr_xml.clear();
                        rpr_depth = 0;
                        size_pt = None;
                        font = None;
                        font_ea = None;
                        font_latin = None;
                        fmt = CharFormat::default();
                        // **rPr の無い run にもリンクは掛かる** — 掛かりを
                        // 決めるのは囲み(w:hyperlink)で、run の書式ではない。
                        // `w:sdt` も同じで、囲みが決めます
                        fmt.sdt = sdt_cur.clone();
                        fmt.sdt_raw = cur_sdt_raw(&sdt_frames);
                        fmt.link = cur_link.clone();
                        fmt.link_attrs = cur_link_attrs.clone();
                        fmt.rev = cur_ins.clone();
                    }
                    b"t" => { in_text = true; cur.clear(); }
                    // 脚注・文末脚注の印。空要素で来るのが普通なので実際に効くのは
                    // Empty の枝だが、**両方の枝に置く** — 片方の枝でしか見ていない
                    // せいで実物を取りこぼした前科がある(xlsx の sheetView)
                    b"footnoteReference" | b"endnoteReference" =>
                        note_mark(&e, &n, &mut para, size_pt, &font, &fmt, &mut rep),
                    // セル結合。横は列数、縦は restart/continue の区別で持つ
                    b"gridSpan" => if stack.last().is_some() {
                        cell_span = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                    },
                    // **行の頭(尻)の空の格子**(`w:trPr/w:gridBefore` / `w:gridAfter`)。
                    // その数の格子を飛ばして最初のセルを置く。読まないと、セルが
                    // 1つ目の格子から詰まって細い列に入り、1字ずつ折れる
                    // (岐阜労働局の認定申請書。54 頁になっていた。2026-09-09)
                    b"gridBefore" => if stack.last().is_some() {
                        row_grid_before = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                    },
                    b"gridAfter" => if stack.last().is_some() {
                        row_grid_after = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                    },
                    b"vMerge" => if stack.last().is_some() {
                        cell_vmerge = match attr(&e, "val").as_deref() {
                            Some("restart") => VMerge::Start,
                            // val 無しは「続き」(docx の既定)
                            _ => VMerge::Continue,
                        };
                    },
                    b"vAlign" => if stack.last().is_some() {
                        cell_valign = Some(match attr(&e, "val").as_deref() {
                            Some("center") => book::VAlign::Middle,
                            Some("bottom") => book::VAlign::Bottom,
                            _ => book::VAlign::Top,
                        });
                    },
                    b"trHeight" => if stack.last().is_some() {
                        row_twips = attr(&e, "val").and_then(|v| v.parse().ok());
                        // `hRule="exact"` は固定(中身が多くても伸びない)。無しと
                        // `atLeast` は下限
                        row_exact = attr(&e, "hRule").as_deref() == Some("exact");
                    },
                    // The exceptions of a row to the table's properties (`w:tblPrEx`, 17.4.61), kept
                    // as written: where it starts here, and the text taken at its end
                    b"tblPrEx" if stack.last().is_some_and(|b| b.in_row) => {
                        if let Some(b) = stack.last_mut() {
                            b.row_x.pr_ex_at = Some(start_pos);
                        }
                    }
                    b"sectPr" => {
                        // 節の設定。用紙・余白のほか、ヘッダーの参照も入っている。
                        // **理解はしないが捨てない**(捨てると保存で用紙設定と
                        // ヘッダーが消える)。寸法だけは読んで組版に使う。
                        //
                        // docx は節を**2か所に書き分ける**:
                        //   * 途中の節 … その節の最後の段落の `w:pPr` の中
                        //   * 最後の節 … `w:body` の直下(段落の外)
                        // 段落の中に居るかどうかがそのまま見分けになる
                        let name = e.name().to_owned();
                        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                            let end = r.buffer_position() as usize;
                            let raw = &xml[start_pos..end];
                            if para.is_some() {
                                // 途中の節の区切り。段落に持たせて保存で返します
                                // (以前はここで doc.sect_raw を上書きしていて、
                                // 区切りごと保存で消えていました)。
                                // 原文・用紙の寸法・改ページするかを一緒に持ちます。
                                // 改ページするかは、ここでは決められません。
                                // docx の `w:type` は「この sectPr で終わる節の
                                // 始め方」なので、この区切りの後で改ページするかは
                                // 1つ後の sectPr を読まないと分かりません。
                                // 本文を読み終えてから [`section_starts`] で埋めます
                                para_sect = Some(typeset::SectionBreak {
                                    raw: raw.to_string(),
                                    page: parse_sect(raw),
                                    continuous: false,
                                    hf: Default::default(),
                                });
                                rep.note("節の区切り(用紙ごと組み直す。保存でも残る)");
                            } else {
                                // 最後の節。用紙・ヘッダーの参照はここから読む
                                doc.page = Some(parse_sect(raw));
                                doc.sect_raw = Some(raw.to_string());
                            }
                            last_pos = end;
                        }
                    }
                    // 数式(OMML)。**理解はしないが、捨てない** — sect_raw や
                    // 画像と同じ作法で、原文を丸ごと控えて保存で返す。
                    //
                    // 部分木は読み飛ばす。これが本題でもある: `local()` は接頭辞を
                    // 落とすので `<m:t>` は `b"t"` の枝に落ち、**数式の中の字が
                    // 本文に混ざっていた**(そして保存すると数式ではなく平文に
                    // なっていた)。読み飛ばせば漏れも止まる。
                    //
                    // `oMathPara`(独立した数式)を先に捕まえるので、その中の
                    // `oMath` は read_to_end に呑まれる = 二重に控えない
                    b"oMath" | b"oMathPara" => {
                        let name = e.name().to_owned();
                        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                            let end = r.buffer_position() as usize;
                            let raw = &xml[start_pos..end];
                            // **表示用: OMML を LaTeX に直す。** 原文の控えとは
                            // 別に、組める形にした物を段落に置きます。こちらは
                            // LaTeX を typst で組めるので、これで数式が絵として
                            // 出ます(bytes は空のまま — 組むのは表示する側)
                            if let Some(tex) = typeset::omml::to_latex(raw) {
                                let off = para.as_ref().map_or(0, |ps: &Vec<Run>| {
                                    ps.iter().map(|r| r.text.len()).sum::<usize>()
                                }) + cur.len();
                                images.push(typeset::InlineImage {
                                    bytes: std::sync::Arc::new(Vec::new()),
                                    w_mm: 0.0,
                                    h_mm: 0.0,
                                    tex: Some(tex),
                                    src: None,
                                    off,
                                    shape: None,
                                    fill: None,
                                    parts: Vec::new(),
                                    valign: Default::default(),
                                });
                            }
                            match carry_math(raw, &ns_decls) {
                                // 段落の並びの中の位置は失われ、段落の頭に寄る
                                // (画像と同じ、正直な限界)。文そのものは残る
                                Some(carried) => {
                                    anchors.push(carried);
                                    rep.note("数式(段落の頭に寄るが、保存で残る)");
                                }
                                None => {
                                    // 出どころの分からない接頭辞。壊れた XML を
                                    // 書くより、落として報告する方がまし
                                    rep.note("数式(接頭辞が解決できず、保存で失われる)");
                                }
                            }
                            last_pos = end;
                        }
                    }
                    // A picture kept in two forms (`mc:AlternateContent`, ECMA-376 Part 3,
                    // 10.1): the whole element is one anchor, so a save writes it back as it
                    // was read, never the drawing and the VML as two siblings (they were drawn twice)
                    b"drawing" | b"pict" | b"object" | b"AlternateContent"
                        if n.as_slice() != b"AlternateContent" || picture_alt_parts(&xml[start_pos..]).is_some() =>
                    {
                        // **理解はしないが、捨てない。** 原文を丸ごと控えて保存で返す。
                        // 部分木は読み飛ばす — 中の a:t(図形の文字)を本文に
                        // 混ぜないため(以前はここから本文へ漏れていた)
                        let alt = (n.as_slice() == b"AlternateContent")
                            .then(|| picture_alt_parts(&xml[start_pos..]))
                            .flatten();
                        let name = e.name().to_owned();
                        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                            let end = r.buffer_position() as usize;
                            let whole = &xml[start_pos..end];
                            // What is drawn from: the Choice, else the Fallback
                            let shown: Vec<&str> = match &alt {
                                Some((_, c, f)) => std::iter::once(c.as_str()).chain(f.as_deref()).collect(),
                                None => vec![whole],
                            };
                            let raw = whole;
                            // 原文が使う接頭辞の宣言を、包む run に付ける。
                            // 付けないと保存した XML が「未宣言の接頭辞」で壊れる
                            // 表示用: 画像の実体と大きさが分かれば拾う
                            // SmartArt with a drawing part: the shapes Word laid out, shown from
                            // a display copy (the original is what a save writes)
                            let shown_image = shown.iter().find_map(|sh| {
                                diagram_image(sh, media).or_else(|| image_of_in(sh, media, stack.is_empty()))
                            });
                            if let Some(mut im) = shown_image {
                                // **字の中のどこに居るか**を覚えます。
                                // 段落の頭に在る絵は行の中に置きます
                                // (a floating picture keeps usize::MAX: it has no place in the text)
                                if im.off != usize::MAX {
                                    im.off = para.as_ref().map_or(0, |ps: &Vec<Run>| {
                                        ps.iter().map(|r| r.text.len()).sum::<usize>()
                                    }) + cur.len();
                                }
                                images.push(im);
                            }
                            // a group draws several pictures in one drawing
                            images.extend(group_pictures(shown[0], media));
                            match wrap_with_ns(&format!("{run_rpr_xml}{raw}"), &ns_decls).map(|x| sdt_around(x, &sdt_frames)) {
                                Some(wrapped) => {
                                    // where in the text a floating drawing stands (Word counts a
                                    // vertical position from the line that holds it)
                                    let off = para.as_ref().map_or(0, |ps: &Vec<Run>| ps.iter().map(|r| r.text.len()).sum::<usize>()) + cur.len();
                                    if off > 0 && wrapped.contains("<wp:anchor ") {
                                        anchor_offs.insert(wrapped.clone(), off);
                                    }
                                    anchors.push(wrapped);
                                    rep.note("画像・図形(保存では残る)");
                                }
                                None => {
                                    // 出どころの分からない接頭辞。壊れたXMLを書くより
                                    // 落として報告する方がまし
                                    rep.note("画像・図形(接頭辞が解決できず、保存で失われる)");
                                }
                            }
                            last_pos = end;
                        }
                    }
                    // 記入欄(コンテンツコントロール)。外側の要素を読んで、
                    // 中の run に印を付ける(中身は普通の本文として読む)
                    b"sdt" => {
                        sdt_depth += 1;
                        sdt_frames.push(SdtFrame { start: start_pos, ..Default::default() });
                    }
                    b"sdtPr" => {
                        in_sdtpr = true;
                        let raw = element_text(xml, start_pos, &e).and_then(|x| carry_math(x, &ns_decls));
                        if let Some(f) = sdt_frames.last_mut() {
                            f.pr = raw;
                        }
                    }
                    b"sdtEndPr" => {
                        let raw = element_text(xml, start_pos, &e).and_then(|x| carry_math(x, &ns_decls));
                        if let Some(f) = sdt_frames.last_mut() {
                            f.end_pr = raw;
                        }
                    }
                    _ if in_sdtpr && sdt_pr_elem(&n, &e, &mut sdt_now) => {}
                    b"sdtContent" => {
                        // ここから中身。以後の run に欄の印が付く
                        sdt_cur = sdt_now.take().map(Box::new);
                        if let Some(f) = sdt_frames.last_mut() {
                            f.cur = sdt_cur.clone();
                        }
                        // A plain control that holds whole paragraphs goes on the paragraphs
                        if para.is_none() {
                            let at = sdt_frames.last().map_or(0, |f| f.start);
                            if block_sdt_of_paragraphs(&xml[at..]) {
                                if let Some(f) = sdt_frames.last_mut() {
                                    if let Some(pr) = f.pr.take() {
                                        sdt_uid += 1;
                                        let raw = std::sync::Arc::new(typeset::SdtRaw {
                                            uid: sdt_uid,
                                            pr,
                                            end_pr: f.end_pr.take(),
                                            snapshot: sdt_cur.as_deref().cloned(),
                                            outer: None,
                                            block: true,
                                            holds: 0,
                                        });
                                        f.block = Some(raw.clone());
                                        f.raw = Some(raw.clone());
                                        pending_sdt_open.push(raw);
                                    }
                                }
                            }
                        }
                        // A control around whole cells (in a `w:tr`) or whole rows (in a `w:tbl`)
                        // goes on the cells
                        if para.is_none() {
                            let holds = match stack.last() {
                                Some(b) if b.in_row && !b.in_cell => 1u8,
                                Some(b) if !b.in_row && !b.in_cell => 2u8,
                                _ => 0,
                            };
                            if holds > 0 {
                                if let Some(f) = sdt_frames.last_mut() {
                                    if let Some(pr) = f.pr.take() {
                                        sdt_uid += 1;
                                        let raw = std::sync::Arc::new(typeset::SdtRaw {
                                            uid: sdt_uid,
                                            pr,
                                            end_pr: f.end_pr.take(),
                                            snapshot: sdt_cur.as_deref().cloned(),
                                            outer: None,
                                            block: true,
                                            holds,
                                        });
                                        f.block = Some(raw.clone());
                                        f.raw = Some(raw.clone());
                                        pending_cell_sdt.push(raw);
                                    }
                                }
                            }
                        }
                        // A control inside a paragraph is kept as the file wrote it
                        if para.is_some() {
                            let outer = cur_sdt_raw(&sdt_frames);
                            if let Some(f) = sdt_frames.last_mut() {
                                if let Some(pr) = f.pr.take() {
                                    sdt_uid += 1;
                                    f.raw = Some(std::sync::Arc::new(typeset::SdtRaw {
                                        uid: sdt_uid,
                                        pr,
                                        end_pr: f.end_pr.take(),
                                        snapshot: sdt_cur.as_deref().cloned(),
                                        outer,
                                        block: false,
                                        holds: 0,
                                    }));
                                }
                            }
                        }
                    }
                    // Tracked changes the file already has. The text inside an
                    // insertion (`w:ins`) is read as body text and the text inside
                    // a deletion (`w:del`, `w:delText`) is not: the document is
                    // shown as if the changes were accepted. The model cannot keep
                    // them, so `Document::tracked_changes` is set (from every part,
                    // in `read`) and the document is not saved as a docx
                    // **Tracked changes** (ECMA-376 17.13.5). Inserted text is
                    // read as text and every run in it carries the insertion;
                    // deleted text is not part of the text: it becomes a
                    // `DelSpan` at the place it stood (the model keeps its XML
                    // as it was, and the runs the layout draws)
                    b"ins" | b"moveTo" | b"del" | b"moveFrom" => {
                        let kind = match n.as_slice() {
                            b"ins" => typeset::RevKind::Ins,
                            b"moveTo" => typeset::RevKind::MoveTo,
                            b"del" => typeset::RevKind::Del,
                            _ => typeset::RevKind::MoveFrom,
                        };
                        let holds_none = (in_ppr && in_rpr) || in_numpr || in_trpr;
                        if holds_none {
                            // The paragraph mark, numbering or row: no runs inside
                            ins_stack.push(None);
                            let rev = super::revision::revision_of(&e, kind, String::new(), String::new());
                            put_revision(rev, in_ppr, in_rpr, in_numpr, in_trpr, &mut fmt, &mut para_rev, &mut stack);
                        } else if kind.adds_text() {
                            ins_stack.push(Some(cur_ins.take()));
                            cur_ins = Some(std::sync::Arc::new(
                                super::revision::revision_of(&e, kind, String::new(), String::new())));
                        } else {
                            let name = e.name().to_owned();
                            if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                                let end = r.buffer_position() as usize;
                                let raw = &xml[start_pos..end];
                                last_pos = end;
                                match para.as_ref() {
                                    Some(ps) => {
                                        let off = ps.iter().map(|r| r.text.len()).sum::<usize>();
                                        let rev = super::revision::revision_of(&e, kind, String::new(), String::new());
                                        para_rev.deleted.push(typeset::DelSpan {
                                            off,
                                            rev: std::sync::Arc::new(rev),
                                            outer: cur_ins.clone(),
                                            raw: carry_math(raw, &ns_decls),
                                            runs: super::revision::deleted_runs(raw),
                                        });
                                        rep.note("変更履歴(削除された字。取り消し線で表示し、保存で残る)");
                                    }
                                    None => rep.note("変更履歴(段落の外の削除。保存で失われる)"),
                                }
                            }
                        }
                    }
                    // Changes of properties hold the old properties; they are
                    // kept as the XML the file had
                    b"rPrChange" | b"pPrChange" | b"tblPrChange" | b"tblPrExChange" | b"tblGridChange"
                    | b"trPrChange" | b"tcPrChange" | b"cellIns" | b"cellDel" | b"cellMerge"
                    | b"numberingChange" => {
                        let kind = typeset::RevKind::from_tag(std::str::from_utf8(&n).unwrap_or("")).unwrap();
                        let name = e.name().to_owned();
                        let (mut inner, mut xmlns) = (String::new(), String::new());
                        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                            let end = r.buffer_position() as usize;
                            inner = super::revision::inner_of(&xml[start_pos..end]);
                            last_pos = end;
                        }
                        match ns_attrs(&inner, &ns_decls, false) {
                            Some(x) => xmlns = x,
                            None => {
                                inner.clear();
                                rep.note("変更履歴(元の書式の接頭辞が解決できず、保存で失われる)");
                            }
                        }
                        let rev = super::revision::revision_of(&e, kind, inner, xmlns);
                        put_revision(rev, in_ppr, in_rpr, in_numpr, in_trpr, &mut fmt, &mut para_rev, &mut stack);
                    }
                    // The range marks of moves and of custom XML changes
                    b"moveFromRangeStart" | b"moveFromRangeEnd" | b"moveToRangeStart" | b"moveToRangeEnd"
                    | b"customXmlInsRangeStart" | b"customXmlInsRangeEnd"
                    | b"customXmlDelRangeStart" | b"customXmlDelRangeEnd"
                    | b"customXmlMoveFromRangeStart" | b"customXmlMoveFromRangeEnd"
                    | b"customXmlMoveToRangeStart" | b"customXmlMoveToRangeEnd" => {
                        if let Some(m) = range_mark(&e, &n) {
                            place_mark(m, &para, &mut para_marks, &mut pending_marks, &mut stack);
                        }
                    }
                    // ページの色(w:background。root 直下)
                    b"background" => {
                        doc.page_color = attr(&e, "color")
                            .filter(|v| !v.is_empty() && v != "auto");
                    }
                    // A simple field (17.16.19): the runs inside it are its result
                    b"fldSimple" => {
                        let look = Run { text: String::new(), size_pt, font: font.clone(), fmt: fmt.clone() };
                        fr.begin_simple(&para, &mut para_fields, &look,
                            &attr(&e, "instr").unwrap_or_default(),
                            attr(&e, "dirty"), attr(&e, "fldLock"));
                    }
                    // ルビ(w:ruby)。読みは w:rt、基底は w:rubyBase から。
                    // 基底の中の書式は落ちる(基底はふつう一様なので許す)
                    b"ruby" => {
                        let name = e.name().to_owned();
                        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                            let end = r.buffer_position() as usize;
                            let raw = &xml[start_pos..end];
                            last_pos = end;
                            let slice = |tag: &str| -> &str {
                                let open = format!("<w:{tag}");
                                let close = format!("</w:{tag}>");
                                match (raw.find(&open), raw.find(&close)) {
                                    (Some(a), Some(b)) if b > a => &raw[a..b],
                                    _ => "",
                                }
                            };
                            let rt = inner_texts(slice("rt"));
                            let base_raw = slice("rubyBase").to_string();
                            let base = inner_texts(&base_raw);
                            // 基底の大きさは rubyBase の中の w:sz から
                            let pt = base_raw
                                .find("<w:sz ")
                                .and_then(|i| {
                                    base_raw[i..].find("w:val=\"").map(|j| i + j + 7)
                                })
                                .and_then(|s0| {
                                    base_raw[s0..].find('"').and_then(|e2| {
                                        base_raw[s0..s0 + e2].parse::<f32>().ok()
                                    })
                                })
                                .map(|h| h / 2.0)
                                .or(size_pt);
                            if !base.is_empty() {
                                if let Some(p) = para.as_mut() {
                                    let mut f2 = fmt.clone();
                                    // `w:rubyPr` and the `w:rt` run's `w:rPr`, as written
                                    let between = |a: &str, b: &str, from: &str| -> String {
                                        match (from.find(a), from.find(b)) {
                                            (Some(i), Some(j)) if j > i => from[i..j + b.len()].to_string(),
                                            _ => String::new(),
                                        }
                                    };
                                    let rt_part = slice("rt");
                                    let pr = between("<w:rubyPr", "</w:rubyPr>", raw);
                                    let rt_rpr = between("<w:rPr", "</w:rPr>", rt_part);
                                    f2.ruby_kept = (!rt.is_empty() && !pr.is_empty())
                                        .then(|| Box::new(typeset::RubyKept { text: rt.clone(), pr, rt_rpr }));
                                    f2.ruby = (!rt.is_empty()).then_some(rt);
                                    // The face of the base run itself (`w:rFonts` in `w:rubyBase`), with its hint
                                    let mut run_font = font.clone();
                                    if let Some(i) = base_raw.find("<w:rFonts") {
                                        let tag = base_raw[i..].split_once('>').map_or("", |(h, _)| h);
                                        let one = format!("{}/>", tag.trim_end_matches('/'));
                                        let mut rd = quick_xml::Reader::from_str(&one);
                                        if let Ok(Event::Empty(fe)) = rd.read_event() {
                                            let ea = attr(&fe, "eastAsia").filter(|s| !s.is_empty());
                                            let latin = attr(&fe, "ascii").or_else(|| attr(&fe, "hAnsi")).filter(|s| !s.is_empty());
                                            let hint = attr(&fe, "hint").as_deref() == Some("eastAsia");
                                            f2.hint_ea = hint;
                                            f2.fonts_kept = kept_attrs(&fe, RFONTS_ATTRS, None);
                                            run_font = erabu_font(&base, &ea, &latin, hint).or(run_font);
                                        }
                                    }
                                    p.push(Run {
                                        text: base,
                                        size_pt: pt,
                                        font: run_font,
                                        fmt: f2,
                                    });
                                }
                            }
                        }
                    }
                    b"instrText" => in_instr = true,
                    // A `w:fldChar` with children (`w:ffData` of a form field):
                    // they are kept as written
                    b"fldChar" => {
                        let name = e.name().to_owned();
                        let mut inner = String::new();
                        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                            let end = r.buffer_position() as usize;
                            let raw = &xml[start_pos..end];
                            if let (Some(i), Some(j)) = (raw.find('>'), raw.rfind("</")) {
                                if i < j {
                                    inner = raw[i + 1..j].to_string();
                                }
                            }
                            last_pos = end;
                        }
                        let look = Run { text: String::new(), size_pt, font: font.clone(), fmt: fmt.clone() };
                        super::fieldread::fld_char(&mut fr, &e, &mut para, &mut para_fields, &look, inner);
                    }
                    other => {
                        let _ = other;
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let n = local(e.name().as_ref()).to_vec();
                if let Some(b) = stack.last_mut() {
                    table_extras(&e, &n, b, in_tblpr, in_tcpr, in_trpr);
                }
                para_run_extras(&e, &n, &mut pflags, &mut fmt, in_ppr, in_rpr);
                if in_ppr && !in_rpr && !in_mark_chg && n.as_slice() == b"cnfStyle" {
                    cnf_style = Some(element_as_written(&e));
                }
                if in_ppr && in_rpr && !in_mark_chg && w14_open.is_none() {
                    keep_mark_rpr(&e, &n, &mut para_rev);
                }
                match n.as_slice() {
                    // 記入欄の設定は空要素で来る(<w:alias w:val="…"/> 等)
                    _ if in_sdtpr && sdt_pr_elem(&n, &e, &mut sdt_now) => {}
                    // **罫線の辺**。`w:val="nil"` と `"none"` は引かない印
                    // **セルの余白の辺**(`w:tcMar` と `w:tblCellMar` の子)。
                    // 2012 年版の綴りの `w:start` / `w:end` も受けます
                    b"top" | b"left" | b"bottom" | b"right" | b"start" | b"end"
                        if in_tc_mar || in_tbl_cell_mar =>
                    {
                        let mm = attr(&e, "w")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(twip_mm)
                            .unwrap_or(0.0);
                        let at = match n.as_slice() {
                            b"top" => 0,
                            b"right" | b"end" => 1,
                            b"bottom" => 2,
                            _ => 3,
                        };
                        if in_tc_mar {
                            // A side the cell does not name stays NaN and is
                            // taken from the table's tblCellMar in the layout;
                            // it used to become 0 (Word's memo template names
                            // only the bottom, and its row lost 28.8pt)
                            cell_mar.get_or_insert([typeset::MARGIN_UNSTATED; 4])[at] = mm;
                        } else if let Some(b) = stack.last_mut() {
                            b.cell_mar_mm.get_or_insert([0.0; 4])[at] = mm;
                            b.cell_mar_sides |= 1 << at;
                        }
                    }
                    b"top" | b"left" | b"bottom" | b"right" | b"insideH" | b"insideV"
                        if in_tbl_borders || in_tc_borders =>
                    {
                        let hiku = !matches!(attr(&e, "val").as_deref(), Some("nil") | Some("none"));
                        if in_tbl_borders {
                            if let Some(b) = stack.last_mut() {
                                let bd = b.borders.get_or_insert_with(typeset::TableBorders::nashi);
                                let i = match n.as_slice() {
                                    b"top" => { bd.top = hiku; 0 }
                                    b"left" => { bd.left = hiku; 1 }
                                    b"bottom" => { bd.bottom = hiku; 2 }
                                    b"right" => { bd.right = hiku; 3 }
                                    b"insideH" => { bd.inside_h = hiku; 4 }
                                    _ => { bd.inside_v = hiku; 5 }
                                };
                                b.border_edges |= 1 << i;
                                bd.pens[i] = border_pen(&e);
                                // The edge's width and colour, as for a cell's
                                // edge below. The header table of Word's tensho
                                // letter ends in a 2.25pt purple bottom edge
                                // here, drawn 0.5pt black (2026-09-29)
                                if hiku {
                                    let sz = attr(&e, "sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                                    let hon: f32 = match attr(&e, "val").as_deref() {
                                        Some("double") => 3.0,
                                        Some("triple") => 5.0,
                                        _ => 1.0,
                                    };
                                    bd.pt[i] = sz / 8.0 * hon;
                                    bd.rgb[i] = attr(&e, "color")
                                        .filter(|v| v != "auto")
                                        .and_then(|v| typeset::hex3(&v));
                                }
                            }
                        } else {
                            // Width in pt. `w:sz` counts eighths of a point for the
                            // line itself (ECMA-376 17.3.4 / 17.18.2 ST_Border); a
                            // `double` border is two such lines with a gap of the
                            // same width, `triple` three, so the space they take is
                            // 3 and 5 times `sz`. Word grows the row by that space
                            // (2026-09-19, measured on the Nagoya loan form: a
                            // `double` sz=4 edge took 1.5pt, its lines 1pt apart)
                            let sz = attr(&e, "sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                            let hon: u8 = match attr(&e, "val").as_deref() {
                                Some("double") => 2,
                                Some("triple") => 3,
                                _ => 1,
                            };
                            let pt = sz / 8.0 * (2 * hon - 1) as f32;
                            // The edge's colour (`w:color`, ECMA-376 17.4.67);
                            // `auto` is black
                            let iro = attr(&e, "color")
                                .filter(|v| v != "auto")
                                .and_then(|v| typeset::hex3(&v));
                            let pen = border_pen(&e);
                            match n.as_slice() {
                                b"top" => {
                                    cell_borders.top = Some(hiku);
                                    cell_borders.top_pt = if hiku { pt } else { 0.0 };
                                    cell_borders.top_lines = hon;
                                    cell_borders.top_rgb = iro;
                                    cell_borders.pens[0] = pen;
                                }
                                b"left" => {
                                    cell_borders.left = Some(hiku);
                                    cell_borders.left_pt = if hiku { pt } else { 0.0 };
                                    cell_borders.left_lines = hon;
                                    cell_borders.left_rgb = iro;
                                    cell_borders.pens[1] = pen;
                                }
                                b"bottom" => {
                                    cell_borders.bottom = Some(hiku);
                                    cell_borders.bottom_pt = if hiku { pt } else { 0.0 };
                                    cell_borders.bottom_lines = hon;
                                    cell_borders.bottom_rgb = iro;
                                    cell_borders.pens[2] = pen;
                                }
                                b"right" => {
                                    cell_borders.right = Some(hiku);
                                    cell_borders.right_pt = if hiku { pt } else { 0.0 };
                                    cell_borders.right_lines = hon;
                                    cell_borders.right_rgb = iro;
                                    cell_borders.pens[3] = pen;
                                }
                                _ => {}
                            }
                        }
                    }
                    // gridCol は空要素で来る
                    b"gridCol" => if let Some(b) = stack.last_mut() {
                        // ECMA-376 Part 1, 17.4.16: an omitted `w` is a width
                        // of zero. Skipping it lost the whole grid, and an
                        // autofit table spread over the page instead of
                        // taking its content's width (the circular's name
                        // table, 2026-10-15)
                        match attr(&e, "w") {
                            None => b.col_mm.push(0.0),
                            Some(v) => if let Ok(w) = v.parse::<f32>() {
                                b.col_mm.push(twip_mm(w));
                            },
                        }
                    },
                    // **空の段落 `<w:p/>`。** 中身の無い段落を Word はこの形で書く。
                    // Start の枝には来ないので、ここで拾わないと**空行がまるごと消える** —
                    // 段落の番号がずれ、保存すると行が詰まる。
                    // (2026-08-10、他人の docx で本文 76 段落中 28 個がこの形だった。
                    //  xlsx の sheetView を Empty の枝でしか読んでいなかったのと**同じ形の穴**)
                    b"p" => {
                        rep.paragraphs += 1;
                        // The line height is left unsaid, so the default
                        // paragraph style decides it (ECMA-376 17.3.1.33).
                        // A fixed 1.0 here blocked that: Word's ATS resume
                        // has Normal at `w:line="320" w:lineRule="exact"`,
                        // and its empty paragraphs came out 12.9pt instead
                        // of 16pt, which walked the page up by 25pt by the
                        // last line (2026-09-21)
                        let p = Paragraph {
                            runs: vec![Run {
                                text: String::new(),
                                size_pt: None,
                                font: None,
                                fmt: Default::default(),
                            }],
                            // The marks that waited for a block sit before this paragraph
                            bookmarks: std::mem::take(&mut pending_marks),
                            ..Default::default()
                        };
                        match stack.last_mut() {
                            Some(b) => b.cell.push(p),
                            None => doc.push_para(p),
                        }
                    }
                    // **`w:type="page"` は改ページ**です(2026-09-01 発注者
                    // 「告知書がおかしいのは7ページ。重複している」)。
                    // 種類を見ずに改行として読んでいたので、内閣府の告知書の
                    // 法令の抄が前の頁に重なって出ていました。
                    //
                    // 段落の途中で割れる形は、次の段落の頭で割ります —
                    // この印は段落の最後の run に置かれるのが普通です
                    b"br" => {
                        if attr(&e, "type").as_deref() == Some("page") {
                            // **段落の頭の改ページは、その段落を新しい紙から始める**
                            // (2026-09-09)。`<w:p><w:r><w:br w:type="page"/></w:r>
                            // <w:r><w:t>別紙５</w:t></w:r></w:p>` の形で、Word は
                            // 「別紙５」を次の紙の頭に置く。次の段落に回すと
                            // 「別紙５」だけが前の紙の尻に残る(厚労省の研究報告)
                            let atama = para.as_ref().is_some_and(|p| p.iter().all(|r| r.text.trim().is_empty()));
                            if atama {
                                page_break_before = true;
                                br_kara = true;
                            } else {
                                tsugi_kaipeji = true;
                            }
                        } else if attr(&e, "type").as_deref() == Some("column") {
                            if para.as_ref().is_some_and(|p| p.iter().all(|r| r.text.trim().is_empty())) {
                                column_break_before = true;
                            } else {
                                column_break_next = true;
                            }
                        } else if let Some(p) = para.as_mut() {
                            p.push(Run {
                                text: "\n".into(),
                                size_pt,
                                font: font.clone(),
                                fmt: fmt.clone(),
                            });
                        }
                    }
                    // **タブの文字は run の中の `w:tab` だけです。**
                    // `w:pPr/w:tabs` の中にも同じ名前の要素が並びますが、
                    // あちらはタブを打ったとき字が止まる位置の定義です。
                    // 見分けていなかったので、内閣府の調査票は開いて保存
                    // しただけで行頭にタブが増えていました(2026-09-01)。
                    // タブの止まる位置(`w:pPr/w:tabs` の中の `w:tab w:pos`)
                    b"tab" if in_ppr => {
                        let val = attr(&e, "val").unwrap_or_default();
                        if val == "clear" {
                            if let Some(v) = attr(&e, "pos").and_then(|v| v.parse::<i32>().ok()) {
                                if !tab_clears.contains(&v) {
                                    tab_clears.push(v);
                                }
                            }
                        } else {
                            if let Some(v) = attr(&e, "pos").and_then(|v| v.parse::<i32>().ok()) {
                                if v > 0 && !tab_stops.iter().any(|t| t.twips == v) {
                                    tab_stops.push(typeset::TabStop {
                                        twips: v,
                                        kind: typeset::TabStop::kind_of(&val),
                                        leader: typeset::TabStop::leader_of(
                                            &attr(&e, "leader").unwrap_or_default(),
                                        ),
                                    });
                                }
                            }
                        }
                    }
                    // A symbol of a font (`w:sym`, 17.3.3.30): the character `w:char` in the font `w:font`
                    b"sym" if !in_ppr && !in_rpr => if let Some(p) = para.as_mut() {
                        let ch = attr(&e, "char").and_then(|h| u32::from_str_radix(h.trim(), 16).ok()).and_then(char::from_u32);
                        if let (Some(ch), Some(face)) = (ch, attr(&e, "font").filter(|f| !f.is_empty())) {
                            let mut f = fmt.clone();
                            f.sym_font = Some(face.clone());
                            p.push(Run { text: ch.to_string(), size_pt, font: Some(face), fmt: f });
                        }
                    },
                    b"noBreakHyphen" if !in_ppr && !in_rpr => if let Some(p) = para.as_mut() {
                        p.push(Run { text: "\u{2011}".into(), size_pt, font: font.clone(), fmt: fmt.clone() }) },
                    b"tab" if !in_ppr => if let Some(p) = para.as_mut() {
                        p.push(Run { text: "\t".into(), size_pt, font: font.clone(), fmt: fmt.clone() }) },
                    b"sz" if in_rpr => {
                        if let Some(v) = attr(&e, "val") {
                            if let Ok(h) = v.parse::<f32>() {
                                size_pt = Some(h / 2.0);
                                // the paragraph mark's own size (`w:pPr/w:rPr`)
                                if in_ppr { mark_pt = size_pt; }
                            }
                        }
                    }
                    b"rFonts" if in_rpr => {
                        // **和文の書体と欧文の書体は別です**(2026-09-09)。前は
                        // eastAsia → ascii → hAnsi の順に1つ取っていたので、
                        // `w:hAnsi="Times New Roman"` だけの run の和文を Times で
                        // 測り、全角空白が半分の幅になっていた(岐阜労働局の様式)。
                        // `w:hint="eastAsia"` は「半角も和文の書体で」の印
                        font_ea = attr(&e, "eastAsia").filter(|s| !s.is_empty());
                        font_latin = attr(&e, "ascii")
                            .or_else(|| attr(&e, "hAnsi"))
                            .filter(|s| !s.is_empty());
                        hint_ea = attr(&e, "hint").as_deref() == Some("eastAsia");
                        // ASCII text takes `w:ascii` only (17.3.2.26); a run with the hint and with
                        // `w:hAnsi` alone has no face of its own for it
                        if hint_ea && font_ea.is_none() && attr(&e, "ascii").filter(|s| !s.is_empty()).is_none() {
                            font_latin = None;
                        }
                        fmt.hint_ea = hint_ea;
                        fmt.fonts_kept = kept_attrs(&e, RFONTS_ATTRS, None);
                        if let Some(c) = attr(&e, "cs").filter(|s| !s.is_empty()) {
                            fmt.cs.get_or_insert_with(Default::default).font = Some(c);
                        }
                        font = erabu_font("", &font_ea, &font_latin, hint_ea);
                        if in_ppr { mark_font = font.clone(); }
                    }
                    // w:val="0"/"false" は「付けない」の意味なので、有無だけで判定しない。
                    // **要素が在ったこと自体も覚えます**(2026-09-01)。
                    // 「言わない」と「切ると言った」は別で、前者はスタイルから
                    // 受け継ぎ、後者はスタイルを打ち消します
                    _ if in_rpr && !in_ppr && rpr_raw_wanted(&e) => keep_rpr_raw(&mut fmt, &e),
                    b"b" if in_rpr => { fmt.bold = on(&e); fmt.itta.bold = true }
                    b"i" if in_rpr => { fmt.italic = on(&e); fmt.itta.italic = true }
                    b"u" if in_rpr => {
                        fmt.underline = attr(&e, "val").as_deref() != Some("none");
                        fmt.itta.underline = true;
                        // A plain single line is what the model writes by itself
                        fmt.u_kept = kept_attrs(&e, &["val", "color", "themeColor", "themeTint", "themeShade"], None)
                            .filter(|k| k.attrs.iter().any(|(n, v)| !(n == "w:val" && v == "single")));
                    }
                    b"strike" if in_rpr => { fmt.strike = on(&e); fmt.itta.strike = true }
                    b"caps" if in_rpr => fmt.caps = on(&e),
                    b"snapToGrid" if in_rpr && !in_ppr => fmt.no_snap = !on(&e),
                    b"noProof" if in_rpr && !in_ppr => fmt.no_proof = on(&e),
                    b"webHidden" if in_rpr && !in_ppr => fmt.web_hidden = on(&e),
                    // **字間**(`w:rPr` の `w:spacing`。1/20 pt)。段落の
                    // `w:spacing`(行の高さ)とは別物なので、`in_rpr` で分けます
                    b"spacing" if in_rpr => {
                        fmt.spacing_pt = attr(&e, "val")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v / 20.0)
                            .unwrap_or(0.0);
                    }
                    // **文字の横倍率**(`w:rPr` の `w:w`。%)
                    b"w" if in_rpr => {
                        fmt.w_pct = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    }
                    b"color" if in_rpr => {
                        fmt.color = attr(&e, "val").filter(|v| !v.is_empty() && v != "auto");
                        fmt.itta.color = true;
                        fmt.color_kept = kept_attrs(&e, &["themeColor", "themeTint", "themeShade"], fmt.color.clone());
                    }
                    // Font kerning from this size up (half-points, 17.3.2.19)
                    b"kern" if in_rpr => {
                        fmt.kern = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0);
                    }
                    b"vertAlign" if in_rpr => {
                        match attr(&e, "val").as_deref() {
                            Some("superscript") => fmt.superscript = true,
                            Some("subscript") => fmt.subscript = true,
                            _ => {}
                        }
                    }
                    b"highlight" if in_rpr => {
                        fmt.highlight = attr(&e, "val").filter(|v| v != "none");
                    }

                    // 箇条書きは numId で決まる。1 を行頭文字、2 を段落番号として扱う
                    // (numbering.xml を持たないので、往復できる最小の約束にしてある)
                    b"ilvl" if in_ppr => {
                        ilvl_seen = true;
                        ilvl = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0).min(8);
                    }
                    b"numId" if in_ppr => {
                        let n: Option<u32> = attr(&e, "val").and_then(|v| v.parse().ok());
                        list_id = n.filter(|n| *n > 0);
                        list_off = n == Some(0);
                        // 段の字下げ(numbering.xml の `w:ind`)を既定として当てる。
                        // 段落自身の `w:ind` は後に来るので、あれば上書きされる
                        if let Some((left, hang, no_tab)) = n.and_then(|n| sagari.get(&(n, ilvl)).copied()) {
                            left_twips = left;
                            first_line = -hang;
                            list_no_tab = no_tab;
                        }
                        // **文書が決めた印を先に引きます**(2026-08-31)。
                        // 無い docx は今までどおり numId の決め打ちです
                        list_text = n.and_then(|n| shirushi.get(&(n, ilvl)).cloned()).map(
                            |(t, kazu, iro, katachi)| {
                                list = if kazu { ListKind::Number } else { ListKind::Bullet };
                                list_color = iro.color;
                                list_size_pt = iro.size_pt;
                                list_fmt = Some(katachi);
                                t
                            },
                        );
                        // A list of ours that came from a multilevel tile of the gallery is
                        // that preset again (its levels count and look as the gallery shows)
                        if let Some((pid, ..)) = n.and_then(|n| shirushi.get(&(n, PRESET_KEY))) {
                            list_id = n.zip(pid.parse::<u8>().ok()).map(|(n, id)| typeset::preset_list_id(id, n));
                        }
                        if list_text.is_none() {
                            list = match n {
                                Some(2) => ListKind::Number,
                                Some(0) | None => ListKind::None,
                                _ => ListKind::Bullet,
                            };
                        }
                    }
                    // 段落のスタイル。見出しと目次の行だけを持つ
                    b"pStyle" if in_ppr => {
                        if let Some(v) = attr(&e, "val") {
                            pstyle = style_of(&v);
                            // 役割を知らないスタイル名も**捨てない** — 原文のまま運ぶ
                            pstyle_id = Some(typeset::canonical_style_name(&v).to_string());
                        }
                    }
                    // 文字スタイル。名前を運んで返すだけ(定義は styles.xml)
                    b"rStyle" if in_rpr => {
                        fmt.style_id = attr(&e, "val").filter(|v| !v.is_empty());
                    }
                    // **`w:outlineLvl` は見出しにしません**(2026-09-09)。前は
                    // スタイル名で見出しと分からなくても outlineLvl があれば見出しに
                    // していたが、Word では outlineLvl は目次の段階を言うだけで
                    // 書式は変えない。見出しにすると見出しの既定の空き(前 9.5pt)と
                    // 大きさが付き、法務局の契約書の例は「一 甲は…」の段落が 1 つ
                    // ごとに 14pt 開いて 8 頁が 9 頁になっていた。保存でも
                    // `w:pStyle` が見出しに書き替わるので、読まない
                    b"outlineLvl" if in_ppr => {}
                    b"framePr" if in_ppr => {
                        dropcap = matches!(attr(&e, "dropCap").as_deref(),
                            Some("drop") | Some("margin"));
                        frame_pr = (!dropcap).then(|| element_as_written(&e));
                    }
                    // **次の段落と同じ頁に置く**(`w:keepNext`)と
                    // **1 行だけを境に残さない**(`w:widowControl`)。
                    // どちらも頁の割り方を変えます
                    b"keepNext" if in_ppr && !in_rpr => { keep_next = Some(on(&e)); }
                    b"keepLines" if in_ppr && !in_rpr => { keep_lines = Some(on(&e)); }
                    b"contextualSpacing" if in_ppr && !in_rpr => { contextual = Some(on(&e)); }
                    b"widowControl" if in_ppr => { widow_control = Some(on(&e)); }
                    b"pageBreakBefore" if in_ppr => {
                        page_break_before = on(&e);
                    }
                    b"ind" if in_ppr => {
                        ind_itta = ind_states_something(&e);
                        // twip。1段 = 全角2文字 = 10.5pt×2 ≒ 420twip
                        indent = attr(&e, "left")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| (v / 420.0).round().clamp(0.0, 20.0) as u8)
                            .unwrap_or(0);
                        // **段数とは別に、twip をそのまま持ちます**(2026-08-30)。
                        // 段数は 420 twip きざみなので、1文字(210)の字下げが
                        // 2文字になり、3文字が4文字になっていました。内閣府の
                        // 告知書で 123 か所ずれていました。
                        //
                        // `w:leftChars` は文字数(100 = 1文字)での指定で、日本語の
                        // Word がよく使います。**両方あれば twip を採ります**
                        // (2026-09-09)。Word は文字数から自分の決まり(文字グリッドの
                        // 送りなど)で解いた twip を書き置くので、そちらが Word の
                        // 置いた位置そのもの。北陸地方整備局の注記表は leftChars=200
                        // / left=777 で、Word の位置は 777 twip の方だった。文字数だけ
                        // の docx(python-docx の出力など)は 10.5pt で解く
                        left_twips = attr(&e, "left")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v as i32)
                            .or_else(|| {
                                attr(&e, "leftChars")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .map(|v| (v / 100.0 * 210.0) as i32)
                            })
                            .unwrap_or(0);
                        // 右のインデント(`w:right` / `w:rightChars`)。行長を縮める
                        right_twips = attr(&e, "right")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v as i32)
                            .or_else(|| {
                                attr(&e, "rightChars")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .map(|v| (v / 100.0 * 210.0) as i32)
                            })
                            .unwrap_or(0);
                        // 1行目の字下げは twip のまま(段落を触っても落とさない —
                        // 2026-08-13 に「黙って消える」を実測で踏んだ)
                        // 文字数の指定(`w:firstLineChars` / `w:hangingChars`)を
                        // 先に見ます。上の `w:leftChars` と同じ理由です
                        let ji = |na: &str| {
                            attr(&e, na)
                                .and_then(|v| v.parse::<f32>().ok())
                                .map(|v| (v / 100.0 * 210.0) as i32)
                        };
                        // 文字数の指定は、そのまま覚えておきます。組むときは
                        // その段落の字の大きさで解き直します
                        // twip が書いてあれば文字数は見ない(上の `w:left` と同じ理由)
                        let twip_ari = attr(&e, "firstLine").is_some() || attr(&e, "hanging").is_some();
                        first_line_chars = if twip_ari {
                            None
                        } else {
                            attr(&e, "firstLineChars")
                                .and_then(|v| v.parse::<f32>().ok())
                                .or_else(|| {
                                    attr(&e, "hangingChars")
                                        .and_then(|v| v.parse::<f32>().ok())
                                        .map(|v| -v)
                                })
                        };
                        // **twip は原文のまま持ちます。** Word が書き置いた
                        // `w:firstLine` はその段落の字の大きさで解いた値で、
                        // python-docx が返すのもこれです。組むときは上で
                        // 覚えた文字数から解き直します
                        first_line = attr(&e, "firstLine")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v as i32)
                            .or_else(|| {
                                attr(&e, "hanging")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .map(|v| -(v as i32))
                            })
                            .or_else(|| ji("firstLineChars"))
                            .or_else(|| ji("hangingChars").map(|v| -v))
                            .unwrap_or(0);
                        ind_chars = ind_chars_of(&e, left_twips, right_twips, first_line);
                    }
                    b"snapToGrid" if in_ppr && !in_rpr => no_grid = Some(!on(&e)),
                    b"autoSpaceDE" if in_ppr && !in_rpr => auto_space_de = Some(on(&e)),
                    b"autoSpaceDN" if in_ppr && !in_rpr => auto_space_dn = Some(on(&e)),
                    b"spacing" if in_ppr => {
                        (line_spacing, line_pt) = gyou_bairitsu(
                            attr(&e, "line").and_then(|v| v.parse::<f32>().ok()),
                            attr(&e, "lineRule"),
                        );
                        line_itta = line_spacing > 0.0;
                        // **こちらは空要素(`<w:spacing …/>`)の腕。**
                        // 実際に書かれるのはほぼこちらなので、上の Start の腕
                        // だけ直しても効かない(2026-08-15 に踏んだ)
                        let twips = |n: &str| {
                            attr(&e, n).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 20.0)
                        };
                        space_before_pt = twips("before").unwrap_or(0.0).max(0.0);
                        space_after_pt = twips("after").unwrap_or(0.0).max(0.0);
                        // 「自動」の空き。値は Word が決める(段落の側の `w:before`
                        // は使われない)。typeset::Paragraph::auto_before を見てください
                        auto_before = attr(&e, "beforeAutospacing").map(|v| on_str(&v));
                        auto_after = attr(&e, "afterAutospacing").map(|v| on_str(&v));
                        before_itta = attr(&e, "before").is_some();
                        after_itta = attr(&e, "after").is_some();
                        // `w:beforeLines` and `w:afterLines` (17.3.1.33), kept for the save
                        para_rev.spacing_lines = kept_attrs(&e, &["beforeLines", "afterLines"], Some(spacing_key(space_before_pt, space_after_pt)));
                    }
                    b"jc" if in_ppr => {
                        align_itta = true;
                        if let Some(v) = attr(&e, "val") { align = Align::from_docx(&v); }
                    }
                    // 表の置き方・スタイル名・列幅の固定(w:tblPr の中)
                    b"jc" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.align = attr(&e, "val").map(|v| Align::from_docx(&v));
                    },
                    b"tblStyle" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.style = attr(&e, "val").filter(|v| !v.is_empty());
                    },
                    // **表スタイルのどの条件を効かせるか**(`w:tblLook`)。
                    // 見出し行や帯を出すかは表ごとに選べます(2026-09-03)
                    b"tblLook" if in_tblpr => if let Some(b) = stack.last_mut() {
                        let on = |k: &str| attr(&e, k).as_deref() == Some("1");
                        b.look = typeset::TblLook {
                            first_row: on("firstRow"),
                            last_row: on("lastRow"),
                            first_col: on("firstColumn"),
                            last_col: on("lastColumn"),
                            no_h_band: on("noHBand"),
                            no_v_band: on("noVBand"),
                        };
                    },
                    b"tblLayout" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.fixed_layout = attr(&e, "type").as_deref() == Some("fixed");
                    },
                    // **浮かぶ表**(`w:tblpPr`)。縦のずれ(`w:tblpY`。twip)を持つ。
                    // 用紙や余白に対する位置(`vertAnchor` が page / margin)はまだ
                    // 解かないので、ずれ 0 の浮かぶ表として扱う
                    b"tblOverlap" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.overlap_never = attr(&e, "val").as_deref() == Some("never");
                    },
                    b"tblpPr" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.float_pos = Some(float_pos_of(&e));
                        let text = !matches!(attr(&e, "vertAnchor").as_deref(), Some("page") | Some("margin"));
                        let y = attr(&e, "tblpY").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                        b.float_y = Some(if text { twip_mm(y) } else { 0.0 });
                        // 横の位置。`tblpXSpec`(左・中央・右)か `tblpX`(twip)
                        b.float_x = match attr(&e, "tblpXSpec").as_deref() {
                            Some("center") => Some(typeset::FloatX::Center),
                            Some("right") | Some("outside") => Some(typeset::FloatX::Right),
                            Some("left") | Some("inside") => Some(typeset::FloatX::Left),
                            _ => attr(&e, "tblpX")
                                .and_then(|v| v.parse::<f32>().ok())
                                .map(|x| typeset::FloatX::At(twip_mm(x).max(0.0))),
                        };
                    },
                    // **The table's preferred width** (`w:tblW`, ECMA-376
                    // 17.4.63). `pct` is in fiftieths of a percent, so
                    // 5000 is 100%. `dxa` is twips, and it is the width
                    // the author asked for even when it is wider than the
                    // text area: Word's business plan template starts with
                    // a 12600 twip table on a 504pt text area and lets it
                    // run past both margins (2026-09-21)
                    b"tblW" if in_tblpr => if let Some(b) = stack.last_mut() {
                        match attr(&e, "type").as_deref() {
                            Some("pct") => {
                                b.width_pct = attr(&e, "w")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .map(|v| v / 50.0)
                                    .filter(|v| *v > 0.0);
                            }
                            Some("dxa") => {
                                b.width_mm = attr(&e, "w")
                                    .and_then(|v| v.parse::<f32>().ok())
                                    .filter(|v| *v > 0.0)
                                    .map(twip_mm);
                            }
                            _ => {}
                        }
                    },
                    // **表の左のインデント**(`w:tblInd`)。原文のまま持ちます
                    b"tblInd" if in_tblpr => if let Some(b) = stack.last_mut() {
                        b.ind_twips = attr(&e, "w").and_then(|v| v.parse::<f32>().ok());
                    },
                    // **見出しの行**(`w:tblHeader`)。この行は紙をまたぐたびに
                    // 繰り返します。`w:val="0"` は「繰り返さない」です
                    b"tblHeader" => if stack.last().is_some() {
                        row_header = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
                    },
                    // 行を頁の境で割らない(`w:cantSplit`)
                    b"cantSplit" => if stack.last().is_some() {
                        row_keep = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
                    },
                    // **セルの幅いっぱいに字を配る**(`w:tcFitText`)
                    b"tcFitText" if in_tcpr => {
                        cell_fit = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
                    }
                    // **セルの縦書き**(`w:textDirection` が tbRl / tbRlV)
                    b"textDirection" if in_tcpr => {
                        cell_tate = attr(&e, "val").and_then(|v| typeset::TextDir::from_docx(&v)).is_some_and(|d| d.is_tate());
                    }
                    // **セルの斜線**(`w:tl2br` は左上から右下、`w:tr2bl` は
                    // 左下から右上)。記入しない欄に引きます
                    b"tl2br" | b"tr2bl" if in_tc_borders => {
                        let hiku = !matches!(attr(&e, "val").as_deref(), Some("none") | Some("nil"));
                        if n.as_slice() == b"tl2br" {
                            cell_borders.diag_down = hiku;
                            cell_borders.pens[4] = border_pen(&e);
                        } else {
                            cell_borders.diag_up = hiku;
                            cell_borders.pens[5] = border_pen(&e);
                        }
                    }
                    // **The cell's fill** (`w:tcPr/w:shd`, ECMA-376 17.4.32).
                    // Word writes it as an empty element, and only the branch
                    // for a start element read it, so no cell of a Word file
                    // was ever filled. The title of Word's executive summary
                    // template is white on a 595959 cell, and it came out
                    // white on white paper (2026-09-21)
                    b"shd" if in_tcpr => {
                        cell_shade = Some(attr(&e, "fill")
                            .filter(|v| !v.is_empty() && v != "auto"));
                        cell_shade_kept = kept_shd(&e, cell_shade.clone().flatten());
                    }
                    // 段落の背景色。fill が色(auto 以外)のときだけ
                    b"shd" if in_ppr && !in_rpr => {
                        shade = attr(&e, "fill")
                            .filter(|v| !v.is_empty() && v != "auto");
                        para_rev.shd_kept = kept_shd(&e, shade.clone());
                    }
                    // 段落の囲み枠。辺の別は持たない(あれば囲みとみなす)
                    // **囲みは辺が1つでも引かれて初めて囲みです。** 空の
                    // `<w:pBdr></w:pBdr>` は ONLYOFFICE が全部の段落に書くので、
                    // 要素があるだけで囲むと文書中の段落が全部枠に入ります
                    // (2026-09-08、発注者の文書で)
                    b"pBdr" if in_ppr => in_pbdr = true,
                    // **どの辺を引くか。** `w:tcBorders`(セルの罫線)にも
                    // 同じ名前の子が並ぶので、`in_pbdr` で見分けます
                    b"top" | b"bottom" | b"left" | b"right" | b"between" if in_pbdr => {
                        // The pen of the side as stated, `none` included (CT_PBdr order:
                        // top, left, bottom, right, between)
                        let at = match n.as_slice() {
                            b"top" => 0,
                            b"left" => 1,
                            b"bottom" => 2,
                            b"right" => 3,
                            _ => 4,
                        };
                        para_border.pens[at] = border_pen(&e);
                        if !matches!(attr(&e, "val").as_deref(), Some("none") | Some("nil")) {
                            boxed = true;
                            let b = &mut para_border;
                            // `w:space` は pt そのもの、`w:sz` は 1/8 pt
                            if let Some(v) = attr(&e, "space").and_then(|v| v.parse::<f32>().ok()) {
                                b.space_pt = b.space_pt.max(v);
                            }
                            if let Some(v) = attr(&e, "sz").and_then(|v| v.parse::<f32>().ok()) {
                                b.w_pt = b.w_pt.max(v / 8.0);
                            }
                            match local(e.name().as_ref()) {
                                b"top" => b.top = true,
                                b"bottom" => b.bottom = true,
                                b"left" => b.left = true,
                                b"right" => b.right = true,
                                _ => b.between = true,
                            }
                        }
                    }
                    // セル結合(空要素で来るのが普通の形)
                    b"gridSpan" => if stack.last().is_some() {
                        cell_span = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                    },
                    // **行の頭(尻)の空の格子**(`w:trPr/w:gridBefore` / `w:gridAfter`)。
                    // その数の格子を飛ばして最初のセルを置く。読まないと、セルが
                    // 1つ目の格子から詰まって細い列に入り、1字ずつ折れる
                    // (岐阜労働局の認定申請書。54 頁になっていた。2026-09-09)
                    b"gridBefore" => if stack.last().is_some() {
                        row_grid_before = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                    },
                    b"gridAfter" => if stack.last().is_some() {
                        row_grid_after = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                    },
                    b"vMerge" => if stack.last().is_some() {
                        cell_vmerge = match attr(&e, "val").as_deref() {
                            Some("restart") => VMerge::Start,
                            _ => VMerge::Continue,
                        };
                    },
                    b"vAlign" => if stack.last().is_some() {
                        cell_valign = Some(match attr(&e, "val").as_deref() {
                            Some("center") => book::VAlign::Middle,
                            Some("bottom") => book::VAlign::Bottom,
                            _ => book::VAlign::Top,
                        });
                    },
                    b"trHeight" => if stack.last().is_some() {
                        row_twips = attr(&e, "val").and_then(|v| v.parse().ok());
                        // `hRule="exact"` は固定(中身が多くても伸びない)。無しと
                        // `atLeast` は下限
                        row_exact = attr(&e, "hRule").as_deref() == Some("exact");
                    },
                    b"drawing" | b"pict" | b"object" =>
                        rep.note(&format!("w:{}", String::from_utf8_lossy(&n))),
                    // 脚注・文末脚注の印。**模型に持てない** — 本文を作り直すときに
                    // 落ちるので、footnotes.xml だけが行き場を失って残る。
                    // 直せていない物を黙って落とさないために、帳簿には必ず出す
                    // (2026-08-10、genoffice の読み手と突き合わせて分かった。
                    //  空要素で来るのが普通だが、念のため Start の枝にも置いてある —
                    //  xlsx の sheetView を Empty の枝でしか読んでいなかった轍を踏まない)
                    b"footnoteReference" | b"endnoteReference" =>
                        note_mark(&e, &n, &mut para, size_pt, &font, &fmt, &mut rep),
                    // ページの色(空要素で来るのが普通の形)
                    b"background" => {
                        doc.page_color = attr(&e, "color")
                            .filter(|v| !v.is_empty() && v != "auto");
                    }
                    // Tracked changes as empty elements: the mark of a paragraph, of a
                    // row, of numbering; a cell's; the range marks
                    b"ins" | b"moveTo" | b"del" | b"moveFrom" if (in_ppr && in_rpr) || in_numpr || in_trpr => {
                        let kind = typeset::RevKind::from_tag(std::str::from_utf8(&n).unwrap_or("")).unwrap();
                        let rev = super::revision::revision_of(&e, kind, String::new(), String::new());
                        put_revision(rev, in_ppr, in_rpr, in_numpr, in_trpr, &mut fmt, &mut para_rev, &mut stack);
                    }
                    b"cellIns" | b"cellDel" | b"cellMerge" | b"numberingChange" => {
                        let kind = typeset::RevKind::from_tag(std::str::from_utf8(&n).unwrap_or("")).unwrap();
                        let rev = super::revision::revision_of(&e, kind, String::new(), String::new());
                        put_revision(rev, in_ppr, in_rpr, in_numpr, in_trpr, &mut fmt, &mut para_rev, &mut stack);
                    }
                    b"moveFromRangeStart" | b"moveFromRangeEnd" | b"moveToRangeStart" | b"moveToRangeEnd"
                    | b"customXmlInsRangeStart" | b"customXmlInsRangeEnd"
                    | b"customXmlDelRangeStart" | b"customXmlDelRangeEnd"
                    | b"customXmlMoveFromRangeStart" | b"customXmlMoveFromRangeEnd"
                    | b"customXmlMoveToRangeStart" | b"customXmlMoveToRangeEnd" => {
                        if let Some(m) = range_mark(&e, &n) {
                            place_mark(m, &para, &mut para_marks, &mut pending_marks, &mut stack);
                        }
                    }
                    // Bookmarks (ECMA-376 17.13.6): both marks are kept at the place
                    // they have in the file ([`place_mark`])
                    b"bookmarkStart" | b"bookmarkEnd" => {
                        if let Some(m) = bookmark_mark(&e, n.as_slice() == b"bookmarkStart") {
                            place_mark(m, &para, &mut para_marks, &mut pending_marks, &mut stack);
                        }
                    }
                    // コメント。id が comments.xml で引けたら**段落のコメント**として
                    // 持つ(保存で作り直す)。引けなければ原文を控えて生かす
                    b"commentRangeStart" | b"commentRangeEnd" => {
                        let known = attr(&e, "id").is_some_and(|i| cmts.contains_key(&i));
                        if known {
                            if let (Some(id), Some(runs)) = (attr(&e, "id"), para.as_ref()) {
                                let at = runs.iter().map(|r| r.text.len()).sum::<usize>();
                                if n.as_slice() == b"commentRangeStart" {
                                    cmt_starts.insert(id, at);
                                } else {
                                    cmt_ends.insert(id, at);
                                }
                            }
                        }
                        if !known
                            && para.is_some() {
                                let raw = &xml[start_pos..last_pos];
                                anchors.push(raw.trim().to_string());
                                rep.note("しおり・コメントの印(段落の頭に寄るが、保存で残る)");
                            }
                    }
                    b"commentReference" => {
                        match attr(&e, "id").and_then(|i| cmts.get(&i)) {
                            Some(c) => {
                                let mut c = c.clone();
                                if let (Some(id), Some(runs)) = (attr(&e, "id"), para.as_ref()) {
                                    // The range of the comment inside this paragraph: from where it
                                    // started (the start of the paragraph when it started in an
                                    // earlier one) to where it ended
                                    let now = runs.iter().map(|r| r.text.len()).sum::<usize>();
                                    let s = cmt_starts.get(&id).copied().unwrap_or(0);
                                    let e2 = cmt_ends.get(&id).copied().unwrap_or(now);
                                    if s < e2 {
                                        c.range = Some((s, e2));
                                    }
                                }
                                let id = attr(&e, "id").unwrap_or_default();
                                para_cmt_ids.push((id.parse().unwrap_or(u64::MAX), para_comments.len()));
                                para_comments.push(c)
                            }
                            None => {
                                if para.is_some() {
                                    let raw = &xml[start_pos..last_pos];
                                    anchors.push(format!("<w:r>{}</w:r>", raw.trim()));
                                    rep.note("しおり・コメントの印(段落の頭に寄るが、保存で残る)");
                                }
                            }
                        }
                    }
                    // `w:fldChar` is an empty element in the usual form
                    b"fldChar" => {
                        let look = Run { text: String::new(), size_pt, font: font.clone(), fmt: fmt.clone() };
                        super::fieldread::fld_char(&mut fr, &e, &mut para, &mut para_fields, &look, String::new());
                    }
                    b"fldSimple" => {
                        // A simple field with no content
                        let look = Run { text: String::new(), size_pt, font: font.clone(), fmt: fmt.clone() };
                        fr.begin_simple(&para, &mut para_fields, &look,
                            &attr(&e, "instr").unwrap_or_default(),
                            attr(&e, "dirty"), attr(&e, "fldLock"));
                        fr.end(&mut para, &mut para_fields, &look);
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if in_text {
                    cur.push_str(&t.unescape().unwrap_or_default());
                } else if in_instr {
                    fr.instr_text(&t.unescape().unwrap_or_default());
                }
            }
            Ok(Event::End(e)) => {
                let n = local(e.name().as_ref()).to_vec();
                if w14_open.as_ref().is_some_and(|(_, q)| q.as_bytes() == e.name().as_ref()) {
                    if let Some((from, q)) = w14_open.take() {
                        if in_ppr {
                            // The paragraph mark's own run properties, written as read
                            para_rev.mark_rpr.get_or_insert_with(Default::default).xml.push_str(&xml[from..last_pos]);
                        } else {
                            keep_rpr_raw_text(&mut fmt, q, xml[from..last_pos].to_string());
                        }
                    }
                }
                if matches!(n.as_slice(), b"rPrChange" | b"pPrChange") {
                    in_mark_chg = false;
                }
                match n.as_slice() {
                    b"sdtPr" => in_sdtpr = false,
                    b"sdt" => {
                        sdt_depth = sdt_depth.saturating_sub(1);
                        if let Some(f) = sdt_frames.pop() {
                            if let Some(raw) = f.block.as_ref().filter(|r| r.holds > 0) {
                                if f.taken {
                                    // The last cell read carries the end
                                    let last = match stack.last_mut() {
                                        Some(b) if raw.holds == 1 => b.row.last_mut(),
                                        Some(b) => b.rows.last_mut().and_then(|r| r.last_mut()),
                                        None => None,
                                    };
                                    if let Some(c) = last {
                                        if raw.holds == 1 { c.sdt.close += 1 } else { c.sdt.close_row += 1 }
                                    }
                                } else {
                                    pending_cell_sdt.retain(|r| r.uid != raw.uid);
                                }
                            } else if let Some(raw) = f.block {
                                if f.taken {
                                    // The last paragraph read carries the end
                                    let last = match stack.last_mut() {
                                        Some(b) => b.cell.last_mut(),
                                        None => match doc.blocks.last_mut() {
                                            Some(Block::Para(p)) => Some(p),
                                            _ => None,
                                        },
                                    };
                                    if let Some(p) = last {
                                        p.sdt_close += 1;
                                    }
                                } else {
                                    // No paragraph of it was kept: nothing to end
                                    pending_sdt_open.retain(|r| r.uid != raw.uid);
                                }
                            }
                        }
                        // Back in the control around this one: what it showed the app
                        if let Some(f) = sdt_frames.last() {
                            sdt_cur = f.cur.clone();
                        }
                        if sdt_depth == 0 {
                            sdt_cur = None;
                            sdt_now = None;
                        }
                    }
                    b"t" => {
                        in_text = false;
                        if fr.hiding() {
                            // The result of a field the model replaces (a page number,
                            // a cross reference, a mail merge field). A cross reference
                            // shows it, so it is held; a page number drops it
                            let look = Run { text: String::new(), size_pt, font: font.clone(), fmt: fmt.clone() };
                            fr.hide_text(&std::mem::take(&mut cur), &look);
                        } else if !cur.is_empty() {
                            if let Some(p) = para.as_mut() {
                                {
                                    // **和文と欧文が混ざる run は、字の種類で切って別の run にする**
                                    // (2026-09-09)。Word は「平成28年度」の 28 を欧文の書体
                                    // (Century)で組む。1 つの書体で測ると幅がずれ、折れる所が
                                    // 変わる(288 枚の違いの大半が折り返しの違いだった)
                                    let text = std::mem::take(&mut cur);
                                    for (kire, ea) in kiru_moji(&text, &font_ea, &font_latin, hint_ea) {
                                        let font = if ea { font_ea.clone() } else { font_latin.clone().or_else(|| font_ea.clone()) };
                                        p.push(Run { text: kire, size_pt, font, fmt: fmt.clone() });
                                    }
                                }
                            }
                        }
                    }
                    b"instrText" => {
                        in_instr = false;
                        // The runs the instruction text makes, cut by script as the
                        // text of a run is, for `EQ` whose text is in the instruction
                        let text = fr.piece_text().to_string();
                        let runs: Vec<Run> = kiru_moji(&text, &font_ea, &font_latin, hint_ea)
                            .into_iter()
                            .map(|(kire, ea)| Run {
                                text: kire,
                                size_pt,
                                font: if ea { font_ea.clone() } else { font_latin.clone().or_else(|| font_ea.clone()) },
                                fmt: fmt.clone(),
                            })
                            .collect();
                        fr.instr_end(&mut para_fields, runs);
                    }
                    // The end of a simple field: its runs have come
                    b"fldSimple" => {
                        let look = Run { text: String::new(), size_pt, font: font.clone(), fmt: fmt.clone() };
                        fr.end(&mut para, &mut para_fields, &look);
                    }
                    b"rPr" => {
                        if !in_ppr && rpr_depth > 0 {
                            rpr_depth -= 1;
                            if rpr_depth == 0 {
                                run_rpr_xml = xml[rpr_from..last_pos].to_string();
                            }
                        }
                        in_rpr = false;
                        // What the run's own size and weight were next to its complex script ones
                        if let Some(c) = fmt.cs.as_mut() {
                            c.size_at = size_pt;
                            c.bold_at = fmt.bold;
                            c.italic_at = fmt.italic;
                        }
                    }
                    b"hyperlink" => {
                        cur_link = None;
                        cur_link_attrs = None;
                    }
                    b"pPr" => {
                        in_ppr = false;
                        // The mark's size and font (`w:pPr/w:rPr`) must not leak
                        // into the runs that follow: a run without `w:sz` has the
                        // style's size, not the mark's (2026-09-19, Word's resume:
                        // the run holding a rule under the subtitle came out 14pt)
                        size_pt = None;
                        font = None;
                        // The faces of the mark go the same way. A run's text is
                        // split and measured with `font_ea` / `font_latin`, so
                        // leaving them set let `w:pPr/w:rPr/w:rFonts` pick the
                        // face of every run in the paragraph (ECMA-376 17.3.1.29
                        // says those run properties belong to the paragraph mark).
                        // Word's "Creative teaching resume" names
                        // `w:ascii="Times"` on the mark of its OBJECTIVE heading
                        // and `w:eastAsia="MS Mincho"` on the mark of its first
                        // date line, and Word draws both in the style's Posterama
                        font_ea = None;
                        font_latin = None;
                        hint_ea = false;
                    }
                    b"pBdr" => in_pbdr = false,
                    b"numPr" => in_numpr = false,
                    b"trPr" => in_trpr = false,
                    b"tblPrEx" => if let Some(b) = stack.last_mut() {
                        if let Some(at) = b.row_x.pr_ex_at.take() {
                            b.row_x.pr_ex = xml[at..r.buffer_position() as usize].to_string();
                        }
                    },
                    // The end of an element that held runs of an insertion, or none
                    b"ins" | b"del" | b"moveFrom" | b"moveTo" => {
                        if let Some(Some(prev)) = ins_stack.pop() {
                            cur_ins = prev;
                        }
                    }
                    b"tblPr" => in_tblpr = false,
                    b"p" => {
                        // decided before the fields below take `images` and `anchors`
                        let karappo = images.is_empty() && anchors.is_empty();
                        // nothing of this paragraph's own drawings sits in the
                        // line: every one of them floats
                        let uku = !karappo
                            && images.iter().all(|im| im.off == usize::MAX)
                            && anchors.iter().all(|a| {
                                (a.contains("<wp:anchor") && (a.contains("<wp:wrapNone") || wraps_text(a)))
                                    || a.contains("position:absolute")
                            });
                        if let Some(runs) = para.take() {
                            rep.runs += runs.len();
                            rep.paragraphs += 1;
                            // **改ページだけの段落**(`<w:p><w:r><w:br w:type="page"/></w:r></w:p>`)は
                            // 次の段落を新しい紙から始める。Word はこの段落の空の行を新しい紙の
                            // 頭に置かない(法務局の記載例で測った)。字のある段落の頭の改ページは
                            // その段落から(厚労省の「別紙５」)
                            if br_kara && runs.iter().all(|r| r.text.trim().is_empty()) {
                                page_break_before = false;
                                keep_next = None;
                                keep_lines = None;
                                contextual = None;
                                // `widow_control` stays: one line has nothing to keep apart, and the
                                // file said it (17.3.1.44)
                                tsugi_kaipeji = true;
                            }
                            br_kara = false;
                            fr.paragraph_closed();
                            let mut p = Paragraph { hidden_head: 0, src: p_src_start.take().and_then(|a| verbatim_src(xml, a, last_pos, "w:p", pkg)), toc: fr.toc_paragraph(runs.iter().any(|r| !r.text.trim().is_empty())), fields: std::mem::take(&mut para_fields), rev: std::mem::take(&mut para_rev), align, raw_adoc: None, list_text: list_text.take(), list_fmt: list_fmt.take(),
                                            anchors: std::mem::take(&mut anchors), anchor_offs: std::mem::take(&mut anchor_offs),
                                sect: para_sect.take(),
                                images: std::mem::take(&mut images),
                                comments: {
                                    para_cmt_ids.sort();
                                    let mut cs: Vec<Option<Comment>> = std::mem::take(&mut para_comments).into_iter().map(Some).collect();
                                    let v = std::mem::take(&mut para_cmt_ids).iter().filter_map(|(_, i)| cs.get_mut(*i).and_then(|c| c.take())).collect();
                                    v
                                },
                                bookmarks: std::mem::take(&mut para_marks),
                                page_break_before, column_break_before: std::mem::replace(&mut column_break_before, std::mem::take(&mut column_break_next)), keep_next, keep_lines, contextual_spacing: contextual, mark: None, widow_control, list,
                                // 深さ: w:ind(直接指定)が無ければ w:ilvl から
                                indent: indent.max(ilvl),
                                list_level: ilvl_seen.then(|| typeset::ListLevel { level: ilvl, indent_at_read: indent.max(ilvl) }),
                                left_twips,
                                right_twips,
                                list_id: if list == ListKind::None { None } else { list_id },
                                list_off,
                                list_no_tab,
                                list_color: list_color.take(),
                                list_size_pt: list_size_pt.take(),
                                list_gap_pt: 0.0, list_font: None, list_bold: false, outline_num: false,
                                first_line_twips: first_line,
                                first_line_chars,
                                align_itta,
                                tab_stops: std::mem::take(&mut tab_stops),
                                line_spacing,
                                line_itta,
                                line_pt,
                                no_grid,
                                auto_space_de: auto_space_de.take(),
                                auto_space_dn: auto_space_dn.take(),
                                flags: { let mut f = std::mem::take(&mut pflags); f.from_file = true; f },
                                ind_itta, ind_chars: ind_chars.take(), tabs_itta: false, tab_clears: std::mem::take(&mut tab_clears), frame_pr: frame_pr.take(), cnf_style: cnf_style.take(), border_itta: false,
                                space_before_pt,
                                space_after_pt,
                                auto_before: std::mem::take(&mut auto_before),
                                auto_after: std::mem::take(&mut auto_after),
                                before_itta: std::mem::take(&mut before_itta),
                                after_itta: std::mem::take(&mut after_itta),
                                tate: cell_tate,
                                nested: None,
                                sdt_open: std::mem::take(&mut pending_sdt_open),
                                sdt_close: 0,
                                style: pstyle,
                                style_id: pstyle_id.take(),
                                shade: shade.take(), boxed,
                                border: para_border,
                                dropcap: false, dropcap_odf: None,
                                images_new: Vec::new(), picture_swaps: Vec::new(),
                                runs: if runs.is_empty() {
                                // An empty paragraph is as high as its paragraph
                                // mark, whose run properties sit in `w:pPr/w:rPr`
                                // (ECMA-376 17.3.1.29). Word's resume has such a
                                // paragraph at 14pt between two headings; at the
                                // style's 10pt the row below ended 5.7pt too high
                                // (2026-09-19)
                                // (a paragraph whose only run holds an inline
                                // drawing is not empty: its line is the run's)
                                if karappo {
                                    vec![Run { text: String::new(), size_pt: mark_pt.or(size_pt), font: mark_font.clone().or_else(|| font.clone()), fmt: Default::default() }]
                                } else if uku {
                                    // Only a floating drawing (`wp:anchor` with
                                    // `wp:wrapNone`). It sits outside the line
                                    // (ECMA-376 20.4.2.3), so the line is the
                                    // paragraph mark's. `None` lets the
                                    // paragraph style say how big the mark is:
                                    // the ticket template writes the run that
                                    // carries the drawing at 2pt, and the table
                                    // under it started 24pt too high (2026-09-20)
                                    vec![Run { text: String::new(), size_pt: mark_pt, font: mark_font.clone(), fmt: Default::default() }]
                                } else {
                                    vec![Run { text: String::new(), size_pt, font: font.clone(), fmt: Default::default() }]
                                }
                            } else { runs } };
                            if let Some(m) = p.rev.mark_rpr.as_mut() {
                                m.font_at = p.runs.first().and_then(|r| r.font.clone());
                                m.size_at = p.runs.first().and_then(|r| r.size_pt);
                            }
                            // ドロップキャップの枠の段落は、次の段落の頭に合流する
                            if dropcap && !p.runs.iter().all(|r| r.text.is_empty()) {
                                pending_sdt_open = std::mem::take(&mut p.sdt_open);
                                pending_cap = Some(p.runs);
                                pending_cap_marks = std::mem::take(&mut p.bookmarks);
                                pending_cap_fields = std::mem::take(&mut p.fields);
                            } else {
                                if let Some(mut cap) = pending_cap.take() {
                                    // 頭の字の大きさは本文に合わせる(2.8倍は組むとき掛かる。
                                    // 読んだ大きさのまま持つと保存のたびに育つ)
                                    let body_pt = p.runs.first().and_then(|r| r.size_pt);
                                    for r in &mut cap {
                                        r.size_pt = body_pt;
                                    }
                                    // The marks of the paragraph move behind the cap
                                    let cap_len: usize = cap.iter().map(|r| r.text.len()).sum();
                                    for m in &mut p.bookmarks {
                                        m.off += cap_len;
                                        if m.off != 0 && m.place == typeset::MarkPlace::Before {
                                            m.place = typeset::MarkPlace::In;
                                        }
                                    }
                                    for d in &mut p.rev.deleted {
                                        d.off += cap_len;
                                    }
                                    let mut marks = std::mem::take(&mut pending_cap_marks);
                                    marks.append(&mut p.bookmarks);
                                    p.bookmarks = marks;
                                    p.sort_marks();
                                    for m in &mut p.fields {
                                        m.off += cap_len;
                                    }
                                    let mut fmarks = std::mem::take(&mut pending_cap_fields);
                                    fmarks.append(&mut p.fields);
                                    p.fields = fmarks;
                                    p.sort_field_marks();
                                    cap.extend(p.runs);
                                    p.runs = cap;
                                    p.dropcap = true;
                                    // (two paragraphs of the file are one here)
                                    p.src = None;
                                }
                                // The controls this paragraph starts have a paragraph now
                                for o in &p.sdt_open {
                                    for f in sdt_frames.iter_mut() {
                                        if f.block.as_ref().is_some_and(|r| r.uid == o.uid) {
                                            f.taken = true;
                                        }
                                    }
                                }
                                // 表のセルの中なら、そのセルへ。外なら本文へ
                                match stack.last_mut() {
                                    Some(b) => b.cell.push(p),
                                    None => doc.push_para(p),
                                }
                            }
                        }
                    }
                    b"tc" => if let Some(b) = stack.last_mut() {
                        // 枠の段落だけで終わったセルは、そのまま段落として置く
                        if let Some(cap) = pending_cap.take() {
                            b.cell.push(Paragraph {
                                dropcap: true,
                                line_spacing: 1.0,
                                runs: cap,
                                bookmarks: std::mem::take(&mut pending_cap_marks),
                                ..Default::default()
                            });
                        }
                        // Marks left at the end of the cell go after its last paragraph
                        pending_to_last(&mut b.cell, &mut pending_marks);
                        b.in_cell = false;
                        let paras = std::mem::take(&mut b.cell);
                        b.row.push(Cellbox {
                            paragraphs: paras,
                            borders: cell_borders,
                            col_span: cell_span,
                            v_merge: cell_vmerge,
                            valign: cell_valign.unwrap_or(book::VAlign::Top),
                            valign_itta: cell_valign.is_some(),
                            shade_itta: cell_shade.is_some(),
                            shade: cell_shade.take().flatten(),
                            shade_kept: cell_shade_kept.take(),
                            mar_mm: cell_mar.take(),
                            fit_text: cell_fit,
                            text_dir: std::mem::take(&mut b.cell_x.text_dir),
                            hide_mark: std::mem::take(&mut b.cell_x.hide_mark),
                            cnf_style: std::mem::take(&mut b.cell_x.cnf_style),
                            no_wrap: std::mem::take(&mut b.cell_x.no_wrap),
                            tcw: std::mem::take(&mut b.cell_x.w).map(|w| (w, 0)),
                            row_pad: None,
                            odf_formula: None,
                            odf_valued: false,
                            sdt: typeset::CellSdt { open: std::mem::take(&mut pending_cell_sdt), ..Default::default() },
                        });
                        // The controls of cells and rows that start at this cell have a cell now
                        if let Some(c) = b.row.last() {
                            for o in &c.sdt.open {
                                for f in sdt_frames.iter_mut() {
                                    if f.block.as_ref().is_some_and(|r| r.uid == o.uid) {
                                        f.taken = true;
                                    }
                                }
                            }
                        }
                        cell_span = 0;
                        cell_vmerge = VMerge::None;
                        cell_valign = None;
                        cell_borders = typeset::CellBorders::default();
                        cell_fit = false;
                        cell_tate = false;
                    },
                    b"tblBorders" => in_tbl_borders = false,
                    b"tcPr" => in_tcpr = false,
                    b"tcBorders" => in_tc_borders = false,
                    b"tcMar" => in_tc_mar = false,
                    b"tblCellMar" => in_tbl_cell_mar = false,
                    b"tr" => if let Some(b) = stack.last_mut() {
                        b.in_row = false;
                        // **見出しの行は最初の行だけ持ちます**(2026-09-03)。
                        // 模型は「見出しの行があるか」の1つしか持たないので、
                        // 2行目以降に付いた `w:tblHeader` は落とします
                        if row_header && b.rows.is_empty() {
                            b.header_row = true;
                        }
                        row_header = false;
                        let mut row = std::mem::take(&mut b.row);
                        // 頭と尻の空の格子は、罫線の無い空のセルで埋める
                        // The cell is marked ([`typeset::RowPad`]) so that saving
                        // writes `w:gridBefore` / `w:gridAfter` and the preferred
                        // widths `w:wBefore` / `w:wAfter` (17.4.15, 17.4.14, 17.4.86,
                        // 17.4.85) instead of a cell
                        let row_x = std::mem::take(&mut b.row_x);
                        b.row_jc.push(row_x.jc);
                        b.row_hrule.push(row_x.hrule);
                        b.row_pr_ex.push(row_x.pr_ex.clone());
                        b.row_pr_raw.push(row_x.raw.clone());
                        let kara = |n: u8, after: bool, w: Option<typeset::StatedWidth>| Cellbox {
                            col_span: n,
                            borders: typeset::CellBorders {
                                top: Some(false), left: Some(false), bottom: Some(false), right: Some(false),
                                ..Default::default()
                            },
                            row_pad: Some(typeset::RowPad { after, w }),
                            odf_formula: None,
                            odf_valued: false,
                            ..Default::default()
                        };
                        if row_grid_before > 0 {
                            row.insert(0, kara(row_grid_before, false, row_x.w_before));
                        }
                        if row_grid_after > 0 {
                            row.push(kara(row_grid_after, true, row_x.w_after));
                        }
                        row_grid_before = 0;
                        row_grid_after = 0;
                        b.rows.push(row);
                        // 指定の無い行は 0(= 中身なり)。**行と同じ長さで
                        // 持つ**ので、後ろの行だけ高さが付いていても
                        // 添字がずれません
                        b.row_mm.push(row_twips.take().map_or(0.0, |t| twip_mm(t as f32)));
                        b.row_exact.push(row_exact);
                        b.row_keep.push(row_keep);
                        row_exact = false;
                        row_keep = false;
                    },
                    b"tbl" => {
                        if let Some(b) = stack.pop() {
                            let tb = Table { src: verbatim_src(xml, b.src_start, last_pos, "w:tbl", pkg),
                                rows: b.rows,
                                external: None,
                                // **docx の既定は「引かない」です。** 表も
                                // スタイルも何も言っていない表に、Word は
                                // 罫線を引きません。四方に引くのは AsciiDoc
                                // の表の決めで、docx には合いません
                                // (2026-08-30)。スタイルが言っていれば
                                // 後で [`hyou_no_kei`] が上書きします
                                borders: b.borders.unwrap_or_else(typeset::TableBorders::nashi),
                                style_borders_unset: b.borders.is_none(),
                                html_div: None,
                                // Filled in by [`hyou_no_kei`] when the style has borders
                                read_borders: (b.border_edges != 0x3F)
                                    .then(|| b.borders.unwrap_or_else(typeset::TableBorders::nashi)),
                                style_edges: if b.borders.is_some() { 0x3F & !b.border_edges } else { 0 },
                                col_mm: b.col_mm,
                                width_mm: b.width_mm,
                                // どの行にも指定が無ければ、持たないのと同じ
                                row_mm: if b.row_mm.iter().all(|h| *h <= 0.0) {
                                    Vec::new()
                                } else {
                                    b.row_mm
                                },
                                row_exact: if b.row_exact.iter().any(|x| *x) { b.row_exact } else { Vec::new() },
                                row_keep: if b.row_keep.iter().any(|x| *x) { b.row_keep } else { Vec::new() },
                                shd_raw: b.shd_raw,
                                ind_stated: b.ind_twips.is_some(),
                                row_jc: if b.row_jc.iter().any(|x| x.is_some()) { b.row_jc } else { Vec::new() },
                                row_hrule: if b.row_hrule.iter().any(|x| *x != 0) { b.row_hrule } else { Vec::new() },
                                row_pr_ex: if b.row_pr_ex.iter().any(|x| !x.is_empty()) { b.row_pr_ex } else { Vec::new() },
                                row_pr_raw: if b.row_pr_raw.iter().any(|x| !x.is_empty()) { b.row_pr_raw } else { Vec::new() },
                                // 役割は `.sheet.adoc` の印なので docx には無い
                                role: None,
                                // docx は幅を mm で持つので、割合は空のまま
                                col_ratio: Vec::new(),
                                header_row: b.header_row,
                                // docx の表は題を持たない
                                title: None,
                                title_para: None,
                                style: b.style,
                                look: b.look,
                                cell_mar_mm: b.cell_mar_mm,
                                cell_mar_sides: b.cell_mar_sides,
                                align: b.align,
                                fixed_layout: b.fixed_layout,
                                width_pct: b.width_pct,
                                rel_width_pct: None,
                                width_stated: b.width_stated,
                                alt_title: b.alt_title,
                                alt_descr: b.alt_descr,
                                marks: b.marks,
                                revs: b.revs,
                                bidi_visual: b.bidi_visual,
                                // **`w:tblInd` はここでは原文のまま**(mm に
                                // 直すだけ)です。セルの余白を引く補正は
                                // 設定を読める [`tblind_wo_naosu`] でします
                                indent_mm: b.ind_twips.map(twip_mm).unwrap_or(0.0),
                                // Nothing is taken off a table's `w:tblInd` here; the top level
                                // tables of an older document get the margin that
                                // [`tblind_wo_naosu`] takes off, once the compatibility mode
                                // is known
                                indent_shift_mm: b.ind_twips.map(|_| 0.0),
                                float_y_mm: b.float_y,
                                float_x: b.float_x,
                                // `w:tblOverlap` counts only for a floating table (17.4.56)
                                float_pos: b.float_pos.map(|mut f| {
                                    f.no_overlap = b.overlap_never;
                                    f
                                }),
                            };
                            let mut tb = tb;
                            // The width the grid gives each cell that stated one
                            for row in &mut tb.rows {
                                let mut ci = 0usize;
                                for cell in row.iter_mut() {
                                    let mm: f32 = (0..cell.span()).filter_map(|k| tb.col_mm.get(ci + k)).sum();
                                    if let Some(t) = cell.tcw.as_mut() {
                                        t.1 = (mm * 1440.0 / 25.4).round().max(1.0) as i32;
                                    }
                                    ci += cell.span();
                                }
                            }
                            if stack.is_empty() {
                                doc.blocks.push(Block::Table(tb));
                            } else if let Some(outer) = stack.last_mut() {
                                // **入れ子の表は、外側のセルの中に「表を持つ段落」
                                // として置く**(2026-09-09。`Paragraph::nested`)。
                                // 前は本文の流れに出していたので中身が外側の表の
                                // 前に出て順が狂い、その後は中の表のセルの段落を
                                // 縦に並べていたので 35 列のスケジュール表が
                                // 20 頁になっていた。組む所が中の表をセルの幅で組む
                                outer.cell.push(Paragraph { nested: Some(Box::new(tb)), ..Default::default() });
                                // 外側のセルと行の読みかけを戻す
                                if let Some(sv) = outer.saved.take() {
                                    cell_span = sv.span;
                                    cell_vmerge = sv.vmerge;
                                    cell_valign = sv.valign;
                                    cell_shade = sv.shade;
                                    cell_shade_kept = sv.shade_kept;
                                    cell_borders = sv.borders;
                                    cell_mar = sv.mar;
                                    cell_fit = sv.fit;
                                    cell_tate = sv.tate;
                                    row_grid_before = sv.grid_before;
                                    row_grid_after = sv.grid_after;
                                    row_twips = sv.row_twips;
                                    row_exact = sv.row_exact;
                                    row_keep = sv.row_keep;
                                    row_header = sv.row_header;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        buf.clear();
    }
    section_starts(&mut doc);
    (doc, rep)
}

/// 節の始め方を、段落が持つ区切りに写します。
///
/// docx の `w:type`(nextPage・continuous など)は、その sectPr で終わる
/// 節の始め方です。Word も python-docx もそう読みます。
/// 模型の [`typeset::SectionBreak::continuous`] は「この区切りで改ページ
/// しないか」、つまり次の節の始め方です。
/// そのため、区切りの値は1つ後の sectPr(次の区切りか、文書末の sectPr)の
/// `w:type` から取ります。
/// 前は区切り自身の `w:type` を読んでいました。Word で continuous にした節が、
/// officework では1つ前の節にずれて見えていました(2026-09-02)。
///
/// 表のセルの中の段落は見ません。Word は表の中に節の区切りを置きません。
pub(super) fn section_starts(doc: &mut Document) {
    let idx: Vec<usize> = doc
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| matches!(b, Block::Para(p) if p.sect.is_some()))
        .map(|(i, _)| i)
        .collect();
    for (k, &i) in idx.iter().enumerate() {
        let next_raw: Option<String> = match idx.get(k + 1) {
            Some(&j) => match &doc.blocks[j] {
                Block::Para(p) => p.sect.as_ref().map(|s| s.raw.clone()),
                Block::Table(_) => None,
            },
            None => doc.sect_raw.clone(),
        };
        let cont = next_raw.as_deref().is_some_and(|r| sect_type(r) == "continuous");
        if let Block::Para(p) = &mut doc.blocks[i] {
            if let Some(s) = p.sect.as_mut() {
                s.continuous = cont;
            }
        }
    }
}
/// **ページに貼り付く図形を DrawingML にする。**
///
/// 2026-08-29 発注者「docx の図形をやって」。ペンの筆
/// ([`ink_anchor_xml`])と同じ置き方(`wp:anchor` の `relativeFrom="page"`)
/// で、形は xlsx と同じ prstGeom / custGeom です。**Word でも図形として
/// 開けます** — 絵に落とさないのが決めです。
///
/// 名前 `joshape…p{page}` が読み戻しの鍵です(ページ番号も名前で持ちます —
/// XML の座標はページの中の位置しか持てないため)。
fn shape_wsp_xml(sp: &typeset::DocShape, ox: i64, oy: i64) -> String {
    let (w, h) = (sp.w_mm.max(0.5), sp.h_mm.max(0.5));
    let (cx, cy) = (emu(w), emu(h));
    let look = &sp.look;

    // The shape. A shape with points is a free form (`a:custGeom`, with curves as
    // `a:cubicBezTo` and one `a:moveTo` for each outline); any other is the preset
    // geometry of its own name with its adjust values, so that no kind is turned into
    // a rectangle on the way out
    let geom = if look.points.is_empty() {
        let prst = if doc_shape_preset(&look.kind) { look.kind.as_str() } else { "rect" };
        let mut av = String::new();
        for (k, v) in &look.adj {
            av.push_str(&format!(r#"<a:gd name="{}" fmla="val {}"/>"#, esc(k), *v as i64));
        }
        format!(r#"<a:prstGeom prst="{prst}"><a:avLst>{av}</a:avLst></a:prstGeom>"#)
    } else {
        let mut path = String::new();
        let g = |p: (f32, f32)| ((p.0 * cx as f32) as i64, (p.1 * cy as f32) as i64);
        let pt = |tag: &str, p: (f32, f32)| {
            let (x, y) = g(p);
            format!(r#"<a:{tag}><a:pt x="{x}" y="{y}"/></a:{tag}>"#)
        };
        // An outline that ends where it began is closed
        let closes = |from: usize, to: usize| to > from + 1 && look.points[from].at == look.points[to].at;
        let mut first = 0usize;
        for (i, p) in look.points.iter().enumerate() {
            if i == 0 || p.start {
                if i > 0 && closes(first, i - 1) {
                    path.push_str("<a:close/>");
                }
                first = i;
                path.push_str(&pt("moveTo", p.at));
                continue;
            }
            let prev = &look.points[i - 1];
            match (prev.c_out, p.c_in) {
                (None, None) => path.push_str(&pt("lnTo", p.at)),
                (co, ci) => {
                    let (c1, c2) = (g(co.unwrap_or(prev.at)), g(ci.unwrap_or(p.at)));
                    let e = g(p.at);
                    path.push_str(&format!(
                        r#"<a:cubicBezTo><a:pt x="{}" y="{}"/><a:pt x="{}" y="{}"/><a:pt x="{}" y="{}"/></a:cubicBezTo>"#,
                        c1.0, c1.1, c2.0, c2.1, e.0, e.1
                    ));
                }
            }
        }
        if closes(first, look.points.len() - 1) {
            path.push_str("<a:close/>");
        }
        // A line made of points (a pen stroke) is not filled
        let nofill = if matches!(look.kind.as_str(), "ink" | "marker" | "spark") { r#" fill="none""# } else { "" };
        format!(
            concat!(
                r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/>"#,
                r#"<a:rect l="0" t="0" r="{cx}" b="{cy}"/>"#,
                r#"<a:pathLst><a:path w="{cx}" h="{cy}"{nofill}>{path}</a:path></a:pathLst></a:custGeom>"#
            ),
            cx = cx,
            cy = cy,
            nofill = nofill,
            path = path
        )
    };

    // 塗りと線。**指定が無ければ書きません**(模型の決め — 無い物を
    // 黒や白に落とすと、字を置くだけの箱にも枠が出ます)
    let a = look.alpha.clamp(0.0, 1.0);
    let usu = if a >= 1.0 {
        String::new()
    } else {
        format!(r#"<a:alpha val="{}"/>"#, (a * 100_000.0) as i64)
    };
    let fill = match (&look.fill_grad, look.fill.as_deref()) {
        (Some(g), _) if !g.stops.is_empty() => gradient_fill_xml(g, &usu),
        (_, Some(c)) => format!(r#"<a:solidFill><a:srgbClr val="{}">{usu}</a:srgbClr></a:solidFill>"#,
                           c.trim_start_matches('#')),
        _ => "<a:noFill/>".into(),
    };
    let line = match look.line.as_deref() {
        Some(c) => format!(
            r#"<a:ln w="{}"><a:solidFill><a:srgbClr val="{}">{usu}</a:srgbClr></a:solidFill>{}</a:ln>"#,
            (look.line_w.max(0.1) * 12_700.0) as i64,
            c.trim_start_matches('#'),
            match look.dash.as_deref() {
                Some(d) if d != "solid" => format!(r#"<a:prstDash val="{}"/>"#, esc(d)),
                _ => String::new(),
            }
        ),
        None => String::new(),
    };
    // 影。xlsx と同じ右下への落ち影です
    let kage = if look.shadow {
        concat!(
            r#"<a:effectLst><a:outerShdw blurRad="38100" dist="38100" dir="2700000" "#,
            r#"algn="tl" rotWithShape="0"><a:srgbClr val="9E9E9E">"#,
            r#"<a:alpha val="35000"/></a:srgbClr></a:outerShdw></a:effectLst>"#
        )
        .to_string()
    } else {
        String::new()
    };
    // 回転(6万分の1度)と反転
    let rot = look.rot.rem_euclid(360.0);
    let mut xfrm = String::new();
    if rot != 0.0 {
        xfrm.push_str(&format!(r#" rot="{}""#, (rot * 60_000.0) as i64));
    }
    if look.flip_h {
        xfrm.push_str(r#" flipH="1""#);
    }
    if look.flip_v {
        xfrm.push_str(r#" flipV="1""#);
    }
    // 図形の中の文字
    let body = match look.text.as_deref() {
        Some(t) if !t.is_empty() => format!(
            r#"<wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx>"#,
            // One paragraph for each line, in the look the text has (17.3.2.1 w:b, 17.3.2.6 w:color,
            // 17.3.2.38 w:sz, 17.3.1.13 w:jc)
            {
                let tf = &look.text_fmt;
                let mut rpr = String::new();
                if tf.bold {
                    rpr.push_str("<w:b/>");
                }
                if let Some(c) = tf.color.as_deref().filter(|c| c.len() == 6) {
                    rpr.push_str(&format!(r#"<w:color w:val="{c}"/>"#));
                }
                if let Some(pt) = tf.size_pt {
                    rpr.push_str(&format!(r#"<w:sz w:val="{}"/>"#, (pt * 2.0).round() as i64));
                }
                let rpr = if rpr.is_empty() { String::new() } else { format!("<w:rPr>{rpr}</w:rPr>") };
                let jc = match tf.align {
                    book::HAlign::Center => r#"<w:pPr><w:jc w:val="center"/></w:pPr>"#,
                    book::HAlign::Right => r#"<w:pPr><w:jc w:val="right"/></w:pPr>"#,
                    _ => "",
                };
                if let Some(paras) = look.rich() {
                    // The paragraphs with their runs: the look of each run in full (17.3.2.26
                    // rFonts, 17.3.2.1 b, 17.3.2.16 i, 17.3.2.37 strike, 17.3.2.6 color, 17.3.2.38 sz,
                    // 17.3.2.40 u) and the alignment of each paragraph (17.3.1.13)
                    paras
                        .iter()
                        .map(|p| {
                            let jc = match look.para_look(p).0 {
                                book::HAlign::Center => r#"<w:pPr><w:jc w:val="center"/></w:pPr>"#,
                                book::HAlign::Right => r#"<w:pPr><w:jc w:val="right"/></w:pPr>"#,
                                book::HAlign::Justify => r#"<w:pPr><w:jc w:val="both"/></w:pPr>"#,
                                _ => "",
                            };
                            let runs: String = p
                                .runs
                                .iter()
                                .map(|r| {
                                    let l = book::RunLook::of(tf, r);
                                    let mut x = String::new();
                                    if let Some(f) = l.font.as_deref() {
                                        let f = esc(f);
                                        x.push_str(&format!(r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}"/>"#));
                                    }
                                    if l.bold {
                                        x.push_str("<w:b/>");
                                    }
                                    if l.italic {
                                        x.push_str("<w:i/>");
                                    }
                                    if l.strike {
                                        x.push_str("<w:strike/>");
                                    }
                                    if let Some(c) = l.color.as_deref().filter(|c| c.len() == 6) {
                                        x.push_str(&format!(r#"<w:color w:val="{c}"/>"#));
                                    }
                                    if r.size_pt.or(tf.size_pt).is_some() {
                                        x.push_str(&format!(r#"<w:sz w:val="{}"/>"#, (l.size_pt * 2.0).round() as i64));
                                    }
                                    if l.underline {
                                        x.push_str(r#"<w:u w:val="single"/>"#);
                                    }
                                    let x = if x.is_empty() { String::new() } else { format!("<w:rPr>{x}</w:rPr>") };
                                    format!(r#"<w:r>{x}<w:t xml:space="preserve">{}</w:t></w:r>"#, esc(&r.text))
                                })
                                .collect();
                            format!("<w:p>{jc}{runs}</w:p>")
                        })
                        .collect::<String>()
                } else {
                t.split('\n')
                    .map(|l| format!(r#"<w:p>{jc}<w:r>{rpr}<w:t xml:space="preserve">{}</w:t></w:r></w:p>"#, esc(l)))
                    .collect::<String>()
                }
            }
        ),
        _ => String::new(),
    };

    // The shape itself (`wps:wsp`), at `ox`, `oy` (EMU) in the box that holds it
    let wsp = format!(
        concat!(
            r#"<wps:wsp><wps:cNvSpPr/><wps:spPr>"#,
            r#"<a:xfrm{xfrm}><a:off x="{ox}" y="{oy}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>"#,
            r#"{geom}{fill}{line}{kage}"#,
            r#"</wps:spPr>{body}<wps:bodyPr rot="0" anchor="ctr"/></wps:wsp>"#
        ),
        ox = ox,
        oy = oy,
        cx = cx,
        cy = cy,
        xfrm = xfrm,
        geom = geom,
        fill = fill,
        line = line,
        kage = kage,
        body = body
    );
    wsp
}

pub fn shape_anchor_xml(sp: &typeset::DocShape, id: usize) -> String {
    let (cx, cy) = (emu(sp.w_mm.max(0.5)), emu(sp.h_mm.max(0.5)));
    drawing_anchor_xml(
        sp.x_mm, sp.y_mm, cx, cy, sp.page,
        &format!("joshape{id}p{}", sp.page), id,
        "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
        &shape_wsp_xml(sp, 0, 0),
    )
}

/// A floating drawing of the page: the `wp:anchor` around `inner` (a `wps:wsp` or a `wpg:wgp`)
#[allow(clippy::too_many_arguments)]
fn drawing_anchor_xml(x_mm: f32, y_mm: f32, cx: i64, cy: i64, _page: usize, name: &str, id: usize, uri: &str, inner: &str) -> String {
    format!(
        concat!(
            r#"<w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" "#,
            r#"relativeHeight="251658241" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>{px}</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="page"><wp:posOffset>{py}</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="{cx}" cy="{cy}"/><wp:wrapNone/>"#,
            r#"<wp:docPr id="{id}" name="{name}"/>"#,
            r#"<a:graphic><a:graphicData uri="{uri}">{inner}"#,
            r#"</a:graphicData></a:graphic></wp:anchor></w:drawing>"#
        ),
        px = emu(x_mm),
        py = emu(y_mm),
        cx = cx,
        cy = cy,
        id = id,
        name = name,
        uri = uri,
        inner = inner
    )
}

/// Shapes grouped on one page, written as one real group (`wpg:wgp`, ECMA-376 20.4.2.39;
/// the content model is CT_WordprocessingGroup): the box of the group is the box around the shapes, and each child stands at its
/// place in it. The name `jogroup…p{page}` is what reads the group back
pub fn shape_group_anchor_xml(shapes: &[&typeset::DocShape], id: usize) -> String {
    let x0 = shapes.iter().map(|s| s.x_mm).fold(f32::MAX, f32::min);
    let y0 = shapes.iter().map(|s| s.y_mm).fold(f32::MAX, f32::min);
    let x1 = shapes.iter().map(|s| s.x_mm + s.w_mm.max(0.5)).fold(f32::MIN, f32::max);
    let y1 = shapes.iter().map(|s| s.y_mm + s.h_mm.max(0.5)).fold(f32::MIN, f32::max);
    let (cx, cy) = (emu(x1 - x0), emu(y1 - y0));
    let mut kids = String::new();
    for s in shapes {
        kids.push_str(&shape_wsp_xml(s, emu(s.x_mm - x0), emu(s.y_mm - y0)));
    }
    let inner = format!(
        concat!(
            r#"<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/>"#,
            r#"<a:chOff x="0" y="0"/><a:chExt cx="{cx}" cy="{cy}"/></a:xfrm></wpg:grpSpPr>{kids}</wpg:wgp>"#
        ),
        cx = cx, cy = cy, kids = kids
    );
    let page = shapes.first().map_or(0, |s| s.page);
    drawing_anchor_xml(
        x0, y0, cx, cy, page,
        &format!("jogroup{id}p{page}"), id,
        "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup",
        &inner,
    )
}

/// [`shape_group_anchor_xml`] in the form a paragraph keeps its drawings in
pub fn shape_group_anchor_run(shapes: &[&typeset::DocShape], id: usize) -> String {
    let inner = shape_group_anchor_xml(shapes, id);
    wrap_with_ns(&inner, &Default::default()).unwrap_or(inner)
}

/// Whether a kind is a preset geometry of DrawingML (ECMA-376 20.1.9.18) that
/// [`shape_anchor_xml`] writes under its own name
fn doc_shape_preset(kind: &str) -> bool {
    kind == "line" || book::spec_has(kind)
}

/// **Whether a page shape of this look cannot be written under its own geometry.**
///
/// A shape with points is written as a free form and a shape of a preset kind
/// under its own name; the kind of anything else would be lost in the file
/// (it comes back as a rectangle), so the app says so in the notes on saving.
pub fn doc_shape_kind_lost(look: &book::SheetShape) -> bool {
    look.points.is_empty() && !look.kind.is_empty() && look.kind != "rect" && !doc_shape_preset(&look.kind)
}

/// [`shape_anchor_xml`] を、段落の控え(anchors)にそのまま置ける形で返す
pub fn shape_anchor_run(sp: &typeset::DocShape, id: usize) -> String {
    let inner = shape_anchor_xml(sp, id);
    wrap_with_ns(&inner, &Default::default()).unwrap_or(inner)
}

/// The line breaking rules of the document settings: `w:strictFirstAndLastChars`
/// (ECMA-376 17.15.1.82, an on/off element that is on when `w:val` is left
/// out) and the custom lists `w:noLineBreaksBefore` / `w:noLineBreaksAfter`
/// (17.15.1.59 / 17.15.1.58), which replace the default lists of their
/// language. The engine knows no language per run, so only the lists for
/// Japanese (`ja`, `ja-JP`) are taken.
pub(super) fn kinsoku_rules_in(settings: &str) -> typeset::KinsokuRules {
    // The start tag of the first `<w:name …>` and the attribute `w:key` in it
    fn tags<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
        let open = format!("<w:{name}");
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(i) = xml[from..].find(&open).map(|i| i + from) {
            let rest = &xml[i + open.len()..];
            // `<w:noLineBreaksBefore2` would be another element
            if rest.starts_with([' ', '/', '>']) {
                if let Some(e) = rest.find('>') {
                    out.push(&rest[..e]);
                }
            }
            from = i + open.len();
        }
        out
    }
    fn attr_in(tag: &str, key: &str) -> Option<String> {
        let pat = format!("{key}=\"");
        let i = tag.find(&pat)? + pat.len();
        let e = tag[i..].find('"')?;
        Some(unesc(&tag[i..i + e]))
    }
    let list = |name: &str| {
        tags(settings, name)
            .into_iter()
            .filter(|t| attr_in(t, "w:lang").is_none_or(|l| l.to_ascii_lowercase().starts_with("ja")))
            .find_map(|t| attr_in(t, "w:val"))
    };
    typeset::KinsokuRules {
        strict: tags(settings, "strictFirstAndLastChars").first().is_some_and(|t| {
            !matches!(attr_in(t, "w:val").as_deref(), Some("0" | "false" | "off"))
        }),
        no_start: list("noLineBreaksBefore"),
        no_end: list("noLineBreaksAfter"),
        hanging: None,
        uax14: false,
    }
}

/// **`w:tblInd` の測り方は Word の版で違う。**
///
/// Word 2013(`compatibilityMode` が 15 以上)からは、`w:tblInd` は表の
/// 左の罫線の位置です。それより前の書き方では**セルの中の字の位置**を
/// 指すので、セルの左余白のぶんだけ表は左へ戻ります。LibreOffice も
/// `DomainMapperTableHandler` で同じ分け方をしています。
///
/// 設定に `compatibilityMode` が無い docx は古い方の扱いです
/// (LibreOffice の `GetWordCompatibilityMode` は無ければ -1 を返します)。
/// 内閣府の調査票がこれで、`w:tblInd` の 108twip はセルの左余白の
/// 108twip とちょうど打ち消し合い、表は本文の左端から始まります。
fn tblind_wo_naosu(doc: &mut Document, sxml: &str) {
    let mode = sxml
        .find(r#"w:name="compatibilityMode""#)
        .and_then(|k| {
            let seg = &sxml[k..];
            let e = seg.find("/>").unwrap_or(seg.len());
            let tag = &seg[..e];
            let k2 = tag.find("w:val=\"")? + 7;
            let e2 = tag[k2..].find('"')? + k2;
            tag[k2..e2].parse::<i32>().ok()
        })
        .unwrap_or(-1);
    if mode >= 15 {
        // Nothing is taken off, and saving must put nothing back
        for b in &mut doc.blocks {
            if let typeset::Block::Table(t) = b {
                t.indent_shift_mm = Some(0.0);
            }
        }
        return;
    }
    // Word の既定のセルの左余白は 108twip(1.9mm)です
    const KITEI: f32 = 108.0 * 25.4 / 1440.0;
    for b in &mut doc.blocks {
        let typeset::Block::Table(t) = b else { continue };
        // A table without `w:tblInd` hangs out of the margin by its left cell margin as well
        // (Word's PDF of hyoshojo_tate_a4, mode 14, 2026-12-15: the cell text of a table of
        // 13776 twips in a 14000 twip text area starts at the margin less the cell margin)
        let hidari = t
            .rows
            .first()
            .and_then(|r| r.first())
            .and_then(|c| c.mar_mm)
            .map(|m| m[3])
            .filter(|v| *v != typeset::MARGIN_UNSTATED)
            .or_else(|| t.cell_mar_mm.map(|m| m[3]))
            .unwrap_or(KITEI);
        t.indent_mm -= hidari;
        t.indent_shift_mm = Some(hidari);
    }
}

/// The borders of tables from their table style.
///
/// ECMA-376 17.4.38 tblBorders and its edges: an edge the table does not name is the one of the
/// associated table style, and there is none when the style hierarchy names none. So a table
/// without `w:tblBorders` takes them all, an empty element says nothing (Euro-Office writes
/// it), and one that names some edges takes the others.
fn hyou_no_kei(doc: &mut Document, styxml: &str) {
    /// The edges the style names (`Some(false)` for `nil` and `none`), its own first and then
    /// those of the styles it is based on
    fn edges_of(styxml: &str, id: &str) -> [Option<bool>; 6] {
        let mut edges = [None; 6];
        let mut id = id.to_string();
        // A chain of styles that comes back to itself ends here
        for _ in 0..16 {
            let Some(i) = styxml.find(&format!("w:styleId=\"{id}\"")) else { break };
            let Some(j) = styxml[i..].find("</w:style>").map(|e| i + e) else { break };
            let seg = &styxml[i..j];
            let own = seg.find("<w:tblBorders>").and_then(|b| {
                seg[b..].find("</w:tblBorders>").map(|e| &seg[b..b + e])
            });
            if let Some(own) = own {
                let tags = ["<w:top", "<w:left", "<w:bottom", "<w:right", "<w:insideH", "<w:insideV"];
                for (tag, at) in tags.into_iter().zip(edges.iter_mut()) {
                    if let (None, Some(k)) = (*at, own.find(tag)) {
                        let end = own[k..].find('>').map(|e| k + e).unwrap_or(own.len());
                        let e = &own[k..end];
                        *at = Some(!e.contains("w:val=\"nil\"") && !e.contains("w:val=\"none\""));
                    }
                }
            }
            let base = seg.find("<w:basedOn").and_then(|b| {
                let e = &seg[b..b + seg[b..].find('>')?];
                let v = &e[e.find("w:val=\"")? + 7..];
                Some(v[..v.find('"')?].to_string())
            });
            match base {
                Some(b) => id = b,
                None => break,
            }
        }
        edges
    }
    for b in &mut doc.blocks {
        let Block::Table(t) = b else { continue };
        let missing = if t.style_borders_unset { 0x3F } else { t.style_edges };
        if missing == 0 {
            continue;
        }
        let Some(edges) = t.style.as_deref().map(|id| edges_of(styxml, id)) else { continue };
        let bd = &mut t.borders;
        let own = [
            &mut bd.top, &mut bd.left, &mut bd.bottom, &mut bd.right, &mut bd.inside_h, &mut bd.inside_v,
        ];
        for (i, at) in own.into_iter().enumerate() {
            if missing & (1 << i) != 0 {
                *at = edges[i].unwrap_or(false);
            }
        }
        // Remember the style's borders, so that saving can tell "not touched" from "edited"
        // (see `Table::read_borders`)
        t.read_borders = Some(t.borders);
    }
}

/// 原文控え(anchors)の中の joshape(ページに貼り付く図形)を模型へ読み戻す。
/// 読めたら控えから外す(保存はモデルから作り直すので、二重になりません)。
///
/// **こちらが書いた図形だけを読みます。** Word や他のソフトが作った
/// `wps:wsp` は名前が違うので手を付けず、原本のまま持ち越します —
/// 読めない物を半端に読むより、そのまま返す方が壊しません。
pub(super) fn extract_shapes(doc: &mut Document) {
    let mut deta: Vec<typeset::DocShape> = Vec::new();
    let mut group_no = doc.shapes.iter().map(|s| s.look.group).max().unwrap_or(0);
    for b in &mut doc.blocks {
        let Block::Para(p) = b else { continue };
        let mut i = 0;
        while i < p.anchors.len() {
            let a = &p.anchors[i];
            // A group written by this program: one shape for each child, all with one group number
            if let Some(gi) = a.find("name=\"jogroup") {
                let name = &a[gi + "name=\"".len()..];
                let name = &name[..name.find('"').unwrap_or(name.len())];
                let page = name.rsplit_once('p').and_then(|(_, n)| n.parse::<usize>().ok()).unwrap_or(0);
                let kids = foreign_shapes_in(a, &[], &[]);
                if kids.is_empty() {
                    i += 1;
                    continue;
                }
                group_no += 1;
                for k in kids {
                    let mut look = k.look;
                    look.group = group_no;
                    deta.push(typeset::DocShape {
                        page,
                        x_mm: k.x_mm + k.dx_mm,
                        y_mm: k.y_mm + k.dy_mm,
                        w_mm: k.w_mm,
                        h_mm: k.h_mm,
                        look,
                        z: 0, boxed: None });
                }
                p.anchors.remove(i);
                continue;
            }
            let Some(ni) = a.find("name=\"joshape") else {
                i += 1;
                continue;
            };
            // `joshape9000p1`: the page stands behind the last `p` of the name
            let name = &a[ni + "name=\"".len()..];
            let name = &name[..name.find('"').unwrap_or(name.len())];
            let page = name.rsplit_once('p').and_then(|(_, n)| n.parse::<usize>().ok()).unwrap_or(0);
            let (Some(sp), Some((w, h))) = (shape_look(a, &[], &[]), shape_size(a)) else {
                i += 1;
                continue;
            };
            let x = mm_of(a, "<wp:positionH relativeFrom=\"page\"><wp:posOffset>");
            let y = mm_of(a, "<wp:positionV relativeFrom=\"page\"><wp:posOffset>");
            let (Some(x_mm), Some(y_mm)) = (x, y) else {
                i += 1;
                continue;
            };
            deta.push(typeset::DocShape { page, x_mm, y_mm, w_mm: w, h_mm: h, look: sp, z: 0, boxed: None });
            p.anchors.remove(i);
        }
    }
    doc.shapes.extend(deta);
}

/// **他所のソフトが作った図形**(テキストボックスなど)を1つ読みます。
///
/// うちが書く図形は `wp:docPr` の名前が `joshape…` で、ページ番号も名前に
/// 入れてあるので [`extract_shapes`] が読めます。Word が作る図形は名前が
/// 違い、位置も「この段落から下へ○mm」のような**相対**で書いてあるので、
/// 置き場所は組み上がりを知っている側(`paper`)が決めます。ここは
/// 寸法と見た目と**基準の名前**だけ返します。
///
/// 2026-08-30 に足しました。内閣府の告知書の窓口の欄が3つとも消えていて、
/// 紙にも画面にも出ませんでした(保存では原文のまま残っていました)。
#[derive(Debug, Clone)]
pub struct ForeignShape {
    /// 基準からのずれ(mm)
    pub x_mm: f32,
    pub y_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
    /// 横の基準。`margin` / `column` / `page` / `character` など
    pub h_from: String,
    /// 縦の基準。`paragraph` / `page` / `line` など
    pub v_from: String,
    /// **横の寄せ方**(docx の `<wp:align>`)。距離ではなく、基準の中で
    /// どちらへ寄せるかです。`left` / `right` / `center` / `inside` /
    /// `outside`。`posOffset` の代わりに来ます
    pub h_align: Option<String>,
    /// **縦の寄せ方**。`top` / `bottom` / `center` / `inside` / `outside`
    pub v_align: Option<String>,
    /// **幅が何かの百分率のとき**(`wp14:sizeRelH`)。(基準, 割合)。
    /// 基準は `page` / `margin` / `leftMargin` など
    pub w_pct: Option<(String, f32)>,
    /// **高さが何かの百分率のとき**(`wp14:sizeRelV`)
    pub h_pct: Option<(String, f32)>,
    /// **The position as a share of the base** (`wp14:pctPosHOffset` and
    /// `wp14:pctPosVOffset`, [MS-ODRAWXML] 2.3.1.x; 0.5 is half of the
    /// base's width or height), in place of `x_mm` / `y_mm`. Word's
    /// engagement card puts its fold lines at 50% of the page this way, and
    /// they came out at the page's top and left edges (2026-10-16)
    pub x_pct: Option<f32>,
    pub y_pct: Option<f32>,
    /// 形・塗り・線・中の文字
    pub look: book::SheetShape,
    /// Offset inside the anchor's box (mm), for a child of a group
    /// (`wpg:wgp`). Zero for a shape that is the anchor itself
    pub dx_mm: f32,
    pub dy_mm: f32,
    /// The text colour this shape's own style gives (`wps:style/a:fontRef`, ECMA-376
    /// 20.1.4.1.17), read from the shape itself: the children of a group (a SmartArt
    /// drawing is one) each have a style of their own
    pub font_ref: Option<String>,
    /// The inside of the shape's `w:txbxContent` when the page draws it as paragraphs and tables
    /// ([`typeset::Document::text_boxes`]): a box whose text runs across, not turned
    /// (`a:bodyPr/@vert`, `a:xfrm/@rot`); `None` for the other shapes
    pub txbx: Option<String>,
}

/// The blocks of the inside of a `w:txbxContent`, read as the body is read
pub(super) fn text_box_blocks(
    content: &str,
    decls: &str,
    media: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    cmts: &std::collections::BTreeMap<String, Comment>,
    targets: &std::collections::BTreeMap<String, String>,
    shirushi: &std::collections::BTreeMap<(u32, u8), (String, bool, MarkLook, typeset::ListNumFmt)>,
    sagari: &std::collections::BTreeMap<(u32, u8), (i32, i32, bool)>,
) -> Vec<Block> {
    let wrapped = format!("<w:document{decls}><w:body>{content}</w:body></w:document>");
    let (d, _) = parse_document_rels_num(&wrapped, media, cmts, targets, shirushi, sagari);
    d.blocks
}

/// The inside of the text box of `a` when the page draws it as the body is drawn: it holds
/// text, is not turned and its text runs across (ECMA-376 21.1.2.1.1 `vert`, 20.1.7.6 `rot`)
fn box_content_of(a: &str, look: &book::SheetShape) -> Option<String> {
    if look.text.is_none() || look.rot != 0.0 {
        return None;
    }
    if let Some(i) = a.find("<wps:bodyPr") {
        let e = a[i..].find('>').map(|e| i + e).unwrap_or(a.len());
        let v = attr_str(&a[i..e], "vert");
        if !v.is_empty() && v != "horz" {
            return None;
        }
    }
    typeset::text_box_content(a).map(str::to_string)
}

/// The colour a shape's style gives its text (`wps:style/a:fontRef`, ECMA-376 20.1.4.1.17).
/// `a:fontRef` holds an optional colour; a SmartArt connector writes it as an empty element
/// (`<a:fontRef idx="minor"/>`) and gives no colour. The colour is read only from inside the
/// element, never from what follows it
pub fn font_ref_colour(xml: &str, palette: &[String]) -> Option<String> {
    let st = xml.find("<wps:style>")?;
    let end = xml[st..].find("</wps:style>").map_or(xml.len(), |e| st + e);
    let style = &xml[st..end];
    let i = style.find("<a:fontRef")?;
    let open_end = style[i..].find('>').map(|e| i + e)?;
    if style[..open_end].ends_with('/') {
        return None;
    }
    let e = style[open_end..].find("</a:fontRef>").map(|e| open_end + e)?;
    crate::theme::dml_iro(&style[i..e], palette)
}

/// 段落の控え1つを [`ForeignShape`] に。うちの図形と、図形でない物は `None`
/// **記号の書体の私用領域を、見えている字に直す。**
///
/// Word の既定の箇条書きは、印を書体と組で書きます。Symbol の U+F0B7 は
/// 行頭文字(•)、Wingdings の U+F0A7 は小さい四角(▪)、Courier New の `o` は
/// そのままです。書体を持たない所で出すには、字の側を直すしかありません。
///
/// 表に無い組は、私用領域の下位バイトが普通の字ならそれを使い、
/// そうでなければ行頭文字にします(何も出ないよりは印がある方がよい)。
fn kigou_wo_naosu(txt: &str, shotai: &str) -> String {
    let watashi = |c: char| ('\u{f000}'..='\u{f0ff}').contains(&c);
    if !txt.chars().any(watashi) {
        return txt.to_string();
    }
    let s = shotai.to_ascii_lowercase();
    txt.chars()
        .map(|c| {
            if !watashi(c) {
                return c;
            }
            let shita = (c as u32 - 0xf000) as u8;
            match (s.as_str(), shita) {
                ("symbol", 0xb7) => '\u{2022}',       // •
                ("symbol", 0xa7) => '\u{25aa}',       // ▪
                ("symbol", 0xa8) => '\u{2666}',       // ♦
                ("wingdings", 0xa7) => '\u{25aa}',    // ▪
                ("wingdings", 0xfc) => '\u{2713}',    // ✓
                ("wingdings", 0x76) => '\u{2756}',    // ❖
                ("wingdings", 0xd8) => '\u{25b6}',    // ▶ (Wingdings draws an arrow head; the face of this program's PDF has no U+27A2)
                ("wingdings", 0x78) => '\u{2612}',    // ☒
                ("wingdings", 0x6f) => '\u{25a1}',    // □
                _ if shita.is_ascii_graphic() => shita as char,
                _ => '\u{2022}',
            }
        })
        .collect()
}

/// **箇条書きの印の表**(docx の `numbering.xml`)。
///
/// 返るのは `(numId, 段) → (印, 番号か)` です。印は `w:lvlText` の字で、
/// `○` や `(%1)` のような書き方をしています。`%1` はその段の番号で、
/// 置き替えるのは組む所です([`typeset::Paragraph::marker`])。
///
/// docx は2段構えで、`w:num` が `numId` を `abstractNumId` に結び付け、
/// 本体の `w:abstractNum` が段ごとの印を持ちます。**両方引かないと**
/// 印にたどり着けません。
/// **箇条書きの段の字下げ**(numbering.xml の `w:lvl/w:pPr/w:ind`)。
/// (numId, ilvl) → (left, hanging) twip。Word は `w:numPr` の段落に、段の
/// 字下げを段落自身の `w:ind` が無いときの既定として当てます。読まないと
/// 番号付きの段落が余白に貼り付く(横浜市の建築の書式で 11pt 左。2026-09-09)
pub(crate) fn num_indents(xml: &str) -> std::collections::BTreeMap<(u32, u8), (i32, i32, bool)> {
    let attr1 = |seg: &str, k: &str| -> Option<String> {
        let pat = format!("{k}=\"");
        let i = seg.find(&pat)? + pat.len();
        seg[i..].find('"').map(|e| seg[i..i + e].to_string())
    };
    let mut honnin: std::collections::BTreeMap<u32, Vec<(u8, i32, i32, bool)>> = Default::default();
    let mut rest = xml;
    while let Some(i) = rest.find("<w:abstractNum ") {
        let owari = rest[i..].find("</w:abstractNum>").map(|e| i + e).unwrap_or(rest.len());
        let blk = &rest[i..owari];
        if let Some(id) = attr1(blk, "w:abstractNumId").and_then(|v| v.parse::<u32>().ok()) {
            let mut lv = blk;
            while let Some(j) = lv.find("<w:lvl ") {
                let le = lv[j..].find("</w:lvl>").map(|e| j + e).unwrap_or(lv.len());
                let one = &lv[j..le];
                let ilvl = attr1(one, "w:ilvl").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
                // **What goes between the mark and the text** (`w:suff`,
                // ECMA-376 17.9.28). Leaving it out means `tab`, and Word
                // then sends the text on to the level's own tab stop, which
                // is where `w:ind w:left` puts it. `space` and `nothing` do
                // not move the text
                let suff = one
                    .find("<w:suff ")
                    .map(|k| attr1(&one[k..], "w:val").unwrap_or_default())
                    .unwrap_or_default();
                let no_tab = matches!(suff.as_str(), "space" | "nothing");
                if let Some(k) = one.find("<w:ind ") {
                    let seg = &one[k..one[k..].find('>').map(|e| k + e).unwrap_or(one.len())];
                    let left = attr1(seg, "w:left").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) as i32;
                    let hang = attr1(seg, "w:hanging").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) as i32;
                    honnin.entry(id).or_default().push((ilvl, left, hang, no_tab));
                }
                lv = &lv[le.max(j + 7)..];
            }
        }
        rest = &rest[owari.max(i + 15)..];
    }
    let mut out = std::collections::BTreeMap::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<w:num ") {
        let owari = rest[i..].find("</w:num>").map(|e| i + e).unwrap_or(rest.len());
        let blk = &rest[i..owari];
        let num: Option<u32> = attr1(blk, "w:numId").and_then(|v| v.parse().ok());
        let abs: Option<u32> = blk
            .find("<w:abstractNumId ")
            .and_then(|k| attr1(&blk[k..], "w:val"))
            .and_then(|v| v.parse().ok());
        if let (Some(n), Some(a)) = (num, abs) {
            for (ilvl, left, hang, no_tab) in honnin.get(&a).into_iter().flatten() {
                out.insert((n, *ilvl), (*left, *hang, *no_tab));
            }
        }
        rest = &rest[owari.max(i + 7)..];
    }
    out
}

/// How a level draws its mark: the colour and size its `w:rPr` gives
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MarkLook {
    pub color: Option<String>,
    pub size_pt: Option<f32>,
}

/// The numbering part with the levels of every definition that only names a numbering style
/// (`w:numStyleLink`, ECMA-376 17.9.21) put into it: they stand in the definition that says it is
/// the one of that style (`w:styleLink`, 17.9.27)
fn with_linked_levels(xml: String) -> String {
    if !xml.contains("<w:numStyleLink ") {
        return xml;
    }
    let val = |blk: &str, tag: &str| -> Option<String> {
        let i = blk.find(tag)?;
        let seg = &blk[i..i + blk[i..].find('>')?];
        Some(attr_str(seg, "w:val")).filter(|v| !v.is_empty())
    };
    let blocks: Vec<&str> = xml.match_indices("<w:abstractNum ").filter_map(|(i, _)| xml[i..].find("</w:abstractNum>").map(|e| &xml[i..i + e])).collect();
    let levels: std::collections::HashMap<String, &str> = blocks
        .iter()
        .filter_map(|b| Some((val(b, "<w:styleLink ")?, &b[b.find("<w:lvl ")?..])))
        .collect();
    let mut out = String::with_capacity(xml.len());
    let mut at = 0usize;
    for b in &blocks {
        let end = b.as_ptr() as usize - xml.as_ptr() as usize + b.len();
        out.push_str(&xml[at..end]);
        if !b.contains("<w:lvl ") {
            if let Some(l) = val(b, "<w:numStyleLink ").and_then(|s| levels.get(&s)) {
                out.push_str(l);
            }
        }
        at = end;
    }
    out.push_str(&xml[at..]);
    out
}

/// The level number under which `num_markers` holds the gallery preset a list of ours came from
/// (the text is the id of the preset)
const PRESET_KEY: u8 = u8::MAX;

pub(crate) fn num_markers(xml: &str) -> std::collections::BTreeMap<(u32, u8), (String, bool, MarkLook, typeset::ListNumFmt)> {
    let mut out = std::collections::BTreeMap::new();
    if xml.is_empty() {
        return out;
    }
    let attr1 = |seg: &str, key: &str| -> Option<String> {
        let pat = format!("{key}=\"");
        let i = seg.find(&pat)? + pat.len();
        seg[i..].find('"').map(|e| unesc(&seg[i..i + e]))
    };
    // 本体: abstractNumId → 段ごとの (印, 番号か, 印の色)
    let mut honnin: std::collections::BTreeMap<u32, Vec<(u8, String, bool, MarkLook, typeset::ListNumFmt)>> = Default::default();
    // abstractNumId → the gallery preset it was written from (`w:name`, 17.9.12)
    let mut presets: std::collections::BTreeMap<u32, String> = Default::default();
    let mut rest = xml;
    while let Some(i) = rest.find("<w:abstractNum ") {
        let owari = rest[i..].find("</w:abstractNum>").map(|e| i + e).unwrap_or(rest.len());
        let blk = &rest[i..owari];
        let id: Option<u32> = attr1(blk, "w:abstractNumId").and_then(|v| v.parse().ok());
        if let Some(id) = id {
            let head = blk.split("<w:lvl ").next().unwrap_or("");
            if let Some(n) = head.find("<w:name ").and_then(|k| attr1(&head[k..], "w:val")).and_then(|v| v.strip_prefix("aiseed-preset-").map(str::to_string)) {
                presets.insert(id, n);
            }
            let mut lv = blk;
            while let Some(j) = lv.find("<w:lvl ") {
                let le = lv[j..].find("</w:lvl>").map(|e| j + e).unwrap_or(lv.len());
                let one = &lv[j..le];
                let ilvl: u8 = attr1(one, "w:ilvl").and_then(|v| v.parse().ok()).unwrap_or(0);
                let fmt = one
                    .find("<w:numFmt ")
                    .and_then(|k| attr1(&one[k..], "w:val"))
                    .unwrap_or_default();
                let txt = one
                    .find("<w:lvlText ")
                    .and_then(|k| attr1(&one[k..], "w:val"))
                    .unwrap_or_default();
                // **記号の書体の私用領域を、普通の字に直します。**
                //
                // Word の既定の箇条書きは、印を Symbol 書体の U+F0B7 と
                // 書きます。LibreOffice はその書体ごと持つので出せますが
                // (`NumberingManager.cxx` が `CharFontName` を残します)、
                // こちらは文書の書体1本で組むので、字が無くて何も出ません。
                // 見えている物と同じ字に置き替えます(2026-09-03)
                let shotai = one
                    .find("<w:rFonts ")
                    .and_then(|k| one[k..].find('>').map(|e| &one[k..k + e]))
                    .map(|seg| attr1(seg, "w:ascii").unwrap_or_default())
                    .unwrap_or_default();
                let txt = kigou_wo_naosu(&txt, &shotai);
                // **The colour of the mark** (`w:lvl/w:rPr/w:color`,
                // ECMA-376 17.3.2.6). It belongs to the mark alone, not to
                // the text behind it. Word's booklet template paints its
                // bullets `63A537` and the text black (2026-09-21)
                let iro = one
                    .find("<w:color ")
                    .and_then(|k| one[k..].find('>').map(|e| &one[k..k + e]))
                    .and_then(|seg| attr1(seg, "w:val"))
                    .filter(|v| !v.is_empty() && v != "auto");
                if !txt.is_empty() && fmt != "none" {
                    // **番号の形**(`w:numFmt`、ECMA-376 17.18.59)。前は
                    // 「箇条書きか番号か」に潰していたので、Word の事業計画の
                    // 型紙 e22e6b47 の目次(`upperRoman`)が I. ではなく
                    // 1. と出ていました(2026-09-21)
                    let katachi = typeset::ListNumFmt::of(&fmt);
                    // **The size of the mark** (`w:lvl/w:rPr/w:sz`, half-points)
                    let ookisa = one
                        .find("<w:rPr>")
                        .and_then(|k| one[k..].find("<w:sz ").map(|x| k + x))
                        .and_then(|k| one[k..].find('>').map(|e| &one[k..k + e]))
                        .and_then(|seg| attr1(seg, "w:val"))
                        .and_then(|v| v.parse::<f32>().ok())
                        .map(|h| h / 2.0);
                    honnin.entry(id).or_default().push((ilvl, txt, fmt != "bullet", MarkLook { color: iro, size_pt: ookisa }, katachi));
                }
                lv = &lv[le.max(j + 7)..];
            }
        }
        rest = &rest[owari.max(i + 15)..];
    }
    // 結び付け: numId → abstractNumId
    let mut rest = xml;
    while let Some(i) = rest.find("<w:num ") {
        let owari = rest[i..].find("</w:num>").map(|e| i + e).unwrap_or(rest.len());
        let blk = &rest[i..owari];
        let num: Option<u32> = attr1(blk, "w:numId").and_then(|v| v.parse().ok());
        let abs: Option<u32> = blk
            .find("<w:abstractNumId ")
            .and_then(|k| attr1(&blk[k..], "w:val"))
            .and_then(|v| v.parse().ok());
        if let (Some(n), Some(a)) = (num, abs) {
            for (ilvl, txt, kazu, iro, katachi) in honnin.get(&a).into_iter().flatten() {
                out.insert((n, *ilvl), (txt.clone(), *kazu, iro.clone(), *katachi));
            }
            if let Some(pid) = presets.get(&a) {
                out.insert((n, PRESET_KEY), (pid.clone(), false, MarkLook::default(), typeset::ListNumFmt::Decimal));
            }
        }
        rest = &rest[owari.max(i + 7)..];
    }
    out
}

pub fn foreign_shape(a: &str) -> Option<ForeignShape> {
    foreign_shape_with(a, &[], &[])
}

/// **文書のテーマの配色つき。** 図形の色はテーマの名前で書いてあることが
/// 多いので、これを渡さないと既定の配色で出ます([`crate::theme::dml_iro`])
pub fn foreign_shape_with(a: &str, palette: &[String], lines: &[f32]) -> Option<ForeignShape> {
    if a.contains("name=\"joshape") || a.contains("name=\"joink") {
        return None; // うちが書いた物は extract_shapes が読みます
    }
    let (w_mm, h_mm) = shape_size(a)?;
    let look = shape_look(a, palette, lines)?;
    // 基準の名前と、そこからのずれ
    //
    // **`<wp:posOffset>` と `<wp:align>` は二択です。** 前者は基準からの
    // 距離、後者は基準の中での寄せ方です。`align` を読まないと、寄せて
    // 置いた図形が全部基準の原点(紙なら左上)へ落ちます。内閣府の
    // 面談の記録の飾り枠がそれでした(2026-09-03 発注者)
    let kijun = |tag: &str| -> (String, f32, Option<String>, Option<f32>) {
        let Some(i) = a.find(tag) else { return (String::new(), 0.0, None, None) };
        let from = a[i..]
            .find("relativeFrom=\"")
            .and_then(|j| {
                let s2 = i + j + 14;
                a[s2..].find('"').map(|e| a[s2..s2 + e].to_string())
            })
            .unwrap_or_default();
        let owari = a[i..].find('>').map(|e| i + e).unwrap_or(a.len());
        // この位置の指定が終わる所まで(次の `</wp:positionH>` など)
        let tojime = format!("</{}>", &tag[1..]);
        let sue = a[owari..]
            .find(&tojime)
            .map(|e| owari + e)
            .unwrap_or(a.len());
        let naka = &a[owari..sue];
        let zure = mm_of(naka, "<wp:posOffset>").unwrap_or(0.0);
        let yose = naka.find("<wp:align>").and_then(|j| {
            let s2 = j + 10;
            naka[s2..].find('<').map(|e| naka[s2..s2 + e].trim().to_string())
        });
        // A share in thousandths of a percent
        let wari = ["<wp14:pctPosHOffset>", "<wp14:pctPosVOffset>"].iter().find_map(|t| {
            let s2 = naka.find(t)? + t.len();
            let e = naka[s2..].find('<')? + s2;
            naka[s2..e].trim().parse::<f32>().ok().map(|v| v / 100_000.0)
        });
        (from, zure, yose, wari)
    };
    let (h_from, x_mm, h_align, x_pct) = kijun("<wp:positionH");
    let (v_from, y_mm, v_align, y_pct) = kijun("<wp:positionV");
    // The size may be a share of the page or the margins (Word 2010's
    // `wp14:sizeRelH` / `wp14:sizeRelV`). `wp:extent` is then only a copy,
    // and the share is the real size. The frame of the Cabinet Office's
    // interview record is 92% x 94% of the page, and comes out 193.2 x
    // 279.2mm, not the 197.9 x 261.4mm of `wp:extent` (2026-09-03)
    let (w_pct, h_pct) = size_shares(a);
    let txbx = box_content_of(a, &look);
    Some(ForeignShape {
        x_mm, y_mm, w_mm, h_mm, h_from, v_from, h_align, v_align, w_pct, h_pct, x_pct, y_pct, look,
        dx_mm: 0.0, dy_mm: 0.0,
        font_ref: font_ref_colour(a, palette),
        txbx,
    })
}

/// The shapes of one anchor. A group (`wpg:wgp`) yields one shape per
/// `wps:wsp` child, each placed inside the group's box by its `a:off` and
/// `a:ext` against the group's `a:chOff`/`a:chExt` (ECMA-376 20.1.7.6;
/// Word's resume template has a page-high band drawn as a group of two
/// rectangles, 2026-09-19). Anything else yields the anchor's own shape
pub fn foreign_shapes_in(a: &str, palette: &[String], lines: &[f32]) -> Vec<ForeignShape> {
    let Some(base) = foreign_shape_with(a, palette, lines) else { return Vec::new() };
    let Some(g) = a.find("<wpg:wgp>") else { return vec![base] };
    let emu = |seg: &str, key: &str| -> Option<f32> {
        let pat = format!("{key}=\"");
        let i = seg.find(&pat)? + pat.len();
        let e = seg[i..].find('"')? + i;
        seg[i..e].parse::<f32>().ok()
    };
    let tag = |from: &str, open: &str| -> Option<String> {
        let i = from.find(open)?;
        let e = from[i..].find('>')? + i;
        Some(from[i..e].to_string())
    };
    // The group's child coordinate space
    let grp = a[g..].find("</wpg:grpSpPr>").map(|e| &a[g..g + e]).unwrap_or(&a[g..]);
    let ch_off = tag(grp, "<a:chOff ");
    let ch_ext = tag(grp, "<a:chExt ").or_else(|| tag(grp, "<a:ext "));
    let (ox, oy) = ch_off
        .as_deref()
        .map(|t| (emu(t, "x").unwrap_or(0.0), emu(t, "y").unwrap_or(0.0)))
        .unwrap_or((0.0, 0.0));
    let (Some(cw), Some(ch)) = (
        ch_ext.as_deref().and_then(|t| emu(t, "cx")).filter(|v| *v > 0.0),
        ch_ext.as_deref().and_then(|t| emu(t, "cy")).filter(|v| *v > 0.0),
    ) else {
        return vec![base];
    };
    let mut out = Vec::new();
    let mut at = g;
    while let Some(i) = a[at..].find("<wps:wsp>") {
        let s = at + i;
        let Some(e) = a[s..].find("</wps:wsp>") else { break };
        let e = s + e + "</wps:wsp>".len();
        let child = &a[s..e];
        at = e;
        let Some(look) = shape_look(child, palette, lines) else { continue };
        let xfrm = child.find("<a:xfrm").map(|i| &child[i..]).unwrap_or("");
        let off = tag(xfrm, "<a:off ");
        let ext = tag(xfrm, "<a:ext ");
        let (x, y) = off
            .as_deref()
            .map(|t| (emu(t, "x").unwrap_or(0.0), emu(t, "y").unwrap_or(0.0)))
            .unwrap_or((0.0, 0.0));
        let (w, h) = ext
            .as_deref()
            .map(|t| (emu(t, "cx").unwrap_or(0.0), emu(t, "cy").unwrap_or(0.0)))
            .unwrap_or((0.0, 0.0));
        let txbx = box_content_of(child, &look);
        out.push(ForeignShape {
            x_mm: base.x_mm,
            y_mm: base.y_mm,
            w_mm: w / cw * base.w_mm,
            h_mm: h / ch * base.h_mm,
            h_from: base.h_from.clone(),
            v_from: base.v_from.clone(),
            h_align: base.h_align.clone(),
            v_align: base.v_align.clone(),
            w_pct: None,
            h_pct: None,
            x_pct: base.x_pct,
            y_pct: base.y_pct,
            look,
            dx_mm: (x - ox) / cw * base.w_mm,
            dy_mm: (y - oy) / ch * base.h_mm,
            font_ref: font_ref_colour(child, palette),
            txbx,
        });
    }
    if out.is_empty() { vec![base] } else { out }
}

/// The width and the height of an anchor given as a share of the page or
/// the margins (`wp14:sizeRelH` / `wp14:sizeRelV`): the frame it is a share
/// of, and the share (1.0 = 100%). `None` when the size is `wp:extent`.
pub fn size_shares(a: &str) -> (Option<(String, f32)>, Option<(String, f32)>) {
    let pct = |tag: &str, key: &str| -> Option<(String, f32)> {
        let i = a.find(tag)?;
        let owari = a[i..].find('>').map(|e| i + e).unwrap_or(a.len());
        let from = a[i..owari]
            .find("relativeFrom=\"")
            .and_then(|j| {
                let s2 = i + j + 14;
                a[s2..].find('"').map(|e| a[s2..s2 + e].to_string())
            })?;
        let k = a[owari..].find(key)? + owari + key.len();
        let e = a[k..].find('<')? + k;
        // In thousandths of a percent
        a[k..e].trim().parse::<f32>().ok().map(|v| (from, v / 100000.0))
    };
    // 0% means the size is not a share (2026-09-09). Word writes
    // `<wp14:pctWidth>0</wp14:pctWidth>` on shapes that do not use a share
    // too. Taking 0 as the size made a box with no width, and the title of
    // a text box broke after every letter (the Gifu Labour Bureau's form
    // for appointing a fair-hiring promoter)
    (
        pct("<wp14:sizeRelH", "<wp14:pctWidth>").filter(|(_, v)| *v > 0.0),
        pct("<wp14:sizeRelV", "<wp14:pctHeight>").filter(|(_, v)| *v > 0.0),
    )
}

/// `<wp:extent cx="…" cy="…"/>` を mm で
fn shape_size(a: &str) -> Option<(f32, f32)> {
    let i = a.find("<wp:extent cx=\"")? + 15;
    let xe = a[i..].find('"')? + i;
    let cx: f32 = a[i..xe].parse().ok()?;
    let j = a[xe..].find("cy=\"")? + xe + 4;
    let ye = a[j..].find('"')? + j;
    let cy: f32 = a[j..ye].parse().ok()?;
    Some((cx / 36000.0, cy / 36000.0))
}

/// EMU の値を mm で拾う
fn mm_of(a: &str, pat: &str) -> Option<f32> {
    let i = a.find(pat)? + pat.len();
    let e = a[i..].find('<')? + i;
    a[i..e].parse::<f32>().ok().map(|v| v / 36000.0)
}

/// **Does this shape fill itself with a picture?** (`a:blipFill` inside the
/// shape's own `wps:spPr`, ECMA-376 20.1.8.14.)
///
/// A `pic:pic` carries its picture in `pic:blipFill`, which is the picture
/// itself and not a shape fill, so only the `spPr` of a `wps:wsp` counts
/// here.
pub fn shape_has_picture_fill(a: &str) -> bool {
    let Some(i) = a.find("<wps:spPr").or_else(|| a.find("<a:spPr")) else { return false };
    let e = a[i..]
        .find("</wps:spPr>")
        .or_else(|| a[i..].find("</a:spPr>"))
        .map(|x| i + x)
        .unwrap_or(a.len());
    a[i..e].contains("<a:blipFill")
}

/// 図形の見た目(形・塗り・線・回転・不透明度・影・中の文字)
fn shape_look(a: &str, palette: &[String], lines: &[f32]) -> Option<book::SheetShape> {
    let mut sp = book::SheetShape { alpha: 1.0, line_w: 1.5, ..Default::default() };
    // 形。prstGeom の名前、無ければ点で作る形
    sp.kind = match a.find("<a:prstGeom prst=\"") {
        Some(i) => {
            let s2 = i + 18;
            let e = a[s2..].find('"')? + s2;
            a[s2..e].to_string()
        }
        None if a.contains("<a:custGeom") => "path".into(),
        None => return None,
    };
    if sp.kind == "path" {
        sp.points = free_form_points(a);
    }
    // 調整値(prstGeom の avLst)。大かっこの曲がりなど、形のつまみ。
    // custGeom の gdLst と混ざらないよう、avLst の中だけを見る
    if sp.kind != "path" {
        if let Some(i) = a.find("<a:avLst>") {
            let end = a[i..].find("</a:avLst>").map(|e| i + e).unwrap_or(a.len());
            let mut at = i;
            while let Some(j) = a[at..end].find("<a:gd name=\"") {
                let s2 = at + j + 12;
                let Some(ne) = a[s2..end].find('"').map(|e| s2 + e) else { break };
                let name = a[s2..ne].to_string();
                if let Some(k) = a[ne..end].find("fmla=\"val ") {
                    let vs = ne + k + 10;
                    if let Some(ve) = a[vs..end].find('"').map(|e| vs + e) {
                        if let Ok(v) = a[vs..ve].trim().parse::<f32>() {
                            sp.adj.push((name, v));
                        }
                    }
                }
                at = ne;
            }
        }
    }
    // 塗りと線の色。**この図形の中の最初の物だけ**を見ます。
    //
    // 色は `srgbClr` で直に書いてあるとは限りません。テーマの名前
    // (`schemeClr`)と濃さの修飾(`lumMod` など)で書いてある方が普通です。
    // 解くのは [`crate::theme::dml_iro`] で、文書のテーマの配色を渡します
    let iro = |from: &str| -> Option<String> {
        let i = a.find(from)? + from.len();
        // その欄の終わりまで(影の色を線の色と読まないため)
        let owari = a[i..]
            .find(if from.starts_with("<a:ln") { "</a:ln>" } else { "</a:solidFill>" })
            .map(|e| i + e + 7)
            .unwrap_or(a.len());
        crate::theme::dml_iro(&a[i..owari], palette)
    };
    // **塗らないと言っている図形は塗りません**(`<a:noFill/>`)。
    //
    // 空要素は `<a:noFill />` と間を空けて書かれることもあります。片方しか
    // 見ていなかったので、内閣府の様式(document_4.docx)の枠が塗り潰され、
    // 紙が1枚まるごと濃い青になっていました(2026-09-03)。
    //
    // `<a:ln>` の中の色は**線の色**です。塗りとして読むと、線だけの図形が
    // その色で塗り潰されます
    let nofill = a.find("<a:noFill/>").or_else(|| a.find("<a:noFill />"));
    let ln_at = a.find("<a:ln ").or_else(|| a.find("<a:ln>"));
    let nuru = match (nofill, ln_at) {
        // 線より前の `noFill` は塗りの指定です
        (Some(i), Some(j)) => i > j,
        (Some(_), None) => false,
        (None, _) => true,
    };
    sp.fill = match (nuru, a.find("<a:solidFill>"), ln_at) {
        (false, _, _) => None,
        (true, Some(i), Some(j)) if i > j => None,
        (true, Some(_), _) => iro("<a:solidFill>"),
        (true, None, _) => None,
    };
    // `<a:ln>` may carry no attribute at all (a line of the theme's width).
    // Looking only for `<a:ln ` missed the white edge Word draws round the
    // plaques of the ticket template, and the theme's line came instead
    // (2026-09-20)
    sp.line = iro("<a:ln ").or_else(|| iro("<a:ln>"));
    // **図形が自分で言わないときは、スタイルの参照を見ます**(2026-09-03)。
    //
    // `<wps:style>` の `<a:fillRef>` と `<a:lnRef>` は、テーマの書式の
    // 並び(`a:fmtScheme`)の何番目かと、そこに差し込む色を持ちます。
    // `idx="0"` は「無し」です。
    //
    // **うちは色だけを取ります。** 模型が持てるのは単色1つなので、
    // テーマの並びがグラデーションでも、その参照色で塗ります。
    // 明に `<a:noFill/>` と言っている図形は上で None になっていて、
    // ここには来ません(規格でも `spPr` の指定がスタイルより強い)
    let sanshou = |tag: &str| -> Option<String> {
        let i = a.find(tag)?;
        let atama = a[i..].find('>').map(|e| i + e)?;
        // idx="0" は「書式なし」
        let idx = a[i..atama].find("idx=\"").and_then(|j| {
            let s2 = i + j + 5;
            a[s2..].find('"').map(|e| a[s2..s2 + e].to_string())
        });
        if idx.as_deref() == Some("0") {
            return None;
        }
        let tojime = format!("</{}>", tag[1..].trim_end_matches(' '));
        let sue = a[atama..].find(&tojime).map(|e| atama + e).unwrap_or(a.len());
        crate::theme::dml_iro(&a[atama..sue], palette)
    };
    // **A picture fill is a fill.** `a:blipFill` is one of the fill choices
    // of a shape's `a:spPr` (ECMA-376 20.1.8.14), so the style's
    // `a:fillRef` (20.1.4.1.24) must not colour the shape on top of it.
    // Word's restaurant brochure fills a whole panel with a photo this way,
    // and the accent colour behind `a:fillRef idx="1"` painted a third of
    // the page orange (2026-09-21)
    // A gradient fill is a fill too (20.1.8.33). `fill` gets one colour
    // for anything that does not draw the gradient
    if sp.fill.is_none() && nuru {
        if let Some(g) = gradient_fill(a, palette) {
            sp.fill = gradient_colour(&g);
            sp.fill_grad = Some(g);
        }
    }
    if sp.fill.is_none() && nuru && !shape_has_picture_fill(a) {
        sp.fill = sanshou("<a:fillRef ");
    }
    // `<a:ln><a:noFill/></a:ln>` says no outline at all; the style's
    // `a:lnRef` must not bring one back (the band of Word's resume
    // template got a dark edge that way, 2026-09-19)
    let ln_nashi = ln_at
        .map(|i| {
            let e = a[i..].find("</a:ln>").map(|e| i + e).unwrap_or(a.len());
            a[i..e].contains("<a:noFill")
        })
        .unwrap_or(false);
    if ln_nashi {
        sp.line = None;
    } else {
        if sp.line.is_none() {
            sp.line = sanshou("<a:lnRef ");
        }
        // **The width comes from the theme entry the reference names**
        // (`a:lnRef idx` into `a:lnStyleLst`, counting from 1; ECMA-376
        // 20.1.4.1.20). Word's business report 4e493df5 names `idx="2"`,
        // whose entry says `w="12700"`, and Word strokes its full-page
        // rectangle with 1pt where we drew the model's 1.5pt default
        // (2026-09-21). It does so too when `a:ln` gives only the colour:
        // the fold lines of Word's engagement card say `a:solidFill` and no
        // `w`, name `idx="1"` (0.5pt), and were drawn 1.5pt (2026-10-16)
        if sp.line.is_some() && !a.contains("<a:ln w=\"") {
            let idx = a
                .find("<a:lnRef ")
                .and_then(|i| a[i..].find('>').map(|e| (i, i + e)))
                .and_then(|(i, e)| a[i..e].find("idx=\"").map(|j| (i + j + 5, e)))
                .and_then(|(v, e)| a[v..e].find('"').and_then(|x| a[v..v + x].parse::<usize>().ok()));
            if let Some(w) = idx.filter(|n| *n >= 1).and_then(|n| lines.get(n - 1)) {
                if *w > 0.0 {
                    sp.line_w = *w;
                }
            }
        }
    }
    // **線の種類**(`<a:prstDash val="dash"/>`)。無ければ実線
    if let Some(i) = a.find("<a:prstDash val=\"") {
        let s2 = i + 17;
        if let Some(e) = a[s2..].find('"') {
            let v = &a[s2..s2 + e];
            if v != "solid" && !v.is_empty() {
                sp.dash = Some(v.to_string());
            }
        }
    }
    if let Some(i) = a.find("<a:ln w=\"") {
        let s2 = i + 9;
        if let Some(e) = a[s2..].find('"') {
            if let Ok(w) = a[s2..s2 + e].parse::<f32>() {
                sp.line_w = w / 12_700.0;
            }
        }
    }
    // 不透明度・回転・反転・影
    // The opacity of the shape is the one of its fill (`a:alpha` in the fill's
    // colour); a gradient states its own per stop (`Gradient::alphas`), so the
    // alpha of a stop must not become the shape's. A shape with no fill takes
    // the one of its line
    {
        let fill_end = ln_at.unwrap_or(a.len());
        let from_fill = if sp.fill_grad.is_some() {
            None
        } else if nuru {
            a[..fill_end].find("<a:solidFill>").and_then(|i| a[i..fill_end].find("<a:alpha val=\"").map(|j| i + j))
        } else {
            None
        };
        // The outline's own opacity: only inside `<a:ln>`, and not in its `a:extLst`
        // (`a14:hiddenLine` is a fallback for consumers that lack the property).
        let ln_end = ln_at.map(|i| {
            let e = a[i..].find("</a:ln>").map(|e| i + e).unwrap_or(a.len());
            a[i..e].find("<a:extLst").map(|x| i + x).unwrap_or(e)
        });
        let from_ln = ln_at.zip(ln_end).and_then(|(i, e)| a[i..e].find("<a:alpha val=\"").map(|j| i + j));
        sp.line_alpha = Some(if ln_nashi {
            1.0
        } else {
            from_ln
                .and_then(|i| {
                    let s2 = i + 14;
                    a[s2..].find('"').and_then(|e| a[s2..s2 + e].parse::<f32>().ok())
                })
                .map_or(1.0, |v| (v / 100_000.0).clamp(0.0, 1.0))
        });
        let from_line = if sp.fill.is_none() && !ln_nashi { from_ln } else { None };
        if let Some(i) = from_fill.or(from_line) {
            let s2 = i + 14;
            if let Some(e) = a[s2..].find('"') {
                if let Ok(v) = a[s2..s2 + e].parse::<f32>() {
                    sp.alpha = (v / 100_000.0).clamp(0.0, 1.0);
                }
            }
        }
    }
    if let Some(i) = a.find("<a:xfrm rot=\"") {
        let s2 = i + 13;
        if let Some(e) = a[s2..].find('"') {
            if let Ok(v) = a[s2..s2 + e].parse::<f32>() {
                sp.rot = v / 60_000.0;
            }
        }
    }
    sp.flip_h = a.contains("flipH=\"1\"");
    sp.flip_v = a.contains("flipV=\"1\"");
    sp.shadow = a.contains("<a:outerShdw");
    // 図形の中の文字
    // **`<w:txbxContent>` の**後ろから**探します。** そのタグ自身が
    // `<w:t` で始まるので、頭から探すと自分に当たり、タグごと字として
    // 拾います(2026-08-29 に往復させて気づきました — 「往復」ではなく
    // `<w:p><w:r><w:t …>往復` が入りました)
    if let Some(i) = a.find("<w:txbxContent>").map(|i| i + "<w:txbxContent>".len()) {
        let owari = a[i..].find("</w:txbxContent>").map(|e| i + e).unwrap_or(a.len());
        let naka = &a[i..owari];
        let t = txbx_text(naka);
        // The paragraphs with their runs, when they spell the same text (21.1.2.2.6; 17.3.1.22,
        // 17.3.2.25). Each run then carries its own look and the look of the whole is left to the
        // paragraph style
        let paras = txbx_paras(naka, &t);
        let rich = paras.is_some();
        if !t.is_empty() {
            sp.text = Some(t);
        }
        if let Some(p) = paras {
            sp.set_paras(p);
        }
        // **箱の中の書き方も読みます**(2026-09-01 発注者)。前は字だけを
        // 拾って `w:rPr` と `w:pPr` を捨てていたので、内閣府の調査票の
        // 担当欄が 9pt の決め打ちで組まれ、行も詰まっていました。
        //
        // 字の大きさは最初の `w:sz`(1/2 pt)。言っていなければ `None` の
        // ままで、描く側が文書の既定を当てます
        if let Some(pt) = hiroi(naka, "<w:sz w:val=\"").filter(|_| !rich) {
            sp.text_fmt.size_pt = Some(pt / 2.0);
        }
        // **太字と字の色**(`w:b` と `w:color`)。読まないと、箱の中の字が
        // いつも黒の細字で出ます。Word の入場券の型紙の箱は `Date` を
        // 名乗り、そのスタイルが太字と橙を言っています(2026-09-20)
        if !rich && (naka.contains("<w:b/>") || naka.contains("<w:b ")) {
            sp.text_fmt.bold = true;
        }
        if let Some(i) = naka.find("<w:color ").filter(|_| !rich) {
            let e = naka[i..].find('>').map(|e| i + e).unwrap_or(naka.len());
            let v = attr_str(&naka[i..e], "w:val");
            if v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()) {
                sp.text_fmt.color = Some(v);
            }
        }
        // A colour in DrawingML form (`jo:iro`, made for a SmartArt's text): the theme decides it
        if sp.text_fmt.color.is_none() {
            if let Some(i) = naka.find("<jo:iro>") {
                let e = naka[i..].find("</jo:iro>").map_or(naka.len(), |e| i + e);
                sp.text_fmt.color = crate::theme::dml_iro(&naka[i + 8..e], palette);
            }
        }
        // 段落の揃え(`w:jc`)。図形の `a:pPr@algn` と同じ働きです
        if let Some(i) = naka.find("<w:jc ").filter(|_| !rich) {
            let e = naka[i..].find('>').map(|e| i + e).unwrap_or(naka.len());
            sp.text_fmt.align = match attr_str(&naka[i..e], "w:val").as_str() {
                "center" => book::HAlign::Center,
                "right" | "end" => book::HAlign::Right,
                "both" => book::HAlign::Justify,
                "distribute" => book::HAlign::Distribute,
                _ => sp.text_fmt.align,
            };
        }
        // 書体の名前。行送りとベースラインの位置がこれで決まります
        if let Some(i) = naka.find("<w:rFonts ").filter(|_| !rich) {
            let e = naka[i..].find('>').map(|e| i + e).unwrap_or(naka.len());
            for k in ["w:eastAsia", "w:ascii"] {
                let v = attr_str(&naka[i..e], k);
                if !v.is_empty() {
                    sp.text_fmt.font = Some(v);
                    break;
                }
            }
        }
        // **箱の内側の余白**(`<wps:bodyPr lIns rIns tIns bIns>`。EMU)。読まないと
        // どの箱も既定(左右 0.1 インチ)になり、岐阜の掲示は Word が左端から 15.2pt に
        // 置く字を 7.2pt に置いていた(2026-09-09、Opus Mac の切り分け)
        if let Some(i) = a.find("<wps:bodyPr") {
            let e = a[i..].find('>').map(|e| i + e).unwrap_or(a.len());
            let tag = &a[i..e];
            let emu = |k: &str, kitei: f32| -> f32 {
                attr_str(tag, k).parse::<f32>().map(|v| v / 36000.0).unwrap_or(kitei)
            };
            let (l0, r0, t0, b0) = sp.text_fmt.ins_mm;
            sp.text_fmt.ins_mm = (emu("lIns", l0), emu("rIns", r0), emu("tIns", t0), emu("bIns", b0));
            // Vertical anchoring (ECMA-376 21.1.2.1.1 bodyPr/@anchor, ST_TextAnchoringType
            // 20.1.10.60): t (default), ctr, b. just and dist spread the lines over the
            // height, which is not drawn; they stay at the top.
            sp.text_fmt.anchor = match attr_str(tag, "anchor").as_str() {
                "ctr" => book::TextAnchor::Middle,
                "b" => book::TextAnchor::Bottom,
                _ => book::TextAnchor::Top,
            };
            // Text direction (ECMA-376 20.1.10.83 ST_TextVerticalType): `eaVert` keeps East
            // Asian characters upright in columns from right to left. Other vertical values are
            // not read here (the DrawingML reader handles `vert` on its own).
            if attr_str(tag, "vert") == "eaVert" {
                sp.text_fmt.upright = true;
            }
        }
        // 行の高さは最初の `w:spacing`。`exact` と `atLeast` は twip の
        // 高さそのものです(`auto` は倍率なので、ここでは見ません)
        // Character spacing is the first `w:spacing` that has a `w:val` (run properties)
        for (j, _) in naka.match_indices("<w:spacing ") {
            let e = naka[j..].find('>').map(|e| j + e).unwrap_or(naka.len());
            if let Ok(v) = attr_str(&naka[j..e], "w:val").parse::<f32>() {
                sp.text_fmt.char_pt = v / 20.0;
                break;
            }
        }
        if let Some(j) = naka.find("<w:spacing ") {
            let e = naka[j..].find('>').map(|e| j + e).unwrap_or(naka.len());
            let tag = &naka[j..e];
            let rule = attr_str(tag, "w:lineRule");
            if matches!(rule.as_str(), "exact" | "atLeast") {
                if let Some(v) = attr_str(tag, "w:line").parse::<f32>().ok().filter(|v| *v > 0.0) {
                    sp.text_fmt.line_pt = Some(v / 20.0);
                }
            }
        }
    }
    Some(sp)
}

/// The gradient fill of a shape's own `spPr` (`a:gradFill`, ECMA-376
/// 20.1.8.33): the stops in place order, and the angle of a linear one
/// (`a:lin ang`, 60000ths of a degree, 20.1.8.41). A gradient that follows
/// the shape (`a:path`, 20.1.8.46) keeps its kind in `path`.
pub fn gradient_fill(a: &str, palette: &[String]) -> Option<book::Gradient> {
    let from = a.find("<wps:spPr").or_else(|| a.find("<a:spPr"))?;
    let to = a[from..]
        .find("</wps:spPr>")
        .or_else(|| a[from..].find("</a:spPr>"))
        .map(|e| from + e)
        .unwrap_or(a.len());
    let pr = &a[from..to];
    let g = pr.find("<a:gradFill")?;
    // A gradient inside the outline is the line's, not the fill's
    if let Some(ln) = pr.find("<a:ln ").or_else(|| pr.find("<a:ln>")) {
        if ln < g {
            return None;
        }
    }
    let end = pr[g..].find("</a:gradFill>").map(|e| g + e)?;
    let body = &pr[g..end];
    let mut stops: Vec<(u32, String, u32)> = Vec::new();
    let mut at = 0;
    while let Some(i) = body[at..].find("<a:gs ") {
        let s = at + i;
        let e = body[s..].find("</a:gs>").map(|e| s + e).unwrap_or(body.len());
        let head = &body[s..body[s..].find('>').map(|x| s + x).unwrap_or(e)];
        let pos = attr_str(head, "pos").parse::<u32>().unwrap_or(0) / 100;
        if let Some(c) = crate::theme::dml_iro(&body[s..e], palette) {
            // `a:alpha` of the stop's colour (20.1.2.3.1): 100000 is opaque
            let alpha = body[s..e]
                .find("<a:alpha ")
                .and_then(|k| attr_str(&body[s + k..], "val").parse::<u32>().ok())
                .map_or(100_000, |v| v.min(100_000));
            stops.push((pos.min(1000), c, alpha));
        }
        at = e;
    }
    if stops.is_empty() {
        return None;
    }
    stops.sort_by_key(|(p, ..)| *p);
    // Only a gradient with a transparent stop carries the opacities
    let alphas: Vec<u32> = if stops.iter().any(|s| s.2 != 100_000) { stops.iter().map(|s| s.2).collect() } else { Vec::new() };
    let stops: Vec<(u32, String)> = stops.into_iter().map(|(p, c, _)| (p, c)).collect();
    let degree_c = body
        .find("<a:lin ")
        .map(|i| attr_str(&body[i..], "ang").parse::<i32>().unwrap_or(0) / 600)
        .unwrap_or(0);
    // `odf` is ours: an odt gradient style that DrawingML has no name for (`radial`, `square`)
    // keeps it, so that it is drawn the way LibreOffice draws it
    let path = body.find("<a:path ").map(|i| {
        let odf = attr_str(&body[i..], "odf");
        if odf.is_empty() { attr_str(&body[i..], "path") } else { odf }
    });
    // The point the gradient starts at: the middle of `a:fillToRect` (20.1.8.30; `l`, `t`, `r`
    // and `b` are the insets from the sides, in 100000ths)
    let center = body.find("<a:fillToRect").map(|i| {
        let head = &body[i..body[i..].find('>').map_or(body.len(), |e| i + e)];
        let v = |k: &str| attr_str(head, k).parse::<i64>().unwrap_or(0);
        let (l, t, r, b) = (v("l"), v("t"), v("r"), v("b"));
        let pm = |a: i64, c: i64| (((100_000 + a - c) / 2 / 100).clamp(0, 1000)) as u32;
        (pm(l, r), pm(t, b))
    });
    let center = center.filter(|c| path.is_some() && *c != (500, 500));
    Some(book::Gradient { degree_c, stops, path, alphas, center })
}

/// The gradient fill of a shape as DrawingML (`a:gradFill`, ECMA-376 20.1.8.33): the stops
/// (`a:gsLst`, 20.1.8.37, positions in 1000ths of a percent) and then either the angle of a
/// linear gradient (`a:lin`, 20.1.8.41, 60000ths of a degree) or the kind of a gradient that
/// follows the shape (`a:path`, 20.1.8.46, centred by `a:fillToRect`). `alpha` is the
/// transparency element of every stop colour.
fn gradient_fill_xml(g: &book::Gradient, alpha: &str) -> String {
    let mut s = String::from(r#"<a:gradFill rotWithShape="1"><a:gsLst>"#);
    for (k, (pos, c)) in g.stops.iter().enumerate() {
        // A stop that states its own opacity keeps it; the others take the shape's
        let own = g.alphas.get(k).filter(|a| **a != 100_000).map(|a| format!(r#"<a:alpha val="{a}"/>"#));
        s.push_str(&format!(
            r#"<a:gs pos="{}"><a:srgbClr val="{}">{}</a:srgbClr></a:gs>"#,
            (*pos).min(1000) * 100,
            c.trim_start_matches('#'),
            own.as_deref().unwrap_or(alpha)
        ));
    }
    s.push_str("</a:gsLst>");
    match &g.path {
        Some(p) => {
            // DrawingML knows `shape`, `circle` and `rect`; the odt's `radial` and `square` are
            // a circle and a rectangle of it
            let kind = match p.as_str() {
                "radial" => "circle",
                "square" => "rect",
                other => other,
            };
            let (cx, cy) = g.center.unwrap_or((500, 500));
            let (cx, cy) = ((cx.min(1000) * 100) as i64, (cy.min(1000) * 100) as i64);
            s.push_str(&format!(
                r#"<a:path path="{}"><a:fillToRect l="{cx}" t="{cy}" r="{}" b="{}"/></a:path>"#,
                esc(kind),
                100_000 - cx,
                100_000 - cy
            ))
        }
        None => s.push_str(&format!(r#"<a:lin ang="{}" scaled="0"/>"#, (g.degree_c.rem_euclid(36000) as i64) * 600)),
    }
    s.push_str("</a:gradFill>");
    s
}

/// One colour for a gradient: the first two stops mixed half and half, as
/// for a cell's gradient (`paper::grid::gradation_iro`)
fn gradient_colour(g: &book::Gradient) -> Option<String> {
    let rgb = |c: &str| u32::from_str_radix(c, 16).ok();
    let a = rgb(&g.stops.first()?.1)?;
    let Some(b) = g.stops.get(1).and_then(|(_, c)| rgb(c)) else {
        return Some(format!("{a:06X}"));
    };
    let mix = |sh: u32| (((a >> sh) & 0xFF) + ((b >> sh) & 0xFF)) / 2;
    Some(format!("{:02X}{:02X}{:02X}", mix(16), mix(8), mix(0)))
}

/// The points of a free-form shape (`a:custGeom`, ECMA-376 20.1.9.8), as
/// fractions of each path's own `w` x `h` (20.1.9.15).
///
/// Reads `moveTo`, `lnTo`, `cubicBezTo`, `quadBezTo` (turned into the same
/// cubic curve) and `close` (a line back to the start of the outline). A
/// path that uses `arcTo` or a guide name instead of a number gives no
/// points, so the shape is not drawn rather than drawn in a wrong form.
fn free_form_points(a: &str) -> Vec<book::PathPoint> {
    #[derive(PartialEq)]
    enum Step { Move, Line, Cubic, Quad }
    let Some(from) = a.find("<a:pathLst") else { return Vec::new() };
    let to = a[from..].find("</a:pathLst>").map(|e| from + e).unwrap_or(a.len());
    // A path without w/h uses the shape's own size in EMU
    let ext = a
        .find("<a:ext cx=")
        .or_else(|| a.find("<wp:extent cx="))
        .map(|i| &a[i..])
        .unwrap_or("");
    let ext_w = attr_str(ext, "cx").parse::<f32>().unwrap_or(1.0);
    let ext_h = attr_str(ext, "cy").parse::<f32>().unwrap_or(1.0);
    let mut pts: Vec<book::PathPoint> = Vec::new();
    let (mut w, mut h) = (ext_w, ext_h);
    let mut step = Step::Move;
    let mut new_outline = false;
    let mut outline_at = 0usize;
    let mut held: Vec<(f32, f32)> = Vec::new();
    let mut at = from;
    while let Some(i) = a[at..to].find('<') {
        let s = at + i;
        let e = a[s..to].find('>').map(|e| s + e + 1).unwrap_or(to);
        let tag = &a[s..e];
        at = e;
        let name = tag[1..].split([' ', '/', '>']).next().unwrap_or("");
        match name {
            "a:path" => {
                let pw = attr_str(tag, "w").parse::<f32>().unwrap_or(0.0);
                let ph = attr_str(tag, "h").parse::<f32>().unwrap_or(0.0);
                w = if pw > 0.0 { pw } else { ext_w };
                h = if ph > 0.0 { ph } else { ext_h };
                new_outline = true;
            }
            "a:moveTo" => {
                step = Step::Move;
                new_outline = true;
            }
            "a:lnTo" => step = Step::Line,
            "a:cubicBezTo" => {
                step = Step::Cubic;
                held.clear();
            }
            "a:quadBezTo" => {
                step = Step::Quad;
                held.clear();
            }
            "a:arcTo" => return Vec::new(),
            "a:close" => {
                if let (Some(first), Some(last)) = (pts.get(outline_at), pts.last()) {
                    if first.at != last.at {
                        let back = first.at;
                        pts.push(book::PathPoint::at(back.0, back.1));
                    }
                }
            }
            "a:pt" => {
                let (Ok(x), Ok(y)) =
                    (attr_str(tag, "x").parse::<f32>(), attr_str(tag, "y").parse::<f32>())
                else {
                    return Vec::new();
                };
                let p = (x / w.max(1.0), y / h.max(1.0));
                match step {
                    Step::Move | Step::Line => {
                        if std::mem::take(&mut new_outline) {
                            outline_at = pts.len();
                            let mut q = book::PathPoint::at(p.0, p.1);
                            q.start = !pts.is_empty();
                            pts.push(q);
                        } else {
                            pts.push(book::PathPoint::at(p.0, p.1));
                        }
                    }
                    Step::Cubic => {
                        held.push(p);
                        if held.len() == 3 {
                            if let Some(prev) = pts.last_mut() {
                                prev.c_out = Some(held[0]);
                            }
                            pts.push(book::PathPoint {
                                at: held[2],
                                start: false,
                                c_in: Some(held[1]),
                                c_out: None,
                            });
                            held.clear();
                        }
                    }
                    Step::Quad => {
                        held.push(p);
                        if held.len() == 2 {
                            let Some(prev) = pts.last_mut() else { return Vec::new() };
                            let (s0, q, e0) = (prev.at, held[0], held[1]);
                            prev.c_out = Some((
                                s0.0 + (q.0 - s0.0) * 2.0 / 3.0,
                                s0.1 + (q.1 - s0.1) * 2.0 / 3.0,
                            ));
                            pts.push(book::PathPoint {
                                at: e0,
                                start: false,
                                c_in: Some((
                                    e0.0 + (q.0 - e0.0) * 2.0 / 3.0,
                                    e0.1 + (q.1 - e0.1) * 2.0 / 3.0,
                                )),
                                c_out: None,
                            });
                            held.clear();
                        }
                    }
                }
            }
            _ => {}
        }
    }
    pts
}

/// タグの属性を字で。無ければ空。
/// The value of `key="…"` in a tag, when the tag has it
fn attr_str_opt(tag: &str, key: &str) -> Option<String> {
    let pat = format!(" {key}=\"");
    let i = tag.find(&pat)? + pat.len();
    let e = tag[i..].find('"')? + i;
    Some(tag[i..e].to_string())
}

fn attr_str(tag: &str, key: &str) -> String {
    let pat = format!("{key}=\"");
    match tag.find(&pat) {
        Some(i) => {
            let s = i + pat.len();
            tag[s..].find('"').map(|e| unesc(&tag[s..s + e])).unwrap_or_default()
        }
        None => String::new(),
    }
}

/// `<w:sz w:val="22"/>` のような、数を1つ拾う。無ければ `None`
fn hiroi(naka: &str, pat: &str) -> Option<f32> {
    let i = naka.find(pat)? + pat.len();
    let e = naka[i..].find('"')? + i;
    naka[i..e].parse().ok()
}

/// The paragraphs of a text box with their runs: one `ShapePara` for each paragraph that has text,
/// with `w:jc` (17.3.1.13) and, for each `w:r` (17.3.2.25), `w:b`, `w:i`, `w:strike`, `w:u`,
/// `w:color`, `w:sz` and `w:rFonts` (17.3.2.1 ... 17.3.2.26) it names. `None` when the text
/// holds fields or anything else the runs cannot spell, or the paragraphs do not spell `want`
fn txbx_paras(naka: &str, want: &str) -> Option<Vec<book::ShapePara>> {
    if want.is_empty() || naka.contains("<w:fld") || naka.contains("<w:instrText") || naka.contains("<w:br") || naka.contains("<w:tab/>") {
        return None;
    }
    let on = |rpr: &str, tag: &str| -> Option<bool> {
        let i = rpr.find(&format!("<w:{tag}"))?;
        let k = i + 3 + tag.len();
        if !matches!(rpr[k..].chars().next(), Some('/') | Some(' ') | Some('>')) {
            return None;
        }
        let e = rpr[i..].find('>')? + i;
        let v = attr_str(&rpr[i..e], "w:val");
        Some(!matches!(v.as_str(), "0" | "false" | "off" | "none"))
    };
    let mut out: Vec<book::ShapePara> = Vec::new();
    for p in naka.split("</w:p>") {
        let mut para = book::ShapePara::default();
        if let Some(i) = p.find("<w:jc ") {
            let e = p[i..].find('>').map_or(p.len(), |e| i + e);
            para.align = match attr_str(&p[i..e], "w:val").as_str() {
                "center" => Some(book::HAlign::Center),
                "right" | "end" => Some(book::HAlign::Right),
                "both" => Some(book::HAlign::Justify),
                "distribute" => Some(book::HAlign::Distribute),
                _ => None,
            };
        }
        let mut at = 0;
        while let Some(i) = p[at..].find("<w:r").map(|i| i + at) {
            if !matches!(p[i + 4..].chars().next(), Some('>') | Some(' ')) {
                at = i + 4;
                continue;
            }
            let end = p[i..].find("</w:r>").map_or(p.len(), |e| i + e);
            let run = &p[i..end];
            at = end;
            let mut text = String::new();
            let mut k = 0;
            while let Some(t) = run[k..].find("<w:t").map(|t| t + k) {
                if !matches!(run[t + 4..].chars().next(), Some('>') | Some(' ')) {
                    k = t + 4;
                    continue;
                }
                let Some(s0) = run[t..].find('>').map(|s| s + t + 1) else { break };
                let Some(e0) = run[s0..].find("</w:t>").map(|e| e + s0) else { break };
                text.push_str(&unesc(&run[s0..e0]));
                k = e0 + 6;
            }
            if text.is_empty() {
                continue;
            }
            let rpr = match (run.find("<w:rPr>"), run.find("</w:rPr>")) {
                (Some(a), Some(b)) if a < b => &run[a..b],
                _ => "",
            };
            let mut r = book::RichRun { text, ..Default::default() };
            r.bold = on(rpr, "b");
            r.italic = on(rpr, "i");
            r.strike = on(rpr, "strike");
            r.underline = on(rpr, "u");
            if let Some(i) = rpr.find("<w:color ") {
                let e = rpr[i..].find('>').map_or(rpr.len(), |e| i + e);
                let v = attr_str(&rpr[i..e], "w:val");
                if v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit()) {
                    r.color = Some(v);
                }
            }
            if let Some(pt) = hiroi(rpr, "<w:sz w:val=\"") {
                r.size_pt = Some(pt / 2.0);
            }
            if let Some(i) = rpr.find("<w:rFonts ") {
                let e = rpr[i..].find('>').map_or(rpr.len(), |e| i + e);
                r.font = ["w:ascii", "w:eastAsia"].iter().map(|k| attr_str(&rpr[i..e], k)).find(|v| !v.is_empty());
            }
            // `w:vertAlign` (17.3.2.42): superscript and subscript
            if let Some(i) = rpr.find("<w:vertAlign ") {
                let e = rpr[i..].find('>').map_or(rpr.len(), |e| i + e);
                r.vert = match attr_str(&rpr[i..e], "w:val").as_str() {
                    "superscript" => Some(book::RunPosition::Superscript),
                    "subscript" => Some(book::RunPosition::Subscript),
                    _ => None,
                };
            }
            para.runs.push(r);
        }
        if !para.runs.is_empty() {
            out.push(para);
        }
    }
    // A box whose runs and paragraphs all look alike keeps the look in the shape's own format
    let first = out.first().and_then(|p| p.runs.first()).map(|r| book::RichRun { text: String::new(), ..r.clone() });
    let alike = out.iter().all(|p| p.align == out[0].align)
        && out.iter().flat_map(|p| p.runs.iter()).all(|r| Some(&book::RichRun { text: String::new(), ..r.clone() }) == first.as_ref());
    if alike {
        return None;
    }
    (book::paras_text(&out) == want).then_some(out)
}

/// テキストボックスの中の字を**全部**拾う。段落の切れ目は改行にします。
///
/// **前は最初の `<w:t>` しか読んでいませんでした**(2026-08-30)。うちが
/// 書く図形は字が1つなので気づきませんでしたが、Word の作る欄は何行も
/// 持ちます。内閣府の告知書の窓口の欄は、5行のうち1行だけが残っていました。
fn txbx_text(naka: &str) -> String {
    let mut gyou: Vec<String> = Vec::new();
    for p in naka.split("</w:p>") {
        let mut s = String::new();
        let mut at = 0usize;
        // **A page number field** (`PAGE` / `NUMPAGES`, ECMA-376 17.16.5.43
        // and 17.16.5.38) keeps the mark the header's paragraphs use in
        // place of its stored result, so each page prints its own number.
        // The page number box in the header of Word's business report read
        // "1" on every page (2026-10-16). `Some(mark)` while the result of
        // such a field is being read
        let mut instr = String::new();
        let mut kekka: Option<char> = None;
        let mut kaita = false;
        let field_mark = |instr: &str| -> Option<char> {
            match instr.split_whitespace().next()? {
                "PAGE" => Some(typeset::PAGE_MARK),
                "NUMPAGES" | "SECTIONPAGES" => Some(typeset::PAGES_MARK),
                _ => None,
            }
        };
        loop {
            let next = ["<w:t", "<w:instrText", "<w:fldChar", "<w:fldSimple"]
                .into_iter()
                .filter_map(|t| p[at..].find(t).map(|i| (i + at, t)))
                .min_by_key(|(i, _)| *i);
            let Some((i, tag)) = next else { break };
            let Some(k) = p[i..].find('>').map(|k| k + i + 1) else { break };
            match tag {
                "<w:fldChar" => {
                    let head = &p[i..k];
                    if head.contains("w:fldCharType=\"begin\"") {
                        instr.clear();
                        kekka = None;
                        kaita = false;
                    } else if head.contains("w:fldCharType=\"separate\"") {
                        kekka = field_mark(&instr);
                    } else if head.contains("w:fldCharType=\"end\"") {
                        // a field whose result holds no text still prints its number
                        if !kaita {
                            if let Some(c) = field_mark(&instr) {
                                s.push(c);
                            }
                        }
                        instr.clear();
                        kekka = None;
                        kaita = false;
                    }
                    at = k;
                }
                "<w:instrText" => {
                    let Some(e) = p[k..].find("</w:instrText>").map(|e| e + k) else { break };
                    instr.push_str(&unesc(&p[k..e]));
                    at = e;
                }
                "<w:fldSimple" => {
                    let head = &p[i..k];
                    if let Some(c) = field_mark(&attr_str(head, "w:instr")) {
                        // its result runs follow inside; they are replaced by the mark
                        s.push(c);
                        at = p[k..].find("</w:fldSimple>").map_or(p.len(), |e| e + k);
                    } else {
                        at = k;
                    }
                }
                _ => {
                    // `<w:tab/>` などを `<w:t>` と読み違えない
                    if !matches!(p[i + 4..].chars().next(), Some('>') | Some(' ')) {
                        at = k;
                        continue;
                    }
                    let Some(e) = p[k..].find("</w:t>").map(|e| e + k) else { break };
                    match kekka {
                        Some(c) => {
                            if !kaita {
                                s.push(c);
                                kaita = true;
                            }
                        }
                        None => s.push_str(&unesc(&p[k..e])),
                    }
                    at = e + 6;
                }
            }
        }
        if !s.is_empty() {
            gyou.push(s);
        }
    }
    gyou.join("\n")
}

/// **`w:spacing` の行の高さを読む。** 返すのは (倍率, 高さ) の組です。
///
/// `w:lineRule="auto"`(既定)なら `w:line` は 240 = 1行 の倍率です。
/// `atLeast` と `exact` は twips の**高さそのもの**なので、pt に直して
/// そのまま持ちます。`exact` は組の2つめが `true` です。
///
/// 前はこの2つも 1行の高さ(`typeset::LINE_MM`)で割って倍率にしていました。
/// 行の高さが 6.4mm の決め打ちだったので割れましたが、書体から出すように
/// 変えたので割れません(2026-09-01)。
fn gyou_bairitsu(line: Option<f32>, rule: Option<String>) -> (f32, Option<(f32, bool)>) {
    // **無指定は 0.0 です**(2026-09-01)。1.0 を入れると「1倍と言った」と
    // 見分けが付かず、python-docx が None を返す所でうちが 1.0 を返します
    let Some(v) = line else { return (0.0, None) };
    match rule.as_deref() {
        Some("atLeast") => (0.0, Some((v / 20.0, false))),
        Some("exact") => (0.0, Some((v / 20.0, true))),
        // A multiple has no upper limit in ECMA-376 17.3.1.33; Word's own limit is 132 lines. 5 lines
        // cut a 7.2 line spacing (`w:line="1733"`) of a certificate, which then took a page less
        // and its lower limit is 0.06 lines (the Multiple box says "between 0.06 and 132 lines");
        // a 0.1 line spacing (`w:line="24"`) was raised to 0.5 line and saved as 120
        _ => ((v / 240.0).clamp(if v > 0.0 { 0.06 } else { 0.5 }, 132.0), None),
    }
}

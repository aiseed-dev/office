//! **docx を書く。** こちらが作り直す部品以外は原本から持ち越す。

use std::io::{Cursor, Read, Seek, Write};

use typeset::{Align, Block, Comment, Document, ListKind, ParaStyle,
              Paragraph, VMerge, PAGES_MARK, PAGE_MARK};
use quick_xml::events::Event;
use quick_xml::Writer;

use super::read::*;

pub(super) const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;

pub(super) const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

pub(super) const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Word 2010 の拡張(チェックの記入欄 w14:checkbox)
pub(super) const W14_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordml";

/// いまの時刻を docx の `w:date` の形(`2026-09-02T12:34:56Z`)で返します。
/// 外の暦のライブラリは使わず、UNIX 時刻から日付を組み立てます
pub fn iso_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    iso_from_unix(secs)
}

/// UNIX 時刻(秒)→ `YYYY-MM-DDThh:mm:ssZ`。閏年も含めた普通の暦の計算です
pub(super) fn iso_from_unix(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // 1970-01-01 からの日数を年月日へ(400年の周期で割る方法)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}


/// **新規の文書の用紙。** 既定は A4 と余白 20mm(1134 twip)です。
///
/// 教師(Word の空)は余白 1440 twip(25.4mm)ですが、**余白だけは
/// 決め済みの 20mm** にします(writer の既定と1本の道)。
///
/// **用紙はいまの言語で決まります**(2026-08-30 発注者)。前は A4 の
/// 決め打ちでした。アメリカ英語のときだけレターになります — 同梱の
/// テンプレートの `[文書.en-us]` がそう言っています。
pub(super) fn default_sect() -> String {
    let p = typeset::theme::default_theme().page.unwrap_or_default();
    sect_xml(&p)
}

/// **用紙の設定から `sectPr` を組む。**
///
/// 新しい節を作るときの元にします。前は空の `<w:sectPr></w:sectPr>` から
/// 始めていたので、途中の節が紙も余白も持たず、開いたソフトの既定
/// (英語圏の Word なら Letter・余白1インチ)で表示されていました。
/// 文書末の節も、後から書き替えた辺の余白しか持ちませんでした
/// (2026-08-30)。
///
/// 横長のときは `w:orient="landscape"` も書きます。Word の「印刷の向き」は
/// 縦横の寸法ではなくこの印を見ます。
pub fn sect_xml(p: &typeset::PageSetup) -> String {
    let tw = |mm: f32| (mm * 1440.0 / 25.4).round() as i64;
    let muki = if p.w_mm > p.h_mm { r#" w:orient="landscape""# } else { "" };
    format!(
        concat!(
            r#"<w:sectPr><w:pgSz{} w:w="{}" w:h="{}"/>"#,
            r#"<w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" "#,
            r#"w:header="851" w:footer="992" w:gutter="0"/></w:sectPr>"#
        ),
        muki,
        tw(p.w_mm),
        tw(p.h_mm),
        tw(p.top_mm),
        tw(p.right_mm),
        tw(p.bottom_mm),
        tw(p.left_mm),
    )
}

/// sectPr の原文の `w:type` を、節の始め方に合わせます。
///
/// docx の `w:type` は「その sectPr で終わる節の始め方」です。
/// `continuous` が true なら `<w:type w:val="continuous"/>` を置きます。
/// false なら continuous の印だけを外します(docx の既定は nextPage)。
/// evenPage や oddPage のような、模型に無い種類はそのまま残します。
/// 置く位置はスキーマの並びに合わせ、pgSz の前(headerReference や
/// footnotePr の後)にします。
pub(super) fn sect_with_start(raw: &str, continuous: bool) -> String {
    let mark = r#"<w:type w:val="continuous"/>"#;
    if let Some(i) = raw.find("<w:type") {
        let Some(n) = raw[i..].find("/>") else { return raw.to_string() };
        let e = i + n + 2;
        let now = sect_type(raw) == "continuous";
        return match (now, continuous) {
            (true, false) => format!("{}{}", &raw[..i], &raw[e..]),
            (false, true) => format!("{}{}{}", &raw[..i], mark, &raw[e..]),
            _ => raw.to_string(),
        };
    }
    if !continuous {
        return raw.to_string();
    }
    // `<w:sectPr/>` の形
    if !raw.contains("</w:sectPr>") {
        return format!("<w:sectPr>{mark}</w:sectPr>");
    }
    // スキーマで w:type の後ろに来る要素のうち、最初に現れる物の前に置く
    let after = ["<w:pgSz", "<w:pgMar", "<w:paperSrc", "<w:pgBorders", "<w:lnNumType",
        "<w:pgNumType", "<w:cols", "<w:formProt", "<w:vAlign", "<w:noEndnote", "<w:titlePg",
        "<w:textDirection", "<w:bidi", "<w:rtlGutter", "<w:docGrid", "<w:printerSettings",
        "<w:sectPrChange", "</w:sectPr>"];
    let at = after.iter().filter_map(|t| raw.find(t)).min().unwrap_or(raw.len());
    format!("{}{}{}", &raw[..at], mark, &raw[at..])
}

pub(super) const RNS_DOC: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// テンプレートのスタイル名を、docx の styleId にする。
///
/// 役割の決まった5つだけ Word の組み込みに寄せる。**読み手(Word・
/// python-docx・LibreOffice)が「見出し」として扱うのは styleId が
/// `Heading1` などのときだけ**なので、ここを日本語の名前のままにすると、
/// 見出しが本文として読まれて目次にも出ない。
/// 利用者が新しく作った名前は、そのまま styleId にする(日本語でも通る)。
/// **テンプレートのスタイル名 → docx の (styleId, w:name)。**
///
/// 「一覧に出す名前」と「保存で書かれる名前」を1箇所から取るための入り口です。
/// 2つに分けて書くと食い違います。
pub fn style_names(name: &str) -> (String, String) {
    let id = style_id_of(name);
    let n = style_name_of(name, &id);
    (id, n)
}

fn style_id_of(name: &str) -> String {
    match name {
        "本文" => "Normal".into(),
        "表題" => "Title".into(),
        "引用" => "Quote".into(),
        _ => match name.strip_prefix("見出し").and_then(|n| n.parse::<u8>().ok()) {
            Some(n) if (1..=9).contains(&n) => format!("Heading{n}"),
            _ => name.to_string(),
        },
    }
}

/// 読み手に見せるスタイルの名前。組み込みの分は Word の英語の名前でないと
/// 「組み込みの見出し」と同じ物だと見てもらえない
fn style_name_of(name: &str, id: &str) -> String {
    match id {
        "Normal" => "Normal".into(),
        "Title" => "Title".into(),
        "Quote" => "Quote".into(),
        _ => match id.strip_prefix("Heading") {
            Some(n) => format!("heading {n}"),
            None => name.to_string(),
        },
    }
}

/// 画面の言語の札を docx の `w:lang` の形に(`ja` → `ja-JP`)
///
/// 英語は `en-us` と `en-gb` の2つです(2026-08-30 発注者)。
/// 前は `en` をそのまま書いていました。短い形も札としては通りますが、
/// Word は国まで書きます。
fn doc_lang_tag(lang: &str) -> String {
    match lang {
        "ja" => "ja-JP".into(),
        "ko" => "ko-KR".into(),
        "zh" => "zh-CN".into(),
        "zh-tw" => "zh-TW".into(),
        "en-us" => "en-US".into(),
        "en-gb" => "en-GB".into(),
        other => other.to_string(),
    }
}

/// `w:lang` の `w:val` — **ラテン文字の言葉に使う言語**です。
///
/// Word は日本語の文書でもここに `en-US` と書きます。英語の文書のときだけ、
/// 選んだほうの英語にします
fn latin_lang_tag(lang: &str) -> &'static str {
    match lang {
        "en-gb" => "en-GB",
        _ => "en-US",
    }
}

/// テンプレート(`Theme`)から docx の `styles.xml` を作る。
///
/// **これが「テンプレートを docx に通す」の本体です**(2026-08-18)。
/// 本文の側には見た目を焼き付けません — HTML の書き出しが本文と CSS に
/// 分かれるのと同じ形で、docx でも本文と styles.xml に分かれます。
/// 受け取った人は Word のスタイルの一覧から見た目を変えられます。
fn styles_from_theme(theme: &typeset::theme::Theme, lang_default: &typeset::DocLang) -> String {
    let mut s = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"{W_NS}\">"
    );
    // 文書の既定(書体と大きさ)。テンプレートの `[文書]` の分。
    //
    // **書体は必ず書きます。** 空にすると Word が機械ごとに別の書体を
    // 当てるので、同じファイルが機械によって違って見えます
    // (2026-08-26 発注者「初期設定ができていないのでは」)。
    //
    // 名指しではなく**テーマ参照**にします。タイトルはゴシック、本文は
    // 明朝、という役ごとの分けができるのはテーマだけです
    // (2026-08-26 発注者「これは、書くべきです」)
    let mut dd = String::new();
    match &theme.font {
        // テンプレートが名指ししていれば、その1つを本文に当てます
        Some(f) => {
            let f = esc(f);
            dd.push_str(&format!(
                r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#
            ));
        }
        // **名指しが無ければテーマを参照します。** 役ごとに書体を変える
        // ためです — 直に名前を書くと、タイトルも本文も同じになります
        None => dd.push_str(crate::theme::MINOR_REF),
    }
    if let Some(pt) = theme.size_pt {
        let half = (pt * 2.0).round() as i64;
        dd.push_str(&format!(r#"<w:sz w:val="{half}"/><w:szCs w:val="{half}"/>"#));
    }
    // カーニングと言語。**教師(Word の空)が持っている物**で、無いと
    // 日本語の組みが本家と揃いません
    let lang = typeset::font::default_language();
    // A document that has a default language of its own (a docx read earlier) keeps it; a
    // new one takes the language of the screen
    let val = lang_default.val.clone().unwrap_or_else(|| latin_lang_tag(&lang).to_string());
    let east = lang_default.east_asia.clone().unwrap_or_else(|| doc_lang_tag(&lang));
    let bidi = lang_default.bidi.clone().unwrap_or_else(|| "ar-SA".to_string());
    dd.push_str(&format!(
        r#"<w:kern w:val="2"/><w:lang w:val="{}" w:eastAsia="{}" w:bidi="{}"/>"#,
        esc(&val),
        esc(&east),
        esc(&bidi)
    ));
    if !dd.is_empty() {
        s.push_str(&format!(
            "<w:docDefaults><w:rPrDefault><w:rPr>{dd}</w:rPr></w:rPrDefault></w:docDefaults>"
        ));
    }
    // Normal は必ず要る(既定の段落スタイル)。テンプレートに「本文」が
    // あればその中身で、無ければ空で
    s.push_str(
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/>"#,
    );
    if let Some(d) = theme.styles.iter().find(|d| d.name == "本文") {
        s.push_str(&style_body_xml(d, None));
    }
    s.push_str("</w:style>");
    for d in &theme.styles {
        if d.name == "本文" {
            continue;
        }
        let id = style_id_of(&d.name);
        let name = style_name_of(&d.name, &id);
        // 見出しは outlineLvl を付ける。目次と見出しの折り畳みがこれを見る
        let lvl = id
            .strip_prefix("Heading")
            .and_then(|n| n.parse::<u8>().ok())
            .map(|n| n - 1);
        s.push_str(&format!(
            r#"<w:style w:type="paragraph" w:styleId="{}"><w:name w:val="{}"/><w:basedOn w:val="Normal"/>"#,
            esc(&id),
            esc(&name),
        ));
        // **見出しの前後の空きは、テンプレートが言っていなければ組版の既定を書く**
        // (`typeset::layout::space_before_mm`: 前は基準の 0.9 倍、2 以下は 0.7 倍、
        // 後は 0.25 倍)。書かないと Word は空き 0 で組み、見出しの位置が
        // 10pt ほどこちらと違う(2026-09-08、Word と並べて見つけた)
        let mut d2 = d.clone();
        if let Some(n) = lvl {
            let base = theme.size_pt.unwrap_or(typeset::DEFAULT_PT);
            if d2.space_before_pt <= 0.0 {
                d2.space_before_pt = base * if n == 0 { 0.9 } else { 0.7 };
            }
            if d2.space_after_pt <= 0.0 {
                d2.space_after_pt = base * 0.25;
            }
        }
        s.push_str(&style_body_xml(&d2, lvl));
        // **タイトルと見出しはゴシック**(テーマの major)。テンプレートが
        // 書体を名指ししていなければ、役の参照を入れます
        // (2026-08-26 発注者「タイトルはゴシック、本文は明朝」)
        if d.font.is_none() && (id == "Title" || id.starts_with("Heading")) {
            let rpr = crate::theme::MAJOR_REF;
            match s.rfind("<w:rPr>") {
                // すでに rPr があれば、その先頭へ(スキーマの並びで rFonts は先)
                Some(i) if s[i..].contains("</w:rPr>") => s.insert_str(i + 7, rpr),
                _ => s.push_str(&format!("<w:rPr>{rpr}</w:rPr>")),
            }
        }
        s.push_str("</w:style>");
    }
    // **本文が名乗る styleId は、定義が無くても置きます。**
    // 定義が無いと読み手は Normal に落とすので、引用や見出しが本文と同じに
    // 見えます(2026-08-18 に python-docx で確かめて見つけました)。
    // テンプレートが何も言っていないスタイルなので中身は空 — 名乗りだけです
    // **見出しの前後の空きも書きます**(2026-09-08、Word と並べて見つけた)。
    // 組版は見出しの前に基準の 0.9 倍(2以下は 0.7 倍)、後に 0.25 倍の空きを
    // 置きます(`typeset::layout::space_before_mm`)。スタイルに書かないと、
    // Word は空き 0 で組むので、同じ文書の見出しの位置が 10pt ほど違いました
    let base_pt = theme.size_pt.unwrap_or(typeset::DEFAULT_PT);
    let twips = |r: f32| (base_pt * r * 20.0).round() as i64;
    for (id, name, lvl) in [
        ("Title", "Title", None),
        ("Quote", "Quote", None),
        ("Heading1", "heading 1", Some(0u8)),
        ("Heading2", "heading 2", Some(1)),
        ("Heading3", "heading 3", Some(2)),
    ] {
        if s.contains(&format!(r#"w:styleId="{id}""#)) {
            continue;
        }
        let outline = lvl
            .map(|n| {
                let before = twips(if n == 0 { 0.9 } else { 0.7 });
                let after = twips(0.25);
                format!(
                    r#"<w:pPr><w:spacing w:before="{before}" w:after="{after}"/><w:outlineLvl w:val="{n}"/></w:pPr>"#
                )
            })
            .unwrap_or_default();
        s.push_str(&format!(
            r#"<w:style w:type="paragraph" w:styleId="{id}"><w:name w:val="{name}"/><w:basedOn w:val="Normal"/>{outline}</w:style>"#
        ));
    }
    s.push_str("</w:styles>");
    s
}

/// スタイル1つの中身(`w:pPr` と `w:rPr`)。並びはスキーマの順
fn style_body_xml(d: &typeset::theme::StyleDef, outline: Option<u8>) -> String {
    let mut p = String::new();
    if let Some(sh) = &d.shade {
        p.push_str(&format!(
            r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
            esc(sh)
        ));
    }
    let mut sp = String::new();
    if d.space_before_pt > 0.0 {
        sp.push_str(&format!(r#" w:before="{}""#, (d.space_before_pt * 20.0).round() as i64));
    }
    if d.space_after_pt > 0.0 {
        sp.push_str(&format!(r#" w:after="{}""#, (d.space_after_pt * 20.0).round() as i64));
    }
    if let Some(ls) = d.line_spacing.filter(|v| *v > 0.0) {
        sp.push_str(&format!(r#" w:line="{}" w:lineRule="auto""#, (ls * 240.0).round() as i64));
    }
    if !sp.is_empty() {
        p.push_str(&format!("<w:spacing{sp}/>"));
    }
    // 1行目の字下げ。**全角の文字数 × 字の大きさ** を twips に
    if let Some(ch) = d.first_line_chars.filter(|c| *c > 0.0) {
        let pt = d.size_pt.unwrap_or(10.5);
        let tw = (ch * pt * 20.0).round() as i64;
        p.push_str(&format!(r#"<w:ind w:firstLine="{tw}"/>"#));
    }
    if let Some(a) = d.align {
        p.push_str(&format!(r#"<w:jc w:val="{}"/>"#, a.as_docx()));
    }
    if let Some(n) = outline {
        p.push_str(&format!(r#"<w:outlineLvl w:val="{n}"/>"#));
    }
    let mut r = String::new();
    if let Some(f) = &d.font {
        let f = esc(f);
        r.push_str(&format!(
            r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#
        ));
    }
    if d.bold {
        r.push_str("<w:b/>");
    }
    if d.italic {
        r.push_str("<w:i/>");
    }
    if let Some(c) = &d.color {
        r.push_str(&format!(r#"<w:color w:val="{}"/>"#, esc(c)));
    }
    if let Some(pt) = d.size_pt {
        let half = (pt * 2.0).round() as i64;
        r.push_str(&format!(r#"<w:sz w:val="{half}"/><w:szCs w:val="{half}"/>"#));
    }
    if d.underline {
        r.push_str(r#"<w:u w:val="single"/>"#);
    }
    let mut out = String::new();
    if !p.is_empty() {
        out.push_str(&format!("<w:pPr>{p}</w:pPr>"));
    }
    if !r.is_empty() {
        out.push_str(&format!("<w:rPr>{r}</w:rPr>"));
    }
    out
}

/// 文書を document.xml の本体にする。
pub fn write_document_xml(doc: &Document) -> String {
    write_document_parts(doc).0
}

/// 本体と、このアプリで挿した画像(出て来る順)を返す。
pub fn write_document_parts(doc: &Document) -> (String, Vec<std::sync::Arc<Vec<u8>>>) {
    let (body, media, _) = write_document_full(doc);
    (body, media)
}

/// **The numbers saving gives to bookmarks.** A bookmark is written only when
/// both its marks are there, the start first (`complete`), and the numbers
/// run on from 1 in the order the starts are written: the end takes the number
/// of the start with the same id (ECMA-376 17.13.6.1)
#[derive(Default)]
pub(super) struct BmIds {
    next: usize,
    map: std::collections::HashMap<String, usize>,
    complete: std::collections::HashSet<String>,
    /// The fields with both their begin and their end: saving writes these
    /// only (a `w:fldChar` without its partner would make Word read on as a
    /// field)
    fields: std::collections::HashSet<String>,
}

impl BmIds {
    pub(super) fn for_blocks(blocks: &[Block]) -> BmIds {
        BmIds {
            complete: typeset::complete_ids(blocks),
            fields: typeset::complete_field_ids(blocks),
            ..Default::default()
        }
    }
    pub(super) fn for_paras(paras: &[Paragraph]) -> BmIds {
        BmIds {
            complete: typeset::complete_ids_of_paras(paras),
            fields: typeset::complete_field_ids_of_paras(paras),
            ..Default::default()
        }
    }

    /// The XML of a mark, or nothing when its partner is missing
    pub(super) fn xml(&mut self, m: &typeset::BookmarkMark) -> String {
        let mut out = String::new();
        // The range marks of tracked changes (17.13.5) are written with their own tags
        let (start_tag, end_tag) = match &m.kind {
            typeset::RangeKind::Bookmark => ("bookmarkStart".to_string(), "bookmarkEnd".to_string()),
            typeset::RangeKind::Revision { tag, .. } => (format!("{tag}Start"), format!("{tag}End")),
        };
        if m.start {
            if !self.complete.contains(&m.id) {
                return out;
            }
            self.next += 1;
            self.map.insert(m.id.clone(), self.next);
            out.push_str(&format!(r#"<w:{start_tag} w:id="{}""#, self.next));
            if m.is_bookmark() || !m.name.is_empty() {
                out.push_str(&format!(r#" w:name="{}""#, esc(&m.name)));
            }
            if let typeset::RangeKind::Revision { author, date, .. } = &m.kind {
                if !author.is_empty() {
                    out.push_str(&format!(r#" w:author="{}""#, esc(author)));
                }
                if let Some(d) = date {
                    out.push_str(&format!(r#" w:date="{}""#, esc(d)));
                }
            }
            if let Some(c) = m.col_first {
                out.push_str(&format!(r#" w:colFirst="{c}""#));
            }
            if let Some(c) = m.col_last {
                out.push_str(&format!(r#" w:colLast="{c}""#));
            }
        } else {
            let Some(n) = self.map.get(&m.id) else { return out };
            out.push_str(&format!(r#"<w:{end_tag} w:id="{n}""#));
        }
        // `w:displacedByCustomXml` (17.18.13) says the mark belongs inside the block-level
        // `w:sdt` next to it. The writer does not write block-level content controls (only
        // those of runs), so the attribute would point at nothing: Word then loses the
        // bookmark ("Error! Bookmark not defined." in a TOC; checked with Word 16.0.20527,
        // 2026-11-04). The mark is written between the paragraphs, where it is read.
        out.push_str("/>");
        out
    }

    /// Write the marks that are in `ms`
    fn write_all<'a>(&mut self, w: &mut Writer<Cursor<Vec<u8>>>, ms: impl IntoIterator<Item = &'a typeset::BookmarkMark>) {
        for m in ms {
            let x = self.xml(m);
            let _ = w.get_mut().write_all(x.as_bytes());
        }
    }
}

/// 本体・挿した画像・段落のコメント(参照した順)を返す。
/// 画像の番号(rIdJO1〜)とコメントの番号(1〜)はこの順で振られる。
// **引数を束ねません。** どれも別々の物で、まとめた構造体を作ると
// 「何を渡したか」が呼ぶ側から見えなくなります
/// **表を1つ書く。** 本文の表も、セルの中の表([`Paragraph::nested`])も
/// これで書きます(2026-09-09)。段落を書く [`write_para`] と互いに呼び合います
#[allow(clippy::too_many_arguments)]
/// Settings that say nothing, for a file that had none
const NO_SETTINGS: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
    "<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"></w:settings>"
);

/// The settings of a new file: it is one of Word 2013 or later (`w:compatSetting`, ECMA-376
/// 17.15.3.4, the version as Euro-Office writes it). Word opens a file that does not say so in
/// its compatibility mode
const NEW_SETTINGS: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
    "<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:compat>",
    "<w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/>",
    "</w:compat></w:settings>"
);

thread_local! {
    /// While a file is written: whether its settings count the place of a table from the text of
    /// its cells ([`super::read::old_table_indent`])
    static OLD_INDENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn write_table(w: &mut Writer<Cursor<Vec<u8>>>, t: &typeset::Table,
        imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>,
        cmts: &mut Vec<Comment>, bmn: &mut BmIds,
        trkn: &mut usize, author: &str, base: f32) {
    // A table kept in another file has no rows until a caller fills it with the rows that the
    // screen shows (`typeset::fill_external_tables`); those are written as an ordinary table.
    // One that is not filled is left out, since a `w:tbl` without `w:tr` is not valid.
    if t.external.is_some() && t.rows.is_empty() {
        return;
    }
    // The shares of an AsciiDoc table (`[cols="1,3"]`) become the widths of `w:tblGrid`. A table
    // that says nothing of its columns has equal ones over the whole width, as on the screen; a
    // `w:gridCol` without a width would make each as wide as its text (17.4.16)
    if wants_widths(t) {
        let mut t = t.clone();
        equal_shares(&mut t);
        let width = t.width_mm.unwrap_or(TEXT_WIDTH_MM.get());
        typeset::theme::widths_from_ratio(&mut t, width);
        write_table(w, &t, imgn, media, cmts, bmn, trkn, author, base);
        return;
    }
    // **The title of the table** (`.題` of AsciiDoc) goes in as a paragraph just before the table,
    // as a block title is written. A table has no title element that is printed:
    // `w:tblCaption` (ECMA-376 17.4.40) only names the table, and Word keeps it as the alternative
    // text of the table (it is not drawn), as the reader here takes it (`Table::alt_title`)
    if let Some(title) = t.title.as_deref().filter(|s| !s.trim().is_empty()) {
        write_para(w, &typeset::Paragraph::for_table_title(title), imgn, media, cmts, bmn, trkn, author, base);
    }
    use quick_xml::events::{BytesEnd, BytesStart as BS};
    // The bookmark marks of the table at one place
    let table_marks = |w: &mut Writer<Cursor<Vec<u8>>>, bmn: &mut BmIds, at: typeset::TableAt| {
        bmn.write_all(w, t.marks.iter().filter(|m| m.at == at).map(|m| &m.mark));
    };
    table_marks(w, bmn, typeset::TableAt::Before);
    // A table that was not edited is written as it was read ([`typeset::verbatim`])
    if let Some(raw) = verbatim_pkg().and_then(|pkg| verbatim_ok(t.verbatim(pkg))) {
        let _ = w.get_mut().write_all(raw.as_bytes());
        table_marks(w, bmn, typeset::TableAt::After);
        return;
    }
    w.write_event(Event::Start(BS::new("w:tbl"))).unwrap();
    // 罫線(事務様式は罫線が見えないと様式にならない)
    w.write_event(Event::Start(BS::new("w:tblPr"))).unwrap();
    // スタイル名(読んだ名前を返すだけ — 定義は styles.xml の持ち物)。
    // スキーマ(CT_TblPr)の並び: tblStyle → jc → tblBorders → tblLayout
    if let Some(st) = &t.style {
        let mut e = BS::new("w:tblStyle");
        e.push_attribute(("w:val", st.as_str()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // **A floating table** (`w:tblpPr`, ECMA-376 17.4.57) and whether other
    // floating tables may overlap it (`w:tblOverlap`, 17.4.56), next after the
    // style in CT_TblPrBase. The attributes are written as the file stated
    // them; 14 tables of 8 files lost them on saving, and with them the
    // position of the table and the text that flows around it (2026-10-21).
    // An omitted `w:tblOverlap` means "overlap", so only `never` is written
    if let Some(fp) = &t.float_pos {
        let mut e = BS::new("w:tblpPr");
        for (name, v) in [
            ("w:leftFromText", fp.left_from_text), ("w:rightFromText", fp.right_from_text),
            ("w:topFromText", fp.top_from_text), ("w:bottomFromText", fp.bottom_from_text),
        ] {
            if let Some(v) = v {
                e.push_attribute((name, v.to_string().as_str()));
            }
        }
        for (name, v) in [("w:vertAnchor", &fp.vert_anchor), ("w:horzAnchor", &fp.horz_anchor),
                          ("w:tblpXSpec", &fp.x_spec)] {
            if let Some(v) = v {
                e.push_attribute((name, v.as_str()));
            }
        }
        if let Some(v) = fp.x {
            e.push_attribute(("w:tblpX", v.to_string().as_str()));
        }
        if let Some(v) = &fp.y_spec {
            e.push_attribute(("w:tblpYSpec", v.as_str()));
        }
        if let Some(v) = fp.y {
            e.push_attribute(("w:tblpY", v.to_string().as_str()));
        }
        w.write_event(Event::Empty(e)).unwrap();
        if fp.no_overlap {
            let mut o = BS::new("w:tblOverlap");
            o.push_attribute(("w:val", "never"));
            w.write_event(Event::Empty(o)).unwrap();
        }
    }
    // **A table that runs from right to left** (`w:bidiVisual`, ECMA-376
    // 17.4.1), after `w:tblOverlap` and before `w:tblW` in CT_TblPrBase
    if t.bidi_visual {
        w.write_event(Event::Empty(BS::new("w:bidiVisual"))).unwrap();
    }
    // **The preferred width** (`w:tblW`, 17.4.63). The model holds a
    // percentage (1/50 % in the file) and a width in twips as numbers the
    // layout uses, so they are written from those; a width of another kind
    // (`auto`, `nil`, or 0) is written as the file stated it. 82 of 216
    // documents lost this on saving (2026-10-21)
    let tbl_w: Option<(&str, i64)> = if let Some(pct) = t.width_pct {
        Some(("pct", (pct * 50.0).round() as i64))
    } else if let Some(mm) = t.width_mm {
        Some(("dxa", (mm * 1440.0 / 25.4).round() as i64))
    } else {
        t.width_stated.map(|sw| (sw.type_name(), sw.w as i64))
    };
    if let Some((kind, v)) = tbl_w {
        let mut e = BS::new("w:tblW");
        e.push_attribute(("w:w", v.to_string().as_str()));
        e.push_attribute(("w:type", kind));
        w.write_event(Event::Empty(e)).unwrap();
    }
    if let Some(a) = t.align {
        let mut e = BS::new("w:jc");
        e.push_attribute(("w:val", a.as_docx()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // **表の左のインデント**(`w:tblInd`)。読むときにセルの左余白を
    // 引いてあるので、返すときは足し直します(古い測り方に戻す)
    // A `w:tblInd` that the reader took the cell margin off and left nothing (the text
    // started at the margin, the border 108 twips outside it) is written back too
    // (and one the file stated as 0, which puts away the indent of the table's style); a table
    // that stated none is saved without one while the indent is what it was read as
    if t.indent_mm.abs() > 0.01 || t.indent_shift_mm.is_some_and(|v| v.abs() > 0.01) || t.ind_stated {
        // What a reader of this file takes off ([`write_body_table`])
        let hidari = t.indent_shift_mm.unwrap_or(0.0);
        let tw = ((t.indent_mm + hidari) * 1440.0 / 25.4).round() as i64;
        if tw != 0 || t.ind_stated {
            let mut e = BS::new("w:tblInd");
            let tw = tw.to_string();
            e.push_attribute(("w:w", tw.as_str()));
            e.push_attribute(("w:type", "dxa"));
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
    // **読んだ辺をそのまま返します**(2026-08-30)。前は必ず
    // 6辺とも書いていたので、下線だけの様式を開いて保存すると
    // 枠だらけになりました
    let bd = t.borders;
    // A table that said nothing of its own about borders and still has the
    // borders it got from its table style gets no `w:tblBorders`: a direct
    // table property is applied after the style (ECMA-376 17.7.2, style
    // hierarchy; 17.4.38 tblBorders is such a property), so writing the
    // style's values back would change how the style's conditional
    // formatting (first row, banding) shows in Word. An edited border, or a
    // table of our own, is written.
    let from_style = t.style_borders_unset && t.read_borders == Some(bd);
    if !from_style {
    w.write_event(Event::Start(BS::new("w:tblBorders"))).unwrap();
    for (i, (side, hiku)) in [
        ("top", bd.top), ("left", bd.left), ("bottom", bd.bottom),
        ("right", bd.right), ("insideH", bd.inside_h), ("insideV", bd.inside_v),
    ].into_iter().enumerate() {
        // An edge the file left to the table style, and nobody has changed since
        if t.style_edges & (1 << i) != 0 && t.read_borders.is_some_and(|r| {
            [r.top, r.left, r.bottom, r.right, r.inside_h, r.inside_v][i] == hiku
                && r.pt[i] == bd.pt[i]
                && r.rgb[i] == bd.rgb[i]
        }) {
            continue;
        }
        let tag = format!("w:{side}");
        let mut e = BS::new(tag.as_str());
        // The pen the file stated, while the edge is as it says (ECMA-376 17.4.38, 17.18.2)
        if let Some(pen) = bd.pen_to_write(i) {
            for (k, v) in pen.attrs() {
                e.push_attribute((k, v.as_str()));
            }
            w.write_event(Event::Empty(e)).unwrap();
            continue;
        }
        if hiku {
            // The width and colour read, else 0.5pt black
            let sz = if bd.pt[i] > 0.0 { (bd.pt[i] * 8.0).round() as i64 } else { 4 };
            let iro = bd.rgb[i].map(|c| format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]));
            e.push_attribute(("w:val", "single"));
            e.push_attribute(("w:sz", sz.to_string().as_str()));
            e.push_attribute(("w:color", iro.as_deref().unwrap_or("000000")));
        } else {
            // **「引かない」と明に言います。** 黙って書かないと、
            // 表のスタイルの罫線が出てきます
            e.push_attribute(("w:val", "nil"));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    w.write_event(Event::End(BytesEnd::new("w:tblBorders"))).unwrap();
    }
    // The table's own shading (`w:shd`, 17.4.33), between `w:tblBorders` and `w:tblLayout`
    if let Some(x) = &t.shd_raw {
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    // 列幅の固定。既定(autofit)は書かない — docx の既定と同じ
    if t.fixed_layout {
        let mut e = BS::new("w:tblLayout");
        e.push_attribute(("w:type", "fixed"));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // **表のセルの余白**(`w:tblCellMar`)
    if let Some(m) = t.cell_mar_mm {
        w.write_event(Event::Start(BS::new("w:tblCellMar"))).unwrap();
        // Only the sides the file named, when it is known which they were
        let sides = if t.cell_mar_sides == 0 { 0x0F } else { t.cell_mar_sides };
        for (bit, na, mm) in [(0, "top", m[0]), (3, "left", m[3]), (2, "bottom", m[2]), (1, "right", m[1])] {
            // (a side the app has set since is no 0 any more, and is written)
            if sides & (1 << bit) == 0 && mm.abs() < 0.001 {
                continue;
            }
            let tag = format!("w:{na}");
            let mut e = BS::new(tag.as_str());
            let tw = ((mm * 1440.0 / 25.4).round() as i64).max(0).to_string();
            e.push_attribute(("w:w", tw.as_str()));
            e.push_attribute(("w:type", "dxa"));
            w.write_event(Event::Empty(e)).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("w:tblCellMar"))).unwrap();
    }
    // **Which conditions of the table style apply** (`w:tblLook`, ECMA-376
    // 17.4.55; `w:val` is the bitmask of Part 4 14.4.11). After
    // `w:tblCellMar` in the order of CT_TblPrBase. It was never written, so a
    // saved table lost its header row, first column and banding settings, and
    // the rules and fills the style draws for them (2026-10-21: 6 of the 38
    // documents whose ruled lines were missing after saving). A table with no
    // condition on is the default of the element, so nothing is written.
    let lk = t.look;
    if lk.first_row || lk.last_row || lk.first_col || lk.last_col || lk.no_h_band || lk.no_v_band {
        let bits = [
            (lk.first_row, 0x0020u32), (lk.last_row, 0x0040), (lk.first_col, 0x0080),
            (lk.last_col, 0x0100), (lk.no_h_band, 0x0200), (lk.no_v_band, 0x0400),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .fold(0, |a, (_, b)| a | b);
        let mut e = BS::new("w:tblLook");
        e.push_attribute(("w:val", format!("{bits:04X}").as_str()));
        for (name, on) in [
            ("w:firstRow", lk.first_row), ("w:lastRow", lk.last_row),
            ("w:firstColumn", lk.first_col), ("w:lastColumn", lk.last_col),
            ("w:noHBand", lk.no_h_band), ("w:noVBand", lk.no_v_band),
        ] {
            e.push_attribute((name, if on { "1" } else { "0" }));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    // The caption and the description for readers that speak (`w:tblCaption`
    // 17.4.40, `w:tblDescription` 17.4.46), last in CT_TblPrBase
    for (tag, v) in [("w:tblCaption", &t.alt_title), ("w:tblDescription", &t.alt_descr)] {
        if let Some(v) = v {
            let mut e = BS::new(tag);
            e.push_attribute(("w:val", v.as_str()));
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
    // The properties before the change (`w:tblPrChange`, 17.13.5.34), last in CT_TblPr
    for r in t.revs_at(typeset::TableRevAt::Table) {
        let x = super::revision::element_xml(r, super::revision::next_id());
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    w.write_event(Event::End(BytesEnd::new("w:tblPr"))).unwrap();
    // 列幅を返す(読んだものを捨てると、保存で表の形が変わる)。
    // tblGrid は ECMA-376 の必須部品 — 幅の指定が無い(等分)表でも
    // **幅なしの gridCol を格子の列数ぶん書く**。省くと python-docx が
    // 表を読めない(2026-08-12 の突き合わせで発覚)
    w.write_event(Event::Start(BS::new("w:tblGrid"))).unwrap();
    if t.col_mm.is_empty() {
        let cols = t
            .rows
            .iter()
            .map(|r| r.iter().map(|c| c.span()).sum::<usize>())
            .max()
            .unwrap_or(1);
        for _ in 0..cols {
            w.write_event(Event::Empty(BS::new("w:gridCol"))).unwrap();
        }
    } else {
        for mm in &t.col_mm {
            let mut g = BS::new("w:gridCol");
            let tw = (mm * 20.0 * 72.0 / 25.4).round() as i64;
            g.push_attribute(("w:w", tw.to_string().as_str()));
            w.write_event(Event::Empty(g)).unwrap();
        }
    }
    // The grid before the change (`w:tblGridChange`, 17.13.5.33), last in CT_TblGrid
    for r in t.revs_at(typeset::TableRevAt::Grid) {
        let x = super::revision::element_xml(r, super::revision::next_id());
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    w.write_event(Event::End(BytesEnd::new("w:tblGrid"))).unwrap();
    // The controls of whole rows that are open (`Cellbox::sdt`); the ends count only the starts
    // that are open, since a deleted row took its control's start or end with it
    let mut rows_open = 0usize;
    for (ri, row) in t.rows.iter().enumerate() {
        table_marks(w, bmn, typeset::TableAt::Row(ri));
        for r in row.iter().flat_map(|c| &c.sdt.open).filter(|r| r.holds == 2) {
            write_sdt_start(w, r);
            rows_open += 1;
        }
        w.write_event(Event::Start(BS::new("w:tr"))).unwrap();
        let mut cells_open = 0usize;
        // `w:tblPrExChange` (17.13.5.35): the exceptions of the row are not held,
        // only the change
        if t.revs_at(typeset::TableRevAt::RowEx(ri)).next().is_some() {
            let mut x = String::from("<w:tblPrEx>");
            for r in t.revs_at(typeset::TableRevAt::RowEx(ri)) {
                x.push_str(&super::revision::element_xml(r, super::revision::next_id()));
            }
            x.push_str("</w:tblPrEx>");
            let _ = w.get_mut().write_all(x.as_bytes());
        } else if let Some(x) = t.row_pr_ex.get(ri).filter(|x| !x.is_empty()) {
            // The exceptions of the row as the file wrote them (17.4.61), the first child of `w:tr`
            let _ = w.get_mut().write_all(x.as_bytes());
        }
        // 行の高さ。0 は「中身なり」なので何も書きません
        let h = t.row_mm.get(ri).copied().unwrap_or(0.0);
        // **見出しの行**(`w:tblHeader`)は最初の行だけです
        let midashi = t.header_row && ri == 0;
        // The cells that stand for `w:gridBefore` / `w:gridAfter` are not
        // written as cells (17.4.15, 17.4.14) unless something was typed in
        // them. A pad that is not at its end of the row (a cell was added
        // beside it) stays a cell
        let kara = |c: &typeset::Cellbox| c.paragraphs.iter().all(|p| {
            p.runs.iter().all(|r| r.text.is_empty()) && p.images.is_empty() && p.images_new.is_empty()
                && p.anchors.is_empty() && p.nested.is_none()
        });
        let pad_before = row.first().filter(|c| matches!(c.row_pad, Some(typeset::RowPad { after: false, .. })) && kara(c))
            .map(|c| (c.span(), c.row_pad.and_then(|p| p.w)));
        let pad_after = (row.len() > usize::from(pad_before.is_some()))
            .then(|| row.last()).flatten()
            .filter(|c| matches!(c.row_pad, Some(typeset::RowPad { after: true, .. })) && kara(c))
            .map(|c| (c.span(), c.row_pad.and_then(|p| p.w)));
        let keep_row = t.row_keep.get(ri).copied().unwrap_or(false);
        let row_revs: Vec<&typeset::Revision> = t.revs_at(typeset::TableRevAt::Row(ri)).collect();
        let row_jc = t.row_jc.get(ri).copied().flatten();
        // What the row's `w:trPr` held that the model has no field for: `w:cnfStyle` and an explicit
        // `w:cantSplit w:val="0"` (not written beside the model's own `w:cantSplit`)
        let row_raw = t.row_pr_raw.get(ri).map(|x| {
            let mut x = x.clone();
            if keep_row {
                while let Some(i) = x.find("<w:cantSplit") {
                    let j = x[i..].find("/>").map_or(x.len(), |j| i + j + 2);
                    x.replace_range(i..j, "");
                }
            }
            x
        }).filter(|x| !x.is_empty());
        if row_raw.is_some() || h > 0.0 || midashi || keep_row || row_jc.is_some() || pad_before.is_some() || pad_after.is_some() || !row_revs.is_empty() {
            w.write_event(Event::Start(BS::new("w:trPr"))).unwrap();
            // The order of Word: gridBefore, gridAfter, wBefore, wAfter,
            // cantSplit, trHeight, tblHeader (CT_TrPrBase is a choice, so any
            // order is valid)
            for (tag, pad) in [("w:gridBefore", pad_before), ("w:gridAfter", pad_after)] {
                if let Some((n, _)) = pad {
                    let mut e = BS::new(tag);
                    e.push_attribute(("w:val", n.to_string().as_str()));
                    w.write_event(Event::Empty(e)).unwrap();
                }
            }
            for (tag, pad) in [("w:wBefore", pad_before), ("w:wAfter", pad_after)] {
                if let Some((_, Some(sw))) = pad {
                    let mut e = BS::new(tag);
                    e.push_attribute(("w:w", sw.w.to_string().as_str()));
                    e.push_attribute(("w:type", sw.type_name()));
                    w.write_event(Event::Empty(e)).unwrap();
                }
            }
            if let Some(x) = &row_raw {
                let _ = w.get_mut().write_all(x.as_bytes());
            }
            // The alignment the row stated (`w:jc`, 17.4.79)
            if let Some(a) = row_jc {
                let mut e = BS::new("w:jc");
                e.push_attribute(("w:val", a.as_docx()));
                w.write_event(Event::Empty(e)).unwrap();
            }
            // A row that cannot split across pages (`w:cantSplit`, 17.4.6)
            if keep_row {
                w.write_event(Event::Empty(BS::new("w:cantSplit"))).unwrap();
            }
            if h > 0.0 {
                let mut e = BS::new("w:trHeight");
                let tw = (h * 1440.0 / 25.4).round().max(1.0) as u32;
                let tw = tw.to_string();
                e.push_attribute(("w:val", tw.as_str()));
                // **固定の行は固定のまま返します**(`w:hRule`、ECMA-376
                // 17.4.80)。`exact` は中身が多くても伸びない高さ、
                // `atLeast` は下限です。いつも `atLeast` と書いていたので、
                // Word の請求書の型紙 0644da1f を開いて保存しただけで
                // 4.3pt 固定の行が中身なりの 25.1pt に伸び、本文が 21pt
                // 下がって 1 頁が 2 頁になっていました(2026-09-21 発注者)
                let kotei = t.row_exact.get(ri).copied().unwrap_or(false);
                // The rule as the file stated it while the row is not fixed: an omitted rule is
                // `auto` (17.4.80), not `atLeast`
                match (kotei, t.row_hrule.get(ri).copied().unwrap_or(0)) {
                    (false, 1) => {}
                    (false, 2) => e.push_attribute(("w:hRule", "auto")),
                    _ => e.push_attribute(("w:hRule", if kotei { "exact" } else { "atLeast" })),
                }
                w.write_event(Event::Empty(e)).unwrap();
            }
            // 並びは CT_TrPr のとおり trHeight の後です
            if midashi {
                w.write_event(Event::Empty(BS::new("w:tblHeader"))).unwrap();
            }
            // An inserted or deleted row, then the old row properties (CT_TrPr,
            // 17.13.5.17, 17.13.5.13, 17.13.5.37)
            for r in &row_revs {
                let x = super::revision::element_xml(r, super::revision::next_id());
                let _ = w.get_mut().write_all(x.as_bytes());
            }
            w.write_event(Event::End(BytesEnd::new("w:trPr"))).unwrap();
        }
        // 格子の何列目かは、前のセルが呑んだ分も数えます
        let mut ci = 0usize;
        // How many cells are written as `w:tc` so far (for the marks between cells)
        let mut written = 0usize;
        for (cx, cell) in row.iter().enumerate() {
            if (cx == 0 && pad_before.is_some()) || (cx + 1 == row.len() && pad_after.is_some()) {
                ci += cell.span();
                continue;
            }
            table_marks(w, bmn, typeset::TableAt::Cell(ri, written));
            written += 1;
            for r in cell.sdt.open.iter().filter(|r| r.holds == 1) {
                write_sdt_start(w, r);
                cells_open += 1;
            }
            w.write_event(Event::Start(BS::new("w:tc"))).unwrap();
            // セル結合を返す(読んだものを捨てると様式の枠が壊れる)
            // セルの幅。**格子(w:tblGrid)だけでは足りません** —
            // Word も python-docx もセルごとの `w:tcW` を見ます
            // (2026-08-27 に python-docx で開いて気づきました)
            let cw: f32 = (0..cell.span())
                .filter_map(|k| t.col_mm.get(ci + k))
                .sum();
            let cb = cell.borders;
            // The diagonals: the model holds on or off; the pen of the file is kept
            // while it agrees ([`typeset::CellBorders::pen_to_write`])
            let diag_pens = [cb.pen_to_write(4), cb.pen_to_write(5)];
            let naname = cb.diag_down || cb.diag_up || diag_pens.iter().any(|p| p.is_some());
            // The edges the cell names itself (`w:tcBorders`, ECMA-376
            // 17.4.66). An edge it does not name (`None`) is not written: it
            // would silently override the table's or the style's rule. Each
            // edge also carries what the model holds of its pen: the width
            // and line count of the top and bottom edges, the colour of all
            // four. The left and right widths and the line styles other than
            // single, double and triple (17.18.2 ST_Border) are not held.
            let hen = [
                ("top", cb.top, cb.top_pt, cb.top_lines, cb.top_rgb),
                ("left", cb.left, cb.left_pt, cb.left_lines, cb.left_rgb),
                ("bottom", cb.bottom, cb.bottom_pt, cb.bottom_lines, cb.bottom_rgb),
                ("right", cb.right, cb.right_pt, cb.right_lines, cb.right_rgb),
            ];
            let kei = hen.iter().any(|(_, v, ..)| v.is_some());
            let cell_revs: Vec<&typeset::Revision> = t.revs_at(typeset::TableRevAt::Cell(ri, written - 1)).collect();
            if cell.col_span > 1
                || !cell_revs.is_empty()
                || cell.v_merge != VMerge::None
                || cell.valign != book::VAlign::Top
                || cell.valign_itta
                || cw > 0.0
                || naname
                || kei
                || cell.mar_mm.is_some()
                || cell.fit_text
                || cell.text_dir.is_some()
                || cell.hide_mark
                || cell.cnf_style.is_some()
                || cell.no_wrap.is_some()
                || cell.shade.is_some()
                || cell.shade_itta
            {
                w.write_event(Event::Start(BS::new("w:tcPr"))).unwrap();
                // The conditional formatting mark the file wrote (`w:cnfStyle`, 17.4.7), first in CT_TcPrBase
                if let Some(x) = &cell.cnf_style {
                    let _ = w.get_mut().write_all(x.as_bytes());
                }
                if cw > 0.0 {
                    let mut e = BS::new("w:tcW");
                    let tw = (cw * 1440.0 / 25.4).round().max(1.0) as u32;
                    let tw = tw.to_string();
                    // The width the file stated, while the grid gives the cell the width it gave then
                    match cell.tcw.filter(|(_, at)| *at == tw.parse::<i32>().unwrap_or(-1)) {
                        Some((s, _)) => {
                            e.push_attribute(("w:w", s.w.to_string().as_str()));
                            e.push_attribute(("w:type", s.type_name()));
                        }
                        None => {
                            e.push_attribute(("w:w", tw.as_str()));
                            e.push_attribute(("w:type", "dxa"));
                        }
                    }
                    w.write_event(Event::Empty(e)).unwrap();
                }
                if cell.col_span > 1 {
                    let mut g = BS::new("w:gridSpan");
                    let v = cell.col_span.to_string();
                    g.push_attribute(("w:val", v.as_str()));
                    w.write_event(Event::Empty(g)).unwrap();
                }
                match cell.v_merge {
                    VMerge::Start => {
                        let mut m = BS::new("w:vMerge");
                        m.push_attribute(("w:val", "restart"));
                        w.write_event(Event::Empty(m)).unwrap();
                    }
                    VMerge::Continue => {
                        // val 無しが「続き」(docx の既定)
                        w.write_event(Event::Empty(BS::new("w:vMerge"))).unwrap();
                    }
                    VMerge::None => {}
                }
                // The cell's borders (`w:tcBorders`, ECMA-376 17.4.66): the four
                // edges and the diagonals, in the order of CT_TcBorders
                // (top, left, bottom, right, tl2br, tr2bl)
                if kei || naname {
                    w.write_event(Event::Start(BS::new("w:tcBorders"))).unwrap();
                    let kaku = |w: &mut quick_xml::Writer<_>, na: &str, hiku: bool,
                                pt: f32, lines: u8, rgb: Option<[u8; 3]>| {
                        let tag = format!("w:{na}");
                        let mut e = BS::new(tag.as_str());
                        if hiku {
                            // `pt` is the space all the lines take together
                            // (3 times `w:sz` for double, 5 for triple, as the
                            // reader makes it); 0 is the ordinary 0.5pt
                            let lines = lines.clamp(1, 3);
                            let sz = if pt > 0.0 {
                                (pt * 8.0 / (2 * lines - 1) as f32).round().clamp(2.0, 96.0) as u32
                            } else {
                                4
                            };
                            e.push_attribute(("w:val", match lines {
                                2 => "double",
                                3 => "triple",
                                _ => "single",
                            }));
                            e.push_attribute(("w:sz", sz.to_string().as_str()));
                            let color = rgb
                                .map(|c| format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
                                .unwrap_or_else(|| "auto".to_string());
                            e.push_attribute(("w:color", color.as_str()));
                        } else {
                            // **Say "no line" outright** (as for the table's
                            // borders): silence lets the table's or the
                            // style's rule through
                            e.push_attribute(("w:val", "nil"));
                        }
                        w.write_event(Event::Empty(e)).unwrap();
                    };
                    // A side whose pen the file stated and the model still agrees
                    // with is written as the file had it (a dotted line, a wide
                    // edge); the others from the fields of the model
                    let pen_el = |w: &mut quick_xml::Writer<_>, na: &str, pen: typeset::BorderPen| {
                        let tag = format!("w:{na}");
                        let mut e = BS::new(tag.as_str());
                        for (k, v) in pen.attrs() {
                            e.push_attribute((k, v.as_str()));
                        }
                        w.write_event(Event::Empty(e)).unwrap();
                    };
                    for (i, (na, v, pt, lines, rgb)) in hen.into_iter().enumerate() {
                        if let Some(pen) = cb.pen_to_write(i) {
                            pen_el(w, na, pen);
                        } else if let Some(hiku) = v {
                            kaku(w, na, hiku, pt, lines, rgb);
                        }
                    }
                    // The pen of a diagonal line not stated by the file: single, 0.5pt
                    for (i, (na, hiku)) in [("tl2br", cb.diag_down), ("tr2bl", cb.diag_up)].into_iter().enumerate() {
                        if let Some(pen) = diag_pens[i] {
                            pen_el(w, na, pen);
                        } else if hiku {
                            kaku(w, na, true, 0.0, 1, None);
                        }
                    }
                    w.write_event(Event::End(BytesEnd::new("w:tcBorders"))).unwrap();
                }
                // **The cell's fill** (`w:shd`, ECMA-376 17.4.33), after
                // `w:tcBorders` and before `w:tcMar` in the order of 17.4.66.
                // It was never written, so opening a document and saving it
                // took the colour out of every table. A cell that states no
                // fill writes `auto`, which keeps a table style's band off it
                // (2026-09-23)
                if cell.shade.is_some() || cell.shade_itta {
                    let mut e = BS::new("w:shd");
                    // The pattern and the theme fill of the file, while the fill is the one it stated
                    let kept = cell.shade_kept.as_ref().filter(|k| k.at == cell.shade);
                    if let Some(k) = kept {
                        for (n, v) in &k.attrs {
                            e.push_attribute((n.as_str(), v.as_str()));
                        }
                    }
                    if !kept.is_some_and(|k| k.attrs.iter().any(|(n, _)| n == "w:val")) {
                        e.push_attribute(("w:val", "clear"));
                    }
                    if !kept.is_some_and(|k| k.attrs.iter().any(|(n, _)| n == "w:color")) {
                        e.push_attribute(("w:color", "auto"));
                    }
                    e.push_attribute(("w:fill", cell.shade.as_deref().unwrap_or("auto")));
                    w.write_event(Event::Empty(e)).unwrap();
                }
                // Do not wrap the content (`w:noWrap`, 17.4.29), after `w:shd`
                // and before `w:tcMar`
                if let Some(v) = cell.no_wrap {
                    let mut e = BS::new("w:noWrap");
                    if !v {
                        e.push_attribute(("w:val", "0"));
                    }
                    w.write_event(Event::Empty(e)).unwrap();
                }
                // **このセルだけの余白**(`w:tcMar`)
                if let Some(m) = cell.mar_mm {
                    w.write_event(Event::Start(BS::new("w:tcMar"))).unwrap();
                    for (na, mm) in
                        [("top", m[0]), ("left", m[3]), ("bottom", m[2]), ("right", m[1])]
                    {
                        if mm == typeset::MARGIN_UNSTATED {
                            continue; // a side the document did not name
                        }
                        let tag = format!("w:{na}");
                        let mut e = BS::new(tag.as_str());
                        let tw = ((mm * 1440.0 / 25.4).round() as i64).max(0).to_string();
                        e.push_attribute(("w:w", tw.as_str()));
                        e.push_attribute(("w:type", "dxa"));
                        w.write_event(Event::Empty(e)).unwrap();
                    }
                    w.write_event(Event::End(BytesEnd::new("w:tcMar"))).unwrap();
                }
                // The direction of the text in the cell (`w:textDirection`,
                // 17.4.72), after `w:tcMar` and before `w:tcFitText`
                if let Some(d) = cell.text_dir {
                    let mut e = BS::new("w:textDirection");
                    e.push_attribute(("w:val", d.as_docx()));
                    w.write_event(Event::Empty(e)).unwrap();
                }
                // **セルの幅いっぱいに字を配る**(`w:tcFitText`)
                if cell.fit_text {
                    w.write_event(Event::Empty(BS::new("w:tcFitText"))).unwrap();
                }
                // 縦位置。**docx の既定は上揃え**なので、上のときは
                // 何も書きません(書くと原本と差分が出ます)
                // A "top" the file stated is written back as well: a table
                // style's band gives its own vAlign only to a cell that says
                // none (ECMA-376 17.7.6)
                if let Some(v) = match cell.valign {
                    book::VAlign::Middle => Some("center"),
                    book::VAlign::Bottom => Some("bottom"),
                    _ if cell.valign_itta => Some("top"),
                    _ => None,
                } {
                    let mut e = BS::new("w:vAlign");
                    e.push_attribute(("w:val", v));
                    w.write_event(Event::Empty(e)).unwrap();
                }
                // Leave the end-of-cell mark out of the row height
                // (`w:hideMark`, 17.4.21), last in CT_TcPrBase
                if cell.hide_mark {
                    w.write_event(Event::Empty(BS::new("w:hideMark"))).unwrap();
                }
                // `w:cellIns`, `w:cellDel`, `w:cellMerge`, then `w:tcPrChange`
                // (CT_TcPr, 17.13.5.2, 17.13.5.1, 17.13.5.3, 17.13.5.36)
                for r in &cell_revs {
                    let x = super::revision::element_xml(r, super::revision::next_id());
                    let _ = w.get_mut().write_all(x.as_bytes());
                }
                w.write_event(Event::End(BytesEnd::new("w:tcPr"))).unwrap();
            }
            if cell.paragraphs.is_empty() {
                write_para(w, &Paragraph { line_spacing: 1.0, ..Default::default() },
                     imgn, media, cmts, bmn, trkn, author, base);
            } else {
                let saved = sdt_enter();
                for p in &cell.paragraphs {
                    write_para(w, p, imgn, media, cmts, bmn, trkn, author, base)
                }
                // Word does not open a cell that ends with a table: a paragraph comes after it
                if cell.paragraphs.last().is_some_and(|p| p.nested.is_some()) {
                    write_para(w, &Paragraph { line_spacing: 1.0, ..Default::default() },
                         imgn, media, cmts, bmn, trkn, author, base);
                }
                sdt_leave(w, saved);
            }
            w.write_event(Event::End(BytesEnd::new("w:tc"))).unwrap();
            let n = (cell.sdt.close as usize).min(cells_open);
            for _ in 0..n {
                let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
            }
            cells_open -= n;
            ci += cell.span();
        }
        table_marks(w, bmn, typeset::TableAt::Cell(ri, written));
        for _ in 0..cells_open {
            let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
        }
        w.write_event(Event::End(BytesEnd::new("w:tr"))).unwrap();
        let n = (row.iter().map(|c| c.sdt.close_row as usize).sum::<usize>()).min(rows_open);
        for _ in 0..n {
            let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
        }
        rows_open -= n;
    }
    for _ in 0..rows_open {
        let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
    }
    table_marks(w, bmn, typeset::TableAt::Row(t.rows.len()));
    w.write_event(Event::End(BytesEnd::new("w:tbl"))).unwrap();
    table_marks(w, bmn, typeset::TableAt::After);
}

/// The drawing without the `a:extLst` inside the blip that names `rid` (an SVG companion of the
/// old picture)
fn strip_blip_ext(a: &str, rid: &str) -> String {
    let pat = format!("<a:blip r:embed=\"{rid}\">");
    let Some(i) = a.find(&pat) else { return a.to_string() };
    let from = i + pat.len();
    let Some(e) = a[from..].find("</a:blip>") else { return a.to_string() };
    format!("{}<a:blip r:embed=\"{rid}\"/>{}", &a[..i], &a[from + e + "</a:blip>".len()..])
}

/// The run of `w:drawing` of a picture that this program put in (`images_new`)
fn new_picture_xml(im: &typeset::InlineImage, imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>) -> String {
    let (n, blip) = add_picture(imgn, media, &im.bytes);
    let (cx, cy) = ((im.w_mm * 36000.0) as i64, (im.h_mm * 36000.0) as i64);
    // **数式なら原文(LaTeX)を代替テキストに積む。** 絵は組んだ結果
    // でしかない — これが無いと、こちらで開き直しても直せなくなる。
    // 渡した先の Word では絵として見え、読み上げにも意味が伝わる
    let descr = match &im.tex {
        Some(t) => format!(
            r#" descr="{}{}""#,
            crate::read::TEX_SIRUSI,
            crate::read::esc(t)
        ),
        None => String::new(),
    };
    let xml = format!(
        r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{n}" name="図{n}"{descr}/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="図{n}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    );
    xml
}

/// Whether the comment is on a part of its paragraph's text (and not on the whole of it)
fn cmt_ranged(c: &Comment, text_len: usize) -> bool {
    matches!(c.range, Some((s, e)) if s < e && e <= text_len && !(s == 0 && e == text_len))
}

/// A mark of the paragraph: a bookmark or a field
enum Mk<'a> {
    Bm(&'a typeset::BookmarkMark),
    Fld(&'a typeset::FieldMark),
    /// Deleted content of a tracked change
    Del(&'a typeset::DelSpan),
    /// The drawing of a picture that stands in the line, written where the picture stands in
    /// the text (a run of `w:drawing`, as the paragraph holds it)
    Draw(&'a str),
}

/// **Deleted content as XML** (`w:del` or `w:moveFrom`, ECMA-376 17.13.5.14,
/// 17.13.5.22); the insertion it is in, if any, is the writer's business. A
/// span read from a file is written as it was read, with a new `w:id`; a span
/// the app recorded is written from its runs
fn del_span_xml(d: &typeset::DelSpan) -> String {
    use super::revision::{close_tag, next_id, open_tag, renumber_raw};
    let mut x = String::new();
    let id = next_id();
    match &d.raw {
        Some(raw) => x.push_str(&renumber_raw(raw, id)),
        None => {
            x.push_str(&open_tag(&d.rev, id));
            for run in &d.runs {
                x.push_str(&deleted_run_xml(run, d.rev.kind == typeset::RevKind::Del));
            }
            x.push_str(&close_tag(&d.rev));
        }
    }
    x
}

/// The run of a drawing with the size `pt` (`w:sz`), which says how high the line is (17.3.2.38).
/// A run that has the size already stays as it is
pub(super) fn sized_drawing(run: &str, pt: Option<f32>) -> String {
    let (Some(pt), Some(end)) = (pt, run.find("</w:rPr>")) else { return run.to_string() };
    if run.find("<w:drawing").is_some_and(|d| d < end) || run[..end].contains("<w:sz ") || run[..end].contains("<mc:") {
        return run.to_string();
    }
    let size = format!(r#"<w:sz w:val="{}"/>"#, (pt * 2.0).round() as i32);
    // What follows the size in CT_RPr stays behind it
    let after = ["<w:szCs", "<w:highlight", "<w:u ", "<w:effect", "<w:bdr", "<w:shd", "<w:fitText", "<w:vertAlign", "<w:rtl", "<w:cs/", "<w:em ", "<w:lang", "<w:eastAsianLayout", "<w:specVanish", "<w:oMath"];
    let at = after.iter().filter_map(|t| run[..end].find(t)).min().unwrap_or(end);
    format!("{}{size}{}", &run[..at], &run[at..])
}

/// One run of deleted content: text goes in `w:delText` in a deletion
/// (17.3.3.7) and in `w:t` in a move
fn deleted_run_xml(run: &typeset::Run, deletion: bool) -> String {
    use quick_xml::events::BytesStart as BS;
    let mut w = Writer::new(Cursor::new(Vec::new()));
    w.write_event(Event::Start(BS::new("w:r"))).unwrap();
    let mut look = run.clone();
    look.fmt.rev = None;
    write_rpr(&mut w, &look);
    let mut out = String::from_utf8(w.into_inner().into_inner()).unwrap();
    let tag = if deletion { "w:delText" } else { "w:t" };
    for (i, seg) in run.text.split('\n').enumerate() {
        if i > 0 {
            out.push_str("<w:br/>");
        }
        for (j, part) in seg.split('\t').enumerate() {
            if j > 0 {
                out.push_str("<w:tab/>");
            }
            if !part.is_empty() {
                out.push_str(&format!(r#"<{tag} xml:space="preserve">{}</{tag}>"#, esc(part)));
            }
        }
    }
    out.push_str("</w:r>");
    out
}

/// A run that carries a field mark, with the properties the mark had
fn marker_run(look: &Option<Box<typeset::Run>>, body: &str) -> String {
    use quick_xml::events::BytesStart as BS;
    let mut w = Writer::new(Cursor::new(Vec::new()));
    w.write_event(Event::Start(BS::new("w:r"))).unwrap();
    if let Some(l) = look {
        // The change of formatting belongs to the run of the text, not to the marker
        let mut l = l.clone();
        l.fmt.rpr_change = None;
        write_rpr(&mut w, &l);
    }
    let mut out = String::from_utf8(w.into_inner().into_inner()).unwrap();
    out.push_str(body);
    out.push_str("</w:r>");
    out
}

/// The XML of a field mark (ECMA-376 17.16.18, 17.16.19). `simple` writes the
/// field as `w:fldSimple`. `eq` is the instruction of an `EQ \o\ad` field
/// with no result and where its text lies, written in the instruction runs
fn field_mark_xml(
    m: &typeset::FieldMark,
    simple: bool,
    eq: Option<(&typeset::EqDistribute, usize, usize)>,
    runs: &[typeset::Run],
    starts: &[usize],
) -> String {
    let flags = |m: &typeset::FieldMark| {
        let mut f = String::new();
        if m.locked {
            f.push_str(r#" w:fldLock="1""#);
        }
        if m.dirty {
            f.push_str(r#" w:dirty="1""#);
        }
        f
    };
    use typeset::FieldPart as P;
    match m.part {
        P::Begin if simple => format!(
            r#"<w:fldSimple w:instr="{}"{}>"#,
            esc(&m.instr),
            flags(m)
        ),
        P::Separate if simple => String::new(),
        P::End if simple => "</w:fldSimple>".to_string(),
        P::Begin => {
            let mut out = marker_run(&m.look, &if m.inner.is_empty() {
                format!(r#"<w:fldChar w:fldCharType="begin"{}/>"#, flags(m))
            } else {
                format!(r#"<w:fldChar w:fldCharType="begin"{}>{}</w:fldChar>"#, flags(m), m.inner)
            });
            match eq {
                Some((e, from, to)) => {
                    // The text of the field is the first argument of the
                    // instruction, one instruction run for each run of the text
                    out.push_str(&marker_run(&m.look,
                        &format!(r#"<w:instrText xml:space="preserve">{}</w:instrText>"#, esc(&e.head))));
                    let mut last: Option<&typeset::Run> = None;
                    for (r, s) in runs.iter().zip(starts) {
                        if *s >= from && s + r.text.len() <= to && !r.text.is_empty() {
                            out.push_str(&marker_run(&Some(Box::new(typeset::Run { text: String::new(), ..r.clone() })),
                                &format!(r#"<w:instrText xml:space="preserve">{}</w:instrText>"#,
                                    esc(&typeset::escape_eq(&r.text)))));
                            last = Some(r);
                        }
                    }
                    let look = last.map(|r| Box::new(typeset::Run { text: String::new(), ..r.clone() })).or_else(|| m.look.clone());
                    out.push_str(&marker_run(&look,
                        &format!(r#"<w:instrText xml:space="preserve">{}</w:instrText>"#, esc(&e.tail))));
                }
                None => out.push_str(&marker_run(&m.look,
                    &format!(r#"<w:instrText xml:space="preserve">{}</w:instrText>"#, esc(&m.instr)))),
            }
            out
        }
        P::Separate => marker_run(&m.look, &format!(r#"<w:fldChar w:fldCharType="separate"{}/>"#, flags(m))),
        P::End => marker_run(&m.look, &format!(r#"<w:fldChar w:fldCharType="end"{}/>"#, flags(m))),
    }
}

/// **The run properties of a run** (`w:rPr`). One function for the runs of the text and
/// for the runs that carry a field mark
pub(super) fn write_rpr(w: &mut Writer<Cursor<Vec<u8>>>, run: &typeset::Run) {
    // A run that has no property gets no `w:rPr` (17.3.2.28): what the run says is what is written
    let mut tmp = Writer::new(Cursor::new(Vec::new()));
    write_rpr_inner(&mut tmp, run);
    let bytes = tmp.into_inner().into_inner();
    if bytes != b"<w:rPr></w:rPr>" && bytes != b"<w:rPr/>" {
        let _ = w.get_mut().write_all(&bytes);
    }
}

fn write_rpr_inner(w: &mut Writer<Cursor<Vec<u8>>>, run: &typeset::Run) {
    use quick_xml::events::{BytesEnd, BytesStart as BS};
    w.write_event(Event::Start(BS::new("w:rPr"))).unwrap();
    // The run properties kept as written (`rpr_raw`) go in the order of CT_RPr (17.3.2.28): each
    // is written before the first property that follows it. One that the app has since set (a
    // letter spacing, a highlight, spell checking off, capitals) is not written twice
    let raws: Vec<(usize, &str)> = {
        const ORDER: &[&str] = &["rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike",
            "dstrike", "outline", "shadow", "emboss", "imprint", "noProof", "snapToGrid", "vanish", "webHidden",
            "color", "spacing", "w", "kern", "position", "sz", "szCs", "highlight", "u", "effect", "bdr", "shd",
            "fitText", "vertAlign", "rtl", "cs", "em", "lang", "eastAsianLayout", "specVanish", "oMath"];
        let mut v: Vec<(usize, &str)> = run.fmt.rpr_raw.as_deref().map(|l| l.iter().filter(|(n, _)| {
            match n.as_str() {
                "w:spacing" => run.fmt.spacing_pt.abs() <= 0.001,
                "w:highlight" => run.fmt.highlight.is_none(),
                "w:noProof" => !run.fmt.no_proof,
                "w:caps" => !run.fmt.caps,
                _ => true,
            }
        }).map(|(n, x)| (n.strip_prefix("w:").and_then(|l| ORDER.iter().position(|o| *o == l)).unwrap_or(100), x.as_str())).collect()).unwrap_or_default();
        v.sort_by_key(|(r, _)| *r);
        v
    };
    let rank = |n: &str| -> usize {
        const ORDER: &[&str] = &["noProof", "webHidden", "spacing", "position", "bdr"];
        match n { "noProof" => 14, "webHidden" => 17, "spacing" => 19, "position" => 22, "bdr" => 28, _ => ORDER.len() }
    };
    let mut ri = 0usize;
    macro_rules! flush_raw {
        (< $below:expr) => {
            while ri < raws.len() && raws[ri].0 < $below {
                let _ = w.get_mut().write_all(raws[ri].1.as_bytes());
                ri += 1;
            }
        };
        (<= $upto:expr) => {
            while ri < raws.len() && raws[ri].0 <= $upto {
                let _ = w.get_mut().write_all(raws[ri].1.as_bytes());
                ri += 1;
            }
        };
    }
    // Character style: the name that was read is written back as it is (first in
    // rPr by the schema). The definition belongs to styles.xml and is not dropped
    // (2026-08-12)
    if let Some(s) = &run.fmt.style_id {
        let mut rs = BS::new("w:rStyle");
        rs.push_attribute(("w:val", s.as_str()));
        w.write_event(Event::Empty(rs)).unwrap();
    }
    // The face is the document's setting, so what was read is written back.
    // For Japanese the face is `eastAsia`; the same name goes into ascii and
    // hAnsi too, or Word draws the Latin letters and digits in another face
    let cs_font = run.fmt.cs.as_deref().and_then(|c| c.font.as_deref());
    let rfonts_kept = run.fmt.fonts_kept.as_ref().filter(|k| {
        let get = |n: &str| k.attrs.iter().find(|(a, _)| a == n).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty());
        match run.font.as_deref() {
            None => true,
            Some(f) => [get("w:eastAsia"), get("w:ascii"), get("w:hAnsi")].contains(&Some(f)),
        }
    });
    if let Some(k) = rfonts_kept {
        let mut rf = BS::new("w:rFonts");
        for (n, v) in &k.attrs {
            rf.push_attribute((n.as_str(), v.as_str()));
        }
        w.write_event(Event::Empty(rf)).unwrap();
    } else if run.font.is_some() || run.fmt.hint_ea || cs_font.is_some() {
        let mut rf = BS::new("w:rFonts");
        if let Some(f) = &run.font {
            rf.push_attribute(("w:ascii", f.as_str()));
            rf.push_attribute(("w:hAnsi", f.as_str()));
            rf.push_attribute(("w:eastAsia", f.as_str()));
        }
        if let Some(f) = cs_font {
            rf.push_attribute(("w:cs", f));
        }
        if run.fmt.hint_ea {
            rf.push_attribute(("w:hint", "eastAsia"));
        }
        w.write_event(Event::Empty(rf)).unwrap();
    }
    // The complex script weight follows the run's when the app changed that (Word sets both)
    let cs_flag = |on: bool, at: bool, cs: Option<bool>| {
        cs.map(|v| if on != at { on } else { v })
    };
    let (b_cs, i_cs) = match run.fmt.cs.as_deref() {
        Some(c) => (cs_flag(run.fmt.bold, c.bold_at, c.bold), cs_flag(run.fmt.italic, c.italic_at, c.italic)),
        None => (None, None),
    };
    // Character formats: the ones that are on, and the ones the file turned off
    // on purpose. A `<w:b w:val="0"/>` in the file is written back as it was;
    // dropping it would bring the style's bold back (2026-09-01)
    for (tag, on, itta) in [
        ("w:b", run.fmt.bold, run.fmt.itta.bold),
        ("w:bCs", b_cs == Some(true), b_cs == Some(false)),
        ("w:i", run.fmt.italic, run.fmt.itta.italic),
        ("w:iCs", i_cs == Some(true), i_cs == Some(false)),
        ("w:strike", run.fmt.strike, run.fmt.itta.strike),
        ("w:caps", run.fmt.caps, false),
    ] {
        if on {
            w.write_event(Event::Empty(BS::new(tag))).unwrap();
        } else if itta {
            let mut t = BS::new(tag);
            t.push_attribute(("w:val", "0"));
            w.write_event(Event::Empty(t)).unwrap();
        }
    }
    // In the order of CT_RPr: `w:noProof`, `w:snapToGrid`, then `w:webHidden`
    flush_raw!(< rank("noProof"));
    if run.fmt.no_proof {
        w.write_event(Event::Empty(BS::new("w:noProof"))).unwrap();
    }
    if run.fmt.no_snap {
        let mut g = BS::new("w:snapToGrid");
        g.push_attribute(("w:val", "0"));
        w.write_event(Event::Empty(g)).unwrap();
    }
    flush_raw!(< rank("webHidden"));
    if run.fmt.web_hidden {
        w.write_event(Event::Empty(BS::new("w:webHidden"))).unwrap();
    }
    if run.fmt.underline || run.fmt.itta.underline {
        let mut u = BS::new("w:u");
        match run.fmt.u_kept.as_deref().filter(|_| run.fmt.underline) {
            // What the file stated: the line style, its colour and theme colour
            Some(k) => for (n, v) in &k.attrs {
                u.push_attribute((n.as_str(), v.as_str()));
            },
            None => u.push_attribute(("w:val", if run.fmt.underline { "single" } else { "none" })),
        }
        w.write_event(Event::Empty(u)).unwrap();
    }
    if run.fmt.superscript || run.fmt.subscript {
        let mut va = BS::new("w:vertAlign");
        va.push_attribute(("w:val",
            if run.fmt.superscript { "superscript" } else { "subscript" }));
        w.write_event(Event::Empty(va)).unwrap();
    }
    // ST_HighlightColor has 16 names and "none" (17.18.40). A colour that is none of them (an
    // older file of ours wrote the colour as it was, a paste can bring any) goes into the run's
    // `w:shd` instead, as Euro-Office and Word write it
    let mut highlight_fill: Option<String> = None;
    if let Some(h) = &run.fmt.highlight {
        match typeset::highlight_name(h) {
            Some(n) => {
                let mut hl = BS::new("w:highlight");
                hl.push_attribute(("w:val", n));
                w.write_event(Event::Empty(hl)).unwrap();
            }
            None => highlight_fill = typeset::highlight_hex(h),
        }
    }
    // A run that said `auto` says it again, so a style's colour does
    // not reach it in Word either
    if let Some(c) = run.fmt.color.as_deref().or(run.fmt.itta.color.then_some("auto")) {
        let mut col = BS::new("w:color");
        col.push_attribute(("w:val", c));
        // The theme colour of the file, while the colour is the one it stated
        if let Some(k) = run.fmt.color_kept.as_ref().filter(|k| k.at == run.fmt.color) {
            for (n, v) in &k.attrs {
                col.push_attribute((n.as_str(), v.as_str()));
            }
        }
        w.write_event(Event::Empty(col)).unwrap();
    }
    // Letter spacing (`w:spacing`, 1/20 pt) and the horizontal scale (`w:w`, %),
    // as they were read
    flush_raw!(<= rank("spacing"));
    if run.fmt.spacing_pt.abs() > 0.001 {
        let mut sp = BS::new("w:spacing");
        sp.push_attribute(("w:val", ((run.fmt.spacing_pt * 20.0).round() as i64).to_string().as_str()));
        w.write_event(Event::Empty(sp)).unwrap();
    }
    if run.fmt.w_pct > 0.0 && (run.fmt.w_pct - 100.0).abs() > 0.001 {
        let mut ww = BS::new("w:w");
        ww.push_attribute(("w:val", (run.fmt.w_pct.round() as i64).to_string().as_str()));
        w.write_event(Event::Empty(ww)).unwrap();
    }
    // Font kerning the run states itself (half-points; after `w:w`
    // in the order of CT_RPr)
    if let Some(k) = run.fmt.kern {
        let mut kn = BS::new("w:kern");
        kn.push_attribute(("w:val", ((k * 2.0).round() as i64).to_string().as_str()));
        w.write_event(Event::Empty(kn)).unwrap();
    }
    flush_raw!(<= rank("position"));
    // `w:sz` is written only for a run that states a size. Writing it always
    // would turn "unstated" (follow the document default) into "10.5pt" on
    // every round trip (found against python-docx, 2026-08-13)
    if let Some(pt) = run.size_pt {
        let mut sz = BS::new("w:sz");
        sz.push_attribute(("w:val",
            format!("{}", (pt * 2.0).round() as i32).as_str()));
        w.write_event(Event::Empty(sz)).unwrap();
    }
    // The complex script size (`w:szCs`, 17.3.2.39): the one the file wrote, or the run's own once
    // the app changed that (Word sets both)
    if let Some(h) = run.fmt.cs.as_deref().and_then(|c| {
        match (run.size_pt, c.size_half) {
            (Some(pt), Some(_)) if run.size_pt != c.size_at => Some((pt * 2.0).round() as u32),
            (_, h) => h,
        }
    }) {
        let mut e = BS::new("w:szCs");
        e.push_attribute(("w:val", h.to_string().as_str()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    flush_raw!(<= 28);
    // The run's own shading (`w:shd`, 17.3.2.32), before `w:fitText`
    if let Some(x) = &run.fmt.shd {
        let _ = w.get_mut().write_all(x.as_bytes());
    } else if let Some(fill) = &highlight_fill {
        let mut e = BS::new("w:shd");
        e.push_attribute(("w:val", "clear"));
        e.push_attribute(("w:color", "auto"));
        e.push_attribute(("w:fill", fill.as_str()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // The run fit into a width (`w:fitText`, ECMA-376 17.3.2.14), the
    // run in a right-to-left script (`w:rtl`, 17.3.2.30) and the East
    // Asian typography (`w:eastAsianLayout`, 17.3.2.10), in the order
    // of CT_RPr: after `w:sz`
    if let Some(ft) = &run.fmt.fit_text {
        let mut e = BS::new("w:fitText");
        e.push_attribute(("w:val", ft.width_twips.to_string().as_str()));
        if let Some(id) = ft.id {
            e.push_attribute(("w:id", id.to_string().as_str()));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    if run.fmt.rtl {
        w.write_event(Event::Empty(BS::new("w:rtl"))).unwrap();
    }
    // The language of the Western text (`w:lang`, 17.3.2.20), before `w:eastAsianLayout`
    if run.fmt.lang.is_some() || run.fmt.lang_kept.is_some() {
        let mut e = BS::new("w:lang");
        if let Some(l) = &run.fmt.lang {
            e.push_attribute(("w:val", l.as_str()));
        }
        if let Some(k) = &run.fmt.lang_kept {
            for (n, v) in &k.attrs {
                if n == "w:val" && run.fmt.lang.is_some() {
                    continue;
                }
                e.push_attribute((n.as_str(), v.as_str()));
            }
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    if let Some(ea) = &run.fmt.east_asian {
        let mut e = BS::new("w:eastAsianLayout");
        if let Some(id) = ea.id {
            e.push_attribute(("w:id", id.to_string().as_str()));
        }
        for (name, v) in [("w:combine", ea.combine), ("w:vert", ea.vert), ("w:vertCompress", ea.vert_compress)] {
            if let Some(v) = v {
                e.push_attribute((name, if v { "1" } else { "0" }));
            }
        }
        if let Some(b) = &ea.combine_brackets {
            e.push_attribute(("w:combineBrackets", b.as_str()));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    flush_raw!(<= usize::MAX);
    // The old properties of a reformatted run (`w:rPrChange`, 17.13.5.31), the
    // last child of `w:rPr`
    // (An odt's format change has no old properties, and a `w:rPrChange` needs
    // them (CT_RPrChange): it is not written)
    if let Some(rc) = run.fmt.rpr_change.as_ref().filter(|rc| !rc.inner.is_empty()) {
        let x = super::revision::element_xml(rc, super::revision::next_id());
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    w.write_event(Event::End(BytesEnd::new("w:rPr"))).unwrap();
}

/// **The pictures of an odt**, made ready to be written. The odt reader keeps a floating picture
/// as a drawing whose `r:embed` names a relationship that does not exist (`rIdodt3`), with the
/// bytes in the paragraph's `images`; and a picture anchored as a character has bytes only, no
/// drawing. A docx needs the picture as a part of the package and a drawing that names it, so
/// each one is put in the list of pictures (the same list the pictures put in with the app go
/// in, numbered by `imgn`) and its drawing is made or given the new relationship id.
/// `None` when the paragraph has no such picture.
fn odt_pictures(
    p: &Paragraph,
    imgn: &mut usize,
    media: &mut Vec<std::sync::Arc<Vec<u8>>>,
) -> Option<Paragraph> {
    let floating = p.anchors.iter().any(|a| a.contains("r:embed=\"rIdodt"));
    let inline = p.unanchored_inline_pictures();
    if !floating && inline.is_empty() && p.picture_swaps.is_empty() {
        return None;
    }
    let mut q = p.clone();
    // A picture of the file that was replaced (Replace Image): its drawing names the new part
    for (old, bytes) in &p.picture_swaps {
        let pat = format!("r:embed=\"{old}\"");
        for k in 0..q.anchors.len() {
            if !q.anchors[k].contains(&pat) {
                continue;
            }
            let (n, blip) = add_picture(imgn, media, bytes);
            let a = &q.anchors[k];
            let plain = format!(r#"<a:blip r:embed="{old}"/>"#);
            q.anchors[k] = if blip.contains("asvg:svgBlip") && a.contains(&plain) {
                a.replacen(&plain, &blip, 1)
            } else {
                // (a blip with children, or the first one: only the id changes; the rest of the
                // blip belonged to the old picture and goes)
                let a = strip_blip_ext(a, old);
                a.replacen(&pat, &format!("r:embed=\"rIdJO{n}\""), 1)
            };
        }
    }
    if floating {
        for k in 0..q.anchors.len() {
            let a = q.anchors[k].clone();
            let Some(at) = a.find("r:embed=\"rIdodt") else { continue };
            let Some(im) = p.images.iter().find(|im| im.shape.as_deref() == Some(a.as_str())) else { continue };
            let (n, blip) = add_picture(imgn, media, &im.bytes);
            let from = at + "r:embed=\"".len();
            let to = from + a[from..].find('"').unwrap_or(0);
            let mut new = format!("{}rIdJO{n}{}", &a[..from], &a[to..]);
            if blip.contains("asvg:svgBlip") {
                // (the drawing names the blip with `/>`: it gets the extension of the SVG too)
                let plain = format!(r#"<a:blip r:embed="rIdJO{n}"/>"#);
                new = new.replacen(&plain, &blip, 1);
            }
            for im in q.images.iter_mut().filter(|i| i.shape.as_deref() == Some(a.as_str())) {
                im.shape = Some(new.clone());
            }
            q.anchors[k] = new;
        }
        // The pictures in the text of a box (a picture in a cell of a table the box holds): the
        // text names each by `rIdodt<n>`, and the bytes stand on this paragraph as a marker
        // picture (`<!--odt-box-picture rIdodt<n>-->`, see the odt reader's `body_xml`)
        for k in 0..q.anchors.len() {
            let mut a = q.anchors[k].clone();
            let mut from = 0usize;
            while let Some(rel) = a[from..].find("r:embed=\"rIdodt") {
                let start = from + rel + "r:embed=\"".len();
                let Some(len) = a[start..].find('"') else { break };
                let rid = a[start..start + len].to_string();
                let marker = format!("<!--odt-box-picture {rid}-->");
                let Some(im) = p.images.iter().find(|im| im.shape.as_deref() == Some(marker.as_str())) else {
                    from = start + len;
                    continue;
                };
                let (n, blip) = add_picture(imgn, media, &im.bytes);
                let plain = format!(r#"<a:blip r:embed="{rid}"/>"#);
                if blip.contains("asvg:svgBlip") && a.contains(&plain) {
                    // (the picture in the text has the png of its SVG and the SVG, as elsewhere)
                    a = a.replacen(&plain, &blip, 1);
                    from = 0;
                    continue;
                }
                let new_rid = format!("rIdJO{n}");
                a.replace_range(start..start + len, &new_rid);
                from = start + new_rid.len();
            }
            q.anchors[k] = a;
        }
    }
    for i in inline {
        let im = &p.images[i];
        let (n, blip) = add_picture(imgn, media, &im.bytes);
        let (cx, cy) = ((im.w_mm * 36000.0).round() as i64, (im.h_mm * 36000.0).round() as i64);
        q.anchors.push(format!(
            concat!(
                r#"<w:r xmlns:r="{rns}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
                r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
                r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
                r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/>"#,
                r#"<wp:docPr id="{n}" name="picture {n}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
                r#"<pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="picture {n}"/><pic:cNvPicPr/></pic:nvPicPr>"#,
                r#"<pic:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
                r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>"#,
                r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#,
                r#"</wp:inline></w:drawing></w:r>"#
            ),
            rns = RNS_DOC, cx = cx, cy = cy, n = n, blip = blip
        ));
    }
    Some(q)
}

#[allow(clippy::too_many_arguments)]
/// The mark's run properties without the face and the size (`w:rFonts`, `w:sz`, `w:szCs`)
fn strip_mark_face(x: &str) -> String {
    let mut out = String::new();
    let mut rest = x;
    while let Some(i) = rest.find('<') {
        let e = rest[i..].find("/>").map_or(rest.len(), |k| i + k + 2);
        let el = &rest[i..e];
        if !(el.starts_with("<w:rFonts ") || el.starts_with("<w:sz ") || el.starts_with("<w:szCs ")) {
            out.push_str(el);
        }
        rest = &rest[e..];
    }
    out
}

/// The bytes of a paragraph that was not edited, with the marks that stand before and after it:
/// those are beside the `w:p` of the file, not in its bytes
fn write_kept(w: &mut Writer<Cursor<Vec<u8>>>, raw: &str, p: &Paragraph, bmn: &mut BmIds) {
    bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place != typeset::MarkPlace::After));
    let _ = w.get_mut().write_all(raw.as_bytes());
    bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::After));
}

pub(super) fn write_para(w: &mut Writer<Cursor<Vec<u8>>>, p: &Paragraph,
        imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>,
        cmts: &mut Vec<Comment>, bmn: &mut BmIds,
        trkn: &mut usize, author: &str, base: f32) {
        use quick_xml::events::{BytesEnd, BytesStart as BS, BytesText};
        // **A paragraph that was not edited is written as it was read** ([`typeset::verbatim`])
        let kept = verbatim_pkg().and_then(|pkg| verbatim_ok(p.verbatim(pkg)));
        // The content controls of the file that hold this paragraph, around it. The ends are
        // written only for the starts that are open (a paragraph deleted or joined since the file
        // was read took its control's start or end with it), and what stays open is ended where
        // the paragraphs of the body, a cell or a part end ([`sdt_leave`])
        if !p.sdt_open.is_empty() || p.sdt_close > 0 {
            let mut q = p.clone();
            let open = std::mem::take(&mut q.sdt_open);
            let close = std::mem::take(&mut q.sdt_close) as usize;
            for r in &open {
                let _ = w.get_mut().write_all(
                    format!("<w:sdt>{}{}<w:sdtContent>", r.pr, r.end_pr.as_deref().unwrap_or("")).as_bytes());
            }
            SDT_DEPTH.with(|d| d.set(d.get() + open.len()));
            match kept {
                Some(raw) => write_kept(w, raw, p, bmn),
                None => write_para(w, &q, imgn, media, cmts, bmn, trkn, author, base),
            }
            let n = close.min(SDT_DEPTH.with(|d| d.get()));
            for _ in 0..n {
                let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
            }
            SDT_DEPTH.with(|d| d.set(d.get() - n));
            return;
        }
        if let Some(raw) = kept {
            write_kept(w, raw, p, bmn);
            return;
        }
        // The pictures of an odt have no part in the package yet
        let with_pictures = odt_pictures(p, imgn, media);
        let p = with_pictures.as_ref().unwrap_or(p);
        // **セルの中の表**を持つ段落は、表そのものを書きます
        if let Some(t) = p.nested.as_deref() {
            // The marks of the paragraph go around the table
            bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place != typeset::MarkPlace::After));
            write_table(w, t, imgn, media, cmts, bmn, trkn, author, base);
            bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::After));
            return;
        }
        // ドロップキャップは Word の作法どおり
        // 「枠の段落(頭の1字・大きめ)+本文の段落」に割って書く
        if p.dropcap {
            // An odt says how many lines the capital covers, how many letters it takes and how
            // far it stands from the text (`w:lines` and `w:hSpace` of `w:framePr`, ECMA-376
            // 17.3.1.11); a docx's capital is one letter over two lines
            let (lines, take, space_tw) = match &p.dropcap_odf {
                Some(d) => (d.lines.max(2), d.length.max(1) as usize, (d.distance_mm * 1440.0 / 25.4).round() as i64),
                None => (2, 1, 0),
            };
            let first_text = p.runs.first().map(|r| r.text.as_str()).unwrap_or("");
            let cut: usize = first_text.chars().take(take).map(char::len_utf8).sum();
            if cut > 0 {
                let ch = &first_text[..cut];
                let r0 = p.runs.first().unwrap();
                let cap_pt = ((r0.pt(base) * 1.4 * lines as f32 * 2.0).round() as i32).to_string();
                // The character style the odt gives the capital: its face, weight and slant
                let cap_style = p.dropcap_odf.as_ref().and_then(|d| d.style.as_ref());
                let font = cap_style.and_then(|c| c.font.as_deref()).or(r0.font.as_deref());
                let mut font_xml = font.map(|f| format!(
                    r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}"/>"#,
                    f = esc(f))).unwrap_or_default();
                if cap_style.is_some_and(|c| c.fmt.bold) {
                    font_xml.push_str("<w:b/>");
                }
                if cap_style.is_some_and(|c| c.fmt.italic) {
                    font_xml.push_str("<w:i/>");
                }
                let hspace = if space_tw > 0 { format!(r#" w:hSpace="{space_tw}""#) } else { String::new() };
                let _ = w.get_mut().write_all(format!(
                    concat!(
                        r#"<w:p><w:pPr><w:framePr w:dropCap="drop" w:lines="{lines}"{hspace} "#,
                        r#"w:wrap="around" w:vAnchor="text" w:hAnchor="text"/></w:pPr>"#,
                        r#"<w:r><w:rPr>{font}<w:sz w:val="{sz}"/></w:rPr>"#,
                        r#"<w:t xml:space="preserve">{t}</w:t></w:r></w:p>"#
                    ),
                    lines = lines, hspace = hspace, font = font_xml, sz = cap_pt, t = esc(ch)
                ).as_bytes());
                let mut rest = p.clone();
                rest.dropcap = false;
                if let Some(r) = rest.runs.first_mut() {
                    r.text = r.text[cut..].to_string();
                }
                // The text lost its first characters: the marks shift with it
                for m in &mut rest.bookmarks {
                    m.off = m.off.saturating_sub(cut);
                }
                write_para(w, &rest, imgn, media, cmts, bmn, trkn, author, base);
                return;
            }
        }
        // The marks outside the paragraph, before it
        bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::Before));
        w.write_event(Event::Start(BS::new("w:p"))).unwrap();
        // 段落の性質。既定のものは書かない — 余計な指定を増やさない
        let has_ppr = p.align != Align::Left
            || p.page_break_before
            || p.list != ListKind::None
            || p.indent > 0
            || p.first_line_twips != 0
            || (p.spacing() - 1.0).abs() > 0.001
            || p.shade.is_some()
            || p.rev.shd_kept.is_some()
            || p.rev.spacing_lines.is_some()
            || p.boxed
            // 節の区切りだけを持つ段落もある(区切り用の空段落)。
            // ここを足し忘れると pPr ごと書かれず、**区切りが黙って消える**
            || p.sect.is_some()
            || p.style != ParaStyle::Body
            // **段落の前後の空き**(2026-08-15)。ここを足さないと pPr ごと
            // 書かれず、空きだけを持つ段落で黙って消える — 上の
            // 「区切りが黙って消える」と同じ抜け方
            || p.space_before_pt > 0.0
            || p.space_after_pt > 0.0
            // **行の高さを書くときも pPr が要ります。** これを足さないと、
            // 何も飾りの無い普通の段落だけ pPr ごと書かれず、行の高さが
            // 入りません(2026-08-29 に 200 段落の文書で、見出し1つにしか
            // 入っていないのを見て気づきました)
            || SARA.with(|c| c.get())
            || !p.tab_stops.is_empty()
            || !p.tab_clears.is_empty()
            || p.frame_pr.is_some()
            || p.cnf_style.is_some()
            || p.style_id.is_some()
            // The properties below are held by the model and were written
            // only when something else made a `w:pPr` (2026-10-21, ECMA-376
            // 17.3.1: keepNext .15, jc .13, widowControl .44, snapToGrid
            // .32, spacing .33, ind .12, pBdr .24, numPr .19)
            || p.keep_next.is_some()
            || p.keep_lines.is_some()
            || p.contextual_spacing.is_some()
            || p.line_itta
            // A line height in points (`w:lineRule` exact or atLeast) on a paragraph
            // with nothing else to write was dropped with its `w:pPr`
            || p.line_pt.is_some()
            || p.widow_control.is_some()
            || p.no_grid.is_some()
            || p.align_itta
            || p.ind_itta || p.ind_chars.is_some()
            || p.left_twips != 0
            || p.right_twips != 0
            || p.first_line_chars.is_some()
            || p.border.aru()
            || p.border.stated()
            || p.auto_before.is_some()
            || p.auto_after.is_some()
            || p.before_itta
            || p.after_itta
            || p.auto_space_de.is_some()
            || p.auto_space_dn.is_some()
            || p.flags != typeset::ParaFlags::default()
            || p.list_off
            // Tracked changes of the paragraph (ECMA-376 17.13.5): the state of its
            // mark, the old properties, numbering that was changed
            || !p.rev.mark.is_empty()
            || p.rev.mark_rpr.as_ref().is_some_and(|m| !m.xml.is_empty())
            || p.rev.mark_rpr_change.is_some()
            || p.rev.ppr_change.is_some()
            || !p.rev.num.is_empty()
            || (p.runs.iter().all(|r| r.text.is_empty()) && p.runs.first().is_some_and(|r| r.font.is_some() || r.size_pt.is_some() || r.fmt != typeset::CharFormat::default()))
            || p.mark.as_deref().is_some_and(|m| m.fmt != typeset::CharFormat::default());
        if has_ppr {
            w.write_event(Event::Start(BS::new("w:pPr"))).unwrap();
            // 段落のスタイル(pPr の先頭に置く — スキーマの並び)。
            // **原文の styleId が第一** — 役割を知らない名前も、日本語版
            // Word の "1" も、読んだままを返す(2026-08-12 発注者確定)
            if let Some(id) = &p.style_id {
                let mut st = BS::new("w:pStyle");
                st.push_attribute(("w:val", id.as_str()));
                w.write_event(Event::Empty(st)).unwrap();
            } else {
                match p.style {
                    ParaStyle::Heading(n) => {
                        let mut st = BS::new("w:pStyle");
                        st.push_attribute(("w:val", format!("Heading{n}").as_str()));
                        w.write_event(Event::Empty(st)).unwrap();
                    }
                    ParaStyle::Toc(n) => {
                        let mut st = BS::new("w:pStyle");
                        st.push_attribute(("w:val", format!("TOC{n}").as_str()));
                        w.write_event(Event::Empty(st)).unwrap();
                    }
                    ParaStyle::Tof => {
                        let mut st = BS::new("w:pStyle");
                        st.push_attribute(("w:val", "TableofFigures"));
                        w.write_event(Event::Empty(st)).unwrap();
                    }
                    ParaStyle::Quote => {
                        let mut st = BS::new("w:pStyle");
                        st.push_attribute(("w:val", "Quote"));
                        w.write_event(Event::Empty(st)).unwrap();
                    }
                    // 文書の表題。Word の「表題」(Title)に当たる
                    ParaStyle::Title => {
                        let mut st = BS::new("w:pStyle");
                        st.push_attribute(("w:val", "Title"));
                        w.write_event(Event::Empty(st)).unwrap();
                    }
                    ParaStyle::Body => {}
                }
            }
            // Keep with the next paragraph (`w:keepNext`, ECMA-376 17.3.1.15). Read
            // and held in the model, and never written: 314 places of 4 files
            // lost it on saving (2026-10-21). The order of the children of
            // `w:pPr` is that of CT_PPrBase (17.3.1.26): pStyle, keepNext,
            // keepLines, pageBreakBefore, framePr, widowControl, numPr, pBdr,
            // shd, tabs, autoSpaceDE, autoSpaceDN, snapToGrid, spacing, ind, jc,
            // outlineLvl, then sectPr
            // `w:keepNext` and `w:keepLines` (17.3.1.15, 17.3.1.14) are
            // three-valued: a paragraph that states an explicit off writes
            // `w:val="0"`, which cancels the style's
            for (tag, v) in [("w:keepNext", p.keep_next), ("w:keepLines", p.keep_lines)] {
                if let Some(v) = v {
                    let mut e = BS::new(tag);
                    if !v {
                        e.push_attribute(("w:val", "0"));
                    }
                    w.write_event(Event::Empty(e)).unwrap();
                }
            }
            // Word does not start a new page for `w:pageBreakBefore` on the paragraph that
            // ends a section (it holds the `w:sectPr`); a page break at the head of its
            // content does (checked with Word 16.0.20527, 2026-11-04: a template whose
            // chapters start after a page break and a continuous section break lost three
            // page breaks and one page)
            if p.page_break_before && p.sect.is_none() {
                w.write_event(Event::Empty(BS::new("w:pageBreakBefore"))).unwrap();
            }
            // The frame the paragraph stands in (`w:framePr`, 17.3.1.11), as the file wrote it
            if let Some(f) = &p.frame_pr {
                let _ = w.get_mut().write_all(f.as_bytes());
            }
            // `w:widowControl` (17.3.1.44): on is the default of Word, and a paragraph
            // that says it either way is written back as it said
            if let Some(v) = p.widow_control {
                let mut e = BS::new("w:widowControl");
                if !v {
                    e.push_attribute(("w:val", "0"));
                }
                w.write_event(Event::Empty(e)).unwrap();
            }
            // `w:numberingChange` and `w:ins` of the numbering (CT_NumPr, 17.9.17)
            let num_rev_xml: String = p.rev.num.iter()
                .map(|r| super::revision::element_xml(r, super::revision::next_id()))
                .collect();
            if p.list != ListKind::None {
                w.write_event(Event::Start(BS::new("w:numPr"))).unwrap();
                let mut lv = BS::new("w:ilvl");
                // The level the file stated while the indent is still what it was
                // when read (`indent` is the larger of the level and the indent);
                // an indent that was changed since is the new level
                let level = match p.list_level {
                    Some(l) if l.indent_at_read == p.indent => l.level,
                    _ => p.indent.min(8),
                };
                lv.push_attribute(("w:val", level.to_string().as_str()));
                w.write_event(Event::Empty(lv)).unwrap();
                let mut id = BS::new("w:numId");
                // The list the paragraph read, when the package keeps the
                // numbering it was read from; else the two this writer makes
                let orig = ORIG_NUM.with(|c| c.get());
                let nid = match p.list_id {
                    Some(n) if typeset::is_own_list_id(n) => {
                        spec_num_id(own_list_index(n, level, ListSpec::of(p, true)), orig).to_string()
                    }
                    Some(n) if orig && typeset::preset_of_list_id(n).is_none() => n.to_string(),
                    _ => match ListSpec::of(p, orig) {
                        Some(spec) => spec_num_id(list_spec_index(spec), orig).to_string(),
                        None => (if p.list == ListKind::Number { "2" } else { "1" }).to_string(),
                    },
                };
                id.push_attribute(("w:val", nid.as_str()));
                w.write_event(Event::Empty(id)).unwrap();
                let _ = w.get_mut().write_all(num_rev_xml.as_bytes());
                w.write_event(Event::End(BytesEnd::new("w:numPr"))).unwrap();
            } else if p.list_off {
                // Keep the removal of the style's numbering (`w:numId
                // w:val="0"`, ECMA-376 17.9.19); without it the style's
                // bullet comes back when the file is opened again
                w.write_event(Event::Start(BS::new("w:numPr"))).unwrap();
                // The level the paragraph stated beside the `0` (CT_NumPr: ilvl, numId)
                if let Some(l) = p.list_level {
                    let mut lv = BS::new("w:ilvl");
                    lv.push_attribute(("w:val", l.level.to_string().as_str()));
                    w.write_event(Event::Empty(lv)).unwrap();
                }
                let mut id = BS::new("w:numId");
                id.push_attribute(("w:val", "0"));
                w.write_event(Event::Empty(id)).unwrap();
                let _ = w.get_mut().write_all(num_rev_xml.as_bytes());
                w.write_event(Event::End(BytesEnd::new("w:numPr"))).unwrap();
            } else if !p.rev.num.is_empty() {
                w.write_event(Event::Start(BS::new("w:numPr"))).unwrap();
                let _ = w.get_mut().write_all(num_rev_xml.as_bytes());
                w.write_event(Event::End(BytesEnd::new("w:numPr"))).unwrap();
            }
            // `w:suppressLineNumbers` (17.3.1.35), after `w:numPr`
            if let Some(v) = p.flags.suppress_line_numbers {
                let mut e = BS::new("w:suppressLineNumbers");
                e.push_attribute(("w:val", if v { "1" } else { "0" }));
                w.write_event(Event::Empty(e)).unwrap();
            }
            // Paragraph borders (`w:pBdr`, 17.3.1.24): the pens the file stated
            // while the model agrees with them; else the sides the model holds
            // with its one width and one space, each `single` and `auto`. A
            // paragraph that is only `boxed` (the screen's switch) gets the
            // four sides
            let sides = if p.border.aru() || p.border.stated() {
                Some(p.border)
            } else if p.boxed {
                Some(typeset::ParaBorder { space_pt: 4.0, w_pt: 0.5, ..typeset::ParaBorder::kakomi() })
            } else {
                None
            };
            if let Some(bd) = sides {
                w.write_event(Event::Start(BS::new("w:pBdr"))).unwrap();
                // The pens the file stated, `none` sides included, while the model
                // still agrees with them
                let stated = if p.border.aru() || p.border.stated() { p.border.pens_to_write() } else { None };
                if let Some(pens) = stated {
                    for (side, pen) in ["top", "left", "bottom", "right", "between"].into_iter().zip(pens) {
                        if let Some(pen) = pen {
                            let tag = format!("w:{side}");
                            let mut b = BS::new(tag.as_str());
                            for (k, v) in pen.attrs() {
                                b.push_attribute((k, v.as_str()));
                            }
                            w.write_event(Event::Empty(b)).unwrap();
                        }
                    }
                }
                // Else from the fields (CT_PBdr: top, left, bottom, right, between)
                for (side, on) in [("top", bd.top), ("left", bd.left), ("bottom", bd.bottom),
                                   ("right", bd.right), ("between", bd.between)] {
                    if !on || stated.is_some() {
                        continue;
                    }
                    let tag = format!("w:{side}");
                    let mut b = BS::new(tag.as_str());
                    b.push_attribute(("w:val", "single"));
                    if bd.w_pt > 0.0 {
                        b.push_attribute(("w:sz", ((bd.w_pt * 8.0).round() as i64).max(2).to_string().as_str()));
                    }
                    b.push_attribute(("w:space", (bd.space_pt.round() as i64).max(0).to_string().as_str()));
                    b.push_attribute(("w:color", if p.border.aru() { "auto" } else { "000000" }));
                    w.write_event(Event::Empty(b)).unwrap();
                }
                w.write_event(Event::End(BytesEnd::new("w:pBdr"))).unwrap();
            }
            // Background colour (`w:shd`, 17.3.1.31)
            // The pattern and the theme fill of the file stay while the fill is the one it stated
            let shd_kept = p.rev.shd_kept.as_ref().filter(|k| k.at == p.shade);
            if p.shade.is_some() || shd_kept.is_some() {
                let mut sh = BS::new("w:shd");
                if let Some(k) = shd_kept {
                    for (n, v) in &k.attrs {
                        sh.push_attribute((n.as_str(), v.as_str()));
                    }
                }
                if !shd_kept.is_some_and(|k| k.attrs.iter().any(|(n, _)| n == "w:val")) {
                    sh.push_attribute(("w:val", "clear"));
                }
                if !shd_kept.is_some_and(|k| k.attrs.iter().any(|(n, _)| n == "w:color")) {
                    sh.push_attribute(("w:color", "auto"));
                }
                sh.push_attribute(("w:fill", p.shade.as_deref().unwrap_or("auto")));
                w.write_event(Event::Empty(sh)).unwrap();
            }
            // **The paragraph's own tab stops** (`w:tabs`, ECMA-376 17.3.1.38),
            // after `w:shd` and before `w:spacing` and `w:ind` in the order of
            // `CT_PPrBase`. They were never written, so saving moved every
            // tab to the default stops: the date of the Tokyo Hello Work
            // resume, sent to a right stop at 7655 twips, sat right after
            // the title (2026-09-23)
            if !p.tab_stops.is_empty() || !p.tab_clears.is_empty() {
                w.write_event(Event::Start(BS::new("w:tabs"))).unwrap();
                // The stops as the paragraph lists them, then the ones it takes away
                let mut at: Vec<(i32, Option<&typeset::TabStop>)> = p.tab_stops.iter().map(|t| (t.twips, Some(t))).collect();
                at.extend(p.tab_clears.iter().filter(|c| !p.tab_stops.iter().any(|t| t.twips == **c)).map(|c| (*c, None)));
                for (pos, t) in at {
                    let Some(t) = t else {
                        let mut e = BS::new("w:tab");
                        e.push_attribute(("w:val", "clear"));
                        e.push_attribute(("w:pos", pos.to_string().as_str()));
                        w.write_event(Event::Empty(e)).unwrap();
                        continue;
                    };
                    let mut e = BS::new("w:tab");
                    let val = match t.kind {
                        typeset::TabKind::Left => "left",
                        typeset::TabKind::Center => "center",
                        typeset::TabKind::Right => "right",
                        typeset::TabKind::Decimal => "decimal",
                    };
                    e.push_attribute(("w:val", val));
                    if let Some(l) = t.leader {
                        let na = match l {
                            '.' => "dot",
                            '\u{00B7}' => "middleDot",
                            '-' => "hyphen",
                            _ => "underscore",
                        };
                        e.push_attribute(("w:leader", na));
                    }
                    e.push_attribute(("w:pos", t.twips.to_string().as_str()));
                    w.write_event(Event::Empty(e)).unwrap();
                }
                w.write_event(Event::End(BytesEnd::new("w:tabs"))).unwrap();
            }
            // `w:suppressAutoHyphens` (17.3.1.34), after `w:tabs`
            if let Some(v) = p.flags.suppress_hyphens {
                let mut e = BS::new("w:suppressAutoHyphens");
                e.push_attribute(("w:val", if v { "1" } else { "0" }));
                w.write_event(Event::Empty(e)).unwrap();
            }
            // The line breaking rules (ECMA-376 17.3.1.16 `w:kinsoku`, 17.3.1.45
            // `w:wordWrap`, 17.3.1.21 `w:overflowPunct`, 17.3.1.43
            // `w:topLinePunct`), in the order of CT_PPrBase: after `w:tabs`
            // and before `w:autoSpaceDE`. A paragraph that states one is
            // written back with its value, off included: it cancels the style's
            for (tag, v) in [
                ("w:kinsoku", p.flags.kinsoku), ("w:wordWrap", p.flags.word_wrap),
                ("w:overflowPunct", p.flags.overflow_punct), ("w:topLinePunct", p.flags.top_line_punct),
            ] {
                if let Some(v) = v {
                    let mut e = BS::new(tag);
                    e.push_attribute(("w:val", if v { "1" } else { "0" }));
                    w.write_event(Event::Empty(e)).unwrap();
                }
            }
            // The automatic space between East Asian text and Latin letters
            // or digits, as the paragraph said it (ECMA-376 17.3.1.2 and
            // 17.3.1.3, after `w:tabs` in `CT_PPrBase`). Dropped on saving,
            // a form that turns it off would get the space in Word
            for (tag, v) in [("w:autoSpaceDE", p.auto_space_de), ("w:autoSpaceDN", p.auto_space_dn)] {
                if let Some(v) = v {
                    let mut e = BS::new(tag);
                    e.push_attribute(("w:val", if v { "1" } else { "0" }));
                    w.write_event(Event::Empty(e)).unwrap();
                }
            }
            // The paragraph runs from right to left (`w:bidi`, 17.3.1.6), after
            // `w:autoSpaceDN` and before `w:snapToGrid`
            if let Some(v) = p.flags.bidi {
                let mut e = BS::new("w:bidi");
                e.push_attribute(("w:val", if v { "1" } else { "0" }));
                w.write_event(Event::Empty(e)).unwrap();
            }
            // `w:adjustRightInd` (17.3.1.1), after `w:bidi`
            if let Some(v) = p.flags.adjust_right_ind {
                let mut e = BS::new("w:adjustRightInd");
                e.push_attribute(("w:val", if v { "1" } else { "0" }));
                w.write_event(Event::Empty(e)).unwrap();
            }
            // Do not snap to the document grid (`w:snapToGrid` 0, 17.3.1.32)
            // A paragraph may state it on as well, to cancel the style's off
            if let Some(no_grid) = p.no_grid {
                let mut e = BS::new("w:snapToGrid");
                e.push_attribute(("w:val", if no_grid { "0" } else { "1" }));
                w.write_event(Event::Empty(e)).unwrap();
            }
            // 行間と**段落の前後の空き**。前は w:line だけ書いていたので、
            // Word の文書を開いて保存すると before / after が黙って消えていた
            // (2026-08-15)。twips = pt × 20
            let has_line_spacing = (p.spacing() - 1.0).abs() > 0.001;
            // **原本が高さそのものを言っていたら、そのまま書き戻します。**
            // 倍率に直して書くと、開き直したときに別の数になります
            let before = (p.space_before_pt * 20.0).round() as u32;
            let after = (p.space_after_pt * 20.0).round() as u32;
            // **新しく作った文書には行の高さを明に書きます。**
            //
            // 書かないと、開いた側が自分の既定を当てます。Word の「1行」は
            // 字の大きさの 1.15 倍ほど、こちらは 10.5pt に対して 6.4mm
            // (1.73 倍)なので、同じ文書が別の頁数に折れます。200 段落の
            // 文書で、こちらは5ページ・LibreOffice は3ページでした
            // (2026-08-29 に実際に変換して分かりました)。頁数がずれると、
            // ページに貼り付く図形の置き場も、目次の頁番号も狂います。
            //
            // **開いた元がある文書では書きません。** 原本が「1.5行」と
            // 言っているのを、こちらの mm に置き替えるのは書き替えです。
            // **倍率の指定がある段落は触りません。** 絶対の高さで書くと
            // 「1.5倍」という指定そのものが消え、開き直すと別の数になります
            // (2026-08-29 に往復の試験が落ちて気づきました)
            let gyou_tw = (SARA.with(|c| c.get()) && !has_line_spacing).then(|| {
                let lh = typeset::LINE_MM * p.spacing() * typeset::head_scale_of(p.style);
                (lh * 72.0 * 20.0 / 25.4).round() as u32
            });
            if has_line_spacing || p.line_itta || before > 0 || after > 0 || gyou_tw.is_some()
                || p.line_pt.is_some() || p.before_itta || p.after_itta
                || p.auto_before.is_some() || p.auto_after.is_some() || p.rev.spacing_lines.is_some()
            {
                let mut sp = BS::new("w:spacing");
                // A `w:before` or `w:after` of 0 the paragraph stated takes away the
                // style's space, so it is written too
                if before > 0 || p.before_itta {
                    sp.push_attribute(("w:before", before.to_string().as_str()));
                }
                if after > 0 || p.after_itta {
                    sp.push_attribute(("w:after", after.to_string().as_str()));
                }
                // `w:beforeLines` and `w:afterLines` of the file (17.3.1.33), while the space is the one
                // it had when the file was read
                if let Some(k) = p.rev.spacing_lines.as_ref()
                    .filter(|k| k.at.as_deref() == Some(spacing_key(p.space_before_pt, p.space_after_pt).as_str()))
                {
                    for (n, v) in &k.attrs {
                        sp.push_attribute((n.as_str(), v.as_str()));
                    }
                }
                // Word's "automatic" space (17.3.1.33 beforeAutospacing and
                // afterAutospacing), in the three states the model holds
                for (name, v) in [("w:beforeAutospacing", p.auto_before), ("w:afterAutospacing", p.auto_after)] {
                    if let Some(v) = v {
                        sp.push_attribute((name, if v { "1" } else { "0" }));
                    }
                }
                if let Some((pt, chodo)) = p.line_pt {
                    sp.push_attribute(("w:line", ((pt * 20.0).round() as i64).to_string().as_str()));
                    sp.push_attribute(("w:lineRule", if chodo { "exact" } else { "atLeast" }));
                } else if let Some(tw) = gyou_tw {
                    // **`atLeast`(この高さ以上)にします。** `exact` だと、
                    // 段落の中に大きい字があるとき Word が字を切ります。
                    // 普通の本文では natural(字の 1.15 倍ほど)より
                    // こちらの方が高いので、同じ高さになります
                    sp.push_attribute(("w:line", tw.to_string().as_str()));
                    sp.push_attribute(("w:lineRule", "atLeast"));
                } else if has_line_spacing || p.line_itta {
                    // A multiple of 1.0 is written only for a paragraph that stated it
                    sp.push_attribute(("w:line", ((p.spacing() * 240.0).round() as u32).to_string().as_str()));
                    sp.push_attribute(("w:lineRule", "auto"));
                }
                w.write_event(Event::Empty(sp)).unwrap();
            }
            // A list item written with a definition of this writer's own (the two default lists, a
            // list with its own mark, a preset of the gallery) takes the indent of its level from
            // the numbering (17.9.23): the level is the paragraph's `indent`, and writing it as
            // `w:ind` as well would count it twice. A list of the original package keeps the
            // indent step as it was written
            let of_file = |n: u32| typeset::preset_of_list_id(n).is_none() && !typeset::is_own_list_id(n);
            let own_def = p.list != ListKind::None && !(ORIG_NUM.with(|c| c.get()) && p.list_id.is_some_and(of_file));
            let indent_step = if own_def { 0 } else { p.indent };
            if indent_step > 0 || p.left_twips != 0 || p.right_twips != 0 || p.first_line_twips != 0
                || p.first_line_chars.is_some() || p.ind_itta || p.ind_chars.is_some()
            {
                let mut ind = BS::new("w:ind");
                // The twips as they were read (2026-08-30). Rounded to steps
                // first, saving alone would move the indent (one character
                // becoming two)
                if p.left_twips != 0 {
                    ind.push_attribute(("w:left", p.left_twips.to_string().as_str()));
                } else if indent_step > 0 {
                    ind.push_attribute(("w:left", (indent_step as u32 * 420).to_string().as_str()));
                }
                // The right indent (`w:right`, 17.3.1.12)
                if p.right_twips != 0 {
                    ind.push_attribute(("w:right", p.right_twips.to_string().as_str()));
                }
                // The indents in characters the file wrote (`w:leftChars` and the others,
                // 17.3.1.12) go back with the twips next to them while the twips are what they
                // were when the file was read; Word takes the characters over the twips, so an
                // indent the app changed would not show if they were kept
                let chars = p.ind_chars.as_deref()
                    .filter(|c| c.at == [p.left_twips, p.right_twips, p.first_line_twips]);
                // A 0 that is stated puts the style's indent away, and stays stated. (A 0 the file
                // gave in characters is written so below)
                let zero = |side: usize| {
                    p.ind_itta && !p.ind_open(side) && chars.is_none_or(|c| {
                        c.zero[side] || ![c.left.is_some(), c.right.is_some(), c.first_line.is_some() || c.hanging.is_some()][side]
                    })
                };
                if p.left_twips == 0 && indent_step == 0 && zero(0) {
                    ind.push_attribute(("w:left", "0"));
                }
                if p.right_twips == 0 && zero(1) {
                    ind.push_attribute(("w:right", "0"));
                }
                if p.first_line_twips == 0 && p.first_line_chars.is_none() && zero(2) {
                    ind.push_attribute(("w:firstLine", "0"));
                }
                if let Some(v) = chars.and_then(|c| c.left) {
                    ind.push_attribute(("w:leftChars", v.to_string().as_str()));
                }
                if let Some(v) = chars.and_then(|c| c.right) {
                    ind.push_attribute(("w:rightChars", v.to_string().as_str()));
                }
                // The first line, in characters when the file said so (100 = one
                // character): the twips were worked out from the characters, and
                // writing both would make a reader take the twips and lose them.
                // Else in twips, a negative one is a hanging indent
                if let Some(c) = p.first_line_chars {
                    let (name, v) = if c >= 0.0 { ("w:firstLineChars", c) } else { ("w:hangingChars", -c) };
                    ind.push_attribute((name, (v.round() as i64).to_string().as_str()));
                } else if p.first_line_twips > 0 {
                    ind.push_attribute(("w:firstLine", p.first_line_twips.to_string().as_str()));
                } else if p.first_line_twips < 0 {
                    ind.push_attribute(("w:hanging", (-p.first_line_twips).to_string().as_str()));
                }
                if p.first_line_chars.is_none() {
                    if let Some(v) = chars.and_then(|c| c.first_line) {
                        ind.push_attribute(("w:firstLineChars", v.to_string().as_str()));
                    }
                    if let Some(v) = chars.and_then(|c| c.hanging) {
                        ind.push_attribute(("w:hangingChars", v.to_string().as_str()));
                    }
                }
                // The paragraph said `w:ind` and every value is 0: say so, or the
                // style's indent comes back (the model drops the style's whole
                // indent for a paragraph that states one)
                // An element the file wrote with no attribute at all stays so: stating 0
                // would put away the indent of the style, which Word keeps
                if ind.attributes().next().is_none() && !chars.is_some_and(|c| c.bare) {
                    ind.push_attribute(("w:left", "0"));
                    ind.push_attribute(("w:firstLine", "0"));
                }
                w.write_event(Event::Empty(ind)).unwrap();
            }
            // The space between paragraphs of one style (`w:contextualSpacing`,
            // 17.3.1.9), after `w:ind` and before `w:jc`
            if let Some(v) = p.contextual_spacing {
                let mut e = BS::new("w:contextualSpacing");
                if !v {
                    e.push_attribute(("w:val", "0"));
                }
                w.write_event(Event::Empty(e)).unwrap();
            }
            if p.align != Align::Left || p.align_itta {
                let mut jc = BS::new("w:jc");
                jc.push_attribute(("w:val", p.align.as_docx()));
                w.write_event(Event::Empty(jc)).unwrap();
            }
            // The flow of the lines (`w:textDirection`, 17.3.1.41), after `w:jc`
            if let Some(d) = p.flags.text_dir {
                let mut e = BS::new("w:textDirection");
                e.push_attribute(("w:val", d.as_docx()));
                w.write_event(Event::Empty(e)).unwrap();
            }
            // `w:textAlignment` (17.3.1.39), after `w:textDirection`
            if let Some(v) = p.flags.text_align {
                let mut e = BS::new("w:textAlignment");
                e.push_attribute(("w:val", v.as_docx()));
                w.write_event(Event::Empty(e)).unwrap();
            }
            // 見出しの階層。スタイル定義(styles.xml)が無い文書でも
            // 見出しとして扱われるように、outlineLvl も付けておく
            // (a heading read from a file gets its level from the style unless the paragraph had
            // its own `w:outlineLvl`, 17.3.1.20)
            if let (ParaStyle::Heading(n), true) = (p.style, !p.flags.from_file || p.flags.outline_own) {
                let mut ol = BS::new("w:outlineLvl");
                ol.push_attribute(("w:val", (n - 1).to_string().as_str()));
                w.write_event(Event::Empty(ol)).unwrap();
            }
            // The conditional formatting mark of the file (`w:cnfStyle`, 17.3.1.8), the last of CT_PPrBase
            if let Some(x) = &p.cnf_style {
                let _ = w.get_mut().write_all(x.as_bytes());
            }
            // The state of the paragraph mark (`w:pPr/w:rPr`, CT_ParaRPr 17.13.5.16:
            // `w:ins`, `w:del`, `w:moveFrom`, `w:moveTo`, then `w:rPrChange`).
            // After `w:outlineLvl` and before `w:sectPr` (CT_PPr)
            // The mark of an empty paragraph gives its line its height (17.3.1.29): the face and
            // the size of its empty run stand there, where a reader looks for them
            let empty_run = p.runs.iter().all(|r| r.text.is_empty()).then(|| p.runs.first()).flatten();
            // The mark's own run properties as the file wrote them. An empty paragraph whose face
            // or size the app has changed since is written from its run: the face and the size of
            // the file are put away, the rest stays
            let mut mark_x = String::new();
            if let Some(m) = &p.rev.mark_rpr {
                mark_x = m.xml.clone();
                if let Some(r) = empty_run {
                    if r.font != m.font_at || r.size_pt != m.size_at {
                        mark_x = strip_mark_face(&mark_x);
                    }
                }
            }
            // A character button pressed at the end of a paragraph, or in an empty one, gives the mark
            // a look of its own: all of it is written (`w:b`, `w:i`, the colour ...), as Euro-Office does
            if mark_x.is_empty() {
                let looks = match empty_run {
                    Some(r) => Some(r),
                    None => p.mark.as_deref(),
                }
                .filter(|r| r.fmt != typeset::CharFormat::default());
                if let Some(r) = looks {
                    let mut tw = Writer::new(Cursor::new(Vec::new()));
                    write_rpr(&mut tw, r);
                    let s = String::from_utf8_lossy(&tw.into_inner().into_inner()).to_string();
                    mark_x = s.strip_prefix("<w:rPr>").and_then(|s| s.strip_suffix("</w:rPr>")).unwrap_or("").to_string();
                }
            }
            let mark_face_kept = ["<w:rFonts ", "<w:sz "].iter().any(|t| mark_x.contains(t));
            if let Some(r) = empty_run {
                if (r.font.is_some() || r.size_pt.is_some()) && !mark_face_kept {
                    if let Some(f) = &r.font {
                        mark_x.push_str(&format!(r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#, f = esc(f)));
                    }
                    if let Some(sz) = r.size_pt {
                        let half = (sz * 2.0).round() as i32;
                        mark_x.push_str(&format!(r#"<w:sz w:val="{half}"/><w:szCs w:val="{half}"/>"#));
                    }
                }
            }
            if !mark_x.is_empty() || !p.rev.mark.is_empty() || p.rev.mark_rpr_change.is_some() {
                let mut x = String::from("<w:rPr>");
                for r in p.rev.mark.iter() {
                    x.push_str(&super::revision::element_xml(r, super::revision::next_id()));
                }
                x.push_str(&mark_x);
                for r in p.rev.mark_rpr_change.iter() {
                    x.push_str(&super::revision::element_xml(r, super::revision::next_id()));
                }
                x.push_str("</w:rPr>");
                let _ = w.get_mut().write_all(x.as_bytes());
            }
            // 節の区切りを原文のまま返す。**pPr の一番後ろ**に置く —
            // スキーマ(CT_PPr)で sectPr は rPr の次、pPrChange の前と
            // 決まっていて、順を守らないと Word が開けない
            if let Some(sb) = &p.sect {
                let _ = w.get_mut().write_all(sb.raw.as_bytes());
            }
            // The properties before the change (`w:pPrChange`, 17.13.5.29), last
            if let Some(pc) = &p.rev.ppr_change {
                let x = super::revision::element_xml(pc, super::revision::next_id());
                let _ = w.get_mut().write_all(x.as_bytes());
            }
            w.write_event(Event::End(BytesEnd::new("w:pPr"))).unwrap();
        }
        if p.page_break_before && p.sect.is_some() {
            let _ = w.get_mut().write_all(br#"<w:r><w:br w:type="page"/></w:r>"#);
        }
        // A paragraph that starts in the next column: the break is the first thing in it
        if p.column_break_before {
            let _ = w.get_mut().write_all(br#"<w:r><w:br w:type="column"/></w:r>"#);
        }
        // The bookmark marks inside the paragraph (ECMA-376 17.13.6), each at
        // its place in the text. The runs are cut where a mark falls inside
        // one, and the marks are written between the pieces. A mark inside a
        // run that cannot be cut (a field, a note mark, a content control,
        // ruby) is written after it
        let text_len = p.text_len();
        // The bookmark marks and the field marks (ECMA-376 17.16.18) go in one
        // list. At one offset a bookmark start comes first, then the field
        // marks in their own order, then the bookmark ends
        let spans = p.field_spans();
        let spans: Vec<typeset::FieldSpan> = spans.into_iter().filter(|s| bmn.fields.contains(&s.id)).collect();
        // A simple field is written as `w:fldSimple` when the paragraph has no
        // hyperlink (the element would have to cross its boundary)
        let linked_span = |s: &typeset::FieldSpan| -> bool {
            let mut at = 0usize;
            p.runs.iter().any(|r| {
                let (a, b) = (at, at + r.text.len());
                at = b;
                a < s.to && b > s.from && has_link(&r.fmt)
            })
        };
        let simple_ids: std::collections::HashSet<&str> = spans.iter()
            .filter(|s| s.simple && !linked_span(s))
            .map(|s| s.id.as_str())
            .collect();
        // `EQ \o\ad(text, pad)` with no result: the text is in the instruction
        let eq_spans: Vec<(usize, usize, typeset::EqDistribute, &str)> = spans.iter()
            .filter(|s| !s.has_result)
            .filter_map(|s| typeset::EqDistribute::parse(&s.instr).map(|e| (s.from, s.to, e, s.id.as_str())))
            .collect();
        let covered = |a: usize, b: usize| -> bool {
            spans.iter().any(|s| s.has_result && s.from <= a && b <= s.to)
        };
        // A picture put in at the caret stands where it was put, in the text
        let text_len_pic = p.text_len();
        let mut new_draws: Vec<(usize, String)> = Vec::new();
        let mut new_placed = vec![false; p.images_new.len()];
        for (i, im) in p.images_new.iter().enumerate() {
            if im.off < text_len_pic && !(im.bytes.is_empty() && im.tex.is_none()) {
                new_draws.push((im.off, new_picture_xml(im, imgn, media)));
                new_placed[i] = true;
            }
        }
        // Comments: numbered through the document, in the order of comments.xml. A comment on a
        // part of the paragraph has its range marks where the range is (17.13.4.3, 17.13.4.4)
        let cmt_ids: Vec<usize> = p.comments.iter()
            .map(|c| {
                cmts.push(c.clone());
                cmts.len()
            })
            .collect();
        let mut cmt_marks: Vec<(usize, u8, String)> = Vec::new();
        for (id, c) in cmt_ids.iter().zip(&p.comments) {
            if let (true, Some((s, e))) = (cmt_ranged(c, text_len_pic), c.range) {
                cmt_marks.push((s, 1, format!(r#"<w:commentRangeStart w:id="{id}"/>"#)));
                cmt_marks.push((e, 3, format!(r#"<w:commentRangeEnd w:id="{id}"/><w:r><w:commentReference w:id="{id}"/></w:r>"#)));
            }
        }
        let mut in_marks: Vec<(usize, u8, Mk)> = Vec::new();
        for (off, rank, x) in &cmt_marks {
            in_marks.push((*off, *rank, Mk::Draw(x)));
        }
        for (off, x) in &new_draws {
            in_marks.push((*off, 4, Mk::Draw(x)));
        }
        for m in p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::In) {
            in_marks.push((m.off.min(text_len), if m.start { 1 } else { 3 }, Mk::Bm(m)));
        }
        // The end of a field that has text comes before a bookmark that starts
        // where it ends; a field with no text keeps its three marks together
        let collapsed: std::collections::HashSet<&str> = spans.iter()
            .filter(|s| s.from == s.to && p.fields.iter().filter(|m| m.id == s.id).all(|m| m.off == s.from))
            .map(|s| s.id.as_str())
            .collect();
        for m in p.fields.iter().filter(|m| bmn.fields.contains(&m.id)) {
            let rank = if m.part == typeset::FieldPart::End && !collapsed.contains(m.id.as_str()) { 0 } else { 1 };
            in_marks.push((m.off.min(text_len), rank + 1, Mk::Fld(m)));
        }
        // Deleted content (a tracked change) stands where it was, after the field marks
        for d in &p.rev.deleted {
            in_marks.push((d.off.min(text_len), 2, Mk::Del(d)));
        }
        // A drawing of an image in the line stands where the image stands in the text. A floating
        // one stands where the paragraph remembers it (`anchor_offs`): its position can be given
        // relative to that character (`relativeFrom="character"`, ECMA-376 20.4.3.4), and a
        // paragraph written anew must not move it. The rest are written first
        let mut draw_at = p.anchor_offsets();
        for (a, at) in p.anchors.iter().zip(&mut draw_at) {
            if at.is_none() {
                *at = p.anchor_offs.get(a).copied().filter(|off| *off > 0);
            }
        }
        for (a, at) in p.anchors.iter().zip(&draw_at) {
            if let Some(off) = at {
                in_marks.push(((*off).min(text_len), 4, Mk::Draw(a)));
            }
        }
        in_marks.sort_by_key(|(o, r, _)| (*o, *r));
        let cuts: Vec<usize> = in_marks.iter().map(|(o, ..)| *o).collect();
        let runs_cut = cut_runs(&p.runs, &cuts);
        // Where each cut run starts
        let run_starts: Vec<usize> = runs_cut.iter().scan(0usize, |at, r| {
            let s = *at;
            *at += r.text.len();
            Some(s)
        }).collect();
        let mark_xml = |bmn: &mut BmIds, m: &Mk| -> String {
            match m {
                Mk::Bm(b) => bmn.xml(b),
                Mk::Del(_) => String::new(),
                Mk::Draw(a) => match p.runs.as_slice() {
                    // A paragraph with nothing but the picture: the size set for it is its run's
                    [r] if r.text.is_empty() && r.fmt.footnote.is_none() => sized_drawing(a, r.size_pt.or(p.mark.as_ref().and_then(|m| m.size_pt))),
                    _ => a.to_string(),
                },
                Mk::Fld(f) => {
                    let eq = (f.part == typeset::FieldPart::Begin)
                        .then(|| eq_spans.iter().find(|e| e.3 == f.id))
                        .flatten();
                    field_mark_xml(f, simple_ids.contains(f.id.as_str()), eq.map(|e| (&e.2, e.0, e.1)),
                        &runs_cut, &run_starts)
                }
            }
        };
        let mut mi = 0usize;
        // The insertion (`w:ins`, `w:moveTo`) that is open: runs that follow one
        // another with the same revision go into one element. It is closed
        // before anything that cannot stand inside it (a hyperlink, a field
        // mark, a deletion)
        let mut open_rev: Option<std::sync::Arc<typeset::Revision>> = None;
        macro_rules! close_rev {
            () => {
                if let Some(r) = open_rev.take() {
                    let _ = w.get_mut().write_all(super::revision::close_tag(&r).as_bytes());
                }
            };
        }
        macro_rules! flush_mark {
            ($m:expr) => {{
                let m: &Mk = $m;
                match m {
                    // A deletion inside an insertion (`<w:ins><w:del>`, text one
                    // author inserted and another deleted) goes into the open
                    // element of the same insertion, or opens it
                    Mk::Del(d) => {
                        let want = d.outer.clone();
                        if open_rev != want {
                            close_rev!();
                            if let Some(r) = &want {
                                let _ = w.get_mut().write_all(
                                    super::revision::open_tag(r, super::revision::next_id()).as_bytes());
                            }
                            open_rev = want;
                        }
                        let _ = w.get_mut().write_all(del_span_xml(d).as_bytes());
                    }
                    _ => {
                        if matches!(m, Mk::Fld(_)) {
                            close_rev!();
                        }
                        let x = mark_xml(bmn, m);
                        let _ = w.get_mut().write_all(x.as_bytes());
                    }
                }
            }};
        }
        while mi < in_marks.len() && in_marks[mi].0 == 0 {
            flush_mark!(&in_marks[mi].2);
            mi += 1;
        }
        // The hyperlink that is open: runs that follow one another with the same
        // target go into one `w:hyperlink`
        let mut open_link: Option<(Option<String>, Option<Box<typeset::LinkAttrs>>)> = None;
        let mut pos = 0usize;
        // The comments of the paragraph that are on the whole paragraph (the others stand where
        // their range is, among the marks)
        for (id, c) in cmt_ids.iter().zip(&p.comments) {
            if !cmt_ranged(c, text_len_pic) {
                let _ = w.get_mut().write_all(
                    format!(r#"<w:commentRangeStart w:id="{id}"/>"#).as_bytes());
            }
        }
        // 読めなかった要素(画像など)を原文のまま返す。
        // (A drawing with a place in the text is written there: the marks below. One with no
        // place comes first)
        for (a, at) in p.anchors.iter().zip(&draw_at) {
            if at.is_some() {
                continue;
            }
            // anchors は宣言付きの <w:r>…</w:r> を丸ごと持っている
            let _ = w.get_mut().write_all(a.as_bytes());
        }
        // The content controls of the file that are open (outermost first)
        let mut raw_open: Vec<std::sync::Arc<typeset::SdtRaw>> = Vec::new();
        // A run with run properties and no content is not written. Properties apply to what a run
        // holds (ECMA-376 17.3.2), so an empty one draws nothing and changes no line; the marks
        // (bookmarks, ranges) and fields that stood beside it are kept on their own.
        for run in &runs_cut {
            // The marks that fall before this run, and the hyperlink around it
            let rs = pos;
            let run_covered = covered(rs, rs + run.text.len());
            let this_link = group_link(run, run_covered);
            // The end of a field stays inside the hyperlink it ends in
            if open_link != this_link {
                close_rev!();
                while mi < in_marks.len() && in_marks[mi].0 <= pos
                    && matches!(&in_marks[mi].2, Mk::Fld(f) if f.part == typeset::FieldPart::End)
                {
                    flush_mark!(&in_marks[mi].2);
                    mi += 1;
                }
                if open_link.take().is_some() {
                    let _ = w.get_mut().write_all(b"</w:hyperlink>");
                }
            }
            while mi < in_marks.len() && in_marks[mi].0 <= pos {
                flush_mark!(&in_marks[mi].2);
                mi += 1;
            }
            // The text of an `EQ` is written in its instruction
            if !run.text.is_empty() && eq_spans.iter().any(|e| e.0 <= rs && rs + run.text.len() <= e.1) {
                pos += run.text.len();
                continue;
            }
            // The content controls the file had around this run, as it wrote them
            let sdt_want = sdt_chain(&run.fmt);
            if raw_open.iter().map(|r| r.uid).ne(sdt_want.iter().map(|r| r.uid)) {
                close_rev!();
                if open_link.take().is_some() {
                    let _ = w.get_mut().write_all(b"</w:hyperlink>");
                }
                let keep = raw_open.iter().zip(&sdt_want).take_while(|(a, b)| a.uid == b.uid).count();
                while raw_open.len() > keep {
                    raw_open.pop();
                    let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
                }
                for r in &sdt_want[keep..] {
                    let _ = w.get_mut().write_all(
                        format!("<w:sdt>{}{}<w:sdtContent>", r.pr, r.end_pr.as_deref().unwrap_or("")).as_bytes());
                    raw_open.push(r.clone());
                }
            }
            if open_link.is_none() {
                if let Some((url, attrs)) = &this_link {
                    let _ = w.get_mut().write_all(link_open(url.as_deref(), attrs.as_deref()).as_bytes());
                    open_link = this_link.clone();
                }
            }
            pos += run.text.len();
            // The insertion this run is in (`w:ins` or `w:moveTo`, 17.13.5.18,
            // 17.13.5.26), inside the hyperlink if there is one. A run with no
            // text leaves the open one as it is
            if !run.text.is_empty() || run.fmt.footnote.is_some() {
                // A cross reference or a merge field is written as `w:fldSimple`,
                // which cannot stand inside the element
                let own_field = (run.fmt.merge.is_some() || run.fmt.field.is_some()) && !run_covered;
                let want = run.fmt.rev.clone().filter(|r| r.kind.adds_text() && !own_field);
                if open_rev != want {
                    close_rev!();
                    if let Some(r) = &want {
                        let _ = w.get_mut().write_all(
                            super::revision::open_tag(r, super::revision::next_id()).as_bytes());
                    }
                    open_rev = want;
                }
            }
            // 脚注・文末脚注の印。**字を持たない run** なので、下の
            // 「空の run は飛ばす」より先に書く。docx は印を run の中に置き、
            // 位置がそのまま「どの語に付いた注か」を表す
            if let Some(fr) = &run.fmt.footnote {
                let tag = if fr.endnote { "endnoteReference" } else { "footnoteReference" };
                let style = if fr.endnote { "EndnoteReference" } else { "FootnoteReference" };
                // The mark keeps what its run says (17.3.2.28), such as bold, and the character
                // style the file has for it, whose id need not be this one
                let mut look = run.clone();
                look.fmt.rev = None;
                look.fmt.style_id.get_or_insert_with(|| style.to_string());
                let _ = w.get_mut().write_all(b"<w:r>");
                write_rpr(w, &look);
                let _ = w.get_mut().write_all(format!(r#"<w:{tag} w:id="{id}"/></w:r>"#, id = esc(&fr.id)).as_bytes());
                continue;
            }
            if run.text.is_empty() { continue }
            // 相互参照はフィールドとして書く(見えている値をキャッシュに持つ)
            let merge_instr = run.fmt.merge.as_ref().map(|name| {
                // A name with a space is quoted, as Word writes it
                if name.contains(char::is_whitespace) {
                    format!(" MERGEFIELD \"{name}\" ")
                } else {
                    format!(" MERGEFIELD {name} ")
                }
            });
            let ref_instr = run.fmt.field.as_ref().map(|rf| {
                if rf.page {
                    format!(" PAGEREF {} \\h ", rf.name)
                } else {
                    format!(" REF {} \\h ", rf.name)
                }
            });
            if let (Some(instr), false) = (ref_instr.or(merge_instr), run_covered) {
                let b = if run.fmt.bold { "<w:b/>" } else { "" };
                let color = run.fmt.color.as_deref()
                    .map(|c| format!(r#"<w:color w:val="{c}"/>"#))
                    .unwrap_or_default();
                // 大きさは指定のある run だけ書く(無指定を焼き込まない)
                let sz_xml = run.size_pt
                    .map(|pt| format!(r#"<w:sz w:val="{}"/>"#, (pt * 2.0).round() as i32))
                    .unwrap_or_default();
                let _ = w.get_mut().write_all(format!(
                    concat!(
                        r#"<w:fldSimple w:instr="{instr}"><w:r><w:rPr>{b}{color}{sz}"#,
                        r#"</w:rPr>"#,
                        r#"<w:t xml:space="preserve">{t}</w:t></w:r></w:fldSimple>"#
                    ),
                    instr = esc(&instr),
                    b = b,
                    color = color,
                    sz = sz_xml,
                    t = esc(&run.text),
                ).as_bytes());
                continue;
            }
            // ページ番号・ページ数の印はフィールドとして書く
            // (印の前後で run を割る)。中の「1」は開く側が計算し直す種
            let mut chunks: Vec<(u8, Option<char>, String)> =
                vec![(0, None, String::new())];
            let mode = 0u8;
            for (bi, ch) in run.text.char_indices() {
                match ch {
                    // Inside a field that was read the instruction is written by
                    // its marks, and the result is a number the reader of the file
                    // works out again
                    PAGE_MARK | PAGES_MARK if covered(rs + bi, rs + bi + ch.len_utf8()) => {
                        chunks.last_mut().unwrap().2.push('1')
                    }
                    PAGE_MARK | PAGES_MARK => chunks.push((mode, Some(ch), String::new())),
                    _ => chunks.last_mut().unwrap().2.push(ch),
                }
            }
            for (_, mark, chunk) in chunks {
            if let Some(mk) = mark {
                let instr = if mk == PAGE_MARK { " PAGE " } else { " NUMPAGES " };
                let _ = w.get_mut().write_all(format!(r#"<w:fldSimple w:instr="{instr}"><w:r>"#).as_bytes());
                write_rpr(w, run);
                let _ = w.get_mut().write_all(b"<w:t>1</w:t></w:r></w:fldSimple>");
            }
            if chunk.is_empty() { continue }
            let ttag = "w:t";
            // 記入欄(コンテンツコントロール)。run を w:sdt で包む
            // A control the file wrote around this run (or its paragraphs) is not written again
            let sdt_kept = sdt_is_kept(run);
            let sdt = run.fmt.sdt.as_deref().filter(|_| !sdt_kept);
            if let Some(sd) = sdt {
                let pr = sdt_pr_of_field(sd, run.text.contains('☑'));
                let _ = w.get_mut().write_all(
                    format!("<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent>").as_bytes(),
                );
            }
            // ルビ。基底の run を w:ruby(rt + rubyBase)で包む(Word の作法)
            let ruby_rt = run.fmt.ruby.as_deref().filter(|t| !t.is_empty());
            if let Some(rt) = ruby_rt {
                // ルビの寸法は無くても書く(hps が無いと Word がルビを出さない)。
                // 無指定の run は文書の既定で導く — run 自身の w:sz とは別の話
                let rpt = run.pt(base);
                let hps = rpt.round() as i32; // 半分の大きさ(半ポイント)
                let base_sz = (rpt * 2.0).round() as i32;
                let raise = (rpt * 2.0 * 0.9).round() as i32;
                // What the file wrote (the `w:rubyPr` and the `w:rt` run's properties) goes back
                // while the ruby text is the one it went with
                if let Some(k) = run.fmt.ruby_kept.as_deref().filter(|k| k.text == rt) {
                    let _ = w.get_mut().write_all(format!(
                        r#"<w:r><w:ruby>{}<w:rt><w:r>{}<w:t xml:space="preserve">{}</w:t></w:r></w:rt><w:rubyBase>"#,
                        k.pr, k.rt_rpr, esc(rt)
                    ).as_bytes());
                } else {
                let _ = w.get_mut().write_all(format!(
                    concat!(
                        // w:ruby は run の中(ECMA-376 §17.3.3.25 — 親は w:r)。
                        // 段落直下に置くと LibreOffice が基底ごと落とす(実測)
                        r#"<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val="center"/>"#,
                        r#"<w:hps w:val="{hps}"/><w:hpsRaise w:val="{raise}"/>"#,
                        r#"<w:hpsBaseText w:val="{base}"/><w:lid w:val="ja-JP"/>"#,
                        r#"</w:rubyPr><w:rt><w:r><w:rPr>"#,
                        r#"<w:rFonts w:hint="eastAsia"/><w:sz w:val="{hps}"/>"#,
                        r#"</w:rPr><w:t xml:space="preserve">{rt}</w:t></w:r></w:rt>"#,
                        r#"<w:rubyBase>"#
                    ),
                    hps = hps, raise = raise, base = base_sz, rt = esc(rt)
                ).as_bytes());
                }
            }
            // リンク。**読んだ的をそのまま返す** — 包まないと、開いて保存
            // しただけでリンクが黙って消える(2026-08-13 に踏んだ)
            // A run in a group is inside the `w:hyperlink` that is open already
            let linked = (open_link.is_none() && has_link(&run.fmt)).then_some(());
            if linked.is_some() {
                let x = link_open(run.fmt.link.as_deref(), run.fmt.link_attrs.as_deref());
                let _ = w.get_mut().write_all(x.as_bytes());
            }
            w.write_event(Event::Start(BS::new("w:r"))).unwrap();
            write_rpr(w, run);
            for (i, seg) in chunk.split('\n').enumerate() {
                if i > 0 { w.write_event(Event::Empty(BS::new("w:br"))).unwrap(); }
                // タブは要素(w:tab)。w:t の中に生のタブを書くと Word が潰す
                for (j, part) in seg.split('\t').enumerate() {
                    if j > 0 { w.write_event(Event::Empty(BS::new("w:tab"))).unwrap(); }
                    // The characters of a `w:sym` run are written as symbols again
                    if let Some(face) = &run.fmt.sym_font {
                        for c in part.chars() {
                            let mut e = BS::new("w:sym");
                            e.push_attribute(("w:font", face.as_str()));
                            e.push_attribute(("w:char", format!("{:04X}", c as u32).as_str()));
                            w.write_event(Event::Empty(e)).unwrap();
                        }
                        continue;
                    }
                    // U+2011 is the non-breaking hyphen: an element, as Word writes it
                    for (k, piece) in part.split('\u{2011}').enumerate() {
                        if k > 0 { w.write_event(Event::Empty(BS::new("w:noBreakHyphen"))).unwrap(); }
                        if piece.is_empty() { continue }
                        let mut t = BS::new(ttag);
                        t.push_attribute(("xml:space", "preserve"));
                        w.write_event(Event::Start(t)).unwrap();
                        w.write_event(Event::Text(BytesText::new(piece))).unwrap();
                        w.write_event(Event::End(BytesEnd::new(ttag))).unwrap();
                    }
                }
            }
            w.write_event(Event::End(BytesEnd::new("w:r"))).unwrap();
            if ruby_rt.is_some() {
                let _ = w.get_mut().write_all(b"</w:rubyBase></w:ruby></w:r>");
            }
            // The hyperlink was opened after the control (inside its content), so it closes first
            if linked.is_some() {
                w.write_event(Event::End(BytesEnd::new("w:hyperlink"))).unwrap();
            }
            if sdt.is_some() {
                let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
            }
            }
        }
        // The end of a field that ends with the last run stays in the hyperlink
        while mi < in_marks.len() && matches!(&in_marks[mi].2, Mk::Fld(f) if f.part == typeset::FieldPart::End) {
            flush_mark!(&in_marks[mi].2);
            mi += 1;
        }
        close_rev!();
        if open_link.take().is_some() {
            let _ = w.get_mut().write_all(b"</w:hyperlink>");
        }
        for _ in raw_open.drain(..) {
            let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
        }
        // このアプリで挿した画像。部品(media・rels)は write_with が同じ番号で作る
        for (i, im) in p.images_new.iter().enumerate() {
            if new_placed[i] {
                continue;
            }
            // A picture that was named by a path and could not be loaded has no bytes: there is
            // nothing to embed (a formula with no picture yet keeps its source in the text)
            if im.bytes.is_empty() && im.tex.is_none() {
                continue;
            }
            let xml = new_picture_xml(im, imgn, media);
            let _ = w.get_mut().write_all(xml.as_bytes());
        }
        for (id, c) in cmt_ids.iter().zip(&p.comments) {
            if !cmt_ranged(c, text_len_pic) {
                let _ = w.get_mut().write_all(format!(
                    r#"<w:commentRangeEnd w:id="{id}"/><w:r><w:commentReference w:id="{id}"/></w:r>"#
                ).as_bytes());
            }
        }
        // The marks left, at the end of the text
        while mi < in_marks.len() {
            flush_mark!(&in_marks[mi].2);
            mi += 1;
        }
        w.write_event(Event::End(BytesEnd::new("w:p"))).unwrap();
        bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::After));
}

/// `paragraphs` of a header or footer has only the paragraphs outside its tables. A part with a
/// table, and one that the model holds without a part of the package (made from an odt, or added
/// here), is written from its blocks; the others from their paragraphs
pub(super) fn hf_from_blocks(hf: &typeset::HeadFoot) -> bool {
    hf.has_table() || hf.part.is_none() && !hf.blocks.is_empty()
}

/// The pictures and the targets of links that a part other than the body names. Their ids go on
/// from the ones its relationships already have (an earlier save of this program)
#[derive(Default, Clone)]
pub(super) struct PartNeeds {
    first_img: usize,
    pub media: Vec<std::sync::Arc<Vec<u8>>>,
    first_link: usize,
    links: Vec<String>,
}

impl PartNeeds {
    fn new(rels: &str) -> PartNeeds {
        let highest = super::write_notes::highest;
        PartNeeds { first_img: highest(rels, "rIdJO"), first_link: highest(rels, "rIdJOlnk"), ..Default::default() }
    }

    fn is_empty(&self) -> bool {
        self.media.is_empty() && self.links.is_empty()
    }

    /// Runs `f` while the links of `paras` are known by their ids in this part
    fn with_links<'a, T>(&mut self, paras: impl Iterator<Item = &'a Paragraph>, f: impl FnOnce(&mut Self) -> T) -> T {
        for u in paras.flat_map(|p| p.runs.iter()).filter_map(|r| r.fmt.link.as_ref()) {
            if !self.links.contains(u) {
                self.links.push(u.clone());
            }
        }
        let map = self.links.iter().enumerate().map(|(i, u)| (u.clone(), self.first_link + i)).collect();
        let was = LINKS.with(|m| m.replace(map));
        let out = f(self);
        LINKS.with(|m| m.replace(was));
        out
    }

    /// The files of the pictures, and the relationships to add to the part's own
    fn files(&self, part: &str) -> (Vec<(String, Vec<u8>)>, String) {
        let file = part.rsplit('/').next().unwrap_or(part);
        let stem = file.strip_suffix(".xml").unwrap_or(file);
        let mut rels = String::new();
        let mut out = Vec::new();
        for (i, m) in self.media.iter().enumerate() {
            let n = self.first_img + i + 1;
            let (ext, _) = image_kind(m);
            rels.push_str(&format!(r#"<Relationship Id="rIdJO{n}" Type="{RNS_DOC}/image" Target="media/{stem}_img{n}.{ext}"/>"#));
            out.push((format!("word/media/{stem}_img{n}.{ext}"), m.to_vec()));
        }
        for (i, u) in self.links.iter().enumerate() {
            rels.push_str(&link_rel(&link_rid(self.first_link + i), u));
        }
        (out, rels)
    }
}

/// The path of the relationships of a part of `word/`
fn rels_path(part: &str) -> String {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("word", part));
    format!("{dir}/_rels/{file}.rels")
}

/// The relationship of an external link
fn link_rel(rid: &str, url: &str) -> String {
    format!(r#"<Relationship Id="{rid}" Type="{RNS_DOC}/hyperlink" Target="{}" TargetMode="External"/>"#, esc(url))
}

/// The xml of a header or footer, and what it needs of relationships. `rels` are those that the
/// part has in the original
pub(super) fn hf_xml_media(hf: &typeset::HeadFoot, footer: bool, base: f32, rels: &str) -> (String, PartNeeds) {
    let paras: Vec<&Paragraph> = if hf_from_blocks(hf) {
        hf.blocks.iter().flat_map(|b| match b { Block::Para(p) => vec![p], Block::Table(t) => t.all_paragraphs() }).collect()
    } else {
        hf.paragraphs.iter().collect()
    };
    let mut needs = PartNeeds::new(rels);
    let xml = needs.with_links(paras.into_iter(), |needs| hf_xml_with(hf, footer, base, needs));
    (xml, needs)
}

fn hf_xml_with(hf: &typeset::HeadFoot, footer: bool, base: f32, needs: &mut PartNeeds) -> String {
    use quick_xml::events::{BytesEnd, BytesStart as BS};
    let root_name = if footer { "w:ftr" } else { "w:hdr" };
    let mut w = Writer::new(Cursor::new(Vec::new()));
    let mut root = BS::new(root_name);
    root.push_attribute(("xmlns:w", W_NS));
    root.push_attribute(("xmlns:r", RNS_DOC));
    w.write_event(Event::Start(root)).unwrap();
    // コメントはヘッダーには無い(集め先はここでは増えない)
    let (mut imgn, mut media, mut cmts, mut trkn) = (needs.first_img, Vec::new(), Vec::new(), 0usize);
    if hf_from_blocks(hf) {
        let paras: Vec<Paragraph> = hf
            .blocks
            .iter()
            .flat_map(|b| match b {
                Block::Para(p) => vec![p.clone()],
                Block::Table(t) => t.all_paragraphs().into_iter().cloned().collect(),
            })
            .collect();
        let mut bmn = BmIds::for_paras(&paras);
        let saved = sdt_enter();
        for b in &hf.blocks {
            match b {
                Block::Para(p) => write_para(&mut w, p, &mut imgn, &mut media, &mut cmts, &mut bmn, &mut trkn, "", base),
                Block::Table(t) => write_table(&mut w, t, &mut imgn, &mut media, &mut cmts, &mut bmn, &mut trkn, "", base),
            }
        }
        sdt_leave(&mut w, saved);
    } else {
        let mut bmn = BmIds::for_paras(&hf.paragraphs);
        let saved = sdt_enter();
        for p in &hf.paragraphs {
            write_para(&mut w, p, &mut imgn, &mut media, &mut cmts, &mut bmn, &mut trkn, "", base);
        }
        sdt_leave(&mut w, saved);
    }
    w.write_event(Event::End(BytesEnd::new(root_name))).unwrap();
    let body = String::from_utf8(w.into_inner().into_inner()).unwrap();
    needs.media = media;
    strip_odf_marks(format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{body}"))
}

/// The marks of the odt reader in a drawing (`odf="radial"` on `a:path`, which names the ODF
/// gradient style that DrawingML has no name for) taken out: Word does not know the attribute
pub(super) fn strip_odf_marks(s: String) -> String {
    if s.contains(" odf=\"") {
        s.replace(" odf=\"radial\"", "").replace(" odf=\"square\"", "")
    } else {
        s
    }
}

/// The part of notes without the notes that the document does not know: not among its notes,
/// not among the ids the part had when the document was read (`note_ids_taken`, which holds the
/// separators too)
fn drop_orphan_notes(part: &str, doc: &typeset::Document, endnote: bool) -> String {
    let tag = if endnote { "endnote" } else { "footnote" };
    let open = format!("<w:{tag} ");
    let close = format!("</w:{tag}>");
    let known = |id: &str| {
        doc.footnotes.iter().any(|f| f.endnote == endnote && f.id == id)
            || doc.note_ids_taken.iter().any(|(i, e)| *e == endnote && i == id)
    };
    let mut out = String::with_capacity(part.len());
    let mut rest = part;
    while let Some(i) = rest.find(&open) {
        out.push_str(&rest[..i]);
        let from = &rest[i..];
        let Some(e) = from.find(&close).map(|e| e + close.len()) else {
            out.push_str(from);
            return out;
        };
        let note = &from[..e];
        let head = &note[..note.find('>').unwrap_or(note.len())];
        let id = head.split("w:id=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
        // A note of ours that is written again below (its earlier copy is in the part from the
        // last save) is not kept twice
        let again = doc.footnotes.iter().any(|f| f.endnote == endnote && f.id == id && f.added);
        if head.contains("w:type=") || (known(id) && !again) {
            out.push_str(note);
        }
        rest = &from[e..];
    }
    out.push_str(rest);
    out
}

/// The xml of paragraphs of a note
fn note_paras(paras: &[Paragraph], needs: &mut PartNeeds, base: f32) -> String {
    let mut w = Writer::new(Cursor::new(Vec::new()));
    let (mut imgn, mut cmts, mut trkn) = (needs.first_img + needs.media.len(), Vec::new(), 0usize);
    let mut bmn = BmIds::for_paras(paras);
    let saved = sdt_enter();
    for p in paras {
        write_para(&mut w, p, &mut imgn, &mut needs.media, &mut cmts, &mut bmn, &mut trkn, "", base);
    }
    sdt_leave(&mut w, saved);
    strip_odf_marks(String::from_utf8(w.into_inner().into_inner()).unwrap())
}

/// 足した注を `footnotes.xml`(`endnotes.xml`)に織り込む。
///
/// **原本があるときは丸ごと作り直さない。** 仕切り線の定義や、こちらが
/// 模型に持っていない書式がそこにあるので、**閉じ札の直前へ差し込む**だけにする
/// (`sectPr` を原文のまま返すのと同じ作法)。
///
/// 原本が無いときだけ、仕切り線ごと新しく作る — Word は
/// `separator` と `continuationSeparator` が無いと注を出さない。
fn notes_xml(orig: Option<&str>, add: &[&typeset::Footnote], endnote: bool, base: f32, needs: &mut PartNeeds) -> String {
    let tag = if endnote { "endnote" } else { "footnote" };
    let root = format!("w:{tag}s");
    let mut body = String::new();
    for n in add {
        let inner = note_paras(&n.paragraphs, needs, base);
        // The mark that shows the note's own number (footnoteRef, endnoteRef) stands first in the note's first paragraph, after its properties
        let mark = if endnote {
            "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:endnoteRef/></w:r>"
        } else {
            "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r>"
        };
        let inner = if inner.starts_with("<w:p>") || inner.starts_with("<w:p ") { super::write_notes::at_head(&inner, mark) } else { inner };
        body.push_str(&format!(
            "<w:{tag} w:id=\"{id}\">{inner}</w:{tag}>",
            tag = tag, id = esc(&n.id), inner = inner));
    }
    match orig {
        // 原本の閉じ札の直前へ差し込む(中身は1文字も触らない)
        Some(o) => match o.rfind(&format!("</{root}>")) {
            Some(at) => super::write_notes::declare(format!("{}{}{}", &o[..at], body, &o[at..]), &body),
            None => o.to_string(),
        },
        None => {
            // 仕切り線の定義。**これが無いと Word は注を出さない**
            let sep = format!(
                concat!(
                    "<w:{tag} w:type=\"separator\" w:id=\"-1\"><w:p><w:r>",
                    "<w:separator/></w:r></w:p></w:{tag}>",
                    "<w:{tag} w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r>",
                    "<w:continuationSeparator/></w:r></w:p></w:{tag}>",
                ),
                tag = tag);
            super::write_notes::declare(format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
                 <{root} xmlns:w=\"{W_NS}\">{sep}{body}</{root}>",
                root = root, sep = sep, body = body), &body)
        }
    }
}


/// 本文に出てくるリンクの的を**文書の順**で集める(重複は最初の1つ)。
/// 書き手と関係(rels)が**同じ番号**を使うための一本道 — 別々に数えると
/// r:id が食い違い、Word が「修復」に入る。
pub(super) fn collect_links(doc: &Document) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |p: &Paragraph, out: &mut Vec<String>| {
        for r in &p.runs {
            if let Some(u) = &r.fmt.link {
                if !out.iter().any(|x| x == u) {
                    out.push(u.clone());
                }
            }
        }
    };
    for b in &doc.blocks {
        match b {
            Block::Para(p) => push(p, &mut out),
            Block::Table(t) => {
                for p in t.all_paragraphs() {
                    push(p, &mut out);
                }
            }
        }
    }
    out
}

/// Whether a run is written inside a `w:hyperlink`: it names a target the
/// relationships have, or it has an anchor or other attributes of its own
fn has_link(f: &typeset::CharFormat) -> bool {
    f.link_attrs.is_some()
        || f.link.as_deref().is_some_and(|u| LINKS.with(|m| m.borrow().contains_key(u)))
}

thread_local! {
    /// The width of the text of the page in mm, for the tables that say their widths as shares
    static TEXT_WIDTH_MM: std::cell::Cell<f32> = const { std::cell::Cell::new(170.0) };
}

/// Equal shares for a table, and those in its cells, that has neither widths nor shares
fn equal_shares(t: &mut typeset::Table) {
    let cols = t.rows.iter().map(|r| r.iter().map(|c| c.span()).sum::<usize>()).max().unwrap_or(0);
    if t.col_mm.is_empty() && t.col_ratio.iter().sum::<f32>() <= 0.0 {
        t.col_ratio = vec![1.0; cols];
    }
    for n in t.rows.iter_mut().flatten().flat_map(|c| &mut c.paragraphs).filter_map(|p| p.nested.as_deref_mut()) {
        equal_shares(n);
    }
}

/// Whether the table, or one in its cells, has no widths
fn wants_widths(t: &typeset::Table) -> bool {
    t.col_mm.is_empty() && t.rows.iter().any(|r| !r.is_empty())
        || t.rows.iter().flatten().flat_map(|c| &c.paragraphs).any(|p| p.nested.as_deref().is_some_and(wants_widths))
}

thread_local! {
    /// How many content controls that hold paragraphs are open in the paragraphs being written
    static SDT_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The contents of `w:sdtPr` for a field the app made (`checked`: the box of a check box or a
/// radio button is ticked)
pub fn sdt_pr_of_field(sd: &typeset::Sdt, checked: bool) -> String {
    use typeset::SdtKind as K;
    let mut pr = String::new();
    if !sd.alias.is_empty() {
        pr.push_str(&format!(r#"<w:alias w:val="{}"/>"#, esc(&sd.alias)));
    }
    // うちだけの種類は印(jo:*)が要る。名前も付いていたら
    // 「jo:email:連絡先」に合成する(読む側の split_tag と対)
    let marker = sd.kind.as_tag();
    let tag = if sd.tag.is_empty() || sd.tag == marker {
        marker.to_string()
    } else if marker.is_empty() {
        sd.tag.clone()
    } else {
        format!("{marker}:{}", sd.tag)
    };
    if !tag.is_empty() {
        pr.push_str(&format!(r#"<w:tag w:val="{}"/>"#, esc(&tag)));
    }
    match sd.kind {
        K::Combo | K::Dropdown => {
            let tag = if sd.kind == K::Combo {
                "w:comboBox"
            } else {
                "w:dropDownList"
            };
            pr.push_str(&format!("<{tag}>"));
            for it in &sd.items {
                pr.push_str(&format!(
                    r#"<w:listItem w:displayText="{0}" w:value="{0}"/>"#,
                    esc(it)
                ));
            }
            pr.push_str(&format!("</{tag}>"));
        }
        K::Picture => pr.push_str("<w:picture/>"),
        K::Date => pr.push_str("<w:date/>"),
        // チェックとラジオは Word 2010 の拡張(w14:checkbox)で書く。
        // 入っているかは欄の字(☑)で決める。ラジオは tag の
        // jo:radio で種類を残す(Word にラジオの部品は無い)
        K::Checkbox | K::Radio => {
            let on = checked;
            pr.push_str(&format!(
                concat!(
                    r#"<w14:checkbox><w14:checked w14:val="{}"/>"#,
                    r#"<w14:checkedState w14:val="2611" w14:font="MS Gothic"/>"#,
                    r#"<w14:uncheckedState w14:val="2610" w14:font="MS Gothic"/>"#,
                    r#"</w14:checkbox>"#
                ),
                u8::from(on)
            ));
        }
        K::Text | K::Email | K::Phone | K::Complex
        | K::Signature => pr.push_str("<w:text/>"),
    }
    pr
}

/// The start of a content control the file wrote, as it was
fn write_sdt_start(w: &mut Writer<Cursor<Vec<u8>>>, r: &typeset::SdtRaw) {
    let _ = w.get_mut().write_all(
        format!("<w:sdt>{}{}<w:sdtContent>", r.pr, r.end_pr.as_deref().unwrap_or("")).as_bytes());
}

/// The start of a run of paragraphs (the body, a cell, a part): none of the controls around the
/// ones before it is open. Gives what to hand to [`sdt_leave`]
fn sdt_enter() -> usize {
    SDT_DEPTH.with(|d| d.replace(0))
}

/// The end of a run of paragraphs: ends the controls that are still open
fn sdt_leave(w: &mut Writer<Cursor<Vec<u8>>>, saved: usize) {
    let open = SDT_DEPTH.with(|d| d.replace(saved));
    for _ in 0..open {
        let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
    }
}

/// The content controls a run is in as the file wrote them, outermost first. Empty when the run
/// has none, or when its field was changed since it was read (it is then written from the model)
fn sdt_chain(f: &typeset::CharFormat) -> Vec<std::sync::Arc<typeset::SdtRaw>> {
    let mut out = Vec::new();
    let Some(inner) = &f.sdt_raw else { return out };
    if f.sdt.as_deref() != inner.snapshot.as_ref() {
        return out;
    }
    let mut at = Some(inner.clone());
    while let Some(r) = at {
        at = r.outer.clone();
        // A control of whole paragraphs is written around them, not around the runs
        if !r.block {
            out.push(r);
        }
    }
    out.reverse();
    out
}

/// The key that tells a run belongs to the `w:hyperlink` that is open. Only
/// a plain run goes into a group: one that is cut into pieces when it is
/// written (a content control, ruby, change marks, page numbers) or written as
/// a field keeps a `w:hyperlink` of its own
fn group_link(run: &typeset::Run, in_field: bool) -> Option<(Option<String>, Option<Box<typeset::LinkAttrs>>)> {
    let f = &run.fmt;
    // A run inside a field that was read (a page number, a cross reference) is
    // written as plain text, so it joins the link round it
    let plain = !run.text.is_empty()
        && f.footnote.is_none() && (in_field || (f.field.is_none() && f.merge.is_none()))
        && f.ruby.is_none() && f.sdt.is_none() && f.sdt_raw.is_none()
        && (in_field || !run.text.chars().any(|c| matches!(c, PAGE_MARK | PAGES_MARK)));
    (plain && has_link(f)).then(|| (f.link.clone(), f.link_attrs.clone()))
}

/// The start tag of a `w:hyperlink` (ECMA-376 17.16.22): the relationship of
/// an external target, and the attributes the file stated
fn link_open(url: Option<&str>, attrs: Option<&typeset::LinkAttrs>) -> String {
    let mut o = String::from("<w:hyperlink");
    if let Some(i) = url.and_then(|u| LINKS.with(|m| m.borrow().get(u).copied())) {
        o.push_str(&format!(r#" r:id="{}""#, link_rid(i)));
    }
    if let Some(a) = attrs {
        for (name, v) in [("w:anchor", &a.anchor), ("w:docLocation", &a.doc_location),
                          ("w:tooltip", &a.tooltip), ("w:tgtFrame", &a.tgt_frame)] {
            if let Some(v) = v {
                o.push_str(&format!(r#" {name}="{}""#, esc(v)));
            }
        }
        if let Some(h) = a.history {
            o.push_str(&format!(r#" w:history="{}""#, if h { "1" } else { "0" }));
        }
    }
    o.push('>');
    o
}

/// Whether the content control of a run is written as the file had it (around all its runs)
fn sdt_is_kept(run: &typeset::Run) -> bool {
    run.fmt.sdt_raw.as_ref().is_some_and(|r| run.fmt.sdt.as_deref() == r.snapshot.as_ref())
}

/// The runs of a paragraph cut at the given byte offsets of its text. A run
/// that cannot be cut (a note mark, a field, ruby, a content control written for the run
/// alone) stays whole, and an offset inside it is left for the next run. A control the file
/// wrote is opened once around all its runs, so those are cut (the page number of a footer from
/// the gallery stands in one, and its field is only part of the text once something is typed
/// beside it)
fn cut_runs(runs: &[typeset::Run], cuts: &[usize]) -> Vec<typeset::Run> {
    if cuts.is_empty() {
        return runs.to_vec();
    }
    let mut out = Vec::with_capacity(runs.len() + cuts.len());
    let mut pos = 0usize;
    for r in runs {
        let len = r.text.len();
        let whole = r.fmt.footnote.is_some() || r.fmt.field.is_some() || r.fmt.merge.is_some()
            || r.fmt.ruby.is_some() || r.fmt.sdt.is_some() && !sdt_is_kept(r);
        let mut at = 0usize;
        if !whole {
            for &c in cuts {
                if c <= pos || c >= pos + len {
                    continue;
                }
                let mut k = c - pos;
                while k > 0 && !r.text.is_char_boundary(k) {
                    k -= 1;
                }
                if k > at {
                    out.push(typeset::Run { text: r.text[at..k].to_string(), ..r.clone() });
                    at = k;
                }
            }
        }
        out.push(typeset::Run { text: r.text[at..].to_string(), ..r.clone() });
        pos += len;
    }
    out
}

/// リンクの関係の Id(番号は collect_links の並び)
pub(super) fn link_rid(i: usize) -> String {
    format!("rIdJOlnk{}", i + 1)
}

thread_local! {
    /// 書いている間だけの「URL → 番号」。書き手(write_para)は段落しか
    /// 見えないので、文書ぜんたいで決まる番号をここから引く
    static LINKS: std::cell::RefCell<std::collections::BTreeMap<String, usize>> =
        std::cell::RefCell::new(Default::default());
}

thread_local! {
    /// **新しく作った文書か。** 真のとき、段落に行の高さを明に書きます。
    ///
    /// 開いた元がある文書では触りません — 原本を壊さないためです
    /// (2026-08-29。下の `GYOU` の説明を見てください)。
    static SARA: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// **The original package has its own `word/numbering.xml`.** Then a
    /// paragraph names the list it read (`Paragraph::list_id`); otherwise the
    /// two definitions this writer makes are all there are (1: bullets,
    /// 2: numbers), and a number from another file would name nothing.
    static ORIG_NUM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The lists with a mark of their own that the paragraphs written so far name (numId 3 and
    /// after, in this order), for the numbering part this writer makes
    static LIST_SPECS: std::cell::RefCell<Vec<ListSpec>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The next free `w:numId` and `w:abstractNumId` of the original's numbering part, where
    /// the lists this writer adds to it start
    static ORIG_NEXT: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((1, 1)) };
}

/// The `w:numId` of the list definition number `i` this writer makes: 3 and after in the
/// numbering part it writes itself, after the ones of the original when it adds to those
pub(crate) fn spec_num_id(i: usize, orig: bool) -> u32 {
    if orig { ORIG_NEXT.with(|c| c.get().0) + i as u32 } else { 3 + i as u32 }
}

/// The largest `w:numId` and `w:abstractNumId` of a numbering part, plus one
fn numbering_next_ids(xml: &str) -> (u32, u32) {
    let max_of = |tag: &str, attr: &str| -> u32 {
        let mut m = 0u32;
        let mut rest = xml;
        while let Some(i) = rest.find(tag) {
            let seg = &rest[i..rest[i..].find('>').map_or(rest.len(), |e| i + e)];
            if let Some(k) = seg.find(attr) {
                let v: String = seg[k + attr.len()..].chars().take_while(char::is_ascii_digit).collect();
                m = m.max(v.parse().unwrap_or(0));
            }
            rest = &rest[i + tag.len()..];
        }
        m
    };
    (max_of("<w:num ", "w:numId=\"") + 1, max_of("<w:abstractNum ", "w:abstractNumId=\"") + 1)
}

/// What a save needs to write the paragraphs and tables that were not edited as they were read
/// ([`typeset::verbatim`]): the hash of the original `word/document.xml`, the namespaces its root
/// declares, the prefixes it lists in `mc:Ignorable`, and the namespaces the bytes written
/// again use besides those this program's root declares
struct Verbatim {
    pkg: u64,
    decls: std::collections::BTreeMap<String, String>,
    ignorable: Vec<String>,
    need: std::collections::BTreeMap<String, String>,
}

thread_local! {
    static VERBATIM: std::cell::RefCell<Option<Verbatim>> = const { std::cell::RefCell::new(None) };
}

/// The prefixes this program's root of `word/document.xml` declares
const OWN_PREFIXES: [&str; 7] = ["w", "r", "wp", "a", "pic", "mc", "w14"];

/// Takes the root of the original `word/document.xml`: its hash and its declarations
fn verbatim_begin(xml: &str) {
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let pkg = typeset::verbatim::hash_of(xml);
    let root = xml.find("<w:document").map(|i| &xml[i..]).and_then(|t| t.find('>').map(|e| &t[..e]));
    let mut decls = std::collections::BTreeMap::new();
    let mut ignorable = Vec::new();
    if let Some(root) = root {
        for part in root.split_whitespace().skip(1) {
            if let Some((k, v)) = part.split_once('=') {
                let v = v.trim_matches(|c| c == '"' || c == '\'' || c == '/');
                if let Some(pfx) = k.strip_prefix("xmlns:") {
                    decls.insert(pfx.to_string(), v.to_string());
                }
            }
        }
        if let Some(i) = root.find("mc:Ignorable=\"") {
            let v = &root[i + "mc:Ignorable=\"".len()..];
            ignorable = v[..v.find('"').unwrap_or(v.len())].split_whitespace().map(str::to_string).collect();
        }
    }
    VERBATIM.with(|c| *c.borrow_mut() = Some(Verbatim { pkg, decls, ignorable, need: Default::default() }));
}

fn verbatim_end() {
    VERBATIM.with(|c| *c.borrow_mut() = None);
}

fn verbatim_pkg() -> Option<u64> {
    VERBATIM.with(|c| c.borrow().as_ref().map(|v| v.pkg))
}

/// The bytes to write for an element that was not edited, if every prefix they use can be
/// declared in the root of the document
fn verbatim_ok(raw: Option<&str>) -> Option<&str> {
    let raw = raw?;
    VERBATIM.with(|c| {
        let mut c = c.borrow_mut();
        let v = c.as_mut()?;
        let attrs = ns_attrs(raw, &v.decls, false)?;
        for part in attrs.split_whitespace() {
            if let Some((k, u)) = part.split_once('=') {
                if let Some(pfx) = k.strip_prefix("xmlns:") {
                    if !OWN_PREFIXES.contains(&pfx) {
                        v.need.insert(pfx.to_string(), u.trim_matches('"').to_string());
                    }
                }
            }
        }
        Some(raw)
    })
}

/// The declarations the bytes written again need go into the root of the document
fn verbatim_root(body: String) -> String {
    let (need, ignorable) = VERBATIM.with(|c| {
        c.borrow().as_ref().map(|v| (v.need.clone(), v.ignorable.clone())).unwrap_or_default()
    });
    if need.is_empty() {
        return body;
    }
    let Some(end) = body.find("<w:document").and_then(|i| body[i..].find('>').map(|e| i + e)) else { return body };
    let mut add = String::new();
    for (p, u) in &need {
        add.push_str(&format!(" xmlns:{p}=\"{u}\""));
    }
    let mut out = body.clone();
    out.insert_str(end, &add);
    // The prefixes the original lists as ignorable stay ignorable
    let more: Vec<&String> = need.keys().filter(|p| ignorable.contains(p)).collect();
    if !more.is_empty() {
        if let Some(i) = out.find("mc:Ignorable=\"").filter(|i| *i < end + add.len()) {
            let j = i + "mc:Ignorable=\"".len();
            if let Some(q) = out[j..].find('"') {
                let extra: String = more.iter().map(|p| format!(" {p}")).collect();
                out.insert_str(j + q, &extra);
            }
        }
    }
    out
}

pub(super) fn write_document_full(doc: &Document) -> (String, Vec<std::sync::Arc<Vec<u8>>>, Vec<Comment>) {
    use quick_xml::events::{BytesEnd, BytesStart as BS};
    // リンクの番号を敷く(この文書を書いている間だけ)
    LINKS.with(|m| {
        let mut m = m.borrow_mut();
        m.clear();
        for (i, u) in collect_links(doc).into_iter().enumerate() {
            m.insert(u, i);
        }
    });
    let mut w = Writer::new(Cursor::new(Vec::new()));

    let mut root = BS::new("w:document");
    root.push_attribute(("xmlns:w", W_NS));
    root.push_attribute(("xmlns:r", RNS_DOC));
    root.push_attribute(("xmlns:wp",
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"));
    root.push_attribute(("xmlns:a", "http://schemas.openxmlformats.org/drawingml/2006/main"));
    root.push_attribute(("xmlns:pic",
        "http://schemas.openxmlformats.org/drawingml/2006/picture"));
    // チェックの記入欄(w14:checkbox)は Word 2010 の拡張です。宣言と
    // mc:Ignorable が無いと、古い Word が文書を壊れた物として扱います
    root.push_attribute(("xmlns:mc",
        "http://schemas.openxmlformats.org/markup-compatibility/2006"));
    root.push_attribute(("xmlns:w14", W14_NS));
    root.push_attribute(("mc:Ignorable", "w14"));
    w.write_event(Event::Start(root)).unwrap();
    // ページの色。w:body の前に置く(スキーマの並び)。
    // 見せるには settings.xml の displayBackgroundShape も要る(write_with が足す)
    if let Some(c) = &doc.page_color {
        let mut bg = BS::new("w:background");
        bg.push_attribute(("w:color", c.as_str()));
        w.write_event(Event::Empty(bg)).unwrap();
    }
    w.write_event(Event::Start(BS::new("w:body"))).unwrap();

    let mut imgn = 0usize;
    let mut media: Vec<std::sync::Arc<Vec<u8>>> = Vec::new();
    let mut cmts: Vec<Comment> = Vec::new();
    let mut bmn = BmIds::for_blocks(&doc.blocks);
    let mut trkn = 0usize;
    let author = doc.track_author.clone().unwrap_or_default();
    let base = doc.base_pt();
    TEXT_WIDTH_MM.set(doc.page.map_or(170.0, |p| p.measure_mm()));
    // 節の始め方。docx の w:type は「その sectPr で終わる節の始め方」で、
    // 模型の continuous は「この区切りで改ページしないか」です。
    // 途中の節の sectPr には1つ前の区切りの値を書きます。
    // 最初の節の sectPr には前の区切りが無いので、原文のまま書きます。
    // 文書末の sectPr には最後の区切りの値を書きます(この関数の末尾)。
    // 読む側([`section_starts`])と同じ対応です
    let mut prev_break: Option<bool> = None;
    let sdt_saved = sdt_enter();
    for b in &doc.blocks {
        match b {
            Block::Para(p) => {
                match (&p.sect, prev_break) {
                    (Some(sb), Some(c)) => {
                        let mut q = p.clone();
                        q.sect = Some(typeset::SectionBreak {
                            raw: sect_with_start(&sb.raw, c),
                            ..sb.clone()
                        });
                        // (when the start type is what the file said, the paragraph is as it was read)
                        let same = q.sect.as_ref().map(|s| &s.raw) == p.sect.as_ref().map(|s| &s.raw);
                        write_para(&mut w, if same { p } else { &q }, &mut imgn, &mut media, &mut cmts, &mut bmn, &mut trkn, &author, base);
                    }
                    _ => write_para(&mut w, p, &mut imgn, &mut media, &mut cmts, &mut bmn, &mut trkn, &author, base),
                }
                if let Some(sb) = &p.sect {
                    prev_break = Some(sb.continuous);
                }
            }
            Block::Table(t) => {
                // The place of the table is counted as the settings of this file have it: a table
                // from another file (or made here) may have been read under the other rule
                let shift = if OLD_INDENT.with(|c| c.get()) { super::read::left_cell_margin(t) } else { 0.0 };
                let moved = t.indent_shift_mm.is_none_or(|s| (s - shift).abs() > 0.01).then(|| typeset::Table { indent_shift_mm: Some(shift), ..t.clone() });
                write_table(&mut w, moved.as_ref().unwrap_or(t), &mut imgn, &mut media, &mut cmts, &mut bmn, &mut trkn, &author, base)
            }
        }
    }
    sdt_leave(&mut w, sdt_saved);

    // The section properties of the last section, as the file had them
    // (paper, margins, header and footer references). A reference to a header
    // or footer this app made is added when the section names none (without
    // a reference the part is not shown).
    //
    // A header or footer part that comes from the file (`word/header1.xml`)
    // is not referenced again: it belongs to an earlier section, and a section
    // that names no header "inherits it from the previous section"
    // (ECMA-376 17.10.5 headerReference, 17.10.2 footerReference). The reader
    // gives the last section the inherited part for editing, so a reference
    // written here would point to a relationship the writer does not make.
    // Only a part of our own (`johdr`/`joftr`, or one not named yet) gets its
    // relationship from this writer.
    let mut sect = doc.sect_raw.clone();
    {
        let cur = sect.as_deref().unwrap_or("");
        let mut refs = String::new();
        let own = |p: &Option<String>| {
            p.as_deref().is_none_or(|n| n.starts_with("word/johdr") || n.starts_with("word/joftr"))
        };
        // A watermark lives in the header, so it needs the header reference
        let need_hdr = super::write_hf::has_content(&doc.header) || doc.watermark.as_deref().is_some_and(|t| !t.is_empty());
        if need_hdr && own(&doc.header.part) && hf_ref(cur, "headerReference").is_none() {
            refs.push_str(r#"<w:headerReference w:type="default" r:id="rIdJOhdr"/>"#);
        }
        if super::write_hf::has_content(&doc.footer)
            && own(&doc.footer.part)
            && hf_ref(cur, "footerReference").is_none()
        {
            refs.push_str(r#"<w:footerReference w:type="default" r:id="rIdJOftr"/>"#);
        }
        if !refs.is_empty() {
            sect = Some(match sect {
                // 参照は sectPr の先頭に置く(スキーマの並び)
                Some(s) if s.contains("</w:sectPr>") => match s.find('>') {
                    Some(i) => format!("{}{}{}", &s[..i + 1], refs, &s[i + 1..]),
                    None => s,
                },
                // 無い・空(<w:sectPr/>)なら作る
                _ => format!("<w:sectPr>{refs}</w:sectPr>"),
            });
        }
    }
    // 縦書きの旗。sectPr の textDirection を旗に合わせて置き直す
    if doc.vertical {
        let mut s2 = sect.take().unwrap_or_else(|| "<w:sectPr></w:sectPr>".into());
        if !s2.contains("</w:sectPr>") {
            // <w:sectPr/> の形
            s2 = "<w:sectPr></w:sectPr>".into();
        }
        if !s2.contains("<w:textDirection") {
            if let Some(i) = s2.rfind("</w:sectPr>") {
                s2.insert_str(i, r#"<w:textDirection w:val="tbRl"/>"#);
            }
        }
        sect = Some(s2);
    } else if let Some(s2) = sect.as_mut() {
        // A section that states the horizontal direction (`w:textDirection
        // w:val="lrTb"`, ECMA-376 17.6.20) keeps it: it is the default, and
        // dropping it lost 6 of the 8 such elements of the save check files.
        // Only a vertical direction the document no longer has is taken out
        if let Some(i) = s2.find("<w:textDirection") {
            if let Some(j) = s2[i..].find("/>") {
                let el = &s2[i..i + j + 2];
                if !(el.contains("\"lrTb\"") || el.contains("\"tb\"")) {
                    s2.replace_range(i..i + j + 2, "");
                }
            }
        }
    }
    // **用紙は必ず書きます**(2026-08-26 発注者「初期設定ができていないのでは」)。
    // 前は指定が無ければ `sectPr` ごと書かず、読む機械の既定に落ちていました
    // — 英語圏の Word なら Letter になります。同じファイルが国によって
    // 違う紙に組まれるので、A4 と余白を名指しします
    let sect = sect.unwrap_or_else(default_sect);
    // 文書末の節の始め方は、最後の区切りが決めます
    let sect = match prev_break {
        Some(c) => sect_with_start(&sect, c),
        None => sect,
    };
    let _ = w.get_mut().write_all(sect.as_bytes());
    w.write_event(Event::End(BytesEnd::new("w:body"))).unwrap();
    w.write_event(Event::End(BytesEnd::new("w:document"))).unwrap();
    let body = String::from_utf8(w.into_inner().into_inner()).unwrap();
    (format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{body}"), media, cmts)
}

/// docx として書き出す(最小の OPC パッケージ)。
/// **箇条書きと番号付きの定義**(`word/numbering.xml`)。
///
/// 段落は `w:numPr` で `numId` 1(行頭文字)か 2(番号)を指します。その
/// 定義がファイルに無いと、Word も LibreOffice も**印を出しません** —
/// スタイルの名前だけでは行頭文字も番号も付きません(2026-09-01 発注者
/// 「箇条書きも番号リストもできていない」)。
///
/// 9段まで作ります。行頭文字は Word と同じ3つ(●・○・■)の繰り返し、
/// 番号は 1. / 1) / (1) の繰り返しです。
#[cfg(test)]
pub(crate) fn numbering_xml() -> String {
    numbering_xml_with(&[])
}

/// The mark of a list level that a paragraph states (`w:numFmt`, `w:lvlText` and the
/// properties of the run of the mark, ECMA-376 17.9.6 and 17.9.11), for a paragraph that the
/// two default lists cannot show as it is
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ListSpec {
    number: bool,
    fmt: Option<typeset::ListNumFmt>,
    text: Option<String>,
    color: Option<String>,
    /// Half-points
    size: Option<u32>,
    font: Option<String>,
    bold: bool,
    /// `w:lvlJc`: "left", "center" or "right"
    jc: &'static str,
    /// The `list_id` of a multilevel preset of the gallery, which has a mark of its own on each
    /// level (the other fields are not used then)
    preset: Option<u32>,
    /// A list made here ([`typeset::is_own_list_id`]): its `list_id` and the mark of each level its
    /// items stand at (the other fields are not used then)
    own: Option<(u32, Vec<(u8, ListSpec)>)>,
    /// How the levels of such a list count, when it came from a docx
    def: Option<Box<typeset::ListDef>>,
}

impl ListSpec {
    /// `None` when the default list of its kind shows the paragraph's mark as it is. `always`
    /// makes a definition of every paragraph (a numbering part that has other lists in it has no
    /// default definition to name)
    pub(crate) fn of(p: &Paragraph, always: bool) -> Option<ListSpec> {
        let preset = p.list_id.filter(|n| typeset::preset_of_list_id(*n).is_some());
        let spec = ListSpec {
            number: p.list == ListKind::Number,
            fmt: p.list_fmt.filter(|f| *f != typeset::ListNumFmt::Decimal),
            text: p.list_text.clone().filter(|t| !t.is_empty()),
            color: p.list_color.clone(),
            size: p.list_size_pt.map(|v| (v * 2.0).round() as u32),
            font: p.list_font.clone(),
            bold: p.list_bold,
            jc: if p.list_jc == 0.0 { "left" } else if p.list_jc < 1.0 { "center" } else { "right" },
            preset,
            own: None,
            def: None,
        };
        let plain = spec.fmt.is_none() && spec.text.is_none() && spec.color.is_none()
            && spec.size.is_none() && spec.font.is_none() && !spec.bold && spec.jc == "left" && preset.is_none();
        (!plain || always).then_some(spec)
    }
}

/// The definition of the list `id` made here, with the mark `spec` at `level`
pub(crate) fn own_list_index(id: u32, level: u8, spec: Option<ListSpec>) -> usize {
    LIST_SPECS.with(|c| {
        let mut v = c.borrow_mut();
        let i = v.iter().position(|s| s.own.as_ref().is_some_and(|o| o.0 == id)).unwrap_or_else(|| {
            v.push(ListSpec { own: Some((id, Vec::new())), ..ListSpec::default() });
            v.len() - 1
        });
        if let (Some(spec), Some((_, levels))) = (spec, &mut v[i].own) {
            if !levels.iter().any(|(l, _)| *l == level) {
                levels.push((level, spec));
            }
        }
        i
    })
}

/// The definitions the paragraphs asked for
fn list_specs(doc: &Document) -> Vec<ListSpec> {
    let mut specs = LIST_SPECS.with(|c| c.borrow().clone());
    for s in &mut specs {
        s.def = s.own.as_ref().and_then(|o| doc.list_defs.get(&o.0)).cloned().map(Box::new);
    }
    specs
}

fn list_spec_index(spec: ListSpec) -> usize {
    LIST_SPECS.with(|c| {
        let mut v = c.borrow_mut();
        match v.iter().position(|s| *s == spec) {
            Some(i) => i,
            None => {
                v.push(spec);
                v.len() - 1
            }
        }
    })
}

/// The private-use code and the face a bullet that the screen holds as the character it looks
/// like has in a file (the reverse of `symbol_marks` of the reader): Symbol and Wingdings
/// bullets are written as U+F000 plus the code of the face (ECMA-376 17.9.11 leaves the text of
/// the mark to the face, and Word writes them so)
fn symbol_bullet(text: &str, font: Option<&str>) -> (String, Option<String>) {
    if font.is_none() {
        let mut it = text.chars();
        if let (Some(c), None) = (it.next(), it.next()) {
            let hit = match c {
                '\u{2022}' => Some(("Symbol", '\u{f0b7}')),
                '\u{2666}' => Some(("Symbol", '\u{f0a8}')),
                '\u{25aa}' => Some(("Wingdings", '\u{f0a7}')),
                '\u{2756}' => Some(("Wingdings", '\u{f076}')),
                '\u{25b6}' => Some(("Wingdings", '\u{f0d8}')),
                '\u{2713}' | '\u{2714}' => Some(("Wingdings", '\u{f0fc}')),
                _ => None,
            };
            if let Some((face, code)) = hit {
                return (code.to_string(), Some(face.to_string()));
            }
        }
    }
    (text.to_string(), font.map(str::to_string))
}

/// The `w:abstractNum` of a multilevel preset of the gallery (ECMA-376 17.9.1): nine levels, each
/// with the mark, the indent and the alignment the preset gives
fn preset_abstract_xml(aid: u32, preset: &typeset::ListPreset) -> String {
    // `w:name` (17.9.12) says which tile of the gallery this is, so that a reopened file
    // shows the levels as the gallery does
    let mut s = format!(r#"<w:abstractNum w:abstractNumId="{aid}"><w:multiLevelType w:val="multilevel"/><w:name w:val="aiseed-preset-{}"/>"#, preset.id);
    for lv in 0..9usize {
        let d = preset.level(lv);
        let fmt = if d.none || d.file_text.is_empty() {
            "none"
        } else if !d.file_text.contains('%') {
            "bullet"
        } else {
            d.fmt.name()
        };
        let suff = match d.suff {
            typeset::Suff::Tab => "",
            typeset::Suff::Space => r#"<w:suff w:val="space"/>"#,
            typeset::Suff::Nothing => r#"<w:suff w:val="nothing"/>"#,
        };
        let rpr = d.font.map_or(String::new(), |f| {
            format!(r#"<w:rPr><w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}" w:hint="default"/></w:rPr>"#)
        });
        s.push_str(&format!(
            concat!(
                r#"<w:lvl w:ilvl="{lv}"><w:start w:val="1"/><w:numFmt w:val="{fmt}"/>{suff}"#,
                r#"<w:lvlText w:val="{txt}"/><w:lvlJc w:val="{jc}"/>"#,
                r#"<w:pPr><w:ind w:left="{left}" w:hanging="{hang}"/></w:pPr>{rpr}</w:lvl>"#,
            ),
            lv = lv, fmt = fmt, suff = suff, txt = crate::read::esc(d.file_text),
            jc = if d.right { "right" } else { "left" }, left = d.left, hang = d.hang, rpr = rpr,
        ));
    }
    s.push_str("</w:abstractNum>");
    s
}

/// The mark of a level of a numbered list that states none
fn default_number(lv: usize) -> String {
    match lv % 3 {
        0 => format!("%{}.", lv + 1),
        1 => format!("%{})", lv + 1),
        _ => format!("(%{})", lv + 1),
    }
}

/// The `w:abstractNum` of a list that states its own mark
fn spec_abstract_xml(aid: u32, spec: &ListSpec) -> String {
    if let Some((preset, _)) = spec.preset.and_then(typeset::preset_of_list_id) {
        return preset_abstract_xml(aid, preset);
    }
    let mut s = format!(r#"<w:abstractNum w:abstractNumId="{aid}">"#);
    let own = spec.own.as_ref().map(|o| &o.1);
    let def = spec.def.as_deref();
    for lv in 0..9usize {
        // A level of a list made here that no item stands at has the look of the nearest one above
        // it, or of the first there is
        let stated = own.and_then(|v| v.iter().find(|(l, _)| *l as usize == lv));
        let spec = match own {
            Some(v) => stated.or_else(|| v.iter().filter(|(l, _)| (*l as usize) < lv).max_by_key(|(l, _)| *l)).or(v.first()).map_or(spec, |x| &x.1),
            None => spec,
        };
        let def = def.map(|d| &d.levels[lv]);
        let number = def.map_or(spec.number, |d| !d.bullet);
        let fmt = match def {
            _ if !number => "bullet",
            Some(d) => d.fmt.name(),
            None => spec.fmt.unwrap_or_default().name(),
        };
        let txt = match &spec.text {
            _ if def.is_some() => def.map_or(String::new(), |d| d.text.clone()),
            // The mark of a level that has items may name the levels above it as well (`%1.%2`)
            Some(t) if stated.is_some() && t.contains(&format!("%{}", lv + 1)) => t.clone(),
            None if spec.number && own.is_some() => default_number(lv),
            Some(t) => {
                let mut out = String::new();
                let mut it = t.chars().peekable();
                while let Some(c) = it.next() {
                    if c == '%' && it.peek().is_some_and(|d| d.is_ascii_digit()) {
                        it.next();
                        out.push_str(&format!("%{}", lv + 1));
                    } else {
                        out.push(c);
                    }
                }
                out
            }
            None if spec.number => format!("%{}.", lv + 1),
            None => ["●", "○", "■"][lv % 3].to_string(),
        };
        let (txt, face) = if number { (txt, spec.font.clone()) } else { symbol_bullet(&txt, spec.font.as_deref()) };
        let mut rpr = String::new();
        if let Some(f) = &face {
            let f = crate::read::esc(f);
            rpr.push_str(&format!(r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:hint="default"/>"#));
        }
        if spec.bold {
            rpr.push_str("<w:b/>");
        }
        if let Some(c) = &spec.color {
            rpr.push_str(&format!(r#"<w:color w:val="{}"/>"#, crate::read::esc(c.trim_start_matches('#'))));
        }
        if let Some(sz) = spec.size {
            rpr.push_str(&format!(r#"<w:sz w:val="{sz}"/>"#));
        }
        let rpr = if rpr.is_empty() { String::new() } else { format!("<w:rPr>{rpr}</w:rPr>") };
        let start = def.map_or(1, |d| d.start_override.unwrap_or(d.start));
        let mut rules = String::new();
        if let Some(d) = def {
            if let Some(r) = d.restart {
                rules.push_str(&format!(r#"<w:lvlRestart w:val="{r}"/>"#));
            }
            if d.legal {
                rules.push_str("<w:isLgl/>");
            }
            match d.suff {
                typeset::Suff::Tab => {}
                typeset::Suff::Space => rules.push_str(r#"<w:suff w:val="space"/>"#),
                typeset::Suff::Nothing => rules.push_str(r#"<w:suff w:val="nothing"/>"#),
            }
        }
        s.push_str(&format!(
            concat!(
                r#"<w:lvl w:ilvl="{lv}"><w:start w:val="{start}"/><w:numFmt w:val="{fmt}"/>{rules}"#,
                r#"<w:lvlText w:val="{txt}"/><w:lvlJc w:val="{jc}"/>"#,
                r#"<w:pPr><w:ind w:left="{left}" w:hanging="420"/></w:pPr>{rpr}</w:lvl>"#,
            ),
            jc = spec.jc, lv = lv, start = start, fmt = fmt, rules = rules, txt = crate::read::esc(&txt), left = 420 * (lv + 1), rpr = rpr,
        ));
    }
    s.push_str("</w:abstractNum>");
    s
}

/// The definitions the lists that state their own mark need, added to the numbering part of the
/// original: the `w:abstractNum` elements go before the first `w:num` (CT_Numbering lists the
/// abstract definitions first, 17.9.17), the `w:num` elements at the end
fn numbering_add_specs(orig: &str, specs: &[ListSpec], next: (u32, u32)) -> String {
    if specs.is_empty() {
        return orig.to_string();
    }
    let abs: String = specs.iter().enumerate().map(|(i, sp)| spec_abstract_xml(next.1 + i as u32, sp)).collect();
    let nums: String = (0..specs.len())
        .map(|i| format!(r#"<w:num w:numId="{}"><w:abstractNumId w:val="{}"/></w:num>"#, next.0 + i as u32, next.1 + i as u32))
        .collect();
    let mut s = orig.to_string();
    let at_num = s.find("<w:num ").or_else(|| s.rfind("</w:numbering>"));
    if let Some(at) = at_num {
        s.insert_str(at, &abs);
    }
    if let Some(at) = s.rfind("</w:numbering>") {
        s.insert_str(at, &nums);
    }
    s
}

pub(crate) fn numbering_xml_with(specs: &[ListSpec]) -> String {
    let mut s = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
    );
    for (aid, tsuki) in [(1usize, false), (2, true)] {
        s.push_str(&format!(r#"<w:abstractNum w:abstractNumId="{aid}">"#));
        for lv in 0..9 {
            let (fmt, txt) = if tsuki {
                ("decimal", default_number(lv))
            } else {
                ("bullet", match lv % 3 { 0 => "●", 1 => "○", _ => "■" }.to_string())
            };
            // The indent is the layout's: the mark stands at the left edge of its level and the
            // text one level further (an item of the layout has a hanging indent of two
            // characters, 420 twips, as Word's Japanese default has; 17.9.23 `w:ind`), with the
            // tab between them that `w:suff` leaves to say (17.9.28). An item written with
            // `w:suff` set to `space` and no hanging indent read back with the text against
            // the mark
            let left = 420 * (lv + 1);
            s.push_str(&format!(
                concat!(
                    // 子の並びはスキーマの順(start, numFmt, suff, lvlText, lvlJc, pPr)。
                    // 順が違うと Word は壊れたファイルと見ます
                    r#"<w:lvl w:ilvl="{lv}"><w:start w:val="1"/>"#,
                    r#"<w:numFmt w:val="{fmt}"/><w:lvlText w:val="{txt}"/>"#,
                    r#"<w:lvlJc w:val="left"/><w:pPr>"#,
                    r#"<w:ind w:left="{left}" w:hanging="420"/></w:pPr></w:lvl>"#,
                ),
                lv = lv, fmt = fmt, txt = crate::read::esc(&txt), left = left,
            ));
        }
        s.push_str("</w:abstractNum>");
    }
    // One definition for each list that states its own mark; the number of a level in the text
    // of the mark (`%1`) is the number of the level the mark stands at
    for (i, spec) in specs.iter().enumerate() {
        s.push_str(&spec_abstract_xml(3 + i as u32, spec));
    }
    for (nid, aid) in [(1, 1), (2, 2)].into_iter().chain((0..specs.len()).map(|i| (3 + i, 3 + i))) {
        s.push_str(&format!(
            r#"<w:num w:numId="{nid}"><w:abstractNumId w:val="{aid}"/></w:num>"#
        ));
    }
    s.push_str("</w:numbering>");
    s
}

pub fn write<W: Write + Seek>(doc: &Document, dst: W) -> Result<(), String> {
    write_with(doc, None::<std::io::Cursor<Vec<u8>>>, dst)
}

/// 保存する。`original` に**開いた元のファイル**を渡すと、
/// こちらが作り直す `word/document.xml` 以外の部品
/// (画像の実体・スタイル・ヘッダー・フッター・設定)を**そのまま持ち越す**。
///
/// 渡さないと部品ごと消える — 「開いて保存したらロゴが消えた」は
/// 書類の事故として重いので、アプリからは必ず元を渡すこと。
/// 画像の中身から拡張子と content type を見分ける。
pub(super) fn image_kind(bytes: &[u8]) -> (&'static str, &'static str) {
    match book::image_format(bytes) {
        Some(f) => (f.ext, f.mime),
        // A part Word cannot open; the bytes are kept all the same
        None => {
            UNKNOWN_PICTURE.with(|c| c.set(true));
            ("bin", "application/octet-stream")
        }
    }
}

/// Puts a picture in the list of media (`rIdJO<n>` is `media[n - 1]`) and returns the `a:blip` that
/// names it. An SVG picture is two parts: the raster picture older readers draw (a blank one when
/// the model has no raster of it) is the `a:blip`, and the SVG is named by `asvg:svgBlip` in its
/// extension list (MS-ODRAWXML 2.3.3)
fn add_picture(imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>, bytes: &std::sync::Arc<Vec<u8>>) -> (usize, String) {
    if book::image_format(bytes) != Some(book::image_format::SVG) {
        *imgn += 1;
        media.push(bytes.clone());
        return (*imgn, format!(r#"<a:blip r:embed="rIdJO{}"/>"#, *imgn));
    }
    *imgn += 1;
    let png = *imgn;
    media.push(std::sync::Arc::new(book::image_format::BLANK_PNG.to_vec()));
    *imgn += 1;
    let svg = *imgn;
    media.push(bytes.clone());
    (
        png,
        format!(
            concat!(
                r#"<a:blip r:embed="rIdJO{png}"><a:extLst><a:ext uri="{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}">"#,
                r#"<asvg:svgBlip xmlns:asvg="http://schemas.microsoft.com/office/drawing/2016/SVG/main" r:embed="rIdJO{svg}"/>"#,
                r#"</a:ext></a:extLst></a:blip>"#
            ),
            png = png,
            svg = svg
        ),
    )
}

/// このアプリで足したスタイル(styles_new)を、styles.xml へ追記する形の
/// XML にする。**既に同じ styleId が居れば足さない**(開き直して保存、で
/// 二重に増えないため)。定義は最小 — 名前の名乗りだけで、見た目は
/// 直接書式が第一のまま。
/// 自作スタイルの見た目を `w:pPr` と `w:rPr` にする。
///
/// **三択(入・切・言わない)を守ります。** 言っていない物は書きません —
/// 元になるスタイルから受け継ぐという意味だからです。
/// 字と段落の見た目を1つの `<w:style>` の中身に。
///
/// **`w:pPr` は1つにまとめます。** 塗りと揃えを別々の `w:pPr` に書くと
/// Word が後ろの1つしか見ません。
fn style_look_xml_with(
    l: &typeset::StyleLook,
    pl: &typeset::StyleParaLook,
) -> String {
    let mut ppr = String::new();
    if let Some(a) = pl.align {
        let v = match a {
            typeset::Align::Left => "left",
            typeset::Align::Center => "center",
            typeset::Align::Right => "right",
            typeset::Align::Justify => "both",
            typeset::Align::Distribute => "distribute",
        };
        ppr.push_str(&format!(r#"<w:jc w:val="{v}"/>"#));
    }
    // 空きと行間は1つの `w:spacing` にまとめます(schema の決め)
    let mut sp = String::new();
    if let Some(v) = pl.space_before_pt {
        sp.push_str(&format!(r#" w:before="{}""#, (v * 20.0).round() as i32));
    }
    if let Some(v) = pl.space_after_pt {
        sp.push_str(&format!(r#" w:after="{}""#, (v * 20.0).round() as i32));
    }
    if let Some(v) = pl.line_spacing {
        sp.push_str(&format!(
            r#" w:line="{}" w:lineRule="auto""#,
            (v * 240.0).round() as i32
        ));
    }
    if !sp.is_empty() {
        ppr.push_str(&format!("<w:spacing{sp}/>"));
    }
    // 字下げも1つの `w:ind` にまとめます。1段 = 全角2文字 = 480 twip
    let mut ind = String::new();
    if let Some(v) = pl.indent {
        ind.push_str(&format!(r#" w:left="{}""#, v as i32 * 480));
    }
    if let Some(v) = pl.first_line_twips {
        if v >= 0 {
            ind.push_str(&format!(r#" w:firstLine="{v}""#));
        } else {
            ind.push_str(&format!(r#" w:hanging="{}""#, -v));
        }
    }
    if !ind.is_empty() {
        ppr.push_str(&format!("<w:ind{ind}/>"));
    }
    if let Some(c) = &l.fill {
        ppr.push_str(&format!(
            r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
            esc(c)
        ));
    }
    if l.is_empty() && ppr.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    if !ppr.is_empty() {
        out.push_str(&format!("<w:pPr>{ppr}</w:pPr>"));
    }
    let mut r = String::new();
    if let Some(f) = &l.font {
        let f = esc(f);
        r.push_str(&format!(
            r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#
        ));
    }
    for (on, tag) in [(l.bold, "b"), (l.italic, "i"), (l.strike, "strike"), (l.caps, "caps")] {
        match on {
            Some(true) => r.push_str(&format!("<w:{tag}/>")),
            // **わざわざ切る**のと「言わない」は違います
            Some(false) => r.push_str(&format!(r#"<w:{tag} w:val="0"/>"#)),
            None => {}
        }
    }
    match l.underline {
        Some(true) => r.push_str(r#"<w:u w:val="single"/>"#),
        Some(false) => r.push_str(r#"<w:u w:val="none"/>"#),
        None => {}
    }
    if let Some(c) = l.color.as_deref().or(l.color_auto.then_some("auto")) {
        r.push_str(&format!(r#"<w:color w:val="{}"/>"#, esc(c)));
    }
    if let Some(pt) = l.size_pt {
        let half = (pt * 2.0).round() as i64;
        r.push_str(&format!(r#"<w:sz w:val="{half}"/><w:szCs w:val="{half}"/>"#));
    }
    // The language of Latin text (17.3.2.20), after the other properties of the run as the
    // schema orders them
    // and the language of East Asian text (`w:eastAsia` of the same element)
    if l.lang.is_some() || l.lang_asian.is_some() {
        r.push_str("<w:lang");
        if let Some(lang) = &l.lang {
            r.push_str(&format!(r#" w:val="{}""#, esc(lang)));
        }
        if let Some(lang) = &l.lang_asian {
            r.push_str(&format!(r#" w:eastAsia="{}""#, esc(lang)));
        }
        r.push_str("/>");
    }
    if !r.is_empty() {
        out.push_str(&format!("<w:rPr>{r}</w:rPr>"));
    }
    out
}

/// スタイル定義の性質を XML に。**順は schema のとおり** —
/// `w:name` の次が `w:basedOn`、その後ろに一覧まわりの旗が並びます。
/// 順を崩すと Word が開けません。
pub(crate) fn style_props_xml(s: &typeset::StyleInfo) -> String {
    let mut out = String::new();
    if let Some(b) = &s.based_on {
        out.push_str(&format!(r#"<w:basedOn w:val="{}"/>"#, esc(b)));
    }
    if let Some(n) = &s.next {
        out.push_str(&format!(r#"<w:next w:val="{}"/>"#, esc(n)));
    }
    if let Some(p) = s.priority {
        out.push_str(&format!(r#"<w:uiPriority w:val="{p}"/>"#));
    }
    for (on, tag) in [
        (s.hidden, "w:semiHidden"),
        (s.unhide_when_used, "w:unhideWhenUsed"),
        (s.quick_style, "w:qFormat"),
        (s.locked, "w:locked"),
    ] {
        if on {
            out.push_str(&format!("<{tag}/>"));
        }
    }
    out
}

/// The children of a `w:style`, in the order of the CT_Style sequence
/// (ECMA-376 17.7.4.17)
const STYLE_ORDER: &[&str] = &[
    "name", "aliases", "basedOn", "next", "link", "autoRedefine", "hidden", "uiPriority",
    "semiHidden", "unhideWhenUsed", "qFormat", "locked", "personal", "personalCompose",
    "personalReply", "rsid", "pPr", "rPr", "tblPr", "trPr", "tcPr", "tblStylePr",
];

/// The children of a style's `w:pPr`, in the order of CT_PPrBase followed by
/// `pPrChange` (CT_PPrGeneral, ECMA-376 17.3.1.26)
pub(crate) const PPR_ORDER: &[&str] = &[
    "pStyle", "keepNext", "keepLines", "pageBreakBefore", "framePr", "widowControl", "numPr",
    "suppressLineNumbers", "pBdr", "shd", "tabs", "suppressAutoHyphens", "kinsoku", "wordWrap",
    "overflowPunct", "topLinePunct", "autoSpaceDE", "autoSpaceDN", "bidi", "adjustRightInd",
    "snapToGrid", "spacing", "ind", "contextualSpacing", "mirrorIndents", "suppressOverlap",
    "jc", "textDirection", "textAlignment", "textboxTightWrap", "outlineLvl", "divId",
    "cnfStyle", "pPrChange",
];

/// The top-level child elements of `inner` (the text between a parent's start
/// and end tag) as (qualified name, source text). None when `inner` holds
/// anything but elements and blank text, or does not parse: the caller then
/// leaves the parent as it is.
fn split_children(inner: &str) -> Option<Vec<(String, String)>> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(inner);
    let mut out = Vec::new();
    let (mut depth, mut start, mut name) = (0usize, 0usize, String::new());
    loop {
        let at = r.buffer_position() as usize;
        match r.read_event().ok()? {
            Event::Start(e) => {
                if depth == 0 {
                    start = at;
                    name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    out.push((name.clone(), inner[start..r.buffer_position() as usize].to_string()));
                }
            }
            Event::Empty(e) => {
                if depth == 0 {
                    let n = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    out.push((n, inner[at..r.buffer_position() as usize].to_string()));
                }
            }
            Event::Text(t) if depth == 0 => {
                if !t.iter().all(|b| b.is_ascii_whitespace()) {
                    return None;
                }
            }
            Event::Text(_) => {}
            Event::Eof => break,
            _ if depth == 0 => return None,
            _ => {}
        }
    }
    (depth == 0).then_some(out)
}

/// Puts `children` in the order of `order` (by local name). An element the
/// list does not know stays behind the element before it, so extension
/// elements keep their place. The sort is stable.
pub(crate) fn sort_children(children: &mut Vec<(String, String)>, order: &[&str]) {
    let mut last = 0usize;
    let mut keyed: Vec<(usize, (String, String))> = std::mem::take(children)
        .into_iter()
        .map(|c| {
            let local = c.0.rsplit(':').next().unwrap_or("");
            // Extension elements (another prefix than `w:`) are not in the list
            let known = c.0.starts_with("w:").then(|| order.iter().position(|o| *o == local)).flatten();
            if let Some(k) = known {
                last = k;
            }
            (known.unwrap_or(last), c)
        })
        .collect();
    keyed.sort_by_key(|(k, _)| *k);
    children.extend(keyed.into_iter().map(|(_, c)| c));
}

/// A document that was read from an odt names its paragraph and character styles by the names
/// of the odt (`Text_20_body`), which a docx written from it does not define: the names are
/// left out, except where a paragraph with `w:contextualSpacing` needs one for Word to compare
/// the styles of its neighbours. What the paragraphs and runs say is written on them either way
fn without_odt_style_names(doc: &Document) -> Document {
    let mut d = doc.clone();
    let odt: std::collections::HashSet<String> = doc.styles.iter().filter(|s| s.odf.is_some()).map(|s| s.id.clone()).collect();
    let mut strip = |p: &mut Paragraph| {
        if p.style_id.as_ref().is_some_and(|i| odt.contains(i)) && p.contextual_spacing != Some(true) {
            p.style_id = None;
        }
        // The indents in characters: a character of an odt is as wide as the East Asian text of
        // the paragraph, and ECMA-376 17.3.1.12 does not say how wide one is. `w:left` says the
        // length, and Word would take the characters over it
        p.ind_chars = None;
        for r in &mut p.runs {
            if r.fmt.style_id.as_ref().is_some_and(|i| odt.contains(i)) {
                r.fmt.style_id = None;
            }
        }
    };
    for b in &mut d.blocks {
        match b {
            typeset::Block::Para(p) => {
                strip(p);
                if let Some(t) = p.nested.as_deref_mut() {
                    t.for_each_paragraph_mut(&mut strip);
                }
            }
            typeset::Block::Table(t) => t.for_each_paragraph_mut(&mut strip),
        }
    }
    for h in [Some(&mut d.header), Some(&mut d.footer), d.first_header.as_mut(), d.first_footer.as_mut()].into_iter().flatten() {
        h.paragraphs.iter_mut().for_each(&mut strip);
    }
    for n in &mut d.footnotes {
        n.paragraphs.iter_mut().for_each(&mut strip);
    }
    d
}

/// **Writes the properties of the original styles back.**
///
/// Styles stay as they are. Only a style whose properties differ from what the
/// reader made of the original is rewritten; an untouched style does not
/// change by a byte.
///
/// `before` is the styles of the original as `ooxml::read` read them
/// (numbering included). They are compared with `doc.styles`, which the same
/// reader made, so a style that names `w:numPr` is not counted as changed. It
/// used to be read again without the numbering tables, and every such style
/// differed (2026-10-21: 290 styles in 40 files lost their `w:numPr`).
///
/// What is replaced is `w:basedOn` `w:uiPriority` `w:semiHidden`
/// `w:unhideWhenUsed` `w:qFormat` `w:locked`, and `w:pPr` when the paragraph
/// look changed. In that `w:pPr` only the elements the model holds
/// (`w:jc` `w:spacing` `w:ind` `w:shd`) are replaced; `w:numPr` and the rest
/// stay. `w:rPr` is never touched. The children of the style are put in the
/// order of CT_Style (ECMA-376 17.7.4.17) and those of `w:pPr` in the order of
/// CT_PPrGeneral (17.3.1.26), so `w:rsid` and `w:next` stay before `w:pPr`.
fn patch_style_props(xml: &str, doc: &Document, before: Option<&[typeset::StyleInfo]>) -> String {
    let reread;
    let moto: &[typeset::StyleInfo] = match before {
        Some(b) => b,
        None => {
            reread = crate::read::parse_styles(xml);
            &reread
        }
    };
    let kawatta: Vec<&typeset::StyleInfo> = doc
        .styles
        .iter()
        .filter(|s| {
            moto.iter().any(|m| {
                m.id == s.id
                    && (m.based_on != s.based_on
                        || m.hidden != s.hidden
                        || m.unhide_when_used != s.unhide_when_used
                        || m.locked != s.locked
                        || m.quick_style != s.quick_style
                        || m.priority != s.priority
                        || m.para != s.para)
            })
        })
        .collect();
    if kawatta.is_empty() {
        return xml.to_string();
    }
    let mut out = xml.to_string();
    for s in kawatta {
        let Some(i) = out.find(&format!("w:styleId=\"{}\"", esc(&s.id))) else { continue };
        // Where the content of this `<w:style>` starts and ends
        let Some(atama) = out[i..].find('>').map(|e| i + e + 1) else { continue };
        if out[..atama].ends_with("/>") {
            continue;
        }
        let Some(owari) = out[atama..].find("</w:style>").map(|e| atama + e) else { continue };
        let Some(mut kids) = split_children(&out[atama..owari]) else { continue };
        let moto_para = moto.iter().find(|m| m.id == s.id).map(|m| &m.para);
        let para_changed = moto_para != Some(&s.para);
        // Drop what is written again from the model
        kids.retain(|(n, _)| {
            !matches!(n.as_str(), "w:basedOn" | "w:uiPriority" | "w:semiHidden"
                | "w:unhideWhenUsed" | "w:qFormat" | "w:locked")
        });
        let Some(props) = split_children(&style_props_xml(s)) else { continue };
        kids.extend(props);
        if para_changed {
            let old = kids.iter().position(|(n, _)| n == "w:pPr");
            let mut ppr: Vec<(String, String)> = Vec::new();
            if let Some(k) = old {
                let (_, chunk) = &kids[k];
                // An empty `<w:pPr/>` has no children
                if !chunk.ends_with("/>") {
                    let (Some(a), Some(b)) = (chunk.find('>'), chunk.rfind("</w:pPr>")) else { continue };
                    let Some(c) = split_children(&chunk[a + 1..b]) else { continue };
                    ppr = c;
                }
                ppr.retain(|(n, _)| !matches!(n.as_str(), "w:jc" | "w:spacing" | "w:ind" | "w:shd"));
                kids.remove(k);
            }
            let mi = style_look_xml_with(&typeset::StyleLook::default(), &s.para);
            if !mi.is_empty() {
                let (Some(a), Some(b)) = (mi.find('>'), mi.rfind("</w:pPr>")) else { continue };
                let Some(c) = split_children(&mi[a + 1..b]) else { continue };
                ppr.extend(c);
            }
            if !ppr.is_empty() {
                sort_children(&mut ppr, PPR_ORDER);
                let inner: String = ppr.into_iter().map(|(_, c)| c).collect();
                kids.push(("w:pPr".to_string(), format!("<w:pPr>{inner}</w:pPr>")));
            }
        }
        sort_children(&mut kids, STYLE_ORDER);
        let atarashii: String = kids.into_iter().map(|(_, c)| c).collect();
        out.replace_range(atama..owari, &atarashii);
    }
    out
}

pub fn write_with<R: Read + Seek, W: Write + Seek>(
    doc: &Document,
    original: Option<R>,
    dst: W,
) -> Result<(), String> {
    write_with_theme(doc, original, None, dst)
}

/// テンプレートつきで保存する。`theme` を渡すと、その中身から
/// `word/styles.xml` を作って入れる(渡さなければ今までどおり)。
///
/// **ネイティブ文書(.adoc)を docx で書き出すときに使います。** 本文は
/// 意味だけ、見た目はスタイル定義、という分け方をそのまま docx に移した
/// 形です。受け取った docx を保存し直すときは渡しません — 相手の
/// スタイル定義を、こちらのテンプレートで上書きしないためです。
pub fn write_with_theme<R: Read + Seek, W: Write + Seek>(
    doc: &Document,
    original: Option<R>,
    theme: Option<&typeset::theme::Theme>,
    dst: W,
) -> Result<(), String> {
    write_with_report(doc, original, theme, dst).map(|_| ())
}

/// What was left out when a docx was written
#[derive(Debug, Default, Clone)]
pub struct WriteReport {
    /// One line for each kind of thing that the model holds and the docx does not get, in the
    /// words of the notes the readers give (`…(保存で失われる)`)
    pub notes: Vec<String>,
}

thread_local! {
    /// Set when a picture of a format that cannot be told by its first bytes is written
    static UNKNOWN_PICTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`write_with_theme`] that also says what the docx does not get
pub fn write_with_report<R: Read + Seek, W: Write + Seek>(
    doc: &Document,
    original: Option<R>,
    theme: Option<&typeset::theme::Theme>,
    dst: W,
) -> Result<WriteReport, String> {
    UNKNOWN_PICTURE.with(|c| c.set(false));
    LIST_SPECS.with(|c| c.borrow_mut().clear());
    write_with_theme_inner(doc, original, theme, dst)?;
    let mut rep = WriteReport::default();
    if UNKNOWN_PICTURE.with(|c| c.replace(false)) {
        rep.notes.push("画像(形式が分からず、Word で開けない。保存で失われる)".to_string());
    }
    if doc.shapes.iter().any(|s| super::read::doc_shape_kind_lost(&s.look)) {
        rep.notes.push("図形の形(書けない種類。保存で失われる)".to_string());
    }
    rep.notes.extend(unwritten_notes(doc));
    Ok(rep)
}

/// A part of a VBA project (`word/vbaProject.bin`, `word/vbaData.xml`)
fn is_vba_part(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.ends_with("vbaproject.bin") || l.ends_with("vbadata.xml") || l.ends_with("vbaprojectsignature.bin")
}

/// The notes for what the model holds and the docx has no element for. The audit that
/// lists every field of the model against the writer is in `docs/design/odf-analysis.ja.adoc`
fn unwritten_notes(doc: &Document) -> Vec<String> {
    let mut notes = Vec::new();
    if !doc.macro_parts.is_empty() && !book::macros::keep_vba() {
        notes.push(format!("マクロ({}。実行せず、保存でも書かない。保存で失われる)", book::macros::describe(&doc.macro_parts)));
    }
    // A section of an odt that is not shown (`text:section` with `text:display="none"`): a docx
    // has no section that hides its text
    if doc.hidden_sections.iter().any(|h| !h.is_md_shape()) {
        notes.push("非表示のセクション(docx に書けない。保存で失われる)".to_string());
    }
    // An odt gives the size, the weight and the slant of East Asian text apart from those of
    // the other text; a docx has `w:sz`, `w:b` and `w:i` for both (only the complex scripts
    // have their own, `w:szCs`)
    let asian_apart = doc.styles.iter().any(|s| {
        let l = &s.look;
        l.size_asian_pt.is_some_and(|a| Some(a) != l.size_pt)
            || l.bold_asian.is_some_and(|a| Some(a) != l.bold)
            || l.italic_asian.is_some_and(|a| Some(a) != l.italic)
    });
    if asian_apart {
        notes.push("和文だけ別の文字の大きさ・太さ・斜体(docx は和文と欧文で別に持てない。保存で失われる)".to_string());
    }
    // The character style of a drop cap: the face, weight and slant are written
    let cap_more = doc.paragraphs().any(|p| {
        p.dropcap_odf.as_ref().and_then(|d| d.style.as_ref()).is_some_and(|c| {
            typeset::CharFormat { bold: false, italic: false, ..c.fmt.clone() } != typeset::CharFormat::default()
        })
    });
    if cap_more {
        notes.push("ドロップキャップの文字スタイル(書体・太さ・斜体だけが残る。保存で失われる)".to_string());
    }
    notes
}

fn write_with_theme_inner<R: Read + Seek, W: Write + Seek>(
    doc: &Document,
    original: Option<R>,
    theme: Option<&typeset::theme::Theme>,
    dst: W,
) -> Result<(), String> {
    let without_odt_names;
    let doc = if doc.odf_source && doc.styles.iter().any(|s| s.odf.is_some()) {
        // (The paragraphs and runs of an odt hold only what they say over their styles; the
        // styles go into them first, since the docx has none of the odt's)
        without_odt_names = without_odt_style_names(&typeset::theme::flatten_odf(doc));
        &without_odt_names
    } else {
        doc
    };
    // The tracked changes of the document are written back as they were read
    // (ECMA-376 17.13.5): the elements are numbered from 1 in this package
    super::revision::reset_ids();
    // **The header and footer as the original holds them**, to tell whether
    // this document changed them. Filling a template changes the body only,
    // and writing an unchanged header again from the model loses what the
    // model does not hold (2026-09-29)
    let mut original = original;
    let before: Option<Document> = original.as_mut().and_then(|r| {
        r.seek(std::io::SeekFrom::Start(0)).ok()?;
        let d = crate::read(&mut *r).ok().map(|(d, _)| d);
        r.seek(std::io::SeekFrom::Start(0)).ok()?;
        d
    });
    let unchanged = |a: &typeset::HeadFoot, b: &typeset::HeadFoot, footer: bool, base: f32| {
        a.part == b.part && a.anchors == b.anchors && {
            let ((x, p), (y, q)) = (hf_xml_media(a, footer, base, ""), hf_xml_media(b, footer, base, ""));
            x == y && p.links == q.links
        }
    };
    let keep_hdr = before.as_ref().is_some_and(|o| {
        o.watermark == doc.watermark && unchanged(&o.header, &doc.header, false, doc.base_pt())
    });
    let keep_ftr = before.as_ref().is_some_and(|o| unchanged(&o.footer, &doc.footer, true, doc.base_pt()));
    let mut zip = zip::ZipWriter::new(dst);
    let opts: zip::write::FileOptions<'_, ()> =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    // **図形は組む所が控えへ入れます**([`paper::doc_with_shapes`])。
    // docx の図形は「どの段落に留まるか」でページが決まり、ここは模型から
    // 作り直す道なので組み上がりを知りません。2026-08-29 まではここで
    // 1ページ目だけ差し込んでいましたが、2ページ目以降が違うページへ
    // 出るので、知っている側へ移しました
    // 開いた元があるかを、段落を書く所へ伝えます(行の高さの決めに使います)
    SARA.with(|c| c.set(original.is_none()));
    // Whether the original package keeps its numbering: only then do the
    // paragraphs name the lists they read
    let mut next_ids = (1, 1);
    let orig_num = original.as_mut().is_some_and(|r| {
        let has = r.seek(std::io::SeekFrom::Start(0)).is_ok()
            && zip::ZipArchive::new(&mut *r).is_ok_and(|mut z| {
                let name = z.file_names().find(|n| n.starts_with("word/numbering") && n.ends_with(".xml")).map(str::to_string);
                if let Some(mut f) = name.and_then(|n| z.by_name(&n).ok()) {
                    let mut xml = String::new();
                    let _ = f.read_to_string(&mut xml);
                    next_ids = numbering_next_ids(&xml);
                    true
                } else {
                    false
                }
            });
        let _ = r.seek(std::io::SeekFrom::Start(0));
        has
    });
    ORIG_NUM.with(|c| c.set(orig_num));
    ORIG_NEXT.with(|c| c.set(next_ids));
    // The header and footer parts that the model holds without a part of the package, and the
    // section properties of the sections that came from an odt
    let mut part_rels: std::collections::BTreeMap<String, String> = Default::default();
    let mut orig_note_parts: std::collections::BTreeMap<&str, String> = Default::default();
    let (used_names, used_ids) = original.as_mut().map_or_else(Default::default, |r| {
        let mut names = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        if r.seek(std::io::SeekFrom::Start(0)).is_ok() {
            if let Ok(mut z) = zip::ZipArchive::new(&mut *r) {
                names = z.file_names().map(str::to_string).collect();
                // The notes. A part named `footnotes2.xml` is written with the usual name (below)
                for (usual, stem) in [("word/footnotes.xml", "word/footnotes"), ("word/endnotes.xml", "word/endnotes")] {
                    let numbered = || names.iter().find(|n| n.strip_prefix(stem).and_then(|n| n.strip_suffix(".xml")).is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())));
                    let Some(name) = names.get(usual).or_else(numbered) else { continue };
                    let mut t = Vec::new();
                    if z.by_name(name).is_ok_and(|mut f| f.read_to_end(&mut t).is_ok()) {
                        orig_note_parts.insert(usual, String::from_utf8_lossy(&t).into_owned());
                    }
                    let mut t = String::new();
                    if name != usual && z.by_name(&rels_path(name)).is_ok_and(|mut f| f.read_to_string(&mut t).is_ok()) {
                        part_rels.insert(rels_path(usual), t);
                    }
                }
                // The relationships of the headers, footers and notes
                for n in names.iter().filter(|n| n.starts_with("word/_rels/") && !n.ends_with("/document.xml.rels")) {
                    let mut t = String::new();
                    if z.by_name(n).is_ok_and(|mut f| f.read_to_string(&mut t).is_ok()) {
                        part_rels.insert(n.clone(), t);
                    }
                }
                if let Ok(mut f) = z.by_name("word/_rels/document.xml.rels") {
                    let mut t = String::new();
                    let _ = f.read_to_string(&mut t);
                    for part in t.split("Id=\"").skip(1) {
                        if let Some(e) = part.find('"') {
                            ids.insert(part[..e].to_string());
                        }
                    }
                }
            }
        }
        let _ = r.seek(std::io::SeekFrom::Start(0));
        (names, ids)
    });
    let own_lists = super::write_lists::with_own_lists(doc, orig_num);
    let doc = own_lists.as_ref().unwrap_or(doc);
    // The notes the original does not have (the document came from an odt, or it is saved to a new
    // file) are written as added ones
    let own_notes = super::write_notes::as_added(doc, before.as_ref().map_or(&[], |b| &b.footnotes));
    let doc = own_notes.as_ref().unwrap_or(doc);
    let planned = super::write_hf::plan(doc, &used_names, &used_ids);
    let (doc_body, new_hf): (&Document, &[super::write_hf::NewPart]) = match &planned {
        Some((d, p)) => (d, p.as_slice()),
        None => (doc, &[]),
    };
    let even_odd_now = super::write_hf::needs_even_odd(doc);
    // Whether the settings have to say something the model holds (note numbering, kinsoku, …)
    let is_new = original.is_none();
    let model_settings = is_new || super::write_settings::needed(doc);
    // The paragraphs and tables of the file that were not edited are written as they were read,
    // when the package is the one they were read from
    verbatim_end();
    let orig_document: Option<String> = original.as_mut().and_then(|r| {
        r.seek(std::io::SeekFrom::Start(0)).ok()?;
        let text = zip::ZipArchive::new(&mut *r).ok().and_then(|mut z| {
            let mut f = z.by_name("word/document.xml").ok()?;
            let mut t = String::new();
            f.read_to_string(&mut t).ok()?;
            Some(t)
        });
        let _ = r.seek(std::io::SeekFrom::Start(0));
        text
    });
    // (a new file says that it is of Word 2013 or later, `NEW_SETTINGS`)
    let old_indent = original.as_mut().is_some_and(|r| {
        let _ = r.seek(std::io::SeekFrom::Start(0));
        let text = zip::ZipArchive::new(&mut *r).ok().and_then(|mut z| {
            let name = z.file_names().find(|n| n.starts_with("word/settings") && n.ends_with(".xml")).map(str::to_string)?;
            let mut t = String::new();
            z.by_name(&name).ok()?.read_to_string(&mut t).ok()?;
            Some(t)
        });
        let _ = r.seek(std::io::SeekFrom::Start(0));
        super::read::old_table_indent(text.as_deref().unwrap_or(""))
    });
    OLD_INDENT.with(|c| c.set(old_indent));
    if let Some(xml) = &orig_document {
        verbatim_begin(xml);
    }
    let (body, new_media, cmts_out) = write_document_full(doc_body);
    let body = verbatim_root(body);
    verbatim_end();
    let body = strip_odf_marks(body);
    SARA.with(|c| c.set(false));
    ORIG_NUM.with(|c| c.set(false));
    // 今回こちらが作り直す部品の名前(これ以外の joimg は既存画像として持ち越す)
    let regen_media: Vec<String> = new_media.iter().enumerate()
        .map(|(i, m)| {
            let (ext, _) = image_kind(m);
            format!("word/media/joimg{}.{ext}", i + 1)
        })
        .collect();
    // ヘッダー・フッター。モデルに持っているもの(編集できたもの)だけ作り直す。
    // paragraphs が空 = 触っていない/持てなかった部品 → 原本のまま持ち越す。
    // 透かしはヘッダーの1段落目に VML として差し込む(Word の作法)
    let mut hdr_src = doc.header.clone();
    if let Some(text) = doc.watermark.as_deref().filter(|t| !t.is_empty()) {
        if let Some(wrapped) = wrap_with_ns(&watermark_vml(text), &Default::default()) {
            hdr_src.edit_paras(None, None, |paras| {
                if paras.is_empty() {
                    paras.push(Paragraph::default());
                }
                paras[0].anchors.push(wrapped);
            });
        }
    }
    // The pictures of the parts made here (an odt's): by the part's name
    let mut part_needs: Vec<(String, PartNeeds)> = Vec::new();
    let mut part_of = |hf: &typeset::HeadFoot, footer: bool, name: String, base: f32| -> (String, String) {
        let (xml, needs) = hf_xml_media(hf, footer, base, part_rels.get(&rels_path(&name)).map_or("", |s| s.as_str()));
        part_needs.push((name.clone(), needs));
        (name, xml)
    };
    let hdr: Option<(String, String)> = (!keep_hdr && super::write_hf::has_content(&hdr_src)).then(|| part_of(
        &hdr_src, false, hdr_src.part.clone().unwrap_or_else(|| "word/johdr1.xml".to_string()), doc.base_pt(),
    ));
    let ftr: Option<(String, String)> = (!keep_ftr && super::write_hf::has_content(&doc.footer)).then(|| part_of(
        &doc.footer, true, doc.footer.part.clone().unwrap_or_else(|| "word/joftr1.xml".to_string()), doc.base_pt(),
    ));

    // The parts that are not the last section's own header and footer (the first page's, the
    // even pages', those of the earlier sections) that were edited. Each is written back to the
    // part it came from; one that came from no part (made when it was opened) has nowhere to go
    let mut extra: Vec<(String, String)> = Vec::new();
    if let Some(o) = before.as_ref() {
        let base = doc.base_pt();
        let mut pairs: Vec<(&typeset::HeadFoot, &typeset::HeadFoot, bool)> = Vec::new();
        for (a, b, f) in [
            (&doc.first_header, &o.first_header, false),
            (&doc.first_footer, &o.first_footer, true),
            (&doc.even_header, &o.even_header, false),
            (&doc.even_footer, &o.even_footer, true),
        ] {
            if let (Some(x), Some(y)) = (a, b) {
                pairs.push((x, y, f));
            }
        }
        for (k, h) in &doc.sect_hf {
            let Some(oh) = o.sect_hf.get(k) else { continue };
            pairs.push((&h.header, &oh.header, false));
            pairs.push((&h.footer, &oh.footer, true));
            for (a, b, f) in [
                (&h.first_header, &oh.first_header, false),
                (&h.first_footer, &oh.first_footer, true),
                (&h.even_header, &oh.even_header, false),
                (&h.even_footer, &oh.even_footer, true),
            ] {
                if let (Some(x), Some(y)) = (a, b) {
                    pairs.push((x, y, f));
                }
            }
        }
        for (now, was, footer) in pairs {
            let Some(name) = now.part.clone() else { continue };
            if now.paragraphs.is_empty() || unchanged(was, now, footer, base) || extra.iter().any(|(n, _)| *n == name)
                || hdr.as_ref().is_some_and(|(n, _)| *n == name)
                || ftr.as_ref().is_some_and(|(n, _)| *n == name)
            {
                continue;
            }
            extra.push(part_of(now, footer, name, base));
        }
    }

    // このアプリで足した注。**あるときだけ**部品を書き直す
    // (無ければ原本の部品がそのまま持ち越される = 今までどおり)
    let notes_add: Vec<&typeset::Footnote> =
        doc.footnotes.iter().filter(|n| n.added && !n.endnote).collect();
    let ends_add: Vec<&typeset::Footnote> =
        doc.footnotes.iter().filter(|n| n.added && n.endnote).collect();
    // The parts of notes that change: a note this program wrote at an earlier save and the
    // document no longer has goes (it was undone; its number can be given again), the edited notes
    // are written in their places, and the added ones after the others
    let mut note_parts: Vec<(String, String)> = Vec::new();
    for (endnote, add) in [(false, &notes_add), (true, &ends_add)] {
        let part = if endnote { "word/endnotes.xml" } else { "word/footnotes.xml" };
        let orig = orig_note_parts.get(part);
        let mut needs = PartNeeds::new(part_rels.get(&rels_path(part)).map_or("", |s| s.as_str()));
        let written = doc.footnotes.iter().filter(|n| n.endnote == endnote && (n.added || n.edited)).flat_map(|n| &n.paragraphs);
        let xml = needs.with_links(written, |needs| {
            let mut kept = orig.map(|o| drop_orphan_notes(o, doc, endnote));
            if let (Some(k), Some(b)) = (&mut kept, &before) {
                let mut write = |p: &Paragraph| note_paras(std::slice::from_ref(p), needs, doc.base_pt());
                *k = super::write_notes::with_edits(k, doc, &b.footnotes, endnote, &mut write);
            }
            if add.is_empty() { kept } else { Some(notes_xml(kept.as_deref(), add, endnote, doc.base_pt(), needs)) }
        });
        if let Some(xml) = xml.filter(|x| Some(x) != orig) {
            note_parts.push((part.to_string(), xml));
            part_needs.push((part.to_string(), needs));
        }
    }

    // [Content_Types] と本文の rels は、挿した画像のぶんを織り込んで作り直す
    let mut orig_ct: Option<String> = None;
    let mut orig_rels: Option<String> = None;
    let mut orig_settings: Option<String> = None;
    let mut orig_core: Option<String> = None;
    let mut orig_root_rels: Option<String> = None;
    // **箇条書きが1つでもあれば、番号の定義を置きます**(2026-09-01)
    let iru_ban = super::write_styles::define_lists(doc)
        || body.contains("<w:numId ")
        || [&doc.header, &doc.footer].iter().any(|h| h.paragraphs.iter().any(|p| p.list != ListKind::None));
    let mut orig_has_num = false;
    let mut orig_has_styles = false;
    // A font table in the original is kept as it is; ours is added only to a
    // document whose styles and theme we write
    let mut orig_has_fonts = false;
    // Parts of the original that a template replaces (its styles and theme).
    // Their relationships and content types go with them, below
    let mut replaced: Vec<String> = Vec::new();
    let has_props = doc.props != Default::default();
    let mut dropped_vba = false;
    // Word's extension parts of the comments (replies, done state, durable ids, UTC dates)
    // point at paragraph ids of the original comments.xml. When the comments were changed,
    // comments.xml is written again and they would point nowhere, so they are dropped
    let mut drop_cmt_ext = false;
    if let Some(src) = original {
        if let Ok(mut z) = zip::ZipArchive::new(src) {
            if let Ok(mut f) = z.by_name("word/comments.xml") {
                let mut t = String::new();
                if f.read_to_string(&mut t).is_ok() {
                    // They stay as long as every paragraph id of the original is still written
                    let was: Vec<String> = super::read::parse_comments(&t).values().flat_map(|c| c.para_ids.clone()).filter(|i| !i.is_empty()).collect();
                    let now: std::collections::HashSet<&str> = cmts_out.iter().flat_map(|c| c.para_ids.iter().map(|i| i.as_str())).collect();
                    drop_cmt_ext = was.iter().any(|i| !now.contains(i.as_str()));
                }
            }
            // `word/styles2.xml`, `word/settings2.xml`: some programs number the parts that there is
            // one of. They get their usual names, and so what was changed is written into them
            let usual: Vec<(String, String)> = {
                let names: Vec<&str> = z.file_names().collect();
                names.iter().filter_map(|n| {
                    let stem = n.strip_prefix("word/")?.strip_suffix(".xml")?;
                    let base = stem.trim_end_matches(|c: char| c.is_ascii_digit());
                    let to = format!("word/{base}.xml");
                    let one = ["styles", "settings", "numbering", "comments", "footnotes", "endnotes"].contains(&base) && base != stem;
                    let alone = !names.contains(&to.as_str()) && names.iter().filter(|m| m.strip_prefix("word/").and_then(|m| m.strip_suffix(".xml")).is_some_and(|m| m.trim_end_matches(|c: char| c.is_ascii_digit()) == base)).count() == 1;
                    (one && alone).then(|| (n.to_string(), to))
                }).flat_map(|(from, to)| {
                    let rels = |n: &str| n.replacen("word/", "word/_rels/", 1) + ".rels";
                    [(rels(&from), rels(&to)), (from, to)]
                }).collect()
            };
            let rename = |mut text: String, rels: bool| {
                for (from, to) in usual.iter().filter(|(f, _)| f.ends_with(".xml")) {
                    text = text.replace(&format!("\"/{from}\""), &format!("\"/{to}\""));
                    if rels {
                        text = text.replace(&format!("Target=\"{}\"", &from[5..]), &format!("Target=\"{}\"", &to[5..]));
                    }
                }
                text
            };
            for i in 0..z.len() {
                let mut f = match z.by_index(i) {
                    Ok(f) => f,
                    Err(_) => continue,
                };
                let name = match usual.iter().find(|(from, _)| from == f.name()) {
                    Some((_, to)) => to.clone(),
                    None => f.name().to_string(),
                };
                // 本文だけがこちらの管轄。他の部品は原本のまま
                if name == "word/document.xml" {
                    continue;
                }
                // A VBA project is not carried (it is never run, and the save says it does
                // not write it); its relationship and the macro-enabled content type go below
                if is_vba_part(&name) && !book::macros::keep_vba() {
                    dropped_vba = true;
                    continue;
                }
                // テンプレートを渡されたときは、原本のスタイル定義を
                // 持ち越さずこちらで作り直す(下の styles_from_theme)
                // **名前は `styles.xml` とは限りません。** 部品の在り処は
                // 関係が決めるので、`styles2.xml` のような名前も来ます。
                // 内閣府の document_4 がそれで、こちらの `styles.xml` を
                // 足してしまい、同じ種類の関係が2つある docx になって
                // いました(2026-09-01。python-docx が読めません)
                if name.starts_with("word/numbering") && name.ends_with(".xml") {
                    orig_has_num = true; // 原本の定義を持ち越す(下で作らない)
                }
                if name.starts_with("word/fontTable") && name.ends_with(".xml") {
                    orig_has_fonts = true;
                }
                // A template brings its own theme, written below with the
                // styles. Carrying the original's over as well put two
                // `word/theme/theme1.xml` in the zip, and the save failed
                if theme.is_some() && name.starts_with("word/theme/") {
                    replaced.push(name);
                    continue;
                }
                if name.starts_with("word/styles") && name.ends_with(".xml") {
                    if theme.is_some() {
                        replaced.push(name);
                        continue;
                    }
                    orig_has_styles = true; // 原本の定義を持ち越す(下で作らない)
                }
                let mut buf = Vec::new();
                if f.read_to_end(&mut buf).is_err() {
                    continue;
                }
                // このアプリで足したスタイルは、原本の styles.xml へ
                // **追記だけ**する(core.xml と同じ外科術 — 作り直さない)
                if name == "word/styles.xml" {
                    let s0 = String::from_utf8_lossy(&buf).to_string();
                    // 原本のスタイルは据え置きですが、**性質を触った物だけ**は
                    // 書き戻します(2026-08-28)。触っていない物は1字も動きません
                    let mut s = patch_style_props(&s0, doc, before.as_ref().map(|d| d.styles.as_slice()));
                    let add = super::write_styles::new_styles_xml(doc, &s, orig_num);
                    if !add.is_empty() {
                        if let Some(pnt) = s.rfind("</w:styles>") {
                            s.insert_str(pnt, &add);
                        }
                    }
                    if s != s0 {
                        zip.start_file(name, opts).map_err(|e| e.to_string())?;
                        zip.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
                        continue;
                    }
                }
                // The lists this writer adds (a mark picked in the gallery) go into the numbering part
                // of the original, after its own definitions
                if name.starts_with("word/numbering") && name.ends_with(".xml") && orig_num {
                    let specs = list_specs(doc);
                    if !specs.is_empty() {
                        let s0 = String::from_utf8_lossy(&buf).to_string();
                        let s = numbering_add_specs(&s0, &specs, ORIG_NEXT.with(|c| c.get()));
                        zip.start_file(name, opts).map_err(|e| e.to_string())?;
                        zip.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
                        continue;
                    }
                }
                if name == "[Content_Types].xml" {
                    orig_ct = Some(rename(String::from_utf8_lossy(&buf).to_string(), false));
                    continue;
                }
                if name == "word/_rels/document.xml.rels" {
                    orig_rels = Some(rename(String::from_utf8_lossy(&buf).to_string(), true));
                    continue;
                }
                // 設定(ページの色・ハイフネーション)は織り込んで書き直す
                if name == "word/settings.xml" {
                    orig_settings = Some(String::from_utf8_lossy(&buf).to_string());
                    continue;
                }
                // 文書の情報。作成者などを織り込んで書き直す
                if name == "docProps/core.xml" {
                    orig_core = Some(String::from_utf8_lossy(&buf).to_string());
                    continue;
                }
                if name == "_rels/.rels" {
                    orig_root_rels = Some(String::from_utf8_lossy(&buf).to_string());
                    continue;
                }
                if drop_cmt_ext
                    && matches!(name.as_str(), "word/commentsExtended.xml" | "word/commentsIds.xml" | "word/commentsExtensible.xml")
                {
                    continue;
                }
                // コメントを持っているなら comments.xml はこちらが作り直す
                if name == "word/comments.xml" && !cmts_out.is_empty() {
                    continue;
                }
                // The notes, and the relationships of the parts written here, are written below
                if note_parts.iter().any(|(n, _)| *n == name) || part_needs.iter().any(|(n, _)| rels_path(n) == name) {
                    continue;
                }
                // 今回作り直す画像の実体だけは持ち越さない(二重に持たない)。
                // 開き直した後の joimg は「既存の画像」なので、普通に持ち越す
                if regen_media.contains(&name) {
                    continue;
                }
                // 作り直すヘッダー・フッターの部品も持ち越さない(後で書く)
                if hdr.as_ref().is_some_and(|(n, _)| *n == name)
                    || ftr.as_ref().is_some_and(|(n, _)| *n == name)
                    || extra.iter().any(|(n, _)| *n == name)
                {
                    continue;
                }
                zip.start_file(name, opts).map_err(|e| e.to_string())?;
                zip.write_all(&buf).map_err(|e| e.to_string())?;
            }
        }
    }

    if drop_cmt_ext {
        if let Some(r) = orig_rels.as_mut() {
            *r = drop_relationships(r, &["/commentsExtended\"", "/commentsIds\"", "/commentsExtensible\""]);
        }
        if let Some(ct) = orig_ct.as_mut() {
            for n in ["commentsExtended", "commentsIds", "commentsExtensible"] {
                *ct = drop_override(ct, &format!("/word/{n}.xml"));
            }
        }
    }

    if dropped_vba {
        if let Some(r) = orig_rels.as_mut() {
            *r = drop_relationships(r, &["/vbaProject\"", "/vbaData\""]);
        }
    }

    // The original's relationships to the styles and theme a template
    // replaced, and their content types, go too. Left in, the relationship
    // to a `styles2.xml` pointed at a part no longer there, and ours was not
    // added because one of that type was already present
    if !replaced.is_empty() {
        if let Some(r) = orig_rels.as_mut() {
            *r = drop_relationships(r, &["/styles\"", "/stylesWithEffects\"", "/theme\""]);
        }
        if let Some(ct) = orig_ct.as_mut() {
            for name in &replaced {
                *ct = drop_override(ct, &format!("/{name}"));
            }
        }
    }

    // The font table goes with the theme we write: it gives Word the other
    // names of the theme's fonts (ECMA-376 Part 1, 17.8.3.1 altName)
    let add_fonts = !orig_has_styles
        && !orig_has_fonts
        && !orig_rels.as_deref().is_some_and(|r| r.contains("/fontTable\""));

    // [Content_Types]。挿した画像の拡張子とヘッダー・フッターの宣言が無ければ足す
    {
        // The main type follows the extension being saved to: macro-enabled for .docm and .dotm,
        // an ordinary document otherwise (the project is not written there)
        let mut ct = book::macros::retarget_main_type(&orig_ct.unwrap_or_else(|| CONTENT_TYPES.to_string()));
        let mut add = String::new();
        let hf_pics = part_needs.iter().flat_map(|(_, m)| &m.media).chain(new_hf.iter().flat_map(|x| &x.needs.media));
        for m in new_media.iter().chain(hf_pics) {
            let (ext, ty) = image_kind(m);
            let decl = format!(r#"<Default Extension="{ext}" ContentType="{ty}"/>"#);
            if !ct.contains(&format!("Extension=\"{ext}\"")) && !add.contains(&decl) {
                add.push_str(&decl);
            }
        }
        for (name, ty) in [
            (hdr.as_ref().map(|(n, _)| n.as_str()),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"),
            (ftr.as_ref().map(|(n, _)| n.as_str()),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"),
            ((doc.page_color.is_some() || doc.hyphenate || doc.protection.is_some() || even_odd_now || model_settings)
                .then_some("word/settings.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"),
            ((!cmts_out.is_empty()).then_some("word/comments.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"),
            ((!notes_add.is_empty()).then_some("word/footnotes.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"),
            ((!ends_add.is_empty()).then_some("word/endnotes.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"),
            ((has_props || orig_core.is_some()).then_some("docProps/core.xml"),
             "application/vnd.openxmlformats-package.core-properties+xml"),
            ((iru_ban && !orig_has_num).then_some("word/numbering.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"),
            ((!orig_has_styles).then_some("word/styles.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"),
            ((!orig_has_styles).then_some("word/theme/theme1.xml"),
             "application/vnd.openxmlformats-officedocument.theme+xml"),
            (add_fonts.then_some("word/fontTable.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"),
        ] {
            let Some(name) = name else { continue };
            if !ct.contains(&format!("PartName=\"/{name}\"")) {
                add.push_str(&format!(
                    r#"<Override PartName="/{name}" ContentType="{ty}"/>"#));
            }
        }
        for x in new_hf {
            let ty = if x.footer { "footer" } else { "header" };
            if !ct.contains(&format!("PartName=\"/{}\"", x.name)) {
                add.push_str(&format!(
                    r#"<Override PartName="/{}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{ty}+xml"/>"#,
                    x.name
                ));
            }
        }
        if !add.is_empty() {
            if let Some(p) = ct.rfind("</Types>") {
                ct.insert_str(p, &add);
            }
        }
        zip.start_file("[Content_Types].xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(ct.as_bytes()).map_err(|e| e.to_string())?;
    }
    {
        let mut rr = orig_root_rels.unwrap_or_else(|| ROOT_RELS.to_string());
        // Checked by the relationship's type: Office writes the target as
        // `/docProps/core.xml`, and a check on the relative form added a
        // second core-properties relationship (2026-09-29)
        if (has_props || orig_core.is_some())
            && !rr.contains("relationships/metadata/core-properties\"")
        {
            if let Some(i) = rr.rfind("</Relationships>") {
                rr.insert_str(i, concat!(
                    r#"<Relationship Id="rIdJOcore" "#,
                    r#"Type="http://schemas.openxmlformats.org/package/2006/"#,
                    r#"relationships/metadata/core-properties" "#,
                    r#"Target="docProps/core.xml"/>"#,
                ));
            }
        }
        zip.start_file("_rels/.rels", opts).map_err(|e| e.to_string())?;
        zip.write_all(rr.as_bytes()).map_err(|e| e.to_string())?;
    }

    // 文書の情報(docProps/core.xml)。原本の他の欄(日時など)は残し、
    // こちらが持つ5つの欄だけ置き直す。空の欄は消す
    if has_props || orig_core.is_some() {
        let mut cx = orig_core.unwrap_or_else(|| concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<cp:coreProperties ",
            "xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" ",
            "xmlns:dc=\"http://purl.org/dc/elements/1.1/\" ",
            "xmlns:dcterms=\"http://purl.org/dc/terms/\" ",
            "xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" ",
            "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            "</cp:coreProperties>",
        ).to_string());
        for (tag, val) in [
            ("dc:creator", &doc.props.creator),
            ("dc:title", &doc.props.title),
            ("cp:keywords", &doc.props.keywords),
            ("dc:subject", &doc.props.subject),
            ("dc:description", &doc.props.description),
        ] {
            // 既存の欄を外す(<tag>…</tag> と <tag/> の両方)
            let open = format!("<{tag}");
            while let Some(i) = cx.find(&open) {
                let close = format!("</{tag}>");
                if let Some(j) = cx[i..].find(&close) {
                    cx.replace_range(i..i + j + close.len(), "");
                } else if let Some(j) = cx[i..].find("/>") {
                    cx.replace_range(i..i + j + 2, "");
                } else {
                    break;
                }
            }
            if !val.is_empty() {
                if let Some(i) = cx.rfind("</cp:coreProperties>") {
                    cx.insert_str(i, &format!("<{tag}>{}</{tag}>", esc(val)));
                }
            }
        }
        zip.start_file("docProps/core.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(cx.as_bytes()).map_err(|e| e.to_string())?;
    }

    // スタイル定義。テンプレートがあればそこから作り、無ければ同梱の
    // 既定のひな型を入れます。
    // このアプリで足したスタイルはその後ろに追記する
    if !orig_has_styles {
        // **新規の文書は同梱の既定のひな型を持ちます**(2026-08-26 発注者
        // 「初期設定ができていないのでは」)。前は最小の6スタイルだけで、
        // 既定の書体も大きさも styles.xml に入っていませんでした。それでは
        // 開く機械ごとに見た目が変わります
        let fallback;
        let t = match theme {
            Some(t) => t,
            None => {
                fallback = typeset::theme::default_theme();
                &fallback
            }
        };
        let mut s = styles_from_theme(t, &doc.lang_default);
        let add = super::write_styles::new_styles_xml(doc, &s, orig_num);
        if let Some(pnt) = s.rfind("</w:styles>") {
            s.insert_str(pnt, &add);
        }
        zip.start_file("word/styles.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(s.as_bytes()).map_err(|e| e.to_string())?;

        // **役ごとの書体はテーマが持ちます**(major = ゴシック、
        // minor = 明朝)。styles.xml が参照するので、対で置きます
        zip.start_file("word/theme/theme1.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(crate::theme::xml().as_bytes()).map_err(|e| e.to_string())?;
    }
    if add_fonts {
        zip.start_file("word/fontTable.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(crate::theme::font_table_xml().as_bytes()).map_err(|e| e.to_string())?;
    }


    // 本文の rels。原本の関係(既存の画像・ヘッダー等)は残し、
    // 挿した画像のぶん(rIdJO1〜)と、新しく作るヘッダー・フッターを足す
    if orig_rels.is_some() || !new_media.is_empty() || hdr.is_some() || ftr.is_some()
        || doc.page_color.is_some() || doc.hyphenate || doc.protection.is_some() || even_odd_now || model_settings
        || !new_hf.is_empty()
        || !cmts_out.is_empty() || !orig_has_styles || !collect_links(doc).is_empty()
        || (iru_ban && !orig_has_num)
    {
        let mut rels = orig_rels.unwrap_or_else(|| {
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>"
            ).to_string()
        });
        // 今回作り直す番号(rIdJO1〜n)だけ除いておく。残すと Id が重なる。
        // それより先の rIdJO は開き直した既存画像の参照なので触らない
        for n in 1..=new_media.len() {
            let needle = format!("<Relationship Id=\"rIdJO{n}\"");
            if let Some(i) = rels.find(&needle) {
                if let Some(j) = rels[i..].find("/>") {
                    rels.replace_range(i..i + j + 2, "");
                }
            }
        }
        let mut add = String::new();
        for (i, m) in new_media.iter().enumerate() {
            let n = i + 1;
            let (ext, _) = image_kind(m);
            add.push_str(&format!(
                r#"<Relationship Id="rIdJO{n}" Type="{RNS_DOC}/image" Target="media/joimg{n}.{ext}"/>"#
            ));
        }
        // リンクの関係(外部の的)。**書いた r:id は必ず宣言する** —
        // 宣言の無い r:id は Word が「修復」に入る。前の保存が残した
        // 同じ Id は除いてから置き直す(番号は collect_links の並び)
        for i in 0..collect_links(doc).len() {
            let rid = link_rid(i);
            let needle = format!("<Relationship Id=\"{rid}\"");
            if let Some(at) = rels.find(&needle) {
                if let Some(j) = rels[at..].find("/>") {
                    rels.replace_range(at..at + j + 2, "");
                }
            }
        }
        for (i, url) in collect_links(doc).into_iter().enumerate() {
            add.push_str(&format!(
                r#"<Relationship Id="{}" Type="{RNS_DOC}/hyperlink" Target="{}" TargetMode="External"/>"#,
                link_rid(i),
                esc(&url),
            ));
        }
        // コメント(comments.xml)への関係。無いときだけ足す
        if !cmts_out.is_empty() && !rels.contains("Target=\"comments.xml\"") {
            add.push_str(&format!(
                r#"<Relationship Id="rIdJOcm" Type="{RNS_DOC}/comments" Target="comments.xml"/>"#
            ));
        }
        // 注(footnotes.xml / endnotes.xml)への関係。無いときだけ足す
        for (need, id, kind, target) in [
            (!notes_add.is_empty(), "rIdJOfn", "footnotes", "footnotes.xml"),
            (!ends_add.is_empty(), "rIdJOen", "endnotes", "endnotes.xml"),
        ] {
            if need && !rels.contains(&format!("Target=\"{target}\"")) {
                add.push_str(&format!(
                    r#"<Relationship Id="{id}" Type="{RNS_DOC}/{kind}" Target="{target}"/>"#
                ));
            }
        }
        // **スタイルとテーマへの関係。** こちらが styles.xml を作ったときは
        // 対で theme1.xml も置くので、両方の関係が要ります。無いと Word が
        // テーマの書体を解けず、役ごとの分け(見出し=ゴシック/本文=明朝)が
        // 効きません
        if iru_ban && !orig_has_num
            && !rels.contains("/numbering\"") && !add.contains("/numbering\"")
        {
            add.push_str(&format!(
                r#"<Relationship Id="rIdJOnum" Type="{RNS_DOC}/numbering" Target="numbering.xml"/>"#
            ));
        }
        if !orig_has_styles {
            for (rid, kind, target) in [
                ("rIdJOsty", "styles", "styles.xml"),
                ("rIdJOthm", "theme", "theme/theme1.xml"),
            ] {
                // 同じ種類の関係は1つだけです。すでに在れば足しません
                if !rels.contains(&format!("/{kind}\"")) && !add.contains(&format!("/{kind}\"")) {
                    add.push_str(&format!(
                        r#"<Relationship Id="{rid}" Type="{RNS_DOC}/{kind}" Target="{target}"/>"#
                    ));
                }
            }
        }
        if add_fonts && !add.contains("/fontTable\"") {
            add.push_str(&format!(
                r#"<Relationship Id="rIdJOfnt" Type="{RNS_DOC}/fontTable" Target="fontTable.xml"/>"#
            ));
        }
        // 設定(settings.xml)への関係。素の文書に設定を足したときだけ要る
        // Checked by type, as the core properties above: `/word/settings.xml`
        // is the same part (Part 1 11.3.3, one relationship from the main
        // document)
        if (doc.page_color.is_some() || doc.hyphenate || doc.protection.is_some() || even_odd_now || model_settings)
            && !rels.contains("relationships/settings\"")
        {
            add.push_str(&format!(
                r#"<Relationship Id="rIdJOset" Type="{RNS_DOC}/settings" Target="settings.xml"/>"#
            ));
        }
        // このアプリで作るヘッダー・フッター(johdr/joftr)の関係。
        // 原本由来の部品(header1.xml 等)は参照も rels も原本のまま
        for (rid, ty, part) in [
            hdr.as_ref().map(|(n, _)| ("rIdJOhdr", "header", n.as_str())),
            ftr.as_ref().map(|(n, _)| ("rIdJOftr", "footer", n.as_str())),
        ].into_iter().flatten() {
            let Some(target) = part.strip_prefix("word/") else { continue };
            if !target.starts_with("johdr") && !target.starts_with("joftr") {
                continue;
            }
            // 前の保存が残した同じ Id は除く(残すと Id が重なる)
            let needle = format!("<Relationship Id=\"{rid}\"");
            if let Some(i) = rels.find(&needle) {
                if let Some(j) = rels[i..].find("/>") {
                    rels.replace_range(i..i + j + 2, "");
                }
            }
            add.push_str(&format!(
                r#"<Relationship Id="{rid}" Type="{RNS_DOC}/{ty}" Target="{target}"/>"#
            ));
        }
        // The last section names the header or footer part the file already holds (the reader
        // gave it the part it inherited) and the part is not written again: the relationship the
        // name points to goes to that part
        for (rid, ty, kept) in [("rIdJOhdr", "header", &doc.header.part), ("rIdJOftr", "footer", &doc.footer.part)] {
            let has = |x: &str| x.contains(&format!("Id=\"{rid}\""));
            if body.contains(&format!("r:id=\"{rid}\"")) && !has(&rels) && !has(&add) {
                if let Some(t) = kept.as_deref().and_then(|p| p.strip_prefix("word/")) {
                    add.push_str(&format!(r#"<Relationship Id="{rid}" Type="{RNS_DOC}/{ty}" Target="{t}"/>"#));
                }
            }
        }
        for x in new_hf {
            let ty = if x.footer { "footer" } else { "header" };
            let needle = format!("<Relationship Id=\"{}\"", x.rid);
            if let Some(i) = rels.find(&needle) {
                if let Some(j) = rels[i..].find("/>") {
                    rels.replace_range(i..i + j + 2, "");
                }
            }
            add.push_str(&format!(
                r#"<Relationship Id="{}" Type="{RNS_DOC}/{ty}" Target="{}"/>"#,
                x.rid,
                x.name.strip_prefix("word/").unwrap_or(&x.name),
            ));
        }
        // **自己完結の `<Relationships/>` も受ける。** 閉じ札を探すだけだと、
        // 関係の1つも無い文書に足したぶんが**黙って落ちる**
        // (画像・コメント・設定も同じ道を通るので、そこも一緒に直る)
        if !add.is_empty() {
            match rels.rfind("</Relationships>") {
                Some(p) => rels.insert_str(p, &add),
                None => {
                    if let Some(p) = rels.rfind("/>") {
                        rels.replace_range(p..p + 2, &format!(">{add}</Relationships>"));
                    }
                }
            }
        }
        zip.start_file("word/_rels/document.xml.rels", opts).map_err(|e| e.to_string())?;
        zip.write_all(rels.as_bytes()).map_err(|e| e.to_string())?;
    }
    // 画像の実体
    for (i, m) in new_media.iter().enumerate() {
        let n = i + 1;
        let (ext, _) = image_kind(m);
        zip.start_file(format!("word/media/joimg{n}.{ext}"), opts)
            .map_err(|e| e.to_string())?;
        zip.write_all(m).map_err(|e| e.to_string())?;
    }
    // ヘッダー・フッターの部品
    for (name, xml) in [&hdr, &ftr].into_iter().flatten().chain(extra.iter()) {
        zip.start_file(name.clone(), opts).map_err(|e| e.to_string())?;
        zip.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    }
    for x in new_hf {
        zip.start_file(x.name.clone(), opts).map_err(|e| e.to_string())?;
        zip.write_all(x.xml.as_bytes()).map_err(|e| e.to_string())?;
    }
    // The relationships and the pictures of the parts that were written here
    let needs = part_needs.iter().map(|(n, m)| (n.as_str(), m)).chain(new_hf.iter().map(|x| (x.name.as_str(), &x.needs)));
    for (name, needs) in needs {
        let path = rels_path(name);
        let orig = part_rels.get(&path).map(|s| s.as_str());
        if needs.is_empty() && orig.is_none() {
            continue;
        }
        let xml = [&hdr, &ftr].into_iter().flatten().chain(extra.iter()).chain(note_parts.iter()).find(|(n, _)| n == name).map_or("", |(_, x)| x.as_str());
        let (files, rels) = needs.files(name);
        zip.start_file(path, opts).map_err(|e| e.to_string())?;
        zip.write_all(super::write_notes::merge_rels(orig, &rels, xml).as_bytes()).map_err(|e| e.to_string())?;
        for (path, bytes) in files {
            zip.start_file(path, opts).map_err(|e| e.to_string())?;
            zip.write_all(&bytes).map_err(|e| e.to_string())?;
        }
    }
    // コメントの部品
    if !cmts_out.is_empty() {
        zip.start_file("word/comments.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(comments_xml(&cmts_out).as_bytes()).map_err(|e| e.to_string())?;
    }
    for (part, xml) in &note_parts {
        zip.start_file(part.as_str(), opts).map_err(|e| e.to_string())?;
        zip.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    }
    // 設定(settings.xml)。ページの色を見せる旗と、ハイフネーションの旗を
    // 織り込む。原本の settings は他の設定ごと生かす(丸ごと作り直さない)
    if doc.page_color.is_some() || doc.hyphenate || doc.protection.is_some() || even_odd_now || model_settings
        || orig_settings.is_some()
    {
        let mut st = orig_settings.unwrap_or_else(|| if is_new { NEW_SETTINGS } else { NO_SETTINGS }.to_string());
        if doc.page_color.is_some() && !st.contains("displayBackgroundShape") {
            super::write_settings::put_setting(&mut st, "displayBackgroundShape", "<w:displayBackgroundShape/>");
        }
        if doc.hyphenate {
            if !st.contains("<w:autoHyphenation") {
                super::write_settings::put_setting(&mut st, "autoHyphenation", "<w:autoHyphenation/>");
            }
        } else if let Some(i) = st.find("<w:autoHyphenation") {
            if let Some(j) = st[i..].find("/>") {
                st.replace_range(i..i + j + 2, "");
            }
        }
        if even_odd_now {
            st = super::write_hf::settings_with_even_odd(&st);
        }
        st = super::write_settings::with_model(&st, doc);
        zip.start_file("word/settings.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(st.as_bytes()).map_err(|e| e.to_string())?;
    }

    // **番号の定義。** 段落が `w:numPr` で指す先です。ヘッダーなどの段落も書き終えた後で、
    // 段落が持つ印ごとの定義を足して書きます
    if iru_ban && !orig_has_num {
        let specs = list_specs(doc);
        zip.start_file("word/numbering.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(numbering_xml_with(&specs).as_bytes()).map_err(|e| e.to_string())?;
    }
    zip.start_file("word/document.xml", opts).map_err(|e| e.to_string())?;
    zip.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}
/// `rels` without the `<Relationship …/>` elements whose `Type` ends with one
/// of `types` (each given with its closing quote, as `/styles"`)
fn drop_relationships(rels: &str, types: &[&str]) -> String {
    let mut out = String::with_capacity(rels.len());
    let mut rest = rels;
    while let Some(i) = rest.find("<Relationship ") {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find("/>").map(|j| i + j + 2) else {
            rest = &rest[i..];
            break;
        };
        let el = &rest[i..j];
        let ty = el.find("Type=\"").map(|k| &el[k..]).unwrap_or("");
        let ty = &ty[..ty[6..].find('"').map(|e| e + 7).unwrap_or(ty.len())];
        if !types.iter().any(|t| ty.ends_with(t)) {
            out.push_str(el);
        }
        rest = &rest[j..];
    }
    out.push_str(rest);
    out
}

/// `[Content_Types].xml` without the `Override` for `part_name`
fn drop_override(ct: &str, part_name: &str) -> String {
    let needle = format!("PartName=\"{part_name}\"");
    let Some(k) = ct.find(&needle) else { return ct.to_string() };
    let Some(i) = ct[..k].rfind("<Override") else { return ct.to_string() };
    let Some(j) = ct[k..].find("/>").map(|j| k + j + 2) else { return ct.to_string() };
    format!("{}{}", &ct[..i], &ct[j..])
}

#[cfg(test)]
mod floating_place_tests {
    use super::*;

    /// A paragraph written anew keeps a floating drawing at its place in the text
    #[test]
    fn a_floating_drawing_is_written_where_it_stands() {
        let anchor = "<w:r><w:drawing><wp:anchor/></w:drawing></w:r>".to_string();
        let p = typeset::Paragraph {
            runs: vec![typeset::Run { text: "before after".into(), size_pt: None, font: None, fmt: Default::default() }],
            anchor_offs: [(anchor.clone(), 7)].into_iter().collect(),
            anchors: vec![anchor],
            ..Default::default()
        };
        let d = typeset::Document { blocks: vec![typeset::Block::Para(p)], ..Default::default() };
        let x = write_document_xml(&d);
        let at = x.find("<w:drawing>").unwrap();
        assert!(x[..at].contains(">before <") && x[at..].contains(">after<"), "{x}");
    }
}

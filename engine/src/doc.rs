//! **文書の模型。** 段落・ラン・表・文書と、組み上がった紙面(`Sheet`)。
//!
//! UI にも PDF にも依らない。**画面も紙も、この紙面を別の面に写すだけ。**



use crate::anchor_edit::Place;
use crate::bookmark::{BookmarkMark, TableMark};
use crate::layout::{FOOTER_MM, HEADER_MM};
/// 相互参照(docx の REF / PAGEREF フィールド)。**run 1つが1つの参照**で、
/// run の text は「いま見えている値」(更新で計算し直す)。
/// 編集で参照の中を割ったら、参照は普通の文字に降りる(予測できる形で壊す)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefField {
    /// 指す先(しおりの名前)
    pub name: String,
    /// true ならページ番号(PAGEREF)、false ならしおりの文字(REF)
    pub page: bool,
}

/// 注の番号の書式(docx の `w:footnotePr` / `w:endnotePr` の `w:numFmt`)。
///
/// **脚注と文末脚注で既定が違う** — Word も LibreOffice も、脚注は算用数字、
/// 文末脚注はローマ数字の小文字にする。実物(both-notes.docx)も
/// `decimal` と `lowerRoman` を明記していた。
///
/// ここ(模型)の既定は算用数字で、**docx の既定を知っているのは読み手のほう**
/// (settings.xml が黙っていたときに文末脚注をローマ数字にするのは ooxml の仕事)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteNumFmt {
    #[default]
    Decimal,
    LowerRoman,
    UpperRoman,
    LowerLetter,
    UpperLetter,
}

impl NoteNumFmt {
    /// docx の `w:numFmt w:val`。知らない書式は算用数字に落とす
    /// (**知った顔をしない** — 出ない番号より出る番号のほうがまし)
    pub fn from_docx(v: &str) -> NoteNumFmt {
        match v {
            "lowerRoman" => NoteNumFmt::LowerRoman,
            "upperRoman" => NoteNumFmt::UpperRoman,
            "lowerLetter" => NoteNumFmt::LowerLetter,
            "upperLetter" => NoteNumFmt::UpperLetter,
            _ => NoteNumFmt::Decimal,
        }
    }

    /// n(1 始まり)をこの書式の字にする
    pub fn label(self, n: usize) -> String {
        match self {
            NoteNumFmt::Decimal => n.to_string(),
            NoteNumFmt::LowerRoman => roman(n).to_lowercase(),
            NoteNumFmt::UpperRoman => roman(n),
            NoteNumFmt::LowerLetter => letter(n).to_lowercase(),
            NoteNumFmt::UpperLetter => letter(n),
        }
    }
}

/// 1 → I、4 → IV。0 以下は空にせず 1 として扱う(番号は必ず出す)
fn roman(n: usize) -> String {
    const T: &[(usize, &str)] = &[
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
        (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut n = n.max(1);
    let mut out = String::new();
    for (v, s) in T {
        while n >= *v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

/// 1 → A、27 → AA(Word の付け方)
fn letter(n: usize) -> String {
    let n = n.max(1);
    let i = (n - 1) % 26;
    let rep = (n - 1) / 26 + 1;
    std::iter::repeat_n((b'A' + i as u8) as char, rep).collect()
}

/// 脚注ひとつぶんの中身。本文の印とは `id` で繋がる。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Footnote {
    /// docx の `w:id`。**原文のまま**(振り直さない)
    pub id: String,
    pub endnote: bool,
    /// 脚注の文章。段落の並び(普通は1段落)
    pub paragraphs: Vec<Paragraph>,
    /// **このアプリで足した**注。保存でこちらが部品
    /// (`footnotes.xml`・宣言・関係)ごと書き出す。
    /// 読み込んだ注(原本の部品が持っている)とは持ち場が違う —
    /// 混ぜると保存で二重になる(`images` と `images_new` と同じ関係)
    pub added: bool,
    /// The text of a note that was read from the file has been changed since: a save writes it
    /// again (a docx keeps the notes that were not changed as they were)
    pub edited: bool,
}

/// 脚注・文末脚注の印(docx の `w:footnoteReference` / `w:endnoteReference`)。
///
/// **中身は持たない。** 脚注の文章は `word/footnotes.xml` にあり、
/// そこは保存で原本のまま持ち越される部品なので触らない。ここが持つのは
/// 「本文のこの位置が、その id の脚注を指している」という**印だけ**。
///
/// `id` を数ではなく字で持つのは、**書き手によって番号の付け方が違う**から
/// (pandoc は 20・21・22、LibreOffice は 2・3・4、仕切り線に -1 を使う物もある)。
/// 数に直して振り直すと、footnotes.xml 側と繋がらなくなる
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootnoteRef {
    /// docx の `w:id`。**原文のまま**持つ(振り直さない)
    pub id: String,
    /// true なら文末脚注(endnote)、false なら脚注(footnote)
    pub endnote: bool,
}

/// **タブの既定の刻み(twip)。** docx の `w:defaultTabStop` の既定は 720
/// (= 0.5インチ)です。`w:pPr/w:tabs` がどれも越えていないときに使います。
pub const TAB_TWIPS: i32 = 720;

/// **What a tab stop does to the text that follows it**
/// (`w:tab w:val`, ECMA-376 17.3.1.37).
///
/// `Left` starts the text at the stop. `Center` puts the middle of the
/// text there and `Right` its end. `Decimal` is read but laid out as
/// `Left` for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabKind {
    #[default]
    Left,
    Center,
    Right,
    Decimal,
}

/// **タブの止まる位置1つ**(`w:pPr/w:tabs/w:tab`)。`twips` は段落の左端
/// ではなく**本文の左端**からの距離です(ECMA-376 17.3.1.38)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TabStop {
    pub twips: i32,
    pub kind: TabKind,
    /// **The character that fills the gap in front of the stop**
    /// (`w:leader`, ECMA-376 17.3.1.37). A table of contents draws the
    /// dotted line between the heading and the page number this way.
    /// `None` means the gap is left empty.
    pub leader: Option<char>,
}

impl TabStop {
    pub fn new(twips: i32) -> Self {
        Self { twips, kind: TabKind::Left, leader: None }
    }
    /// `w:val` の名前から。知らない名前は左です
    pub fn kind_of(val: &str) -> TabKind {
        match val {
            "center" => TabKind::Center,
            "right" | "end" => TabKind::Right,
            "decimal" => TabKind::Decimal,
            _ => TabKind::Left,
        }
    }
    /// `w:leader` の名前から。`none` と知らない名前は `None` です
    pub fn leader_of(val: &str) -> Option<char> {
        match val {
            "dot" => Some('.'),
            "middleDot" => Some('\u{00B7}'),
            "hyphen" => Some('-'),
            "underscore" | "heavy" => Some('_'),
            _ => None,
        }
    }
}

/// **書式を「言った」かどうか。** [`CharFormat::explicit`] が持ちます。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Explicit {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// The run states its colour (`w:color`), `auto` included. `auto`
    /// leaves `color` empty, and a style's colour must not fill it in
    /// (ECMA-376 17.3.2.6)
    pub color: bool,
    /// **The run states all of its look itself** and the styles under it are not asked (an odt's
    /// paragraph mark, or a run on a style that the file does not define). Not written to a file
    pub whole: bool,
    /// **The run is measured in the East Asian slot whatever its text is** (the mark of a
    /// paragraph that LibreOffice measures in the East Asian face, and signs that go with the
    /// Japanese before them, `font::odf_pieces`): the styles' East Asian size, weight, slant and
    /// face are put under it
    pub asian: bool,
}

impl Explicit {
    /// 1つでも言っているか
    pub fn is_any(&self) -> bool {
        self.bold || self.italic || self.underline || self.strike || self.color
    }
}

/// 文字の書式。**docx の `w:rPr` に対応する。**
///
/// 既定(全部 false・色なし)が普通の本文。`Default` で作れば何も付きません。
/// Attributes of `w:color` or `w:shd` that the app does not model (`w:themeColor`, `w:themeTint`,
/// `w:themeShade`, `w:themeFill`, the pattern of a shading ...), kept as the file wrote them
/// (names with the `w:` prefix). `at` is the colour the element stated when the file was read: the
/// attributes are written again only while the colour is still that one, so a colour the app has
/// changed does not keep the theme colour it was before
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptAttrs {
    pub attrs: Vec<(String, String)>,
    pub at: Option<String>,
}

/// The `w:rubyPr` element and the `w:rt` run's `w:rPr` of a ruby, as the file wrote them, with the
/// ruby text they went with
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RubyKept {
    pub text: String,
    pub pr: String,
    pub rt_rpr: String,
}

/// What a run says for its complex script text (Arabic, Hebrew, Thai ...), as the file wrote it. The
/// size and weight follow the run's own when the app changes those: `size_at`, `bold_at` and
/// `italic_at` are what the run's `w:sz`, `w:b` and `w:i` were when the file was read
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CsProps {
    /// `w:rFonts w:cs`
    pub font: Option<String>,
    /// `w:szCs`, in half-points
    pub size_half: Option<u32>,
    /// `w:bCs` and `w:iCs`; `Some(false)` is the explicit `w:val="0"`
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub size_at: Option<f32>,
    pub bold_at: bool,
    pub italic_at: bool,
}

/// The marks at the two edges of a content control of an odt (`loext:content-control`), as (face,
/// size in pt). LibreOffice has a character there that is not seen but counts for the height of its
/// line. Only a mark in the East Asian face beside Western text is held, where it makes the line
/// higher. `start` stands before the first character of the run and `end` after the last
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OdfControl {
    pub start: Option<(Option<String>, f32)>,
    pub end: Option<(Option<String>, f32)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CharFormat {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// All capitals (`w:caps`). The text keeps its own case; the layout
    /// draws it in upper case (2026-09-19, Word's resume templates)
    pub caps: bool,
    /// The run does not snap to the document grid (`w:snapToGrid w:val="0"` in `w:rPr`, ECMA-376
    /// 17.3.2.34). Read and written back; the layout does not use it
    pub no_snap: bool,
    /// `w:noProof` (ECMA-376 17.3.2.21): the text is not checked for spelling and grammar
    pub no_proof: bool,
    /// The attributes `w:u` stated (`w:val`, `w:color`, `w:themeColor`, `w:themeTint`,
    /// `w:themeShade`, ECMA-376 17.3.2.40), written again while the run is underlined
    pub u_kept: Option<Box<KeptAttrs>>,
    /// Run properties kept as the file wrote them, with their local names: the ones with no field
    /// here (`w:position`, `w:bdr`, `w:smallCaps`, `w14:ligatures` ...) and explicit "off" values
    /// that override a style (`w:spacing w:val="0"`, `w:highlight w:val="none"`, `w:noProof
    /// w:val="0"`, `w:caps w:val="0"`, ECMA-376 17.7.2: direct formatting wins)
    pub rpr_raw: Option<std::sync::Arc<Vec<(String, String)>>>,
    /// `w:webHidden` (17.3.2.44): the text is hidden in a web page view
    pub web_hidden: bool,
    /// The complex script properties of the run (`w:rFonts w:cs`, `w:szCs`, `w:bCs`, `w:iCs`, ECMA-376
    /// 17.3.2.26, 17.3.2.39, 17.3.2.2, 17.3.2.17). Read and written back; the layout does not use them
    pub cs: Option<Box<CsProps>>,
    /// `w:themeColor`, `w:themeTint` and `w:themeShade` of the run's `w:color` (ECMA-376 17.3.2.6).
    /// Read and written back while the colour is unchanged; the layout uses `w:val`
    pub color_kept: Option<Box<KeptAttrs>>,
    /// The run's own `w:shd` (17.3.2.32) as the file wrote it, for a save to write it again. The
    /// app neither shows nor changes it
    pub shd: Option<std::sync::Arc<str>>,
    /// The run's text is symbols of a font (`w:sym`, ECMA-376 17.3.3.30): the font's name. The text
    /// holds the characters (`w:char`, usually U+F020 to U+F0FF) and a save writes `w:sym` for them
    pub sym_font: Option<String>,
    /// The run says its ambiguous characters are East Asian (`w:rFonts w:hint="eastAsia"`, ECMA-376
    /// 17.3.2.26): the face of a space or a bracket in it is the East Asian one, so its width and the
    /// breaks of its line follow. Read and written back
    pub hint_ea: bool,
    /// The run is at an edge of a content control of an odt, which gives its line a height
    pub odf_control: Option<std::sync::Arc<OdfControl>>,
    /// Every slot of the run's `w:rFonts` as the file wrote it (`w:ascii`, `w:hAnsi`, `w:eastAsia`,
    /// `w:cs`, their theme names and `w:hint`), for a save to write them again while the run's face
    /// is still one of the faces read. A run holds one face, so the others would be lost
    pub fonts_kept: Option<Box<KeptAttrs>>,
    /// 上付き(x²)・下付き(H₂O)。docx の w:vertAlign
    pub superscript: bool,
    pub subscript: bool,
    /// How far above the baseline a superscript or subscript letter stands (points, below it when
    /// negative), where the layout has worked it out ([`crate::raised_rise_mm`]). Only the letters
    /// of a laid out line have it; a run of the document never does
    pub rise_pt: Option<f32>,
    /// 蛍光ペン。docx の w:highlight(yellow 等の名前で持つ)
    pub highlight: Option<String>,
    /// 文字色。`RRGGBB`(docx の `w:color w:val` と同じ形)
    pub color: Option<String>,
    /// 相互参照。ここ(書式)に持つのは、run の分割・結合・描画の
    /// 既存の道具立てがそのまま使えるため(field が違えば繋がらない)
    pub field: Option<RefField>,
    /// **A mail merge field** (`MERGEFIELD name`, ECMA-376 Part 1
    /// 17.16.5.35): the name of the data item it takes. The run's text is
    /// what the field shows now (`«氏名»`); filling puts the value there
    /// and the field goes (`fill::fill_form`)
    pub merge: Option<String>,
    /// ルビ(ふりがな)。この run の字の上に半分の大きさで振る。
    /// field と同じ理由でここに持つ — run の切り貼りが面倒を見てくれる
    pub ruby: Option<String>,
    /// What the file wrote around that ruby text (`w:rubyPr`, ECMA-376 17.3.3.26, and the
    /// run properties of the `w:rt` run), written again while the ruby text is unchanged
    pub ruby_kept: Option<Box<RubyKept>>,
    /// 脚注・文末脚注の印。**位置が意味そのもの**なので、段落の控え
    /// (anchors)ではなく run に持つ — どの語に付いた注かが変わると困る。
    /// field・ruby と同じ持ち場で、run の切り貼りがそのまま効く。
    /// **この run は字を持たない**(印だけの run)
    pub footnote: Option<FootnoteRef>,
    /// 記入欄(docx の w:sdt = コンテンツコントロール)。
    /// **ここに持つと欄の中を普通に打てる** — 中で run が割れても、
    /// 両方が同じ欄を名乗るので欄は保たれる(field・ruby と逆で、
    /// 分割で落とさない。欄の中の編集は欄の中身だから)
    pub sdt: Option<Box<Sdt>>,
    /// The content control as the file wrote it (see [`SdtRaw`]); kept only so a save returns it
    pub sdt_raw: Option<std::sync::Arc<SdtRaw>>,
    /// リンク先(docx の `w:hyperlink` の外部の的。URL をそのまま)。
    /// **ここ(書式)に持つのは field・ruby と同じ理由** — run の切り貼りが
    /// そのまま効く。持たないと、リンクは読みも報告もされず保存で黙って
    /// 消えていた(2026-08-13 に踏んで足した)
    pub link: Option<String>,
    /// **The rest of a hyperlink** (`w:hyperlink`, ECMA-376 17.16.22): the
    /// bookmark it jumps to (`w:anchor`), the location in the target
    /// (`w:docLocation`), the tooltip, `w:history` and `w:tgtFrame`. A link
    /// with an anchor and no `link` goes to a bookmark of this document;
    /// with both, the anchor is a place inside the document that `link`
    /// names. Kept here for the same reason as `link`
    pub link_attrs: Option<Box<LinkAttrs>>,
    /// **The run is inserted or moved here** (`w:ins`, `w:moveTo`, ECMA-376
    /// 17.13.5.18 and 17.13.5.26) by the author and at the time the revision
    /// says. Kept here for the reason `link` is: cutting, pasting and typing
    /// inside the run keep it. Deleted text is not in a run; it is held by
    /// the paragraph ([`crate::DelSpan`]). The layout's display copy of a
    /// deleted run carries the `w:del` here
    pub rev: Option<std::sync::Arc<crate::Revision>>,
    /// The run's formatting was changed (`w:rPrChange`, 17.13.5.31): the
    /// revision holds the old run properties as the file wrote them
    pub rpr_change: Option<std::sync::Arc<crate::Revision>>,
    /// 文字スタイル(docx の `w:rStyle w:val`。原文のまま)。
    /// 定義は styles.xml が持ち、こちらは名前を運んで返すだけ
    /// (2026-08-12 発注者確定 — スタイルを捨てない)
    pub style_id: Option<String>,
    /// **字間(pt)。** docx の `w:rPr` の `w:spacing`(1/20 pt)です。
    ///
    /// 1文字ごとに、この幅だけ余分に送ります。負なら詰めます。
    /// 日本語の Word はこれで行末を揃えるので、読まないと**1行に入る
    /// 文字数が変わります**。内閣府の調査票は run ごとに 0.35〜0.85pt を
    /// 持っていて、うちは1行あたり2文字ほど多く詰めていました
    /// (2026-09-01 発注者「漢字の横幅は同じはず。どうして文字数が違ってくる」)。
    pub spacing_pt: f32,
    /// **The language of the run's Western text** when it is not American English (an odt's
    /// `fo:language` and `fo:country`: `ja`, `fr-FR`). LibreOffice picks the stand-in for a
    /// face that is not installed by the language, and a Western text in `ja` takes a Japanese
    /// face, which has other widths than the Western stand-in. Only an odt carries it
    pub lang: Option<String>,
    /// `w:lang w:eastAsia` and `w:lang w:bidi` of the run (ECMA-376 17.3.2.20) as the file wrote
    /// them. Read and written back; the layout does not use them
    pub lang_kept: Option<Box<KeptAttrs>>,
    /// **文字の横倍率**(%。docx の `w:rPr/w:w`。0 は無指定 = 100%)。
    /// 「文字の幅を 150% にする」の指定で、官公庁の様式 288 枚のうち 68 枚が
    /// 持つ。字送りをこの倍率で伸縮し、PDF は字形も横に伸縮する(`Tz`)。
    /// 画面は字送りだけ合わせる(2026-09-09)
    pub w_pct: f32,
    /// Font kerning from this size up (pt; `w:kern`, ECMA-376 17.3.2.19).
    /// `None` is not stated here; the styles and the document default
    /// fill it in when the document is composed
    pub kern: Option<f32>,
    /// **The run is right to left** (`w:rtl`, ECMA-376 17.3.2.30): the
    /// characters of the run take the order of a right-to-left script
    pub rtl: bool,
    /// **The run is fit into a width** (`w:fitText`, 17.3.2.14)
    pub fit_text: Option<FitText>,
    /// **East Asian typography of the run** (`w:eastAsianLayout`, 17.3.2.10)
    pub east_asian: Option<EastAsianLayout>,
    /// **どの書式を「言った」か。**
    ///
    /// docx の `<w:b/>` は入、`<w:b w:val="0"/>` は切、要素そのものが
    /// 無ければ「言わない」の三択です。上の `bold` などは入か切かしか
    /// 持てないので、言ったかどうかをここに持ちます。
    ///
    /// 言わない書式はスタイルや文書の既定から受け継ぎます。二択に潰すと
    /// 受け継ぎの情報が消え、`w:val="0"`(あえて切る)も書き戻せません
    /// (2026-09-01、python-docx との差分検査で分かりました)。
    pub explicit: Explicit,
}

/// The attributes of a `w:hyperlink` other than the relationship (17.16.22)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkAttrs {
    /// `w:anchor`: the name of a bookmark
    pub anchor: Option<String>,
    /// `w:docLocation`
    pub doc_location: Option<String>,
    /// `w:tooltip`
    pub tooltip: Option<String>,
    /// `w:history`: add the target to the viewed links
    pub history: Option<bool>,
    /// `w:tgtFrame`
    pub tgt_frame: Option<String>,
}

impl LinkAttrs {
    /// Whether nothing is stated
    pub fn is_empty(&self) -> bool {
        *self == LinkAttrs::default()
    }
}

/// A content control (`w:sdt`, ECMA-376 17.5.2) kept as the file wrote it: its `w:sdtPr` and
/// `w:sdtEndPr` as XML, so a save writes back what the model has no field for (the placeholder,
/// the data binding, the lock, the appearance). It is not a form field of the app: that is
/// [`Sdt`], and a control with only these is not one. A run carries the innermost one; `outer`
/// leads to the one around it. A save writes them again only while the run's `Sdt` is as it was
/// read (`snapshot`); an edited one is written from the model
#[derive(Debug, Clone, PartialEq)]
pub struct SdtRaw {
    /// Tells the controls of a paragraph apart: runs with the same one are in the same control
    pub uid: u32,
    /// The `w:sdtPr` element, with the namespace declarations it needs
    pub pr: String,
    /// The `w:sdtEndPr` element, when the file has one
    pub end_pr: Option<String>,
    /// What the reader made of the control as a field of the app (none for a plain one)
    pub snapshot: Option<Sdt>,
    /// The control around this one
    pub outer: Option<std::sync::Arc<SdtRaw>>,
    /// The control holds whole paragraphs and the paragraphs carry it (`Paragraph::sdt_open`); a run
    /// has this only to say that its own `Sdt` is not to be written again around it
    pub block: bool,
    /// What a control that is `block` holds: 0 whole paragraphs, 1 whole cells (`w:sdt` in a
    /// `w:tr`, ECMA-376 17.5.2.32), 2 whole rows (`w:sdt` in a `w:tbl`, 17.5.2.31). Cells and
    /// rows carry the control on a [`Cellbox`] (`Cellbox::sdt`)
    pub holds: u8,
}

/// The character-unit indents of a `w:ind` (ECMA-376 17.3.1.12) as the file wrote them, in hundredths
/// of a character, and the indents it states as 0. The twips next to them are what the layout uses; the characters are kept so a
/// save can write them again. They are written only while the twips of the paragraph are still
/// what they were when the file was read (`at`): an indent the app changed is written from the model
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IndChars {
    pub left: Option<i32>,
    pub right: Option<i32>,
    pub first_line: Option<i32>,
    pub hanging: Option<i32>,
    /// The file states the left, the right and the first line indent as 0 (`w:left="0"`), which
    /// puts away what the paragraph's style gives; the twips alone cannot tell it from "not stated"
    pub zero: [bool; 3],
    /// The element does not state the left, the right and the first line indent: each comes from the
    /// numbering level or the style (17.3.1.12: an attribute that is left out has the value that
    /// was set below). See [`Paragraph::ind_open`]
    pub unsaid: [bool; 3],
    /// The element has no attribute (`<w:ind/>`), which leaves every indent to the style; it is
    /// written again as it was
    pub bare: bool,
    /// `left_twips`, `right_twips` and `first_line_twips` when the file was read
    pub at: [i32; 3],
}

/// The content controls a cell of a docx starts and ends around itself or its row: `w:sdt`
/// elements that hold whole cells or whole rows, kept as the file wrote them
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellSdt {
    /// The controls that start at this cell (outermost first): those that hold rows before the
    /// row, those that hold cells before the cell
    pub open: Vec<std::sync::Arc<SdtRaw>>,
    /// How many controls of cells end after this cell
    pub close: u32,
    /// How many controls of rows end after the row that has this cell
    pub close_row: u32,
}

/// 記入欄の中身(docx の w:sdtPr)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sdt {
    pub kind: SdtKind,
    /// 画面に出す名前(w:alias)
    pub alias: String,
    /// 機械で引く名前(w:tag)
    pub tag: String,
    /// 選ばせる欄の選択肢(コンボ・ドロップダウン)
    pub items: Vec<String>,
}

/// 記入欄の種類。docx の sdtPr の子要素に対応する
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SdtKind {
    #[default]
    Text,
    /// 選べる+打てる(w:comboBox)
    Combo,
    /// 選ぶだけ(w:dropDownList)
    Dropdown,
    /// ☐ / ☑(w14:checkbox)
    Checkbox,
    /// ラジオボタン。docx には Word のチェック(w14:checkbox)として書き、
    /// tag の `jo:radio` で種類を残します(Word にラジオの部品は無い)
    Radio,
    /// 絵(w:picture)
    Picture,
    /// 日付(w:date)
    Date,
    /// 以下はうちの区別(docx では text として往復し、tag に印を残す)
    Email,
    Phone,
    Complex,
    Signature,
}

impl SdtKind {
    /// 画面に出す呼び名
    pub fn label(self) -> &'static str {
        match self {
            SdtKind::Text => "テキスト",
            SdtKind::Combo => "コンボ",
            SdtKind::Dropdown => "ドロップダウン",
            SdtKind::Checkbox => "チェック",
            SdtKind::Radio => "ラジオ",
            SdtKind::Picture => "画像",
            SdtKind::Date => "日付",
            SdtKind::Email => "メール",
            SdtKind::Phone => "電話",
            SdtKind::Complex => "複合",
            SdtKind::Signature => "署名",
        }
    }
    /// docx の tag に残す印(うちの区別を往復させるため)
    pub fn as_tag(self) -> &'static str {
        match self {
            SdtKind::Email => "jo:email",
            SdtKind::Phone => "jo:phone",
            SdtKind::Complex => "jo:complex",
            SdtKind::Signature => "jo:signature",
            SdtKind::Radio => "jo:radio",
            _ => "",
        }
    }
    pub fn from_tag(tag: &str) -> Option<SdtKind> {
        match tag {
            "jo:email" => Some(SdtKind::Email),
            "jo:phone" => Some(SdtKind::Phone),
            "jo:complex" => Some(SdtKind::Complex),
            "jo:signature" => Some(SdtKind::Signature),
            "jo:radio" => Some(SdtKind::Radio),
            _ => None,
        }
    }

    /// docx の tag から(種類, 名前)を解く。「jo:email」は種類だけ
    /// (名前は印のまま)、「jo:email:連絡先」は種類+名前 —
    /// 「名前」ボタンで付けた名とうちだけの種類の印を、一つの w:tag で両立させる形
    pub fn split_tag(tag: &str) -> Option<(SdtKind, String)> {
        use SdtKind as K;
        for k in [K::Email, K::Phone, K::Complex, K::Signature, K::Radio] {
            let m = k.as_tag();
            if tag == m {
                return Some((k, tag.to_string()));
            }
            if let Some(rest) = tag.strip_prefix(m).and_then(|r| r.strip_prefix(':')) {
                if !rest.is_empty() {
                    return Some((k, rest.to_string()));
                }
            }
        }
        None
    }
}

impl CharFormat {
    pub fn is_plain(&self) -> bool {
        *self == CharFormat::default()
    }
}

/// 文書が大きさを何も言っていないときの見た目(pt)。**模型には入れない** —
/// 模型では「言っていない」は `None` のまま持ち、画面・紙に写す瞬間だけ
/// この値で解く。ここを模型に焼き込むと、無指定の docx が往復で
/// 「10.5pt 指定」に化ける(2026-08-13、本家 python-docx との突き合わせで発覚)
pub const DEFAULT_PT: f32 = 10.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    /// 字の大きさ(pt)。docx の `w:sz`。
    /// `None` は文書の既定に従う — `font` と同じ意味論。
    /// **表示で困るからと勝手に数を入れない**(それが焼き付きの正体だった)
    pub size_pt: Option<f32>,
    /// 書体の名前。**フォントは文書の設定**であって、アプリの好みではない。
    /// docx の `w:rFonts`、xlsx の `<font><name>` に入っているもの。
    /// `None` は文書の既定に従う
    pub font: Option<String>,
    pub fmt: CharFormat,
}

impl Run {
    /// 画面・紙に写すときの大きさ。`base` は文書の既定
    /// ([`Document::base_pt`])。模型の外へ出る瞬間だけここで解く
    pub fn pt(&self, base: f32) -> f32 {
        self.size_pt.unwrap_or(base)
    }
}

/// 段落に入っている画像。表示のためのもの。
#[derive(Debug, Clone, PartialEq)]
pub struct InlineImage {
    /// 画像ファイルの中身(png/jpeg のまま)
    pub bytes: std::sync::Arc<Vec<u8>>,
    /// A drawn shape instead of a picture: the raw `w:drawing` XML of an
    /// inline `wps:wsp` (a rule under a heading, a box). `bytes` is empty
    /// then; the paper side turns the XML into a `DocShape` (2026-09-19)
    pub shape: Option<String>,
    pub w_mm: f32,
    pub h_mm: f32,
    /// **数式なら、その原文(LaTeX)。** 絵は組んだ結果でしかないので、
    /// これが無いと開き直したとき直せない(絵を消して打ち直しになる)。
    /// docx では画像の代替テキスト(`wp:docPr descr`)に積んで往復する —
    /// 渡した先の Word では絵として見え、こちらでは式として直せる。
    /// 普通の画像は None
    pub tex: Option<String>,
    /// The **relative path** in a native document (.adoc) (`image::images/図1.png[]`).
    /// The file holds the original image data; bytes is the copy made when opening.
    /// For images that came from docx this is None (bytes is the original).
    pub src: Option<String>,
    /// **段落の字の中でこの画像が居る位置**(先頭からのバイト数)。
    ///
    /// docx の `<wp:inline>` は run の中に入るので、字の流れの一部です。
    /// 位置を持たないと段落の下にしか置けず、内閣府の document_4 では
    /// 見出しの絵が見出しの1行下に落ちていました(2026-09-01)。
    /// いまは段落の頭(0)にある物だけを行の中に置きます。
    pub off: usize,
    /// The fill rectangle a picture that fills a shape is stretched to, as
    /// the offsets (l, t, r, b) of each edge from the shape's box, fractions
    /// of its width and height, negative outward (`a:stretch/a:fillRect`,
    /// ECMA-376 20.1.8.30). `None` when the picture fills the box exactly
    pub fill: Option<[f32; 4]>,
    /// **The pictures inside a drawn shape** (`shape` is `Some`): a
    /// `pic:pic` in an inline group, with its box as fractions (x, y, w, h)
    /// of the shape's box. Word's event brochure puts each icon in an inline
    /// group of a pink circle and the icon's picture; the group was read as
    /// one picture, and the circle was lost (2026-10-16)
    pub parts: Vec<(std::sync::Arc<Vec<u8>>, [f32; 4])>,
    /// Where the picture stands in the height of its line (odt
    /// `style:vertical-pos` and `style:vertical-rel` of a picture anchored as a
    /// character). Word's `wp:inline` has no such choice: it always sits on
    /// the baseline
    pub valign: ImgVAlign,
}

/// **The vertical place of a picture that stands in the line**, as
/// LibreOffice lays a picture anchored as a character (`style:vertical-pos`
/// and `style:vertical-rel` of the odt, checked on its PDF, 2026-11-04):
/// `top`/`middle`/`bottom` relative to the baseline put the picture's bottom,
/// centre or top on the baseline; relative to the line they put its top,
/// centre or bottom at the top, centre or bottom of the line; `from-top` puts
/// the top at an offset from the baseline. LibreOffice reads `char` like
/// `baseline`, so the odt reader does too
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ImgVAlign {
    /// Bottom of the picture on the baseline (the default)
    #[default]
    Baseline,
    /// Centre of the picture on the baseline
    BaselineMiddle,
    /// Top of the picture on the baseline (it hangs below)
    BaselineBottom,
    /// Top of the picture at the top of the line
    LineTop,
    /// Centre of the picture at the centre of the line
    LineMiddle,
    /// Bottom of the picture at the bottom of the line
    LineBottom,
    /// Top of the picture this far (mm, down is positive) from the baseline
    FromBaseline(f32),
    /// A docx `wp:inline` whose `wp:effectExtent` (ECMA-376 20.4.2.6) is taller than 0 above or
    /// below: it stands on the baseline as `Baseline` does, and the extent above and below it
    /// (mm) counts in the height of the line it stands alone in (Word 16.0 build 20625,
    /// 2026-12-11: a 100pt picture with 4.5pt below it is a 104.5pt line)
    Effect { top_mm: f32, bottom_mm: f32 },
    /// An object of an odt whose style has margins above and below (`fo:margin-top`,
    /// `fo:margin-bottom`, mm): the bottom margin stands on the baseline, and both count in the
    /// height of the line (LibreOffice 26.8.3.1, 2026-12-26: a 28.35pt shape with 1.5pt on each
    /// side is a 31.4pt line)
    Margins { top_mm: f32, bottom_mm: f32 },
}

impl ImgVAlign {
    /// The extent above and below the picture that counts in its line (mm)
    pub fn effect_mm(self) -> (f32, f32) {
        match self {
            ImgVAlign::Effect { top_mm, bottom_mm } => (top_mm, bottom_mm),
            _ => (0.0, 0.0),
        }
    }

    /// The margins of an odt object above and below it (mm), which are part of its line
    pub fn margins_mm(self) -> (f32, f32) {
        match self {
            ImgVAlign::Margins { top_mm, bottom_mm } => (top_mm, bottom_mm),
            _ => (0.0, 0.0),
        }
    }

    /// The top of a picture of height `h` relative to the baseline (down is
    /// positive), for a line whose text goes `asc` above and `desc` below the
    /// baseline
    pub fn top_mm(self, h: f32, asc: f32, desc: f32) -> f32 {
        match self {
            ImgVAlign::Baseline => -h,
            ImgVAlign::BaselineMiddle => -h / 2.0,
            ImgVAlign::BaselineBottom => 0.0,
            ImgVAlign::LineTop => -asc,
            ImgVAlign::LineMiddle => (desc - asc) / 2.0 - h / 2.0,
            ImgVAlign::LineBottom => desc - h,
            ImgVAlign::FromBaseline(y) => y,
            ImgVAlign::Effect { .. } => -h,
            ImgVAlign::Margins { bottom_mm, .. } => -h - bottom_mm,
        }
    }
}

/// **段落の罫線の、引く辺**(docx の `w:pBdr` の子)。
///
/// `between` は「同じ指定の段落が続くとき、その間に引く」です。
/// 上下の辺と合わせて、記入欄の並びが1本ずつ線で仕切られます。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParaBorder {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
    pub between: bool,
    /// **字と線の間の空き(pt)。** docx の `w:space`(pt そのもの)。
    /// 線の上と下の両方に空きます
    pub space_pt: f32,
    /// **線の太さ(pt)。** docx の `w:sz`(1/8 pt)
    pub w_pt: f32,
    /// **The pen of each side as the file states it**: top, left, bottom,
    /// right, between ([`BorderPen`]), `none` sides included. The fields above
    /// hold one width and one space for all sides; saving writes the pens
    /// while the fields still agree with them ([`Self::pens_to_write`])
    pub pens: [Option<BorderPen>; 5],
}

impl ParaBorder {
    /// Whether the paragraph states any side of its border, `none` included. A
    /// paragraph that says `none` for every side cancels the border of its style
    pub fn stated(&self) -> bool {
        self.pens.iter().any(|p| p.is_some())
    }

    /// The stated pens, when the sides, the width and the space of the model
    /// still agree with them; else `None` and the writer makes the border from
    /// the fields
    pub fn pens_to_write(&self) -> Option<[Option<BorderPen>; 5]> {
        if !self.stated() {
            return None;
        }
        let sides = [self.top, self.left, self.bottom, self.right, self.between];
        let mut w = 0.0f32;
        let mut sp = 0.0f32;
        for (on, pen) in sides.into_iter().zip(self.pens) {
            match (on, pen) {
                (true, Some(p)) if !p.is_none() => {
                    w = w.max(p.line_pt());
                    sp = sp.max(p.space.unwrap_or(0) as f32);
                }
                (false, None) => {}
                (false, Some(p)) if p.is_none() => {}
                _ => return None,
            }
        }
        // (A pen has its width in eighths of a point and its space in points: those of an odt are
        // the nearest)
        ((w - self.w_pt).abs() < 0.07 && (sp - self.space_pt).abs() <= 0.5).then_some(self.pens)
    }

    /// Whether two paragraphs with these borders are drawn as one box when they follow each
    /// other with the same indents: the sides top, left, bottom and right (drawn or not, and
    /// their pens: style, width, space, colour) agree. The `between` side is not compared, as
    /// Euro-Office does not (`Paragraph.private_CompareBorderSettings`; ECMA-376 17.3.1.24)
    pub fn same_box(&self, o: &ParaBorder) -> bool {
        (0..4).all(|i| {
            self.side(i) == o.side(i)
                && (!self.side(i)
                    || self.pens[i] == o.pens[i]
                        && (self.pens[i].is_some() || (self.w_pt - o.w_pt).abs() < 0.001 && (self.space_pt - o.space_pt).abs() < 0.001))
        })
    }

    /// Whether side `i` is drawn, in the order of [`Self::pens`]: top, left, bottom, right, between
    pub fn side(&self, i: usize) -> bool {
        [self.top, self.left, self.bottom, self.right, self.between][i]
    }

    /// **Draws side `i` with `pen`, or takes it off (`None`), and leaves the other sides as they
    /// are**: the pens the file stated stay, and a side that was drawn without a pen of its own
    /// (its width and space came from the one width and space of the model) gets one made from
    /// them first, so that saving still writes the pens ([`Self::pens_to_write`]). The width
    /// and the space of the model follow the drawn pens (ECMA-376 17.3.1.24, 17.3.4)
    pub fn put_side(&mut self, i: usize, pen: Option<BorderPen>) {
        let (w, sp) = (self.w_pt, self.space_pt);
        for k in 0..5 {
            if self.side(k) && self.pens[k].is_none() {
                let sz = if w > 0.0 { (w * 8.0).round() as u16 } else { 4 };
                self.pens[k] = BorderPen::parse("single", Some(&sz.to_string()), Some(&(sp.round() as i64).to_string()), Some("auto"));
            }
        }
        match pen {
            Some(p) => {
                self.set_flag(i, true);
                self.pens[i] = Some(p);
            }
            None => {
                self.set_flag(i, false);
                self.pens[i] = BorderPen::parse("none", Some("0"), Some("0"), Some("auto"));
            }
        }
        let (mut w, mut sp) = (0.0f32, 0.0f32);
        for k in 0..5 {
            if let (true, Some(p)) = (self.side(k), self.pens[k]) {
                w = w.max(p.line_pt());
                sp = sp.max(p.space.unwrap_or(0) as f32);
            }
        }
        self.w_pt = w;
        self.space_pt = sp;
    }

    fn set_flag(&mut self, i: usize, on: bool) {
        match i {
            0 => self.top = on,
            1 => self.left = on,
            2 => self.bottom = on,
            3 => self.right = on,
            _ => self.between = on,
        }
    }

    /// 1辺でも引くか
    pub fn present(&self) -> bool {
        self.top || self.bottom || self.left || self.right || self.between
    }

    /// 4辺を囲む(画面の「囲み」の切り替えが作る形)
    pub fn boxed_all() -> Self {
        ParaBorder { top: true, bottom: true, left: true, right: true, ..Default::default() }
    }

    /// **How much the rules add to the paragraph's height** (pt).
    ///
    /// A rule takes its own width plus the space it asks to keep from the
    /// text (`w:space` of `w:top` / `w:bottom`, ECMA-376 17.3.1.7), and only
    /// on the side it is drawn. Counting both sides for a paragraph that
    /// only underlines itself made Word's business plan e22e6b47 put the
    /// table under its `Heading 1` 8pt too high: the style draws a bottom
    /// rule with `w:space="8"`, Word leaves 8.5pt under the heading and we
    /// left 16.5pt (2026-09-22)
    pub fn height_pt(&self) -> f32 {
        self.top_pt() + self.bottom_pt()
    }

    /// What the top rule adds above the first line: its width plus its `w:space`
    /// (ECMA-376 17.3.1.7 `top`, 17.3.4 `space`)
    pub fn top_pt(&self) -> f32 {
        if self.top { self.space_of(0) + self.width_of(0) } else { 0.0 }
    }

    /// What the bottom rule (or the `between` rule) adds below the last line
    pub fn bottom_pt(&self) -> f32 {
        let i = if self.bottom { 2 } else { 4 };
        if self.bottom || self.between { self.space_of(i) + self.width_of(i) } else { 0.0 }
    }

    /// The space between the text and the line of side `i` (pt): the side's own `w:space`, which
    /// may differ from the others' (17.3.4). The space of the model stands for it where the pen
    /// has it in whole points
    pub fn space_of(&self, i: usize) -> f32 {
        match self.pens[i].filter(|p| !p.is_none()).map(|p| p.space.unwrap_or(0) as f32) {
            Some(own) if (own - self.space_pt).abs() > 0.5 => own,
            _ => self.space_pt,
        }
    }

    /// The width of the line of side `i` (pt), the gaps of a double line included
    pub fn width_of(&self, i: usize) -> f32 {
        self.pens[i].filter(|p| !p.is_none()).map_or(self.w_pt, |p| p.line_pt() * (2 * p.lines() as usize - 1) as f32)
    }
}

/// 段落の揃え。docx の `w:jc`。
///
/// `Hash` は蒸留([`crate::distill`])が使う — 見た目の鍵にして
/// 同じ見た目の段落をまとめる
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    /// 両端揃え
    Justify,
    /// 均等割付(docx の distribute)。**最後の行も**行長いっぱいに
    /// 字間を配る — 両端揃えとの違いはそこ。見出しや表の項目名の作法
    Distribute,
}

impl Align {
    /// docx の `w:jc w:val` の値
    pub fn as_docx(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "both",
            Align::Distribute => "distribute",
        }
    }
    pub fn from_docx(v: &str) -> Align {
        match v {
            "center" => Align::Center,
            "right" | "end" => Align::Right,
            "both" => Align::Justify,
            "distribute" => Align::Distribute,
            _ => Align::Left,
        }
    }
}

/// **The format of a list number** (`w:numFmt`, ECMA-376 17.18.59 ST_NumberFormat). A name that is
/// not here is read as 1, 2, 3
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ListNumFmt {
    /// 1, 2, 3
    #[default]
    Decimal,
    /// 01, 02, 03
    DecimalZero,
    /// I, II, III
    UpperRoman,
    /// i, ii, iii
    LowerRoman,
    /// A, B, C
    UpperLetter,
    /// a, b, c
    LowerLetter,
    /// １, ２, ３
    DecimalFullWidth,
    /// ①, ②, ③
    DecimalEnclosedCircle,
    /// ⑴, ⑵, ⑶
    DecimalEnclosedParen,
    /// ⒈, ⒉, ⒊
    DecimalEnclosedFullstop,
    /// ア, イ, ウ
    AiueoFullWidth,
    /// ｱ, ｲ, ｳ
    Aiueo,
    /// イ, ロ, ハ
    IrohaFullWidth,
    /// ｲ, ﾛ, ﾊ
    Iroha,
    /// 一, 二, 三, 十一
    JapaneseCounting,
    /// 一, 二, 三, 一一
    IdeographDigital,
    /// 壱, 弐, 参
    JapaneseLegal,
    /// 甲, 乙, 丙
    IdeographTraditional,
    /// 子, 丑, 寅
    IdeographZodiac,
    /// - 1 -, - 2 -, - 3 -
    NumberInDash,
    /// no number: only the letters around it show
    Nothing,
}

impl ListNumFmt {
    /// Each format with its name in `w:numFmt w:val`
    const NAMES: [(Self, &'static str); 21] = [
        (Self::Decimal, "decimal"),
        (Self::DecimalZero, "decimalZero"),
        (Self::UpperRoman, "upperRoman"),
        (Self::LowerRoman, "lowerRoman"),
        (Self::UpperLetter, "upperLetter"),
        (Self::LowerLetter, "lowerLetter"),
        (Self::DecimalFullWidth, "decimalFullWidth"),
        (Self::DecimalEnclosedCircle, "decimalEnclosedCircle"),
        (Self::DecimalEnclosedParen, "decimalEnclosedParen"),
        (Self::DecimalEnclosedFullstop, "decimalEnclosedFullstop"),
        (Self::AiueoFullWidth, "aiueoFullWidth"),
        (Self::Aiueo, "aiueo"),
        (Self::IrohaFullWidth, "irohaFullWidth"),
        (Self::Iroha, "iroha"),
        (Self::JapaneseCounting, "japaneseCounting"),
        (Self::IdeographDigital, "ideographDigital"),
        (Self::JapaneseLegal, "japaneseLegal"),
        (Self::IdeographTraditional, "ideographTraditional"),
        (Self::IdeographZodiac, "ideographZodiac"),
        (Self::NumberInDash, "numberInDash"),
        (Self::Nothing, "none"),
    ];

    /// The format `w:numFmt w:val` names
    pub fn of(val: &str) -> Self {
        match val {
            "decimalFullWidth2" => Self::DecimalFullWidth,
            "decimalEnclosedCircleChinese" => Self::DecimalEnclosedCircle,
            "chineseCounting" | "chineseCountingThousand" | "taiwaneseCounting" | "taiwaneseCountingThousand" => Self::JapaneseCounting,
            "japaneseDigitalTenThousand" => Self::IdeographDigital,
            _ => Self::NAMES.iter().find(|n| n.1 == val).map_or(Self::Decimal, |n| n.0),
        }
    }

    /// The name in `w:numFmt w:val`
    pub fn name(self) -> &'static str {
        Self::NAMES.iter().find(|n| n.0 == self).map_or("decimal", |n| n.1)
    }

    /// The letters of the number `n`. Letters go on doubled after 26 (27 is AA); the letters of
    /// the Japanese orders begin again after the last (Euro-Office `repeatNumberingLvl`); a number
    /// that has no enclosed character is 1, 2, 3
    pub fn text_of(self, n: usize) -> String {
        let one_of = |set: &str| -> String {
            let len = set.chars().count();
            n.checked_sub(1).and_then(|i| set.chars().nth(i % len)).map_or_else(|| n.to_string(), String::from)
        };
        let enclosed = |first: u32| (1..=20).contains(&n).then(|| char::from_u32(first + n as u32 - 1)).flatten().map_or_else(|| n.to_string(), String::from);
        let digits = |set: &str| n.to_string().chars().filter_map(|c| set.chars().nth(c as usize - '0' as usize)).collect::<String>();
        match self {
            Self::Decimal => n.to_string(),
            Self::DecimalZero => format!("{n:02}"),
            Self::UpperRoman => roman(n),
            Self::LowerRoman => roman(n).to_lowercase(),
            Self::UpperLetter => letter(n),
            Self::LowerLetter => letter(n).to_lowercase(),
            Self::DecimalFullWidth => digits("０１２３４５６７８９"),
            Self::DecimalEnclosedCircle => enclosed(0x2460),
            Self::DecimalEnclosedParen => enclosed(0x2474),
            Self::DecimalEnclosedFullstop => enclosed(0x2488),
            Self::AiueoFullWidth => one_of("アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン"),
            Self::Aiueo => one_of("ｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜｦﾝ"),
            Self::IrohaFullWidth => one_of("イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセスン"),
            Self::Iroha => one_of("ｲﾛﾊﾆﾎﾍﾄﾁﾘﾇﾙｦﾜｶﾖﾀﾚｿﾂﾈﾅﾗﾑｳヰﾉｵｸﾔﾏｹﾌｺｴﾃｱｻｷﾕﾒﾐｼヱﾋﾓｾｽﾝ"),
            Self::JapaneseCounting => counted(n, ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"], ["", "十", "百", "千"], "万", false),
            Self::JapaneseLegal => counted(n, ["零", "壱", "弐", "参", "四", "伍", "六", "七", "八", "九"], ["", "拾", "百", "阡"], "萬", true),
            Self::IdeographDigital => digits("〇一二三四五六七八九"),
            Self::IdeographTraditional => one_of("甲乙丙丁戊己庚辛壬癸"),
            Self::IdeographZodiac => one_of("子丑寅卯辰巳午未申酉戌亥"),
            Self::NumberInDash => format!("- {n} -"),
            Self::Nothing => String::new(),
        }
    }
}

/// A number written with the characters for ten, hundred and thousand. `ones`: a one before them
/// is written too (壱拾)
fn counted(n: usize, digits: [&str; 10], tens: [&str; 4], ten_thousand: &str, ones: bool) -> String {
    if n == 0 {
        return digits[0].to_string();
    }
    if n >= 10_000 {
        let rest = if n.is_multiple_of(10_000) { String::new() } else { counted(n % 10_000, digits, tens, ten_thousand, ones) };
        return counted(n / 10_000, digits, tens, ten_thousand, ones) + ten_thousand + &rest;
    }
    let mut out = String::new();
    for k in (0..4).rev() {
        let d = n / 10usize.pow(k as u32) % 10;
        if d > 0 {
            if d > 1 || k == 0 || ones {
                out.push_str(digits[d]);
            }
            out.push_str(tens[k]);
        }
    }
    out
}

/// One level of the outline numbering of an odt (`text:outline-level-style` of
/// `text:outline-style`, ODF 1.3 19.806, 20.370): how the headings of that level are numbered.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutlineLevel {
    /// `style:num-format`; `None` for a level that shows no number (the empty format)
    pub fmt: Option<ListNumFmt>,
    /// `style:num-prefix` and `style:num-suffix`
    pub prefix: String,
    pub suffix: String,
    /// `text:display-levels`: how many levels the number shows, this one and those above it
    pub display_levels: u8,
    /// `text:start-value`
    pub start: u32,
    /// `loext:num-list-format` (`%1%.%2%. `), which LibreOffice writes and prefers when it is there
    pub format: Option<String>,
    /// `text:label-followed-by="space"`: a space follows the number
    pub space: bool,
}

impl OutlineLevel {
    pub fn start_value(&self) -> u32 {
        self.start.max(1)
    }
}

/// The number shown before a heading of `level` (1 to 10), when `counts` holds the number each
/// level has now (0 for a level not yet used). LibreOffice shows each displayed level in the
/// format of that level, joined by a dot, with the prefix and the suffix of this level around
/// them; `loext:num-list-format` replaces that when the file has it. `None` when the level shows
/// no number.
pub fn outline_label(levels: &[OutlineLevel], counts: &[u32; 10], level: usize) -> Option<String> {
    let def = levels.get(level.checked_sub(1)?)?;
    def.fmt?;
    let show = |k: usize| -> String {
        let n = counts[k - 1].max(1) as usize;
        levels.get(k - 1).and_then(|d| d.fmt).unwrap_or_default().text_of(n)
    };
    if let Some(t) = def.format.as_deref() {
        let mut out = String::new();
        let mut it = t.chars().peekable();
        while let Some(c) = it.next() {
            if c == '%' {
                let digits: String = it.clone().take_while(|d| d.is_ascii_digit()).collect();
                let after = it.clone().nth(digits.len());
                if !digits.is_empty() && after == Some('%') {
                    for _ in 0..=digits.len() {
                        it.next();
                    }
                    if let Ok(k) = digits.parse::<usize>() {
                        if (1..=10).contains(&k) {
                            out.push_str(&show(k));
                        }
                    }
                    continue;
                }
            }
            out.push(c);
        }
        if def.space {
            out.push(' ');
        }
        return Some(out);
    }
    let from = level.saturating_sub(def.display_levels.max(1) as usize - 1).max(1);
    let nums: Vec<String> = (from..=level).map(show).collect();
    Some(format!("{}{}{}{}", def.prefix, nums.join("."), def.suffix, if def.space { " " } else { "" }))
}

/// 箇条書きの種類。docx の `w:numPr` に対応する。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ListKind {
    #[default]
    None,
    /// 行頭文字の箇条書き
    Bullet,
    /// 段落番号
    Number,
}

/// 段落の役割(docx の `w:pStyle` のうち、このアプリが**意味を知る**もの)。
///
/// 見出しは目次の材料。目次の行は「目次の更新」で作り直すための印。
///
/// **役割を知らないスタイルも捨てない**(2026-08-12 発注者確定 —
/// 「スタイル定義は持たない主義では無理」)。原文の styleId は
/// [`Paragraph::style_id`] が運び、定義(styles.xml)は原文を正として
/// 持ち越し、足した分だけ追記する([`Document::styles_new`])。
/// 見た目の直接書式が第一、は変わらない — スタイルは名前と定義を
/// **落とさない**ための入れ物。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ParaStyle {
    #[default]
    Body,
    /// **文書の表題**(AsciiDoc の `= 題`、docx の Title)。
    ///
    /// 2026-08-18 まで表題は [`CoreProps::title`] にしか入らず、**紙面には
    /// 出ませんでした**(開くと題名が消えて見える)。本文の段落にしたので、
    /// 画面で直せて、紙にも Web にも出ます。`props.title` にも同じ字が入り、
    /// docx の文書の情報として往復します
    Title,
    /// 見出し(1〜6)。docx の Heading1〜6 / outlineLvl。
    /// AsciiDoc では `==`(1段)から `======`(5段)まで
    Heading(u8),
    /// 目次の行(1〜3)。docx の TOC1〜3(このアプリが目次を作った印)
    Toc(u8),
    /// 図表目次の行(docx の TableofFigures。「図表目次の更新」の印)
    Tof,
    /// 引用(2026-08-16、AsciiDoc の ____ を受けるために足した。
    /// docx では w:pStyle "Quote")
    Quote,
}

/// 段落に付くコメント(docx の comments.xml)。**段落単位**で持つ
/// (文中の範囲は持たない — 2026-08-03 発注者確認の粒度)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comment {
    pub author: String,
    pub text: String,
    /// The date as the file wrote it (ST_DateTime), or as this app made it:
    /// a local wall clock `YYYY-MM-DDThh:mm:00` with no zone. Word writes
    /// the local wall clock followed by `Z`, so a trailing `Z` is not a zone.
    pub date: Option<String>,
    pub initials: Option<String>,
    /// The part of the paragraph's text the comment is on, as bytes of that text
    /// (`w:commentRangeStart` to `w:commentRangeEnd`, ECMA-376 17.13.4.4, 17.13.4.3). `None`: the
    /// whole paragraph. It follows the text when the paragraph is edited
    pub range: Option<(usize, usize)>,
    /// `w14:paraId` of each paragraph of the comment in `comments.xml`, as the file had them. The
    /// parts that belong to the comment (`commentsExtended.xml`: resolved, replies; `commentsIds.xml`)
    /// point at the paragraphs by these ids, so a save writes them again
    pub para_ids: Vec<String>,
}

impl Comment {
    /// The date as a wall clock `(year, month, day, hour, minute)` on this
    /// computer. `YYYY-MM-DDThh:mm[:ss[.frac]]` is read as it is, and a `Z`
    /// is ignored (Word's `Z` value is local time). An explicit `+hh:mm` or
    /// `-hh:mm` offset is converted to this computer's zone.
    pub fn wall_clock(&self) -> Option<(i32, u32, u32, u32, u32)> {
        Self::parse_date(self.date.as_deref()?)
    }

    /// `wall_clock` for a date string
    pub fn parse_date(date: &str) -> Option<(i32, u32, u32, u32, u32)> {
        wall_clock_of(date, &book::tz::machine_zone())
    }
}

fn wall_clock_of(s: &str, zone: &str) -> Option<(i32, u32, u32, u32, u32)> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 16 || b[4] != b'-' || b[7] != b'-' || !(b[10] == b'T' || b[10] == b' ') || b[13] != b':' {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z)?.parse::<u32>().ok();
    let (y, mo, d, h, mi) = (num(0, 4)? as i32, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 {
        return None;
    }
    // After the minutes: optional `:ss[.frac]`, then optional `Z` or `+hh:mm`
    let mut rest = &s[16..];
    if let Some(r) = rest.strip_prefix(':') {
        rest = r.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    }
    let sign = match rest.chars().next() {
        Some('+') => 1i64,
        Some('-') => -1,
        _ => return Some((y, mo, d, h, mi)),
    };
    let off = &rest[1..];
    let oh: i64 = off.get(0..2)?.parse().ok()?;
    let om: i64 = off.get(3..5).or_else(|| off.get(2..4))?.parse().ok()?;
    let unix = days_from_civil(y as i64, mo, d) * 86_400 + (h * 3600 + mi * 60) as i64 - sign * (oh * 3600 + om * 60);
    let local = unix + book::tz::offset_secs(zone, unix);
    let (days, rem) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let (ly, lm, ld) = civil_from_days(days);
    Some((ly as i32, lm, ld, (rem / 3600) as u32, ((rem % 3600) / 60) as u32))
}

/// Days from 1970-01-01 to a civil date (Howard Hinnant's algorithm)
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

#[cfg(test)]
mod comment_date_tests {
    use super::*;

    fn at(date: &str, zone: &str) -> Option<(i32, u32, u32, u32, u32)> {
        wall_clock_of(date, zone)
    }

    #[test]
    fn a_comment_date_is_read_as_a_wall_clock() {
        assert_eq!(at("2024-12-17T10:45:00Z", "UTC"), Some((2024, 12, 17, 10, 45)));
        assert_eq!(at("2014-02-18T17:40:26", "UTC"), Some((2014, 2, 18, 17, 40)));
        assert_eq!(at("2015-08-18T01:04:36.833326485", "UTC"), Some((2015, 8, 18, 1, 4)));
        assert_eq!(at("2024-12-17T10:45:00+09:00", "UTC"), Some((2024, 12, 17, 1, 45)));
        assert_eq!(at("2024-12-17T10:45:00-05:00", "Asia/Tokyo"), Some((2024, 12, 18, 0, 45)));
        assert_eq!(at("", "UTC"), None);
        assert_eq!(at("yesterday", "UTC"), None);
        assert_eq!(at("2024-13-17T10:45:00", "UTC"), None);
        let c = Comment { date: Some("2024-12-17T10:45:00Z".into()), ..Default::default() };
        assert_eq!(c.wall_clock(), Some((2024, 12, 17, 10, 45)));
        assert_eq!(Comment::default().wall_clock(), None);
    }
}

/// `raw_adoc` of the paragraph of a table's title; the paragraph is never in `Document::blocks`
/// and never written, so the text can not meet a real line of AsciiDoc
const TABLE_TITLE_MARK: &str = "\u{1}table-title";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paragraph {
    pub runs: Vec<Run>,
    /// 段落の役割(見出し・目次の行)。既定は本文
    /// **Bytes of the document's text that are not in the runs**, in the copy that is laid out: a
    /// task item is drawn with `☐ ` in place of the longer `* [ ] `. The layout adds them to the
    /// places after the mark, so that the caret and the selection stand where the text is
    pub hidden_head: usize,
    pub style: ParaStyle,
    /// 原文の `w:pStyle w:val`(そのまま)。役割を知らないスタイル名も
    /// **保存で消さない**ためにここが運ぶ(2026-08-12 発注者確定)。
    /// None はスタイル指定なし(このアプリで作った段落は役割から書く)
    pub style_id: Option<String>,
    /// この段落に付いたコメント
    pub comments: Vec<Comment>,
    /// **This paragraph is the result of a table of contents field**
    /// (`TOC`, ECMA-376 17.16.5.68). Word works the field out again every
    /// time it prints and draws the runs it has just built, so the
    /// character style the stored runs name does not reach the page: the
    /// entries of the business plan e22e6b47 name `w:rStyle w:val="Hyperlink"`
    /// (13pt) and Word draws them at the `TOC1` and `TOC2` sizes
    /// (2026-09-22). The flag is not written back; the runs keep their own
    /// `w:rStyle`
    pub toc: bool,
    /// **The paragraph takes its style's numbering away** (`w:numPr/w:numId
    /// w:val="0"`, ECMA-376 17.9.19). 0 names no numbering definition; it
    /// removes the numbering the style would give, and with it the indent
    /// that numbering brings. The balance sheet of the business plan
    /// e22e6b47 writes it on "Cash" inside `TipTextBullet` paragraphs, and
    /// Word draws that one line without the bullet and without the hanging
    /// indent (2026-09-23)
    pub list_off: bool,
    /// **The bookmark marks that sit in this paragraph** (`w:bookmarkStart` and
    /// `w:bookmarkEnd`, ECMA-376 17.13.6), each at its byte offset in the
    /// text, so a bookmark may begin and end anywhere, in another paragraph
    /// too. See [`BookmarkMark`]
    pub bookmarks: Vec<BookmarkMark>,
    /// **The tracked changes of this paragraph** that are not in its runs:
    /// deleted text, the state of the paragraph mark, changes of properties
    /// ([`crate::revision`])
    pub rev: crate::revision::ParaRev,
    /// **The field marks that sit in this paragraph** (ECMA-376 17.16.18,
    /// 17.16.19), each at its byte offset in the text. The result of a field
    /// is ordinary runs; the marks hold the instruction and where the field
    /// begins and ends, which may be in another paragraph. See [`FieldMark`]
    pub fields: Vec<crate::field::FieldMark>,
    /// 読めなかった要素(画像など)の原文。**理解はしないが、捨てない。**
    /// 保存でそのまま返す
    pub anchors: Vec<String>,
    /// Byte offset in the paragraph text of a floating drawing in `anchors` (keyed by its
    /// XML); only drawings that stand after the first character are listed
    pub anchor_offs: std::collections::HashMap<String, usize>,
    /// **この段落で終わる節**(`w:pPr` の中の `w:sectPr`)。
    /// 途中の節の区切りはここに載り、**最後の節は `Document::sect_raw`** が持つ
    /// (docx はそう書き分ける)
    pub sect: Option<SectionBreak>,
    /// 表示できる画像(anchors のうち、絵の実体と大きさが分かったもの)。
    /// 保存には使わない — 保存は anchors の原文が担う
    pub images: Vec<InlineImage>,
    /// **このアプリで挿した**画像。保存でこちらが部品(media・rels)ごと書き出す。
    /// 読み込んだ画像(anchors 由来)とは持ち場が違う — 混ぜると保存で二重になる
    pub images_new: Vec<InlineImage>,
    /// Pictures of the file that the user replaced (Replace Image): the relationship id the
    /// drawing in `anchors` names, and the bytes that take its place. A save writes the new
    /// bytes as a part of their own and gives the drawing the new relationship
    pub picture_swaps: Vec<(String, std::sync::Arc<Vec<u8>>)>,
    pub align: Align,
    /// この段落の前で改ページする(docx の w:pageBreakBefore)
    pub page_break_before: bool,
    /// This paragraph starts in the next column (a `w:br w:type="column"` at its head, ECMA-376
    /// 17.3.3.1 and 17.18.3). In a one-column section it starts a new page, as in Word
    pub column_break_before: bool,
    /// **次の段落と同じ頁に置く**(docx の `w:keepNext`、ECMA-376
    /// 17.3.1.15)。見出しのスタイルがよく持ちます。次の段落が頁を
    /// またぐときは、この段落も次の頁へ送ります
    ///
    /// Three-valued: `Some(false)` is a stated `<w:keepNext w:val="0"/>`,
    /// which cancels the style's (ECMA-376 17.7.2); `None` leaves it to the
    /// style
    pub keep_next: Option<bool>,
    /// **All the lines of the paragraph on one page** (`w:keepLines`, ECMA-376
    /// 17.3.1.14). Three-valued like [`keep_next`](Self::keep_next)
    pub keep_lines: Option<bool>,
    /// **Do not add the space between paragraphs of the same style**
    /// (`w:contextualSpacing`, ECMA-376 17.3.1.9). Three-valued: the style
    /// may say it and the paragraph cancel it
    pub contextual_spacing: Option<bool>,
    /// **The size and the face of the paragraph mark** of a paragraph that has text (an odt's
    /// `loext:marker-style-name`, over the paragraph style's own text properties; a docx's
    /// `w:pPr/w:rPr`). A file that LibreOffice made from a Word file lets the mark give the
    /// height of the last line, so a paragraph whose mark is larger than its text is taller. A
    /// paragraph with no text keeps its mark in its one empty run instead. Only the size and
    /// the face are held; `None` for a paragraph whose mark is not told
    pub mark: Option<Box<Run>>,
    /// The Western face of a paragraph of an odt that has no text and whose mark is held in the
    /// East Asian one. LibreOffice does not format such a paragraph when nothing in it asks for
    /// it, and gives it the height of the Western face (`odf_unformatted` in the layout)
    pub odf_empty_face: Option<String>,
    /// The Western face and the size (pt) of the last span of a paragraph of an odt that has no
    /// text but an empty `text:span` with a style. LibreOffice does not format such a paragraph
    /// however it is aligned, and gives it the height of these (26.8.3.1, 2026-12-26)
    pub odf_empty_span: Option<(Option<String>, f32)>,
    /// **How the list mark of an odt's paragraph looks**, for its Western and its East Asian
    /// characters. LibreOffice takes the look from the paragraph's mark and style, not from the
    /// first text of the paragraph. Only the copy that is laid out has it (the composition of the
    /// styles puts it there); it is never written
    pub odf_label: Option<Box<[Run; 2]>>,
    /// The last paragraph of a table cell of an odt that comes right after a section or an index in
    /// the cell. With no text it takes no room, as the one after a nested table
    /// ([`Document::odf_collapses_cell_ends`])
    pub odf_after_section: bool,
    /// **1 行だけを頁の境に残さない**(docx の `w:widowControl`、
    /// ECMA-376 17.3.1.44)。Word の既定は入で、`<w:widowControl w:val="0"/>`
    /// と書いたときだけ切れます。`None` は「言っていない」で、入と同じです
    pub widow_control: Option<bool>,
    /// **The paragraph has a `w:ind` of its own**, which tells "0" from "not stated". Which of the
    /// three indents it leaves to the style is in [`IndChars::unsaid`]; see [`Paragraph::ind_open`]
    pub indent_explicit: bool,
    /// **An odt paragraph states its tab stops itself** (`tab_stops` then holds the whole list,
    /// an empty one included, and the styles' tab stops are not put under it). `tab_stops` of a
    /// paragraph that does not state them is filled from its styles when the page is composed
    pub tabs_explicit: bool,
    /// The tab stops the paragraph removes from the ones its style gives (`w:tab w:val="clear"`,
    /// ECMA-376 17.3.1.37), as positions in twips
    pub tab_clears: Vec<i32>,
    /// The `w:framePr` of a paragraph that stands in a frame (not a drop cap, which `dropcap`
    /// holds), as the file wrote it: the model does not lay frames out, and a save returns it
    pub frame_pr: Option<String>,
    /// `w:pPr/w:cnfStyle` (ECMA-376 17.3.1.8) as the file wrote it: the table style's conditional
    /// formatting the paragraph was last laid out with. Written again
    pub cnf_style: Option<String>,
    /// **An odt paragraph states its borders and the space inside them itself** (`border` then
    /// holds all of them, none on every side included). Otherwise the styles' are put under it
    pub border_explicit: bool,
    /// **行グリッドに合わせない**(docx の `w:pPr/w:snapToGrid w:val="0"`)。
    /// 既定(`None`)は合わせる。[`PageSetup::line_pitch_pt`] が 0 なら意味を持たない。
    ///
    /// Three-valued (ECMA-376 17.3.1.32): `Some(true)` is "do not snap",
    /// `Some(false)` is a stated `<w:snapToGrid w:val="1"/>`, which cancels
    /// the style's `Some(true)`
    pub no_grid: Option<bool>,
    /// Space between East Asian text and Latin letters (`w:autoSpaceDE`) and
    /// digits (`w:autoSpaceDN`), ECMA-376 Part 1, 17.3.1.2 and 17.3.1.3.
    /// None: not said here, so the style's, else on
    pub auto_space_de: Option<bool>,
    pub auto_space_dn: Option<bool>,
    /// The rules of East Asian line breaking and the direction of the
    /// paragraph (`w:kinsoku`, `w:wordWrap`, `w:overflowPunct`,
    /// `w:topLinePunct`, `w:bidi`); see [`ParaFlags`]
    pub flags: ParaFlags,
    pub list: ListKind,
    /// **文書が決めている箇条書きの印**(docx の `numbering.xml` の
    /// `w:lvlText`)。`○` や `(%1)` のような書き方で、`%1` はその段の番号に
    /// 置き替わります。
    ///
    /// `None` なら段の深さから作ります([`Paragraph::marker`])。前は常に
    /// そちらで、内閣府の調査票が9か所で使っている `○` が行頭文字で出て
    /// いました(2026-08-31)。
    /// **段落番号の形**(docx の `w:numFmt`、ECMA-376 17.18.59)。
    /// `None` は算用数字です
    pub list_fmt: Option<ListNumFmt>,
    pub list_text: Option<String>,
    /// **どの箇条書きの一員か**(docx の `w:numId`)。同じ番号の段落は、
    /// 間に普通の段落を挟んでも番号が続きます(Word の約束。「1. 2. 3.」の
    /// 間に説明の段落を置く手順書の形)。`None` は AsciiDoc から来た段落で、
    /// 今までどおり、普通の段落を挟むと数え直します(2026-09-08)。
    pub list_id: Option<u32>,
    /// **The level the file states** (`w:numPr/w:ilvl`, ECMA-376 17.9.3) and
    /// the [`indent`](Self::indent) step the paragraph had when it was read.
    /// `indent` is the level as well as the indent (it is the larger of the
    /// two when a file is read), so writing it back as the level moved a
    /// paragraph with a deep indent to a wrong level. Saving writes `level`
    /// while `indent` is still what it was, else the new `indent`
    pub list_level: Option<ListLevel>,
    /// **No tab between the mark and the text** (docx `w:lvl/w:suff` set to
    /// `space` or `nothing`, ECMA-376 17.9.28).
    ///
    /// Leaving `w:suff` out means `tab`, and Word then sends the text on to
    /// the level's tab stop, which sits where `w:ind w:left` does. The 337
    /// levels of the corpus and the templates that say `space` or `nothing`
    /// keep the text right behind the mark (2026-09-21).
    pub list_no_tab: bool,
    /// **The colour of the list mark** (docx `w:lvl/w:rPr/w:color`,
    /// ECMA-376 17.3.2.6), when the level paints it differently from the
    /// text. Word's booklet template 22568a97 puts its bullets in `63A537`
    /// and leaves the text black (2026-09-21).
    pub list_color: Option<String>,
    /// **The size of the list mark** (docx `w:lvl/w:rPr/w:sz`, ECMA-376
    /// 17.9.6 and 17.3.2.38, in pt), when the level gives one. Word's event
    /// brochure draws its pink bullets at 20pt beside 12pt text (2026-10-16)
    pub list_size_pt: Option<f32>,
    /// **The least space between the mark and the text** (pt), which an odt list level in the old
    /// mode gives (`text:min-label-distance`). The text starts after the mark at the larger of
    /// the hanging indent (`text:min-label-width`) and the width of the mark plus this space, as
    /// LibreOffice sets it. 0 for a docx, where the text goes to the tab stop whatever the mark's width
    pub list_gap_pt: f32,
    /// **The face of the list mark** when the level gives its own (an odt's
    /// `style:text-properties style:font-name` of the list level: a bullet of a symbol face), and
    /// whether the mark is bold. The mark takes them instead of the text's
    pub list_font: Option<String>,
    pub list_bold: bool,
    /// **The alignment of the list mark** (`w:lvlJc`, ECMA-376 17.9.7; `fo:text-align` of an odt's
    /// list level): the share of its width that stands before the place of the mark, 0 for left,
    /// 0.5 for center, 1 for right
    pub list_jc: f32,
    /// **The heading takes its number from the outline numbering of the document**
    /// ([`Document::outline_num`]): an odt heading outside a list whose style does not say it has
    /// no list style (`style:list-style-name=""`)
    pub outline_num: bool,
    /// 左のインデント段数。1段 = 全角2文字ぶん(日本の書類の慣習)。
    ///
    /// **段数なので、1文字や3文字は表せません。** 箇条書きの深さでもあり
    /// (adoc の `*` の数・HTML の入れ子)、刻みは変えられません。docx から
    /// 読んだ細かい値は [`left_twips`](Self::left_twips) が持ちます
    pub indent: u8,
    /// 左のインデント(twip)。docx の `w:ind w:left` をそのまま持ちます。
    ///
    /// **段数では足りないので足しました**(2026-08-30)。内閣府の告知書で、
    /// 1文字(210 twip)の字下げが2文字に、3文字が4文字になっていました。
    /// 段数は 420 twip きざみに丸めるためです。
    ///
    /// 0 は「指定なし」で、そのときは `indent` の段数を使います。
    pub left_twips: i32,
    /// **右のインデント**(docx の `w:ind w:right`。twip)。行長をこの分だけ縮める
    /// (2026-09-09、福岡県の様式で右寄せの行が 21pt ずれていた)
    pub right_twips: i32,
    /// **タブの止まる位置**(docx の `w:pPr/w:tabs`。twip、左からの距離)。
    ///
    /// 行にタブ(`\t`)が来たら、この一覧の中でいまの位置より右にある
    /// いちばん近い所まで送ります。どれも越えていれば、既定の刻み
    /// ([`crate::TAB_TWIPS`])で送ります。
    ///
    /// 読まないとタブが1文字ぶんにしかならず、内閣府の調査票では
    /// 氏名欄の下線が 78.6pt ぶん縮んでいました(2026-09-01)。
    pub tab_stops: Vec<TabStop>,
    /// **寄せを言ったかどうか。** docx は `w:jc` が無ければ「言わない」で、
    /// スタイルから受け継ぎます。`align` の既定は左なので、言わない場合と
    /// 「左と言った」場合が見分けられません。ここで見分けます(2026-09-01)。
    pub align_explicit: bool,
    /// **1行目の字下げの、文字数での指定**(docx の `w:firstLineChars` /
    /// `w:hangingChars`。100 = 1文字)。日本語の Word はこちらでよく書きます。
    ///
    /// `first_line_twips` は Word がその段落の字の大きさで解いた値です。
    /// 字の大きさが 12pt なら 100文字ぶんは 240twip、10.5pt なら 210twip に
    /// なるので、**組むときは文字数から解き直します**(2026-09-01)。
    /// python-docx は twip の方を返すので、読む口はそちらを渡します。
    pub first_line_chars: Option<f32>,
    /// 1行目の字下げ(twip。正= w:firstLine、負= w:hanging のぶら下げ)。
    /// **原文の値をそのまま持って往復する** — 段落を触っても落とさないための箱で、
    /// 紙面はまだ使わない(組みに効かせるのは K4 の均等割付と同じ回で)
    pub first_line_twips: i32,
    /// 行間の倍率。1.0 が既定。`line_pt` が入っているときは見ません
    pub line_spacing: f32,
    /// **The paragraph itself states a line spacing as a multiple**
    /// (`w:spacing w:line` with `w:lineRule="auto"`, ECMA-376 17.3.1.33), a
    /// single line (240) included. `line_spacing` is 1.0 for a new paragraph
    /// too, and writing that would cancel the style's spacing, so saving
    /// writes a multiple of 1.0 only for a paragraph that stated it
    pub line_explicit: bool,
    /// **行の高さそのもの(pt)。** docx の `w:lineRule` が `exact` か
    /// `atLeast` のときに入ります。`exact` はこの高さで固定、`atLeast` は
    /// 下限です(`true` が exact)。
    ///
    /// 前は [`crate::LINE_MM`] で割って倍率に直していました。行の高さが
    /// 6.4mm の決め打ちだったので割れましたが、書体から出すようにすると
    /// 割れません(2026-09-01)。
    pub line_pt: Option<(f32, bool)>,
    /// The height `line_pt` was given for a drawing that stands in the line (odt). The file does
    /// not say it, so a save writes `line_pt` only when it is another
    pub line_drawn_pt: Option<f32>,
    /// 段落の**前後の空き**(pt)。docx の `w:spacing` の `w:before` / `w:after`
    /// (twips = pt × 20)。0 は「無指定」。
    ///
    /// **前は読んでも書いてもいなかった**(`w:line` だけ見ていた)ので、
    /// Word の文書を開いて保存すると段落の空きが黙って消えていた
    /// (2026-08-15 に見出しの詰まり方を直すとき見つけた)。
    pub space_before_pt: f32,
    pub space_after_pt: f32,
    /// **前後の空きを Word の「自動」にする**(docx の `w:spacing` の
    /// `w:beforeAutospacing` / `w:afterAutospacing`)。HTML から貼った文書や
    /// 古い様式のスタイルが持ちます。立っていると `w:before` / `w:after` の
    /// 値は使われず、Word は本文では 14pt(設定
    /// `doNotUseHTMLParagraphAutoSpacing` なら 5pt)、表のセルの最初の段落の
    /// 前と最後の段落の後、文書の先頭の段落の前は 0 にします。読まないと
    /// 表の行が前後 5pt ずつ高くなりました(省力化の事業計画書。2026-09-09)。
    /// [`crate::theme::compose`] が解いて `space_before_pt` などに入れ、
    /// 解いた後は旗を下ろします。三択です — 段落が `="0"` と書いて切る
    /// (`Some(false)`)のと、書かずにスタイルから受け継ぐ(`None`)のは別です
    pub auto_before: Option<bool>,
    pub auto_after: Option<bool>,
    /// **段落が前(後)の空きを自分で書いた**(docx の `w:spacing` に
    /// `w:before` / `w:after` がある)。`space_before_pt` は 0 を「無指定」と
    /// 見るので、段落が `w:before="0"` と書いてスタイルの 5pt を打ち消して
    /// いるのを見分けられませんでした。省力化の事業計画書は表の中の注が
    /// 全部これで、1段落に 10pt ずつ余計に入って 9 頁が 29 頁になりました
    /// (2026-09-09)
    pub before_explicit: bool,
    pub after_explicit: bool,
    /// **セルの中の表**(docx の入れ子の表。2026-09-09)。
    ///
    /// 模型のセルは段落の列しか持たないので、入れ子の表は「表を1つ持つ
    /// 段落」としてセルの段落の列に置きます。この段落の `runs` は空です。
    /// 官公庁の様式は 1 列の表を枠にして中に表を置く物が多く(コーパス
    /// 288 枚のうち 80 枚以上)、前は中の表のセルを段落として縦に並べていた
    /// ので、35 列のスケジュール表が 20 頁になっていました(省力化の
    /// 事業計画書。Word は 1 頁)。組む所([`crate::layout`])が中の表を
    /// セルの幅で組んで、その高さをセルの高さに足します
    pub nested: Option<Box<Table>>,
    /// The content controls (`w:sdt`) that open before this paragraph and hold whole paragraphs,
    /// outermost first, as the file wrote them, and how many of them end after it. The first and
    /// the last paragraph of a control carry them. A save writes only the ends that have an open
    pub sdt_open: Vec<std::sync::Arc<SdtRaw>>,
    pub sdt_close: u32,
    /// The character-unit indents the file wrote on `w:ind` (see [`IndChars`])
    pub ind_chars: Option<Box<IndChars>>,
    /// 段落の背景色 `RRGGBB`(docx の w:shd)。見出しの背景色に使われる
    pub shade: Option<String>,
    /// 段落を枠で囲む(docx の w:pBdr)。囲みの注意書きに使われる。
    /// **どの辺かは [`Paragraph::border`] が持ちます** — こちらは
    /// 「囲みが付いているか」の1つの札で、画面の切り替えが使います
    pub boxed: bool,
    /// **段落の罫線の、どの辺を引くか**(docx の `w:pBdr` の子)。
    ///
    /// 記入欄の下線はこれです。内閣府の調査票の「記入日」以下の6行は
    /// `w:bottom` と `w:between` を持っていて、紙では欄の下に線が出ます。
    /// 前は4辺の区別が無く、紙にも出していませんでした(2026-09-01 発注者)。
    pub border: ParaBorder,
    /// ドロップキャップ(頭の1字を大きく)。docx では w:framePr の
    /// 「枠の段落+本文の段落」に割れるが、モデルでは1つの段落で持つ
    pub dropcap: bool,
    /// What an odt's `style:drop-cap` says (ODF 1.3). With it the capital stands over
    /// that many lines and the text beside it is narrowed for those lines only; without it
    /// (a docx) the capital is two lines high and the whole paragraph is narrowed
    pub dropcap_odf: Option<DropCapOdf>,
    /// **AsciiDoc の原文のまま持ち越す行。**
    ///
    /// 本家にあってうちが扱わない書き方(註記・コードブロック・取り込みなど)は、
    /// 意味は分からなくても**字はそのまま返します**。ここに原文を持ち、
    /// [`crate::adoc::write`] がそのまま書き戻します。これが無いと、
    /// 開いて保存しただけで人の書いた AsciiDoc が壊れます
    /// (2026-08-18。`----` の塊に空行が入っていました)。
    /// docx の [`Paragraph::anchors`] と同じ「理解はしないが捨てない」
    pub raw_adoc: Option<String>,
    /// The bytes of this paragraph as the docx had them, while the model is still what they
    /// made ([`crate::verbatim`]); a save writes them again
    pub src: Option<crate::verbatim::SrcXml>,
}

impl Paragraph {
    /// Takes off what the paragraph states itself about its format, so that its style and the
    /// document's defaults rule again (Euro-Office's `Paragraph.Clear_Formatting`, which a
    /// paragraph style also does): alignment, indents, spacing, line spacing, tab stops, borders,
    /// shading, keep and page-break flags, widow control and the list. The text, the runs and
    /// everything that belongs to a place (bookmarks, fields, comments, pictures, the section)
    /// stay. The style itself is not touched
    pub fn reset_direct_format(&mut self) {
        let d = Paragraph::default();
        self.align = d.align;
        self.align_explicit = false;
        self.page_break_before = false;
        self.column_break_before = false;
        self.keep_next = None;
        self.keep_lines = None;
        self.contextual_spacing = None;
        self.widow_control = None;
        self.indent_explicit = false;
        self.tabs_explicit = false;
        self.tab_stops = Vec::new();
        self.tab_clears = Vec::new();
        self.border_explicit = false;
        self.border = d.border;
        self.boxed = false;
        self.shade = None;
        self.list = ListKind::None;
        self.list_fmt = None;
        self.list_text = None;
        self.list_id = None;
        self.list_level = None;
        self.list_no_tab = false;
        self.list_color = None;
        self.list_size_pt = None;
        self.list_gap_pt = 0.0;
        self.list_font = None;
        self.list_bold = false;
        self.list_jc = 0.0;
        self.list_off = false;
        self.indent = 0;
        self.left_twips = 0;
        self.right_twips = 0;
        self.first_line_chars = None;
        self.first_line_twips = 0;
        self.ind_chars = None;
        self.line_spacing = d.line_spacing;
        self.line_explicit = false;
        self.line_pt = None;
        self.space_before_pt = 0.0;
        self.space_after_pt = 0.0;
        self.auto_before = None;
        self.auto_after = None;
        self.before_explicit = false;
        self.after_explicit = false;
    }

    /// The paragraph the layout draws above a titled table: the style of a block title
    /// (`ブロックの題`), kept with the table's first row. It lives in `Table::title_para` only
    pub fn for_table_title(text: &str) -> Paragraph {
        Paragraph {
            runs: vec![Run { text: text.to_string(), size_pt: None, font: None, fmt: CharFormat::default() }],
            style_id: Some("ブロックの題".to_string()),
            line_spacing: 1.0,
            keep_next: Some(true),
            raw_adoc: Some(TABLE_TITLE_MARK.to_string()),
            ..Default::default()
        }
    }

    /// Whether this is the paragraph of a table's title ([`Paragraph::for_table_title`]):
    /// part of the table, not of the text (no byte offset, no caret)
    pub fn is_table_title(&self) -> bool {
        self.raw_adoc.as_deref() == Some(TABLE_TITLE_MARK)
    }

    /// Whether the lines snap to the document grid (ECMA-376 17.3.1.32): yes
    /// unless the paragraph, its style or the default turns it off
    pub fn snaps_to_grid(&self) -> bool {
        self.no_grid != Some(true)
    }

    /// 行間の倍率。0 や負が入っていても壊れない値を返す。
    pub fn spacing(&self) -> f32 {
        if self.line_spacing <= 0.0 { 1.0 } else { self.line_spacing.clamp(0.06, 132.0) }
    }

    /// The left (0), the right (1) and the first line (2) indent in twips, as the paragraph has them
    fn ind_now(&self) -> [i32; 3] {
        [self.left_twips, self.right_twips, self.first_line_twips]
    }

    /// Whether the paragraph leaves the left (0), the right (1) or the first line (2) indent to its
    /// style: it states none of the three, or others of them only
    pub fn ind_open(&self, side: usize) -> bool {
        if self.ind_now()[side] != 0 || side == 2 && self.first_line_chars.is_some() {
            return false;
        }
        !self.indent_explicit || self.ind_chars.as_deref().is_some_and(|c| c.unsaid[side] && c.at[side] == 0)
    }

    /// The indents of `sides` (0 left, 1 right, 2 first line) are set by hand: they are what the
    /// paragraph has now, also when that is 0. The others stay with the style when they were
    pub fn state_indent(&mut self, sides: &[usize]) {
        if !self.indent_explicit {
            self.indent_explicit = true;
            let mut c = IndChars { unsaid: [true; 3], ..Default::default() };
            c.at = self.ind_now();
            self.ind_chars = Some(Box::new(c));
        }
        if let Some(c) = &mut self.ind_chars {
            for s in sides {
                c.unsaid[*s] = false;
            }
        }
    }

    /// The level of a list item, from 0: the one the file states while the indent is what it was
    /// when it was read
    pub fn level(&self) -> usize {
        match self.list_level {
            Some(l) if l.indent_at_read == self.indent => l.level.min(8) as usize,
            _ => self.indent.min(8) as usize,
        }
    }

    /// 箇条書きの頭に付く印。組版のときに本文の前へ置く。
    /// **レベル(インデント)で印が変わる**(Word の複数レベルのリストの慣習)。
    pub fn marker(&self, nth: usize) -> Option<String> {
        self.marker_of(nth, &[])
    }

    /// [`marker`](Self::marker) when the levels have the numbers `counters`, the last of them the
    /// one of this paragraph
    pub fn marker_at(&self, counters: &[usize]) -> Option<String> {
        self.marker_of(counters.last().copied().unwrap_or(1).max(1) - 1, counters)
    }

    fn marker_of(&self, nth: usize, counters: &[usize]) -> Option<String> {
        // **文書が印を決めているなら、それを使います**(2026-08-31)。
        // `%1`〜`%9` はその段の番号です(docx の `w:lvlText` の書き方)
        if let Some(t) = self.list_text.as_deref() {
            // (an empty mark is a level that shows none)
            if self.list == ListKind::None || t.is_empty() {
                return None;
            }
            // A mark with the numbers of several levels: the deepest is the one of this paragraph.
            // The format of the levels above is not known here
            let own = t.as_bytes().windows(2).filter(|w| w[0] == b'%' && w[1].is_ascii_digit()).map(|w| (w[1] - b'0') as u32).max();
            let mut out = String::with_capacity(t.len() + 2);
            let mut glyph = t.chars().peekable();
            while let Some(c) = glyph.next() {
                match (c, glyph.peek().and_then(|d| d.to_digit(10))) {
                    ('%', Some(d)) => {
                        glyph.next();
                        if Some(d) != own && counters.len() > d as usize {
                            out.push_str(&counters[(d as usize).max(1) - 1].max(1).to_string());
                            continue;
                        }
                        // **番号の形は `w:numFmt` が決めます**(ECMA-376
                        // 17.18.59)。Word の事業計画の型紙 e22e6b47 は目次を
                        // `upperRoman` で数え、I. II. III. と出します
                        out.push_str(&self.list_fmt.unwrap_or_default().text_of(nth + 1));
                    }
                    _ => out.push(c),
                }
            }
            // 数字で終わる印は、本文とくっつかないように空白を1つ足します
            if out.ends_with(|c: char| c.is_ascii_digit()) {
                out.push(' ');
            }
            return Some(out);
        }
        match self.list {
            ListKind::None => None,
            ListKind::Bullet => Some(
                match self.indent % 3 {
                    0 => "・",
                    1 => "○",
                    _ => "■",
                }
                .into(),
            ),
            // **日本の事務の様式の並び**(2026-08-25)。
            // 「1 →(1)→ ア →(ア)」が役所の文書の決まりで、Word の
            // 日本語の既定もこの順です。前は3段目が `1)` でした
            ListKind::Number => Some(match self.indent {
                0 => format!("{}. ", nth + 1),
                1 => format!("({}) ", nth + 1),
                2 => format!("{} ", katakana(nth)),
                3 => format!("({}) ", katakana(nth)),
                _ => format!("{}) ", nth + 1),
            }),
        }
    }
}

/// **Paragraph flags that the file states or leaves to the style**: the rules
/// of East Asian line breaking and the direction of the paragraph. `None` is
/// "not stated here", so the style and the document default decide (ECMA-376
/// 17.7.2); `Some(false)` is an explicit off, which cancels them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParaFlags {
    /// `w:kinsoku` (17.3.1.16): apply the rules for the characters that may
    /// not begin or end a line. On when nothing says otherwise
    pub kinsoku: Option<bool>,
    /// `w:wordWrap` (17.3.1.45): `true` breaks a word only between words (the
    /// default); `false` ("off") lets a line break between any two characters
    pub word_wrap: Option<bool>,
    /// `w:overflowPunct` (17.3.1.21): punctuation may stand one character
    /// beyond the line's end. On when nothing says otherwise
    pub overflow_punct: Option<bool>,
    /// `w:topLinePunct` (17.3.1.43): compress punctuation at the start of a
    /// line. Off when nothing says otherwise. The standard gives no amount,
    /// so the layout does not act on it
    pub top_line_punct: Option<bool>,
    /// `w:bidi` (17.3.1.6): the paragraph runs from right to left
    pub bidi: Option<bool>,
    /// `w:textDirection` of the paragraph (17.3.1.41): the flow of its lines.
    /// Held and written back; the layout does not act on it
    pub text_dir: Option<TextDir>,
    /// `w:adjustRightInd` (17.3.1.1): adjust the right indent to the document grid. Held and
    /// written back; the layout does not act on it
    pub adjust_right_ind: Option<bool>,
    /// `w:suppressAutoHyphens` (17.3.1.34) and `w:suppressLineNumbers` (17.3.1.19). Held and
    /// written back
    pub suppress_hyphens: Option<bool>,
    pub suppress_line_numbers: Option<bool>,
    /// `w:textAlignment` (17.3.1.39): where the characters of a line sit vertically when they differ
    /// in size. Held and written back
    pub text_align: Option<TextAlign>,
    /// The paragraph was read from a file, and `w:outlineLvl` (17.3.1.20) stood in its own
    /// `w:pPr`. A heading read from a file without it gets the level from its style, and the
    /// save writes none (what the paragraph says is what comes back)
    pub from_file: bool,
    pub outline_own: bool,
}

/// The values of `w:textAlignment` (17.18.91)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Top,
    Center,
    Baseline,
    Bottom,
    Auto,
}

impl TextAlign {
    pub fn from_docx(v: &str) -> Option<TextAlign> {
        Some(match v {
            "top" => TextAlign::Top,
            "center" => TextAlign::Center,
            "baseline" => TextAlign::Baseline,
            "bottom" => TextAlign::Bottom,
            "auto" => TextAlign::Auto,
            _ => return None,
        })
    }

    pub fn as_docx(self) -> &'static str {
        match self {
            TextAlign::Top => "top",
            TextAlign::Center => "center",
            TextAlign::Baseline => "baseline",
            TextAlign::Bottom => "bottom",
            TextAlign::Auto => "auto",
        }
    }
}

impl ParaFlags {
    /// What this paragraph states, and for the rest what `under` (the style,
    /// then the document default) says
    pub fn or(self, under: ParaFlags) -> ParaFlags {
        ParaFlags {
            kinsoku: self.kinsoku.or(under.kinsoku),
            word_wrap: self.word_wrap.or(under.word_wrap),
            overflow_punct: self.overflow_punct.or(under.overflow_punct),
            top_line_punct: self.top_line_punct.or(under.top_line_punct),
            bidi: self.bidi.or(under.bidi),
            text_dir: self.text_dir.or(under.text_dir),
            adjust_right_ind: self.adjust_right_ind.or(under.adjust_right_ind),
            suppress_hyphens: self.suppress_hyphens.or(under.suppress_hyphens),
            suppress_line_numbers: self.suppress_line_numbers.or(under.suppress_line_numbers),
            text_align: self.text_align.or(under.text_align),
            from_file: self.from_file,
            outline_own: self.outline_own,
        }
    }

    /// Whether the rules for characters that may not begin or end a line apply
    pub fn kinsoku_on(&self) -> bool {
        self.kinsoku.unwrap_or(true)
    }

    /// Whether a line may break inside a word of Latin letters
    pub fn break_in_word(&self) -> bool {
        self.word_wrap == Some(false)
    }

    /// Whether punctuation may stand beyond the end of the line
    pub fn overflow_on(&self) -> bool {
        self.overflow_punct.unwrap_or(true)
    }
}

/// **A run fitted to a width** (`w:fitText`, ECMA-376 17.3.2.14): the width
/// the run takes whatever its text, in twips, and the id that joins runs that
/// were split by their formatting and fit into one width together
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FitText {
    pub width_twips: i32,
    pub id: Option<i64>,
}

/// **East Asian typography of a run** (`w:eastAsianLayout`, ECMA-376
/// 17.3.2.10): two lines in one (`combine`, with the brackets round them),
/// and horizontal text in vertical text (`vert`, `vert_compress`). `None` is
/// "not stated". The standard gives no sizes for the two lines, so the layout
/// does not act on it
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EastAsianLayout {
    pub id: Option<i64>,
    pub combine: Option<bool>,
    /// ST_CombineBrackets (17.18.8): `none`, `round`, `square`, `angle`, `curly`
    pub combine_brackets: Option<String>,
    pub vert: Option<bool>,
    pub vert_compress: Option<bool>,
}

/// The list level a paragraph states (`w:ilvl`) with the indent step it had when
/// it was read; see [`Paragraph::list_level`]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListLevel {
    pub level: u8,
    pub indent_at_read: u8,
}

/// **浮かぶ表の横の位置**(docx の `w:tblpPr` の `w:tblpXSpec` か `w:tblpX`)。
/// 余白の左端からの mm、または左・中央・右
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FloatX {
    Left,
    Center,
    Right,
    /// 余白の左端から(mm)
    At(f32),
}

/// **The position of a floating table** as the file states it: the attributes
/// of `w:tblpPr` (ECMA-376 17.4.57) and `w:tblOverlap` (17.4.56). Lengths are
/// in twips; the anchors and alignments are the values of the schema
/// (ST_VAnchor and ST_HAnchor: `text`, `margin`, `page`; ST_XAlign: `left`,
/// `center`, `right`, `inside`, `outside`; ST_YAlign: `inline`, `top`,
/// `center`, `bottom`, `inside`, `outside`), and `None` is "not stated".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FloatPos {
    pub left_from_text: Option<i32>,
    pub right_from_text: Option<i32>,
    pub top_from_text: Option<i32>,
    pub bottom_from_text: Option<i32>,
    pub vert_anchor: Option<String>,
    pub horz_anchor: Option<String>,
    pub x_spec: Option<String>,
    pub x: Option<i32>,
    pub y_spec: Option<String>,
    pub y: Option<i32>,
    /// `w:tblOverlap w:val="never"`: other floating tables may not overlap it
    pub no_overlap: bool,
}

/// **How a width is stated** (`w:type` of CT_TblWidth, ECMA-376 17.4.87 and
/// 17.18.90 ST_TblWidth): `auto`, twips (`dxa`), fiftieths of a percent
/// (`pct`) or `nil`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidthKind {
    Auto,
    Dxa,
    Pct,
    Nil,
}

/// **A width as the file states it** (`w:tblW` 17.4.63, `w:wBefore` 17.4.86,
/// `w:wAfter` 17.4.85): the unit and the number, unchanged. `w` is in the
/// unit `kind` names (twips for `Dxa`, fiftieths of a percent for `Pct`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatedWidth {
    pub kind: WidthKind,
    pub w: i32,
}

impl StatedWidth {
    /// Read the attributes `w:type` and `w:w`. A missing `w:type` is `dxa`
    /// (17.4.87: the default of ST_TblWidth)
    pub fn from_docx(kind: Option<&str>, w: Option<&str>) -> StatedWidth {
        let kind = match kind {
            Some("auto") => WidthKind::Auto,
            Some("pct") => WidthKind::Pct,
            Some("nil") => WidthKind::Nil,
            _ => WidthKind::Dxa,
        };
        // A percentage may be written with a percent sign ("50%"), and a width with a
        // unit ("2.5cm", "1in", "12pt"; ST_MeasurementOrPercent, 22.9.2.9 and
        // ST_UniversalMeasure, 22.9.2.15), as Strict files do; the number is
        // twips (fiftieths of a percent for `pct`)
        let w = w.and_then(|v| {
            let v = v.trim();
            if let Some(p) = v.strip_suffix('%') {
                return p.parse::<f32>().ok().map(|x| (x * 50.0).round() as i32);
            }
            for (unit, twips) in [("mm", 1440.0 / 25.4), ("cm", 1440.0 / 2.54), ("in", 1440.0),
                                  ("pt", 20.0), ("pc", 240.0), ("pi", 240.0)] {
                if let Some(n) = v.strip_suffix(unit) {
                    return n.parse::<f32>().ok().map(|x| (x * twips).round() as i32);
                }
            }
            v.parse::<f32>().ok().map(|x| x.round() as i32)
        });
        StatedWidth { kind, w: w.unwrap_or(0) }
    }

    /// `w:type` as written
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            WidthKind::Auto => "auto",
            WidthKind::Dxa => "dxa",
            WidthKind::Pct => "pct",
            WidthKind::Nil => "nil",
        }
    }
}

/// **The direction of the text in a table cell** (`w:textDirection`,
/// ECMA-376 17.4.72; the values are ST_TextDirection, 17.18.93). The names
/// are those of Transitional, which Word writes. Part 4 (14.11.7) says
/// `tbRl` is `rl`, `btLr` is `lr`, `lrTb` is `tb`, `tbRlV` is `rlV`,
/// `lrTbV` is `tbV` and `tbLrV` is `lrV` of Strict, and the reader takes both
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextDir {
    LrTb,
    TbRl,
    BtLr,
    LrTbV,
    TbRlV,
    TbLrV,
}

impl TextDir {
    pub fn from_docx(v: &str) -> Option<TextDir> {
        Some(match v {
            "lrTb" | "tb" => TextDir::LrTb,
            "tbRl" | "rl" => TextDir::TbRl,
            "btLr" | "lr" => TextDir::BtLr,
            "lrTbV" | "tbV" => TextDir::LrTbV,
            "tbRlV" | "rlV" => TextDir::TbRlV,
            "tbLrV" | "lrV" => TextDir::TbLrV,
            _ => return None,
        })
    }

    pub fn as_docx(self) -> &'static str {
        match self {
            TextDir::LrTb => "lrTb",
            TextDir::TbRl => "tbRl",
            TextDir::BtLr => "btLr",
            TextDir::LrTbV => "lrTbV",
            TextDir::TbRlV => "tbRlV",
            TextDir::TbLrV => "tbLrV",
        }
    }

    /// Whether the characters run top to bottom in columns from the right,
    /// the way the layout does it for a vertical cell ([`Cellbox::text_dir`]).
    /// Word draws East Asian text upright for both `tbRl` and `tbRlV`
    /// (ECMA-376 17.18.93 differs only for Latin text, which is upright here
    /// too). `btLr` (bottom to top, columns from the left) is not laid out yet
    pub fn runs_vertical(self) -> bool {
        matches!(self, TextDir::TbRl | TextDir::TbRlV)
    }
}

/// **A row's empty grid columns that the file states with `w:gridBefore` or
/// `w:gridAfter`** (ECMA-376 17.4.15 and 17.4.14), with the preferred width
/// `w:wBefore` or `w:wAfter` (17.4.86 and 17.4.85). The layout needs a cell
/// that takes the columns, so the reader puts an empty cell without borders
/// there and marks it with this. Saving writes the marks back into `w:trPr`
/// and leaves the cell out, unless something was typed into it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowPad {
    /// `true` for `w:gridAfter`, `false` for `w:gridBefore`
    pub after: bool,
    pub w: Option<StatedWidth>,
}

/// The values of ST_Border (ECMA-376 17.18.2), in the order of the schema
/// (`wml.xsd`). A [`BorderPen`] holds an index into this list
pub const BORDER_STYLES: &[&str] = &[
    "nil", "none", "single", "thick", "double", "dotted", "dashed", "dotDash", "dotDotDash",
    "triple", "thinThickSmallGap", "thickThinSmallGap", "thinThickThinSmallGap",
    "thinThickMediumGap", "thickThinMediumGap", "thinThickThinMediumGap", "thinThickLargeGap",
    "thickThinLargeGap", "thinThickThinLargeGap", "wave", "doubleWave", "dashSmallGap",
    "dashDotStroked", "threeDEmboss", "threeDEngrave", "outset", "inset", "apples",
    "archedScallops", "babyPacifier", "babyRattle", "balloons3Colors", "balloonsHotAir",
    "basicBlackDashes", "basicBlackDots", "basicBlackSquares", "basicThinLines", "basicWhiteDashes",
    "basicWhiteDots", "basicWhiteSquares", "basicWideInline", "basicWideMidline",
    "basicWideOutline", "bats", "birds", "birdsFlight", "cabins", "cakeSlice", "candyCorn",
    "celticKnotwork", "certificateBanner", "chainLink", "champagneBottle", "checkedBarBlack",
    "checkedBarColor", "checkered", "christmasTree", "circlesLines", "circlesRectangles",
    "classicalWave", "clocks", "compass", "confetti", "confettiGrays", "confettiOutline",
    "confettiStreamers", "confettiWhite", "cornerTriangles", "couponCutoutDashes",
    "couponCutoutDots", "crazyMaze", "creaturesButterfly", "creaturesFish", "creaturesInsects",
    "creaturesLadyBug", "crossStitch", "cup", "decoArch", "decoArchColor", "decoBlocks",
    "diamondsGray", "doubleD", "doubleDiamonds", "earth1", "earth2", "earth3", "eclipsingSquares1",
    "eclipsingSquares2", "eggsBlack", "fans", "film", "firecrackers", "flowersBlockPrint",
    "flowersDaisies", "flowersModern1", "flowersModern2", "flowersPansy", "flowersRedRose",
    "flowersRoses", "flowersTeacup", "flowersTiny", "gems", "gingerbreadMan", "gradient",
    "handmade1", "handmade2", "heartBalloon", "heartGray", "hearts", "heebieJeebies", "holly",
    "houseFunky", "hypnotic", "iceCreamCones", "lightBulb", "lightning1", "lightning2", "mapPins",
    "mapleLeaf", "mapleMuffins", "marquee", "marqueeToothed", "moons", "mosaic", "musicNotes",
    "northwest", "ovals", "packages", "palmsBlack", "palmsColor", "paperClips", "papyrus",
    "partyFavor", "partyGlass", "pencils", "people", "peopleWaving", "peopleHats", "poinsettias",
    "postageStamp", "pumpkin1", "pushPinNote2", "pushPinNote1", "pyramids", "pyramidsAbove",
    "quadrants", "rings", "safari", "sawtooth", "sawtoothGray", "scaredCat", "seattle",
    "shadowedSquares", "sharksTeeth", "shorebirdTracks", "skyrocket", "snowflakeFancy",
    "snowflakes", "sombrero", "southwest", "stars", "starsTop", "stars3d", "starsBlack",
    "starsShadowed", "sun", "swirligig", "tornPaper", "tornPaperBlack", "trees", "triangleParty",
    "triangles", "triangle1", "triangle2", "triangleCircle1", "triangleCircle2", "shapes1",
    "shapes2", "twistedLines1", "twistedLines2", "vine", "waveline", "weavingAngles",
    "weavingBraid", "weavingRibbon", "weavingStrips", "whiteFlowers", "woodwork", "xIllusions",
    "zanyTriangles", "zigZag", "zigZagStitch", "custom",
];

/// The values of ST_ThemeColor (ECMA-376 17.18.97), for `w:themeColor`
pub const THEME_COLORS: &[&str] = &[
    "dark1", "light1", "dark2", "light2", "accent1", "accent2", "accent3", "accent4", "accent5",
    "accent6", "hyperlink", "followedHyperlink", "none", "background1", "text1", "background2",
    "text2",
];

/// The colour of a border as the file states it (`w:color` of CT_Border)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PenColor {
    /// No `w:color`
    Absent,
    /// `w:color="auto"`
    Auto,
    Rgb([u8; 3]),
}

/// **One border line as the file states it** (CT_Border, ECMA-376 17.18.2):
/// the line style, the width in eighths of a point, the space to the text in
/// points and the colour. The layout draws what it knows of it (the number of
/// lines, the width and the colour); this keeps the rest, such as a dotted or
/// dashed line, so that saving writes the pen the file had. The theme colour
/// the file names beside the `w:color` (`w:themeColor`, `w:themeTint`,
/// `w:themeShade`) is kept as well
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorderPen {
    /// Index into [`BORDER_STYLES`]
    pub style: u8,
    pub sz: Option<u16>,
    pub space: Option<u16>,
    pub color: PenColor,
    /// Index into [`THEME_COLORS`] and the tint and the shade (hexadecimal
    /// bytes of ST_UcharHexNumber)
    pub theme: Option<(u8, Option<u8>, Option<u8>)>,
}

/// Added to the kind of a broken line ([`BorderPen::dash`]) of an odt
pub const ODF_DASH: u8 = 16;

impl BorderPen {
    /// The pen of the attributes `w:val`, `w:sz`, `w:space` and `w:color`; `None`
    /// when `w:val` is not a value of ST_Border
    pub fn parse(val: &str, sz: Option<&str>, space: Option<&str>, color: Option<&str>) -> Option<BorderPen> {
        BorderPen::parse_theme(val, sz, space, color, None, None, None)
    }

    /// As [`parse`](Self::parse), with `w:themeColor`, `w:themeTint` and `w:themeShade`
    pub fn parse_theme(val: &str, sz: Option<&str>, space: Option<&str>, color: Option<&str>,
                       theme: Option<&str>, tint: Option<&str>, shade: Option<&str>) -> Option<BorderPen> {
        let style = BORDER_STYLES.iter().position(|v| *v == val)? as u8;
        let num = |v: Option<&str>| v.and_then(|v| v.trim().parse::<f32>().ok()).map(|v| v.round().clamp(0.0, 65535.0) as u16);
        let color = match color {
            None => PenColor::Absent,
            Some("auto") | Some("") => PenColor::Auto,
            Some(c) => hex3(c).map(PenColor::Rgb).unwrap_or(PenColor::Auto),
        };
        let hex = |v: Option<&str>| v.and_then(|v| u8::from_str_radix(v.trim(), 16).ok());
        let theme = theme
            .and_then(|t| THEME_COLORS.iter().position(|v| *v == t))
            .map(|i| (i as u8, hex(tint), hex(shade)));
        Some(BorderPen { style, sz: num(sz), space: num(space), color, theme })
    }

    /// The pen of a plain line (`single`) of `pt` points, with the space `space_pt` to the text
    /// and the colour `rgb` (`None` is `auto`): what Euro-Office's border buttons draw
    pub fn plain(pt: f32, space_pt: f32, rgb: Option<[u8; 3]>) -> BorderPen {
        let style = BORDER_STYLES.iter().position(|v| *v == "single").unwrap_or(2) as u8;
        BorderPen {
            style,
            sz: Some(((pt * 8.0).round() as i64).clamp(2, 96) as u16),
            space: Some(space_pt.round().clamp(0.0, 31.0) as u16),
            color: rgb.map_or(PenColor::Auto, PenColor::Rgb),
            theme: None,
        }
    }

    /// `w:val` as written
    pub fn style_name(&self) -> &'static str {
        BORDER_STYLES.get(self.style as usize).copied().unwrap_or("single")
    }

    /// `nil` and `none`: no line
    pub fn is_none(&self) -> bool {
        matches!(self.style_name(), "nil" | "none")
    }

    /// How many lines the layout draws for the style: `double` two, `triple`
    /// three, the others one
    pub fn lines(&self) -> u8 {
        match self.style_name() {
            "double" => 2,
            "triple" => 3,
            _ => 1,
        }
    }

    /// How the layout breaks the line up: 1 dotted, 2 dashed, 3 dash and dot, 4 dash and two
    /// dots, 5 dashed with small gaps; 0 is a solid line (ECMA-376 17.18.2). While an odt is laid
    /// out, [`ODF_DASH`] is added: LibreOffice's lengths of the dashes are others
    pub fn dash(&self) -> u8 {
        let kind = match self.style_name() {
            "dotted" => 1,
            "dashed" => 2,
            "dotDash" => 3,
            "dotDotDash" => 4,
            "dashSmallGap" | "dashDotStroked" => 5,
            _ => 0,
        };
        if kind > 0 && crate::font::odf_lines() { kind + ODF_DASH } else { kind }
    }

    /// The colour the layout draws (`None` is black)
    pub fn rgb(&self) -> Option<[u8; 3]> {
        match self.color {
            PenColor::Rgb(c) => Some(c),
            _ => None,
        }
    }

    /// The width of one line in pt (`w:sz` is eighths of a point)
    pub fn line_pt(&self) -> f32 {
        self.sz.unwrap_or(0) as f32 / 8.0
    }

    /// The attributes of CT_Border for the writer: (name, value)
    pub fn attrs(&self) -> Vec<(&'static str, String)> {
        let mut v = vec![("w:val", self.style_name().to_string())];
        if let Some(sz) = self.sz {
            v.push(("w:sz", sz.to_string()));
        }
        if let Some(sp) = self.space {
            v.push(("w:space", sp.to_string()));
        }
        match self.color {
            PenColor::Absent => {}
            PenColor::Auto => v.push(("w:color", "auto".to_string())),
            PenColor::Rgb(c) => v.push(("w:color", format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]))),
        }
        if let Some((i, tint, shade)) = self.theme {
            v.push(("w:themeColor", THEME_COLORS.get(i as usize).copied().unwrap_or("none").to_string()));
            if let Some(t) = tint {
                v.push(("w:themeTint", format!("{t:02X}")));
            }
            if let Some(s) = shade {
                v.push(("w:themeShade", format!("{s:02X}")));
            }
        }
        v
    }
}

/// 縦のセル結合(docx の w:vMerge)。
/// **日本の様式は結合で見出しを作る**ので、読めないと枠がずれて出る。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VMerge {
    #[default]
    None,
    /// 結合の始まり(w:vMerge w:val="restart")。下の Continue を呑み込む
    Start,
    /// 結合の続き。上のセルに呑まれており、中身は描かれない
    Continue,
}

/// A side of [`Cellbox::mar_mm`] that the cell does not state (the table's margin holds). It is a
/// number, not NaN, because a document must be equal to its own copy
pub const MARGIN_UNSTATED: f32 = f32::MIN;

/// 表の1セル。中は段落の列(セルの中にも段落がある)
#[derive(Debug, Clone, PartialEq)]
pub struct Cellbox {
    pub paragraphs: Vec<Paragraph>,
    /// このセルだけの罫線の指定(docx の `w:tcPr/w:tcBorders`)。
    /// `None` は「言わない」で、表の指定に従います
    pub borders: CellBorders,
    /// 横の結合(docx の w:gridSpan)。このセルが占める格子の列数。
    /// 0 と 1 はどちらも「結合なし」(既定の 0 を特別扱いしない)
    pub col_span: u8,
    /// 縦の結合
    pub v_merge: VMerge,
    /// The text begins with `{empty}` in AsciiDoc: a sheet takes it as text also when it looks
    /// like a number, a logical value or a formula
    pub as_text: bool,
    /// **セルの中の縦の揃え**(docx の `w:tcPr/w:vAlign`)。
    ///
    /// 表計算と同じ型を使います([`book::VAlign`])。docx の既定は上揃えで、
    /// 表計算の既定は下揃えなので、**docx の既定は `Top`** です
    /// (読み書きの所で `None` に畳みます)。
    pub valign: book::VAlign,
    /// **The cell states its own `w:vAlign`.** A table style's band gives
    /// its `w:tcPr/w:vAlign` (ECMA-376 17.7.6) only to a cell that does not.
    /// `valign` alone cannot tell "top" from "not stated"
    pub valign_explicit: bool,
    /// **セルの塗り**(docx の `w:tcPr/w:shd w:fill`、または表スタイルの帯)。
    ///
    /// 前は最初の段落の `shade` を借りていました。表スタイルの帯の色は
    /// 段落ではなくセルに付くので、セル自身が持ちます(2026-09-03)
    pub shade: Option<String>,
    /// **The cell states its own fill**, "no fill" included
    /// (`w:tcPr/w:shd w:fill="auto"`, ECMA-376 17.4.33). A table style's band
    /// paints only a cell that states none (17.7.2). The balance sheet of the
    /// business plan e22e6b47 keeps the gap column between ASSETS and
    /// LIABILITIES white this way, and we painted it with the bands
    /// (2026-09-23)
    pub shade_explicit: bool,
    /// **このセルだけの余白**(docx の `w:tcPr/w:tcMar`)。[上, 右, 下, 左] mm。
    ///
    /// 言っていなければ表の [`Table::cell_mar_mm`]、それも無ければ既定です
    pub mar_mm: Option<[f32; 4]>,
    /// **セルの幅いっぱいに字を配る**(docx の `w:tcPr/w:tcFitText`)。
    ///
    /// 帳票の項目名で使います。組むときは段落の揃えを
    /// [`Align::Distribute`] にします
    pub fit_text: bool,
    /// **The direction of the text in the cell** as the file states it
    /// (`w:tcPr/w:textDirection`, ECMA-376 17.4.72). `None` is "not stated".
    /// A stated `lrTb` is kept as well: it stops a vertical direction that
    /// the table style would give. The layout reads [`TextDir::runs_vertical`]: in a
    /// vertical cell the text runs down in columns from the right, a paragraph
    /// breaks at the row height less the cell margins, and each line is a
    /// column as wide as its line height
    pub text_dir: Option<TextDir>,
    /// **Leave the end-of-cell mark out of the row height** (`w:tcPr/w:hideMark`,
    /// ECMA-376 17.4.21). Only the printing characters of this cell decide
    /// the height of the row
    pub hide_mark: bool,
    /// `w:tcPr/w:cnfStyle` (17.4.7) as the file wrote it. Written again
    pub cnf_style: Option<String>,
    /// **Do not wrap the content of the cell** (`w:tcPr/w:noWrap`, ECMA-376
    /// 17.4.29). It matters only to the auto-fit algorithm of the table
    /// (the cell is never narrower than its content), and the layout takes
    /// its widths from the grid, so it is held and written back
    pub no_wrap: Option<bool>,
    /// Set for the empty cell that stands for the grid columns before or after
    /// a row (`w:gridBefore`, `w:gridAfter`); see [`RowPad`]
    pub row_pad: Option<RowPad>,
    /// The formula of a cell of a Writer table (an odt's `table:formula`, as the file has it,
    /// `ooow:sum <A1:B2>`). The text of the cell is what the formula gives; the formula is kept
    /// so the saved file still has it
    pub odf_formula: Option<String>,
    /// The cell of a Writer table holds a value (`office:value-type` is a number, a currency
    /// amount, a date or the like), which the file writes back only as the text it shows, with no
    /// number format; the formulas of its table keep working only when no cell is like that
    pub odf_valued: bool,
    /// The widths (pt) of the lines above and below a covered cell of an odt, for the cell of its
    /// own that the file states under a merged cell ([`VMerge::Continue`]). They are not drawn, but
    /// LibreOffice makes room for them between the rows
    pub covered_rules_pt: Option<[f32; 2]>,
    /// The content controls the file wrote around this cell or its row
    pub sdt: CellSdt,
    /// The theme fill and the pattern of the cell's `w:shd` (ECMA-376 17.4.33, 17.18.78), kept as
    /// the file wrote them while the fill is unchanged
    pub shade_kept: Option<Box<KeptAttrs>>,
    /// The preferred width the file stated for the cell (`w:tcW`, ECMA-376 17.4.72) and the width in
    /// twips the grid gave it when the file was read. The stated width is written again while the
    /// grid still gives that width; the layout uses the grid
    pub tcw: Option<(StatedWidth, i32)>,
}

/// **表スタイルのどの条件を効かせるか**(docx の `w:tblLook`)。
///
/// `no_h_band` / `no_v_band` は**裏返し**で持ちます — docx がそう書くので、
/// `Default` の false がそのまま「帯を出す」になります。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TblLook {
    pub first_row: bool,
    pub last_row: bool,
    pub first_col: bool,
    pub last_col: bool,
    /// 行の帯を**出さない**
    pub no_h_band: bool,
    /// 列の帯を**出さない**
    pub no_v_band: bool,
}

/// **表スタイルの1つの条件が言う書式**(docx の `w:tblStylePr` の中身)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableCond {
    /// **段落の書式**(`w:pPr`)。表スタイルは「段落後 0・行間 1.0」を
    /// ここで言います。当てないと、文書の既定の段落後がセルにも入って
    /// 行が高くなります(2026-09-03)
    pub para: StyleParaLook,
    /// セルの塗り(`w:tcPr/w:shd w:fill`)
    pub shade: Option<String>,
    /// 字を太く(`w:rPr/w:b`)
    pub bold: Option<bool>,
    /// **All capitals** (`w:rPr/w:caps`, ECMA-376 17.3.2.5). Word's business
    /// plan e22e6b47 gives the `firstRow` band of its `FinancialTable` a
    /// `w:caps`, and prints the month names of the start-up capital table in
    /// capitals while the cells hold "Jan." (2026-09-22)
    pub caps: Option<bool>,
    /// 字の色(`w:rPr/w:color`)
    pub color: Option<String>,
    /// **The size the band gives its text** (`w:rPr/w:sz`, ECMA-376
    /// 17.3.2.38, in pt here). Word's invoice template 0644da1f writes
    /// `w:sz w:val="22"` on the `firstRow` band and nothing in the cells,
    /// and the header row came out at the document's 10pt (2026-09-21).
    pub size_pt: Option<f32>,
    /// **The rules the band draws round its cells** (`w:tcPr/w:tcBorders`,
    /// ECMA-376 17.4.67). A side the cell states itself wins.
    ///
    /// Word's invoice template 0644da1f gives its `lastRow` band a `double`
    /// top and a 2.25pt bottom (`w:sz w:val="18"`) where every other rule of
    /// that table is 0.5pt, and we drew them all the same (2026-09-21).
    pub cell_borders: Option<CellBorders>,
    /// **Where the band puts the text inside its cells** (`w:tcPr/w:vAlign`,
    /// ECMA-376 17.4.84). The `FinancialTable` style of the business plan
    /// e22e6b47 centres its header row this way, and the cells state
    /// nothing; Word prints the one-line headings in the middle of the
    /// three-line one beside them (2026-09-23)
    pub v_align: Option<book::VAlign>,
}

impl TableCond {
    /// 何か言っているか
    pub fn is_any(&self) -> bool {
        *self != Self::default()
    }

    /// Fill what this band does not state from the style it is based on.
    pub fn inherit(&mut self, parent_look: &TableCond) {
        self.para.inherit(&parent_look.para);
        self.shade = self.shade.take().or_else(|| parent_look.shade.clone());
        self.bold = self.bold.or(parent_look.bold);
        self.caps = self.caps.or(parent_look.caps);
        self.color = self.color.take().or_else(|| parent_look.color.clone());
        self.size_pt = self.size_pt.or(parent_look.size_pt);
        self.cell_borders = self.cell_borders.or(parent_look.cell_borders);
        self.v_align = self.v_align.or(parent_look.v_align);
    }
}

/// **表のスタイルが持つ書式**(docx の `w:style w:type="table"`)。
///
/// python-docx の `add_table(style="Light Grid Accent 1")` は、本文に色も
/// 罫線も1文字も書きません。全部この定義の側にあります(2026-09-03)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableStyleLook {
    /// 表全体に効く分
    pub base: TableCond,
    pub first_row: TableCond,
    pub last_row: TableCond,
    pub first_col: TableCond,
    pub last_col: TableCond,
    /// 行の帯。1が奇数番、2が偶数番
    pub band1_h: TableCond,
    pub band2_h: TableCond,
    /// 列の帯
    pub band1_v: TableCond,
    pub band2_v: TableCond,
    /// 帯の幅(何行・何列ごとか。0 は 1 と同じ)
    pub row_band: u8,
    pub col_band: u8,
    /// セルの中の余白(mm。上右下左)
    pub cell_mar_mm: Option<[f32; 4]>,
    /// 表の罫線
    pub borders: Option<TableBorders>,
}

impl TableStyleLook {
    /// 何も言っていないか
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// **Fill what this style does not state from `w:basedOn`**
    /// (ECMA-376 17.7.6).
    ///
    /// Word's invoice template 449fdde7 gives its table the `TableGrid`
    /// style, which states only borders and is based on the default
    /// `TableNormal`, where the `w:tblCellMar` of 108 twips lives. We read
    /// the named style alone, so the cells took the fallback margin and
    /// their text stood 1.3pt left of Word's (2026-09-21).
    pub fn inherit(&mut self, parent_look: &TableStyleLook) {
        self.base.inherit(&parent_look.base);
        self.first_row.inherit(&parent_look.first_row);
        self.last_row.inherit(&parent_look.last_row);
        self.first_col.inherit(&parent_look.first_col);
        self.last_col.inherit(&parent_look.last_col);
        self.band1_h.inherit(&parent_look.band1_h);
        self.band2_h.inherit(&parent_look.band2_h);
        self.band1_v.inherit(&parent_look.band1_v);
        self.band2_v.inherit(&parent_look.band2_v);
        if self.row_band == 0 {
            self.row_band = parent_look.row_band;
        }
        if self.col_band == 0 {
            self.col_band = parent_look.col_band;
        }
        self.cell_mar_mm = self.cell_mar_mm.or(parent_look.cell_mar_mm);
        self.borders = self.borders.or(parent_look.borders);
    }
}

/// **表のどこに罫線を引くか**(docx の `w:tblBorders`)。
///
/// 既定は6か所とも引きます。AsciiDoc の表と、新しく作る表がこれです。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TableBorders {
    pub top: bool,
    pub left: bool,
    pub bottom: bool,
    pub right: bool,
    /// 行と行の間
    pub inside_h: bool,
    /// 列と列の間
    pub inside_v: bool,
    /// The width of each edge in pt, in the order top, left, bottom, right,
    /// inside horizontal, inside vertical (`w:sz` of `w:tblBorders`,
    /// ECMA-376 17.4.39). 0 is the ordinary 0.5pt
    pub pt: [f32; 6],
    /// The colour of each edge, in the same order (`w:color`). `None` is
    /// `auto`, drawn black
    pub rgb: [Option<[u8; 3]>; 6],
    /// **The pen of each edge as the file states it** (CT_Border of `w:tblBorders`), in the
    /// order of [`Self::pt`]. The fields above are what the layout uses; saving writes the
    /// pen while they still agree with it ([`Self::pen_to_write`]), so a dotted or double
    /// edge, or one in a theme colour, comes back as it was
    pub pens: [Option<BorderPen>; 6],
}

impl Default for TableBorders {
    fn default() -> Self {
        TableBorders { top: true, left: true, bottom: true, right: true,
                       inside_h: true, inside_v: true, pt: [0.0; 6], rgb: [None; 6], pens: [None; 6] }
    }
}

impl TableBorders {
    /// 1本も引かない
    pub fn none_of() -> Self {
        TableBorders { top: false, left: false, bottom: false, right: false,
                       inside_h: false, inside_v: false, pt: [0.0; 6], rgb: [None; 6], pens: [None; 6] }
    }

    /// **Draws edge `i` (top, left, bottom, right, inside horizontal, inside vertical) with
    /// `pen`, or does not draw it (`None`)**, and leaves the other edges as they are
    pub fn set_edge(&mut self, i: usize, pen: Option<BorderPen>) {
        let on = pen.is_some();
        match i {
            0 => self.top = on,
            1 => self.left = on,
            2 => self.bottom = on,
            3 => self.right = on,
            4 => self.inside_h = on,
            _ => self.inside_v = on,
        }
        self.pt[i] = pen.map_or(0.0, |p| p.line_pt() * (2 * p.lines() as usize - 1) as f32);
        self.rgb[i] = pen.and_then(|p| p.rgb());
        self.pens[i] = pen;
    }

    /// Whether edge `i` (top, left, bottom, right, inside horizontal, inside vertical) is drawn
    pub fn on(&self, i: usize) -> bool {
        [self.top, self.left, self.bottom, self.right, self.inside_h, self.inside_v][i]
    }

    /// How the stated pen of edge `i` breaks the line up (see [`BorderPen::dash`])
    pub fn dash_of(&self, i: usize) -> u8 {
        self.pens[i].filter(|p| !p.is_none()).map_or(0, |p| p.dash())
    }

    /// How many lines the stated pen of edge `i` is drawn with (see [`BorderPen::lines`])
    pub fn lines_of(&self, i: usize) -> u8 {
        self.pens[i].filter(|p| !p.is_none()).map_or(1, |p| p.lines())
    }

    /// The stated pen of edge `i` while the edge is as it says: drawn or not as the pen says,
    /// with the pen's width (all its lines) and colour. An edge that was changed since it was
    /// read has no such pen, and the writer makes one from the fields
    pub fn pen_to_write(&self, i: usize) -> Option<BorderPen> {
        let pen = self.pens[i]?;
        if self.on(i) == pen.is_none() {
            return None;
        }
        if pen.is_none() {
            return Some(pen);
        }
        let want = pen.line_pt() * (2 * pen.lines() as usize - 1) as f32;
        ((self.pt[i] - want).abs() < 0.01 && self.rgb[i] == pen.rgb()).then_some(pen)
    }
}

/// **そのセルだけの罫線**(docx の `w:tcBorders`)。
///
/// `None` は「言わない」で、表の指定に従います。`Some(false)` は
/// **わざわざ引かない**で、意味が違います。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CellBorders {
    pub top: Option<bool>,
    pub left: Option<bool>,
    pub bottom: Option<bool>,
    pub right: Option<bool>,
    /// **左上から右下への斜線**(docx の `w:tcBorders/w:tl2br`)。
    ///
    /// 記入しない欄に斜線を引く様式は事務でよく使います。表計算側は
    /// [`book::Borders::diag_down`] で同じことをしています(2026-08-31)
    pub diag_down: bool,
    /// **左下から右上への斜線**(docx の `w:tcBorders/w:tr2bl`)。
    /// 両方立てれば×になります
    pub diag_up: bool,
    /// Width of the top border in pt (docx `w:sz` is eighths of a point);
    /// 0 when the file gives none. Word adds this width to the row's height:
    /// the border sits inside the row, above the content (2026-09-19,
    /// measured on the Nagoya loan form: every row was taller than its
    /// `w:trHeight` by exactly its top border, 19pt over 31 rows)
    pub top_pt: f32,
    /// **How many lines that top border is drawn with** (`w:val` of
    /// ECMA-376 17.18.2 ST_Border): 1 for `single`, 2 for `double`, 3 for
    /// `triple`. 0 is read as 1. [`top_pt`](Self::top_pt) is the space all
    /// of them take together, so each line and each gap is
    /// `top_pt / (2 * lines - 1)`.
    pub top_lines: u8,
    /// Width of the bottom border in pt; see [`Self::top_pt`]
    pub bottom_pt: f32,
    /// **How many lines that bottom border is drawn with**, as
    /// [`top_lines`](Self::top_lines)
    pub bottom_lines: u8,
    /// **The colour of each edge** (`w:color` of `w:tcBorders`, ECMA-376
    /// 17.4.67). `None` is `auto`, which is drawn black.
    ///
    /// Word's service invoice template 449fdde7 draws all 228 of its rules
    /// in `83B29B`, one `w:tcBorders` at a time, and we drew them black
    /// (2026-09-21).
    pub top_rgb: Option<[u8; 3]>,
    /// The colour of the left edge; see [`top_rgb`](Self::top_rgb)
    pub left_rgb: Option<[u8; 3]>,
    /// The colour of the bottom edge; see [`top_rgb`](Self::top_rgb)
    pub bottom_rgb: Option<[u8; 3]>,
    /// The colour of the right edge; see [`top_rgb`](Self::top_rgb)
    pub right_rgb: Option<[u8; 3]>,
    /// Width of the left border in pt, with all its lines; see [`top_pt`](Self::top_pt).
    /// It adds nothing to the row; the layout draws the vertical rule with it
    /// (2026-10-21)
    pub left_pt: f32,
    /// How many lines the left border is drawn with; see [`top_lines`](Self::top_lines)
    pub left_lines: u8,
    /// Width of the right border in pt; see [`left_pt`](Self::left_pt)
    pub right_pt: f32,
    /// How many lines the right border is drawn with
    pub right_lines: u8,
    /// **The pen of each side as the file states it**: top, left, bottom,
    /// right, `tl2br`, `tr2bl` ([`BorderPen`]). The fields above are what the
    /// layout uses; saving writes the pen while the fields still agree with
    /// it ([`pen_to_write`](Self::pen_to_write)), so a dotted line or a
    /// wide left edge comes back as it was (2026-10-21)
    pub pens: [Option<BorderPen>; 6],
}

impl CellBorders {
    /// Whether side `i` (0 top, 1 left, 2 bottom, 3 right) is drawn as the cell says; `None`
    /// when the cell leaves it to the table
    pub fn side(&self, i: usize) -> Option<bool> {
        [self.top, self.left, self.bottom, self.right][i]
    }

    /// **Draws side `i` (0 top, 1 left, 2 bottom, 3 right) of the cell with `pen`, or says that
    /// it is not drawn (`None`)**, and leaves the other sides as they are. The width, the number
    /// of lines and the colour the layout uses follow the pen (ECMA-376 17.4.66, 17.18.2)
    pub fn put_side(&mut self, i: usize, pen: Option<BorderPen>) {
        let (pt, lines, rgb) = match pen {
            Some(p) => (p.line_pt() * (2 * p.lines() as usize - 1) as f32, p.lines(), p.rgb()),
            None => (0.0, 1, None),
        };
        let on = Some(pen.is_some());
        match i {
            0 => (self.top, self.top_pt, self.top_lines, self.top_rgb) = (on, pt, lines, rgb),
            1 => (self.left, self.left_pt, self.left_lines, self.left_rgb) = (on, pt, lines, rgb),
            2 => (self.bottom, self.bottom_pt, self.bottom_lines, self.bottom_rgb) = (on, pt, lines, rgb),
            _ => (self.right, self.right_pt, self.right_lines, self.right_rgb) = (on, pt, lines, rgb),
        }
        self.pens[i] = pen;
    }

    /// The width of side `i` (0 top, 1 left, 2 bottom, 3 right) in pt, all its lines counted
    pub fn pt_of(&self, i: usize) -> f32 {
        [self.top_pt, self.left_pt, self.bottom_pt, self.right_pt][i]
    }

    /// The colour of side `i`; `None` is automatic
    pub fn rgb_of(&self, i: usize) -> Option<[u8; 3]> {
        [self.top_rgb, self.left_rgb, self.bottom_rgb, self.right_rgb][i]
    }

    /// The stated pen of a side (0 top, 1 left, 2 bottom, 3 right, 4 `tl2br`,
    /// 5 `tr2bl`) when the fields of the model still agree with it: the side is
    /// on or off as the pen says, and the number of lines, the width and the
    /// colour are the pen's. A side that was changed since it was read has no
    /// such pen, and the writer makes one from the fields
    pub fn pen_to_write(&self, side: usize) -> Option<BorderPen> {
        let pen = self.pens.get(side).copied().flatten()?;
        let (say, pt, lines, rgb) = match side {
            0 => (self.top, self.top_pt, self.top_lines, self.top_rgb),
            1 => (self.left, self.left_pt, self.left_lines, self.left_rgb),
            2 => (self.bottom, self.bottom_pt, self.bottom_lines, self.bottom_rgb),
            3 => (self.right, self.right_pt, self.right_lines, self.right_rgb),
            4 => return (self.diag_down != pen.is_none()).then_some(pen),
            _ => return (self.diag_up != pen.is_none()).then_some(pen),
        };
        let on = say == Some(true);
        if say.is_none() || on == pen.is_none() {
            return None;
        }
        if !on {
            return Some(pen);
        }
        let lines = lines.max(1);
        let want = pen.line_pt() * (2 * lines as usize - 1) as f32;
        (lines == pen.lines() && (pt - want).abs() < 0.01 && rgb == pen.rgb()).then_some(pen)
    }
}

/// **既定の縦位置は上揃え。**
///
/// `book::VAlign` の既定は下揃えですが、それは表計算の決めです。docx の
/// 既定は上揃えなので、`derive` に任せると新しいセルが全部
/// `w:vAlign val="bottom"` になります(2026-08-27 に実物の docx を
/// python-docx で開いて気づきました)。
impl Default for Cellbox {
    fn default() -> Self {
        Cellbox {
            paragraphs: Vec::new(),
            borders: CellBorders::default(),
            col_span: 0,
            v_merge: VMerge::None,
            as_text: false,
            valign: book::VAlign::Top,
            valign_explicit: false,
            shade: None,
            shade_explicit: false,
            mar_mm: None,
            fit_text: false,
            text_dir: None,
            hide_mark: false,
            cnf_style: None,
            no_wrap: None,
            row_pad: None,
            odf_formula: None,
            odf_valued: false,
            covered_rules_pt: None,
            sdt: CellSdt::default(),
            shade_kept: None,
            tcw: None,
        }
    }
}

impl Cellbox {
    /// 占める格子の列数(最低1)。
    pub fn span(&self) -> usize {
        (self.col_span as usize).max(1)
    }
}

/// The `table::target[attrs]` line of a table that is kept in another file
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExternalTable {
    /// The path as written on the line, relative to the folder of the document
    pub target: String,
    /// What is between `[` and `]`, as written
    pub attrs: String,
    /// How many data rows the file has, once the table is filled
    /// ([`crate::fill_external_tables`]); 0 until then
    pub total_rows: usize,
    /// How many data rows the filled `Table::rows` show (the header row and the note row
    /// are not counted); 0 until the table is filled, or when the file could not be read
    pub shown_rows: usize,
}

/// 罫線の表。日本の事務様式の本体。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub rows: Vec<Vec<Cellbox>>,
    /// The table's own `w:tblPr/w:shd` (17.4.33) as the file wrote it, for a save to write it again
    pub shd_raw: Option<String>,
    /// The sides of the table's `w:tblCellMar` the file named (bit 0 top, 1 right, 2 bottom, 3 left);
    /// 0 when it named none or the margins did not come from the file. A save writes only these
    /// sides, as the others come from the table's style
    pub cell_mar_sides: u8,
    /// The file stated `w:tblInd` for this table (also 0), which a save writes again; a table
    /// without it is saved without it
    pub ind_stated: bool,
    /// The alignment a row states itself (`w:trPr/w:jc`, 17.4.79), by row; empty when no row does.
    /// A save writes it again; the layout does not act on it
    pub row_jc: Vec<Option<Align>>,
    /// How a row's `w:trHeight` stated its rule (`w:hRule`, 17.4.80), by row: 1 the attribute was
    /// omitted, 2 it said `auto`, 0 anything else (the model's `row_exact` says which). Empty when
    /// every row is 0. A save writes the rule as the file stated it while the row is not fixed;
    /// writing `atLeast` for an omitted rule (which the standard reads as `auto`) took LibreOffice
    /// a page more
    pub row_hrule: Vec<u8>,
    /// The `w:tblPrEx` of each row (17.4.61, table-level exceptions: cell margins, borders, width of
    /// this row) as the file wrote it, by row; empty when no row has one. A save writes it again as
    /// the first child of the row; the layout does not act on it
    pub row_pr_ex: Vec<String>,
    /// The `w:trPr` children the model has no field for, as the file wrote them, by row: the
    /// conditional formatting mark (`w:cnfStyle`, 17.4.7) and an explicit `w:cantSplit w:val="0"`
    /// (17.4.6), which overrides a table style. Empty when no row has one. A save writes them again
    pub row_pr_raw: Vec<String>,
    /// A table kept in another file, as a `table::target[attrs]` line names it
    /// (a large table of a workbook). Such a table has no rows until a caller reads the
    /// file and fills them ([`crate::fill_external_tables`]); the rows are what the screen,
    /// the PDF, a docx and an odt show, and `adoc::write` does not write them.
    pub external: Option<ExternalTable>,
    /// **Tracked changes of the table, its rows and cells** (`w:tblPrChange`,
    /// `w:trPr/w:ins`, `w:cellDel` ..., ECMA-376 17.13.5): what the file said
    /// is held as it was and written back ([`crate::revision`])
    pub revs: Vec<crate::revision::TableRev>,
    /// **どこに罫線を引くか**(docx の `w:tblBorders`)。
    ///
    /// 既定は6か所とも引きます。docx に `w:tblBorders` が書いてあれば、
    /// **そこに挙がっている辺だけ**引きます(2026-08-30)。前は指定を
    /// 読まずに必ず四方へ引いていたので、下線だけの様式が枠だらけに
    /// なっていました。
    pub borders: TableBorders,
    /// **`w:tblBorders` を自分では言っていない**という印。
    ///
    /// 言っていなければ、名乗っているスタイルの罫線に従います
    /// (`ooxml` が読んだ後で当てます)。AsciiDoc の表と新しく作る表は
    /// 自分で言っているので false です
    pub style_borders_unset: bool,
    /// A table that stands for the columns or the gallery of an HTML page (`<div class="columns">`
    /// with a `div` for each cell): the opening tags, the outer one first and then one for each
    /// cell. The table is written back as those `div` elements ([`crate::html_doc`]).
    pub html_div: Option<Vec<String>>,
    /// The borders this table had when it was read with no direct
    /// `w:tblBorders` of its own (the table style's, else none). Set by
    /// `ooxml` together with `style_borders_unset`. Saving a docx leaves
    /// `w:tblBorders` out while `borders` still equals this, because a direct
    /// table property is applied after the table style (ECMA-376 17.7.2) and
    /// would change how the style's conditional formatting shows. `None` for
    /// a table that was not read from a docx.
    pub read_borders: Option<TableBorders>,
    /// The edges the file's own `w:tblBorders` left out, one bit for each in the order of
    /// [`TableBorders::pt`]: they came from the table style (ECMA-376 17.4.38) and are not
    /// written back unless they were changed (`read_borders`). 0 for a table with all six edges
    /// of its own, and for one with none (`style_borders_unset`).
    pub style_edges: u8,
    /// 列の幅(mm)。docx の `w:gridCol`。空なら等分
    pub col_mm: Vec<f32>,
    /// **行の高さ(mm)**。docx の `w:trPr/w:trHeight`。空なら中身なり。
    ///
    /// 行より短ければ足りない分は既定、長ければ余りは捨てます
    /// (行を足し引きしても添字がずれないように、`rows` とは別に持ちます)。
    pub row_mm: Vec<f32>,
    /// **行の高さが固定か**(docx の `w:trHeight w:hRule="exact"`)。`row_mm` と同じ並び。
    /// 固定の行は中身が多くても伸びない(Word は切れる)。空なら全部「下限」
    /// (2026-09-09、厚労省の研究費様式の詰め物の行 94 本が伸びて 3 頁増えていた)
    pub row_exact: Vec<bool>,
    /// **行を頁の境で割らない**(docx の `w:trPr/w:cantSplit`)。`row_mm` と同じ並び。
    /// 空なら全部「割ってよい」(Word の既定)。頁割り(`paper::paginate_full`)が
    /// 見て、入り切らない行を丸ごと次の紙へ送る(2026-09-09。288 枚のうち 63 枚が持つ)
    pub row_keep: Vec<bool>,
    /// **列の幅の割合**(AsciiDoc の `[cols="1,3"]`)。2026-08-18。
    ///
    /// adoc は幅を mm で言わず、比で言います。紙の幅が決まって初めて mm に
    /// なるので、比のまま持ち、テンプレートを合成するとき
    /// ([`crate::theme::compose_page`])に `col_mm` へ直します。
    /// docx から読んだ表は mm を持っているので、こちらは空です
    pub col_ratio: Vec<f32>,
    /// 表のスタイルの**名前だけ**(docx の `w:tblStyle w:val`)。
    /// 定義(styles.xml)は持たない主義のまま — 名前を運んで返すだけ。
    /// 読めた名前を書きで落とすと様式が崩れるので、往復のために持つ
    pub style: Option<String>,
    /// **表の幅を本文の幅の割合で言う**(docx の `w:tblW w:type="pct"`)。
    ///
    /// 単位は%で、docx の 5000 は 100.0 です(docx は 1/50 %で書きます)。
    /// `w:tblGrid` は LibreOffice が言うとおり**比でしかない**ので、割合が
    /// あれば比を保ったまま本文の幅へ伸ばします。無ければ `w:gridCol` の
    /// 合計をそのまま使います
    pub width_pct: Option<f32>,
    /// **`style:rel-width` of an odt table** (%), as the file says it next to its `style:width`.
    /// LibreOffice places a table that has it in another way than one without it (the table
    /// of a label sheet with a margin of -4.76mm took the width of its columns, and its
    /// text stood 29pt to the left without it). The layout does not act on it; saving an odt
    /// writes it back
    pub rel_width_pct: Option<f32>,
    /// **The width the table asks for** (`w:tblW w:type="dxa"`, ECMA-376
    /// 17.4.63, in mm here).
    ///
    /// A grid on its own is only a ratio, so a grid wider than the text
    /// area is scaled down to fit. A `w:tblW` in twips is the author's
    /// stated width, and Word keeps it even past the margins: the first
    /// table of Word's business plan template is 12600 twips (630pt) on a
    /// 504pt text area, centred, and Word draws it from x=-9 to x=621
    /// (2026-09-21).
    pub width_mm: Option<f32>,
    /// **表の左のインデント**(mm)。docx の `w:tblInd` から出します。
    ///
    /// docx の `w:tblInd` は Word 2013 より前の書き方では**セルの中の字の
    /// 位置**を指すので、読み手がセルの左余白を引いた後の値を入れます
    /// (LibreOffice の DomainMapperTableHandler と同じ扱い)
    pub indent_mm: f32,
    /// **What the reader took off `w:tblInd` for the cell margin** (mm). Before
    /// Word 2013 (`compatibilityMode` under 15) `w:tblInd` points at the text
    /// in the cells, so the reader takes the left margin off; from 15 on it
    /// takes nothing off. Saving puts back exactly this. `None` for a table
    /// that was not read from a docx, or had no `w:tblInd`: the margin of the
    /// first cell is put back, as the older Word did
    pub indent_shift_mm: Option<f32>,
    /// **The preferred width as the file stated it** (`w:tblW`, ECMA-376
    /// 17.4.63), unchanged. `width_pct` and `width_mm` are what the layout
    /// makes of a `pct` and a `dxa` width and are what saving writes; this
    /// is written only for what they cannot hold: `auto`, `nil` and a width
    /// of 0
    pub width_stated: Option<StatedWidth>,
    /// **The caption and the description of the table** for readers that
    /// speak the text out (`w:tblCaption` 17.4.40, `w:tblDescription`
    /// 17.4.46). They are not printed. `title` is the caption of AsciiDoc
    /// and the name of a sheet, which is something else
    pub alt_title: Option<String>,
    pub alt_descr: Option<String>,
    /// **The table runs from right to left** (`w:tblPr/w:bidiVisual`,
    /// ECMA-376 17.4.1): its first column is at the right edge
    pub bidi_visual: bool,
    /// **浮かぶ表**(docx の `w:tblPr/w:tblpPr`。文字列の折り返しを設定した表)の
    /// 縦のずれ(mm。`w:tblpY`。負は上へ)。`None` は普通の表。
    ///
    /// Word は表を次の段落の位置から `tblpY` だけずらして置き、後ろの字は表の
    /// 周りに流す。まだ周りに流すことはしないが、ずれと「表の直後の空の段落は
    /// 表の横に置かれて場所を取らない」の 2 つは合わせる(288 枚のうち 42 枚が
    /// 持ち、19 枚で頁数が違っていた。2026-09-09)
    pub float_y_mm: Option<f32>,
    /// 浮かぶ表の横の置き方(docx の `w:tblpXSpec` / `w:tblpX`)。`None` は左
    pub float_x: Option<FloatX>,
    /// **The attributes of `w:tblpPr` as the file stated them**, and
    /// `w:tblOverlap` (ECMA-376 17.4.57 and 17.4.56). `Some` for a floating
    /// table. `float_y_mm` and `float_x` are what the layout makes of them;
    /// this is what is written back (2026-10-21)
    pub float_pos: Option<FloatPos>,
    /// 表の置き方(docx の tblPr の `w:jc`)。None は指定なし(左)。
    /// 使うのは Left / Center / Right だけ(表の置き方に両端揃えは無い)
    pub align: Option<Align>,
    /// **表の役割**(AsciiDoc の `[.name]`)。2026-08-26。
    ///
    /// `.sheet.adoc` は「表1つ = シート1枚」なので、シートでない表
    /// (名前の定義・入力規則など)は印で見分けます。**名前は英語の
    /// 識別子**です — 表の題や列の見出しと違って、画面に出る字ではなく
    /// 書式の一部だからです。
    pub role: Option<String>,
    /// **表の題**(AsciiDoc の `.題`)。2026-08-18。
    ///
    /// calc のシート名になり、式の中では*表の名前*になる
    /// (`=SUM(売上台帳[金額])`)。HTML では `caption`。
    /// docx は表に題を持たないので、書き出しでは落ちる
    pub title: Option<String>,
    /// `title` as the paragraph the layout draws above the table, with the look the
    /// template gives a block title. Only `theme::compose` fills it (in the document it
    /// returns); without it the layout makes a plain one
    pub title_para: Option<Box<Paragraph>>,
    /// **1行目が見出しの行か。** AsciiDoc は「1行目の後ろに空行」で表します
    /// (2026-08-18)。HTML では `thead` になります。docx から読んだ表は
    /// いまのところ false です
    pub header_row: bool,
    /// **表スタイルのどの条件を効かせるか**(docx の `w:tblLook`)。
    /// 見出し行・最後の行・最初の列・最後の列を特別扱いするか、
    /// 行と列の帯を出すかを、表ごとに選びます
    pub look: TblLook,
    /// **セルの中の余白**(docx の `w:tblPr/w:tblCellMar`。mm。上右下左)。
    /// 書いていなければ `None` で、既定(左右 1.9mm・上下 0)になります
    pub cell_mar_mm: Option<[f32; 4]>,
    /// 列幅を固定する(docx の `w:tblLayout w:type="fixed"`)。
    /// **裏返しで持つ** — docx の既定は autofit(要素なし)なので、
    /// `Default` の false がそのまま「autofit」になる
    pub fixed_layout: bool,
    /// Bookmark marks that sit in the table outside every paragraph: around
    /// the table, between its rows, between the cells of a row
    /// (`w:bookmarkStart` and `w:bookmarkEnd` as children of `w:tbl` and
    /// `w:tr`, ECMA-376 17.13.6)
    pub marks: Vec<TableMark>,
    /// The bytes of this table as the docx had them ([`crate::verbatim`])
    pub src: Option<crate::verbatim::SrcXml>,
}

impl Table {
    /// The cell on the other side of side `side` (0 top, 1 left, 2 bottom, 3 right) of the cell
    /// at (`row`, `col`), as (row, index in the row): the cell that covers the same grid
    /// column in the row above or below, past the rows a vertical merge takes. `None` at the
    /// edge of the table
    pub fn neighbour(&self, row: usize, col: usize, side: usize) -> Option<(usize, usize)> {
        let cells = self.rows.get(row)?;
        match side {
            1 => col.checked_sub(1).map(|c| (row, c)),
            3 => (col + 1 < cells.len()).then_some((row, col + 1)),
            _ => {
                let at = |r: usize, g: usize| -> Option<usize> {
                    let mut start = 0usize;
                    for (i, c) in self.rows.get(r)?.iter().enumerate() {
                        let span = (c.col_span as usize).max(1);
                        if g >= start && g < start + span {
                            return Some(i);
                        }
                        start += span;
                    }
                    None
                };
                let g: usize = cells[..col].iter().map(|c| (c.col_span as usize).max(1)).sum();
                if side == 0 {
                    let mut r = row.checked_sub(1)?;
                    loop {
                        let i = at(r, g)?;
                        if self.rows[r][i].v_merge != VMerge::Continue {
                            return Some((r, i));
                        }
                        r = r.checked_sub(1)?;
                    }
                } else {
                    let mut r = row + 1;
                    loop {
                        let i = at(r, g)?;
                        if self.rows[r][i].v_merge != VMerge::Continue {
                            return Some((r, i));
                        }
                        r += 1;
                    }
                }
            }
        }
    }
}

impl Table {
    /// 表の中身を**字の並び**にする(行優先)。
    ///
    /// 式の計算に載せるための形です。計算する側(`ops::table`)は
    /// `typeset` を知らないままで済み、`typeset` は `sheet` を知らないまま
    /// で済みます(DESIGN「エンジンの統一」2段目の決め)。
    ///
    /// **結合したセルは、左上に字を置いて残りを空にします。**
    /// そうしないと結合の右にある列が1つずつずれ、見出しで引く
    /// 構造化参照(`売上台帳[金額]`)が別の列を指してしまいます。
    /// 表計算の結合セルも同じ持ち方です。
    /// **セルの中の段落を、入れ子の表の中まで順に見る**(2026-09-09)。
    /// 段落を歩く処理(スタイルの適用・書体の解決・コメントの回収)は
    /// これで歩くと、中の表の段落も漏れません
    pub fn all_paragraphs(&self) -> Vec<&Paragraph> {
        fn go<'a>(t: &'a Table, v: &mut Vec<&'a Paragraph>) {
            for c in t.rows.iter().flatten() {
                for p in &c.paragraphs {
                    v.push(p);
                    if let Some(n) = p.nested.as_deref() {
                        go(n, v);
                    }
                }
            }
        }
        let mut v = Vec::new();
        go(self, &mut v);
        v
    }
    /// [`Table::all_paragraphs`] の書き替え版
    pub fn for_each_paragraph_mut(&mut self, f: &mut dyn FnMut(&mut Paragraph)) {
        for c in self.rows.iter_mut().flatten() {
            for p in c.paragraphs.iter_mut() {
                f(p);
                if let Some(n) = p.nested.as_deref_mut() {
                    n.for_each_paragraph_mut(f);
                }
            }
        }
    }
    pub fn text_rows(&self) -> Vec<Vec<String>> {
        self.rows
            .iter()
            .map(|row| {
                let mut out = Vec::new();
                for c in row {
                    out.push(paras_text(&c.paragraphs));
                    // 結合で余分に占める格子の分だけ空を足す
                    for _ in 1..c.span() {
                        out.push(String::new());
                    }
                }
                out
            })
            .collect()
    }
}

/// A drawn shape or a group that stands in a line: its drawing, its box on the sheet
/// ([x, top, w, h], mm) and the pictures in it ([`InlineImage::parts`])
pub type InlineShape = (String, [f32; 4], Vec<(std::sync::Arc<Vec<u8>>, [f32; 4])>);

/// **A floating picture placed by the paper side** ([`Sheet::float_images`])
#[derive(Debug, Clone)]
pub struct FloatImage {
    pub bytes: std::sync::Arc<Vec<u8>>,
    /// [x, top, w, h] in sheet coordinates (mm)
    pub rect: [f32; 4],
    /// Its place in the draw order (see [`DocShape::z`])
    pub z: i32,
    /// The box to cut it to (see [`Sheet::float_images`])
    pub clip: Option<[f32; 4]>,
    /// How it is turned in its box
    pub turn: Turn,
    /// **The page it belongs to** (from 0), when the paper side knows it.
    /// Sheet coordinates run on over pages, and the foot of one page and
    /// the head of the next overlap there, so `rect` alone cannot tell: the
    /// logo at the foot of the cover of Word's business report went to
    /// page 2 (2026-10-16)
    pub page: Option<usize>,
}

/// **How a picture is turned in its box**: the degrees it is turned
/// clockwise about the box's centre, and whether it is mirrored first
/// (`a:xfrm` `rot`, `flipH`, `flipV`, ECMA-376 20.1.7.6). Word's business
/// card template turns its yellow half circle by 180 degrees, and it came out
/// upside down (2026-10-16)
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Turn {
    pub deg: f32,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Turn {
    /// Not turned and not mirrored
    pub fn is_none(&self) -> bool {
        self.deg == 0.0 && !self.flip_h && !self.flip_v
    }
}

/// What reads the inside of a `w:txbxContent` into blocks, with the numbering and the
/// relationships of the file the document came from. Two readers are never told apart
#[derive(Clone, Default)]
pub struct BoxReader(pub Option<std::sync::Arc<dyn Fn(&str) -> Vec<Block> + Send + Sync>>);

impl std::fmt::Debug for BoxReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BoxReader")
    }
}

impl PartialEq for BoxReader {
    fn eq(&self, _: &BoxReader) -> bool {
        true
    }
}

/// 文書の中身は、段落か表。順序を保つ。
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)] // boxing the paragraph would touch every match on Block
pub enum Block {
    Para(Paragraph),
    Table(Table),
}

impl Block {
    /// The pieces of text of the block's runs, with the deleted text of tracked changes (it is
    /// drawn, so its characters count)
    pub fn texts(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        let paras: Box<dyn Iterator<Item = &Paragraph> + '_> = match self {
            Block::Para(p) => Box::new(std::iter::once(p)),
            Block::Table(t) => Box::new(t.rows.iter().flatten().flat_map(|c| c.paragraphs.iter())),
        };
        Box::new(paras.flat_map(|p| {
            p.runs
                .iter()
                .chain(p.rev.deleted.iter().flat_map(|d| d.runs.iter()))
                .map(|r| r.text.as_str())
        }))
    }
}

/// 用紙の設定(mm)。docx の `w:pgSz` / `w:pgMar` / `w:cols`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSetup {
    pub w_mm: f32,
    pub h_mm: f32,
    pub left_mm: f32,
    pub right_mm: f32,
    pub top_mm: f32,
    pub bottom_mm: f32,
    /// 段組みの段数(docx の w:cols w:num)。1 が普通の1段
    pub columns: u8,
    /// **行グリッドの行送り**(pt。docx の `w:docGrid w:linePitch`、
    /// `w:type` が `lines` か `linesAndChars` のとき)。0 はグリッド無し。
    ///
    /// 日本語の Word の文書はほぼ全部これを持ち(既定 360 twip = 18pt)、
    /// 行の高さをこの整数倍に切り上げます。官公庁の様式 45 枚のうち 45 枚が
    /// 持っていました(2026-09-09)。段落ごとに `w:snapToGrid w:val="0"` で外せます
    pub line_pitch_pt: f32,
    /// **ヘッダーの位置**(用紙の上端から字の頭まで。mm。docx の `w:pgMar w:header`)。
    /// 既定は Word と同じ 851 twip = 15.0mm
    pub header_mm: f32,
    /// **フッターの位置**(用紙の下端から字の底まで。mm。docx の `w:pgMar w:footer`)。
    /// 既定は 992 twip = 17.5mm
    pub footer_mm: f32,
    /// **文字グリッド**(docx の `w:docGrid w:type="linesAndChars"`)。真なら全角の
    /// 字送りを `基準の字の大きさ + char_space_pt` にそろえる(2026-09-09、Opus Mac が
    /// Word の PDF で確かめた: 10.5pt + 5734/4096 = 11.9pt → 12.0pt)。288 枚のうち
    /// 0.5pt 以上ずれる物が 53 枚(法務局・裁判所)
    pub char_grid: bool,
    /// `w:charSpace` を pt にした物(1/4096 pt 単位。負もある)
    pub char_space_pt: f32,
    /// **上(下)の余白が負**(docx の `w:top="-1134"`)。Word は負の余白を
    /// 「ヘッダーに関わらず紙の端からその距離」と読む。値は絶対値で持ち、
    /// ヘッダーによる押し下げをしない(法務局の様式 29 枚。2026-09-09)
    pub top_fixed: bool,
    pub bottom_fixed: bool,
    /// Margins of the section's first page when `w:titlePg` gives it its own
    /// header and footer (or none): the body then starts and ends where those
    /// leave room. `None` means the same as the other pages (2026-09-19)
    pub first_top_mm: Option<f32>,
    pub first_bottom_mm: Option<f32>,
    /// The same for the even pages of a section that shows different headers and footers on
    /// the odd and the even pages: each page is pushed by its own part (Word starts the body
    /// below the header when the header is taller than the top margin, page by page).
    /// `None` means the same as the other pages
    pub even_top_mm: Option<f32>,
    pub even_bottom_mm: Option<f32>,
    /// **The format of the page numbers printed in this section** (docx
    /// `w:pgNumType w:fmt`, ECMA-376 17.6.12). Word's non-fiction template
    /// numbers its front matter i, ii, iii, iv (2026-10-17)
    pub page_fmt: NoteNumFmt,
    /// **The space between the header and the body** (mm), as an odt gives it
    /// (`fo:margin-bottom` of `style:header-footer-properties`). LibreOffice makes the
    /// header as tall as the larger of its height (`fo:min-height`, which `top_mm` holds) and its
    /// text plus this space. 0 for a docx: Word starts the body right under the header text
    pub header_gap_mm: f32,
    /// The same for the footer (`fo:margin-top`)
    pub footer_gap_mm: f32,
    /// Whether the text of the header and that of the footer may take that space when it is
    /// higher than its part (`style:dynamic-spacing`)
    pub gap_gives: [bool; 2],
    /// **The page borders** of the section (docx `w:pgBorders`, ECMA-376 17.6.10)
    pub borders: Option<PageBorders>,
    /// The columns of the section besides their number: the space between them, the line
    /// between them and the widths of columns that are not all equal (`w:cols`, ECMA-376 17.6.4)
    pub col_spec: ColumnSpec,
    /// The line numbers of the section (`w:lnNumType`, ECMA-376 17.6.8)
    pub line_num: LineNum,
}

/// How a page border line is drawn (the plain kinds of `ST_Border`, ECMA-376 17.18.2)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderKind {
    /// `single`, `thick` and every kind drawn as one plain line
    #[default]
    Solid,
    /// `double` and the kinds with two or three lines (`triple`, `thinThickSmallGap`, ...)
    Double,
    Dotted,
    Dashed,
    /// `dashSmallGap`
    DashSmall,
    DotDash,
    DotDotDash,
}

/// One side of the page border (`w:top`, `w:left`, `w:bottom`, `w:right` of `w:pgBorders`)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageBorder {
    pub kind: BorderKind,
    /// An art border (`w:val` is a picture name such as `apples`, `decoArch`). `w:sz` is then
    /// in points, and it is drawn as two thin lines on the edges of the band for now
    pub art: bool,
    /// The line width in points (`w:sz` is in eighths of a point; points for an art border)
    pub width_pt: f32,
    /// `w:space`: the distance in points from the page edge, or from the text margin
    pub space_pt: f32,
    /// `w:color`; `None` is `auto` (black)
    pub rgb: Option<(u8, u8, u8)>,
    /// `w:shadow` and `w:frame` are kept but not drawn
    pub shadow: bool,
    pub frame: bool,
}

/// Which pages of the section show the border (`w:display`, ECMA-376 17.18.62)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderDisplay {
    #[default]
    AllPages,
    FirstPage,
    NotFirstPage,
}

/// `w:pgBorders`. The sides are top, left, bottom, right
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PageBorders {
    pub sides: [Option<PageBorder>; 4],
    /// `w:offsetFrom="text"`: `space` counts from the text margin (else from the page edge)
    pub from_text: bool,
    /// `w:zOrder="back"`: behind the text (the default is in front)
    pub back: bool,
    pub display: BorderDisplay,
}

impl Default for PageSetup {
    fn default() -> Self {
        // A4 縦・余白 20mm(日本の事務の慣行に近い値)
        PageSetup { w_mm: 210.0, h_mm: 297.0, left_mm: 20.0, right_mm: 20.0,
                    top_mm: 20.0, bottom_mm: 20.0, columns: 1, line_pitch_pt: 0.0,
                    header_mm: HEADER_MM, footer_mm: FOOTER_MM,
                    char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false,
                    first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: NoteNumFmt::Decimal, header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: ColumnSpec::NONE, line_num: LineNum::NONE }
    }
}

/// 節の切れ目。**この段落でひとつの節が終わる**という印。
///
/// 3つを**まとめて1つにしてある**。別々の欄にすると、片方だけ更新して
/// 食い違う形の事故が必ず出る(必ず一緒に動く物なので)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SectionBreak {
    /// 保存でそのまま返す原文。**理解はしないが捨てない**の口
    /// (`anchors` と同じ持ち場)
    pub raw: String,
    /// 組版のための顔 — 行長と紙の高さを決める。
    /// **engine は docx を解析しない**ので、読み手が解いた形で受け取る
    pub page: PageSetup,
    /// `w:type="continuous"` — **改ページしない**節。
    /// 段組みを変えるためだけの節が実物には多く、そこで頁を割ると
    /// 見た目が大きく変わる(2026-08-10、pyoffice の指摘)
    pub continuous: bool,
    /// Which header and footer the section has
    pub hf: HfKey,
}

/// The key of a section in [`Document::sect_hf`]. It goes with the section's end when paragraphs
/// are added, taken out or joined. Not stated: the number of the block that holds the end, as
/// the document was made. Two sections are compared without it, as a paragraph is
#[derive(Clone, Copy, Default)]
pub struct HfKey(pub Option<usize>);

impl HfKey {
    /// The section shows the header and footer of the document itself (those of the last section)
    pub const DOCUMENT: HfKey = HfKey(Some(usize::MAX));
}

impl PartialEq for HfKey {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for HfKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HfKey")
    }
}

/// How an odt declares a face (`style:font-face`): the family type and the pitch. LibreOffice
/// picks a stand-in for a face that is not installed by them, and the stand-in has its own
/// widths and line height, so they belong to the layout (see [`Document::odf_fonts`])
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FontDecl {
    /// The name of the family, as `Run::font` has it
    pub family: String,
    /// The declaration is the one the East Asian slot (`style:font-name-asian`) names. A face
    /// is often declared once for each slot, with another family type
    pub asian: bool,
    /// `style:font-family-generic`: `roman`, `swiss`, `modern`, `decorative`, `script`, `system`
    pub generic: String,
    /// `style:font-pitch`: `fixed` or `variable`
    pub pitch: String,
}

/// A drawing resource of an odt (`draw:gradient`, `draw:hatch`, `draw:fill-image`, `draw:marker`,
/// `draw:stroke-dash`, `draw:opacity`), which graphic styles name (see [`Document::odf_draw_defs`])
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OdfDrawDef {
    /// The element as XML. The picture of a fill image stands as `{PIC}` in `xlink:href`
    pub xml: String,
    /// The picture of a `draw:fill-image`
    pub picture: Option<std::sync::Arc<Vec<u8>>>,
}

/// A section of an odt that is not shown (see [`Document::hidden_sections`])
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HiddenSection {
    /// The block of `Document::blocks` it stands before; `blocks.len()` is the end
    pub at: usize,
    /// `text:name`
    pub name: String,
    /// `text:display`: `none` or `condition`
    pub display: String,
    /// `text:condition`, kept as the file wrote it
    pub condition: String,
    /// The variables the file declared (`text:user-field-decl`: name, `office:value-type`
    /// and value), which its condition looks at; saving writes them back
    pub vars: Vec<(String, String, String)>,
    pub blocks: Vec<Block>,
}

/// **1つの節のヘッダー・フッター**(docx の sectPr の `headerReference` /
/// `footerReference`)。`title_pg` は `w:titlePg`(先頭頁だけ別)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SectionHf {
    pub header: HeadFoot,
    pub footer: HeadFoot,
    pub first_header: Option<HeadFoot>,
    pub first_footer: Option<HeadFoot>,
    pub title_pg: bool,
    /// **Different headers and footers on odd and even pages** (docx `w:evenAndOddHeaders`
    /// of the settings, ECMA-376 17.15.1.35; odt: the master page has a
    /// `style:header-left` or `style:footer-left`). When set, the even pages show
    /// `even_header` and `even_footer` (none: empty) and the odd pages show `header` and `footer`
    pub even_odd: bool,
    pub even_header: Option<HeadFoot>,
    pub even_footer: Option<HeadFoot>,
    /// **The number this section's first page carries** (docx
    /// `w:pgNumType w:start`, ECMA-376 17.6.12). `None` means the numbering
    /// runs on from the section before. The business plan e22e6b47 starts
    /// its contents section at 0, so the third sheet prints 1
    pub page_start: Option<i32>,
}

/// Which of a section's header and footer parts a page shows
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HfPart {
    /// The part for the pages that have no part of their own (the odd pages when the odd and
    /// even pages differ)
    #[default]
    Default,
    /// The first page of a section that has a first-page header and footer (`w:titlePg`,
    /// `style:header-first`)
    First,
    /// The even pages, when the odd and even pages differ (`w:evenAndOddHeaders`,
    /// `style:header-left`)
    Even,
}

impl Document {
    /// The name of the format this document uses (`:書式: 名前`), if it names one.
    ///
    /// A value that names a Word or Excel file (`:template: 送付状.docx`) is the file the text
    /// fills with data, not a format, so it gives `None` here.
    pub fn format_name(&self) -> Option<&str> {
        let n = self.template.as_deref()?;
        let l = n.to_ascii_lowercase();
        let file = [".docx", ".dotx", ".xlsx", ".xltx", ".xlsm"].iter().any(|e| l.ends_with(e));
        (!file).then_some(n)
    }

    /// Sets (`Some`) or clears (`None`) the name of the format the document uses. It is the
    /// `:書式:` line of the head for AsciiDoc and the `書式:` line of the front matter for
    /// Markdown (`markdown`). Clearing the name of a Markdown file removes its front matter when
    /// nothing else is in it, and a Markdown file never gets front matter for no name.
    pub fn set_format_name(&mut self, name: Option<&str>, markdown: bool) {
        if markdown {
            crate::md::set_format(self, name);
        } else {
            crate::adoc::set_format(self, name);
        }
    }

    /// The key in [`Document::sect_hf`] of the section that ends at the block `j`, when it has one
    pub fn sect_key(&self, j: usize) -> Option<usize> {
        let Some(Block::Para(p)) = self.blocks.get(j) else { return None };
        let k = p.sect.as_ref()?.hf.0.unwrap_or(j);
        self.sect_hf.contains_key(&k).then_some(k)
    }

    /// The header and footer of the section that ends at the block `j`
    pub fn sect_hf_of(&self, j: usize) -> Option<&SectionHf> {
        self.sect_key(j).and_then(|k| self.sect_hf.get(&k))
    }

    /// What a section break put into the section that block `bi` belongs to has for its header and
    /// footer: those of that section
    pub fn hf_key_for_break(&self, bi: usize) -> HfKey {
        crate::layout::section_hf_key_at(self, bi).map_or(HfKey::DOCUMENT, |k| HfKey(Some(k)))
    }

    /// Every header and footer the document holds, the sections' own included
    pub fn each_hf_mut(&mut self, f: &mut dyn FnMut(&mut HeadFoot)) {
        f(&mut self.header);
        f(&mut self.footer);
        for h in [&mut self.first_header, &mut self.first_footer, &mut self.even_header, &mut self.even_footer].into_iter().flatten() {
            f(h);
        }
        for s in self.sect_hf.values_mut() {
            f(&mut s.header);
            f(&mut s.footer);
            for h in [&mut s.first_header, &mut s.first_footer, &mut s.even_header, &mut s.even_footer].into_iter().flatten() {
                f(h);
            }
        }
    }

    /// The sections that show the same part of the file (a section without a header of its own has
    /// the one of the section before it, 17.10.5) show what was changed in this one
    pub fn share_hf(&mut self, key: Option<usize>, part: HfPart, footer: bool) {
        let now = self.hf_part_mut(key, part, footer).clone();
        if now.part.is_none() {
            return;
        }
        self.each_hf_mut(&mut |h| {
            if h.part != now.part || *h == now {
                return;
            }
            let plain = h.blocks.is_empty() && !now.has_table();
            *h = now.clone();
            if plain {
                h.blocks.clear();
            } else if h.blocks.is_empty() {
                h.blocks = h.paragraphs.iter().cloned().map(Block::Para).collect();
            }
        });
    }

    /// The header or footer of `part` in the section whose key in [`Document::sect_hf`] is `key`
    /// (`None`: the part the document itself holds), made when the section has none yet
    pub fn hf_part_mut(&mut self, key: Option<usize>, part: HfPart, footer: bool) -> &mut HeadFoot {
        let (h, f, fh, ff, eh, ef) = match key.and_then(|k| self.sect_hf.get_mut(&k)) {
            Some(s) => (&mut s.header, &mut s.footer, &mut s.first_header, &mut s.first_footer, &mut s.even_header, &mut s.even_footer),
            None => (&mut self.header, &mut self.footer, &mut self.first_header, &mut self.first_footer, &mut self.even_header, &mut self.even_footer),
        };
        let blank = || HeadFoot { paragraphs: vec![Paragraph::default()], ..Default::default() };
        match (part, footer) {
            (HfPart::Default, false) => h,
            (HfPart::Default, true) => f,
            (HfPart::First, false) => fh.get_or_insert_with(blank),
            (HfPart::First, true) => ff.get_or_insert_with(blank),
            (HfPart::Even, false) => eh.get_or_insert_with(blank),
            (HfPart::Even, true) => ef.get_or_insert_with(blank),
        }
    }
}

/// A drop cap as ODF states it (`style:drop-cap`): the number of lines it covers
/// (`style:lines`), of letters it takes (`style:length`; the word is taken as one letter) and the
/// distance to the text (`style:distance`)
#[derive(Debug, Clone, PartialEq)]
pub struct DropCapOdf {
    pub lines: u8,
    pub length: u8,
    pub distance_mm: f32,
    /// The character style of the capital (`style:style-name`, ODF 1.3 17.6.1)
    pub style: Option<DropCapStyle>,
}

/// The character style a drop cap names: its name, and what it says that the capital is set
/// in (the face and the format; the size is the drop cap's own, from the lines it covers)
#[derive(Debug, Clone, PartialEq)]
pub struct DropCapStyle {
    pub name: String,
    pub fmt: CharFormat,
    pub font: Option<String>,
}

/// 段の間(mm)。Word の既定(425twip ≒ 7.5mm)に合わせる
pub const COLUMN_GAP_MM: f32 = 7.5;

impl PageSetup {
    /// 行長(本文の幅)
    pub fn measure_mm(&self) -> f32 {
        (self.w_mm - self.left_mm - self.right_mm).max(10.0)
    }

    /// 段数(0 が入っていても壊れない)
    pub fn cols(&self) -> usize {
        (self.columns as usize).clamp(1, 8)
    }

    /// 1段の行長。段組みなら段の間を除いて割る(幅がそろわない段組みでは、1つ目の段の幅)
    pub fn column_measure_mm(&self) -> f32 {
        self.column_measure_at(0)
    }

    /// The space between equal columns (mm): the one the file gives, else Word's 425 twips
    pub fn column_gap_mm(&self) -> f32 {
        if self.col_spec.gap_mm > 0.0 { self.col_spec.gap_mm } else { COLUMN_GAP_MM }
    }

    /// Whether the columns have widths of their own (`w:equalWidth="0"`)
    pub fn uneven_columns(&self) -> bool {
        self.cols() > 1 && self.col_spec.widths_mm[0] > 0.0
    }

    /// The width of column `k` (counted from 0), mm
    pub fn column_measure_at(&self, k: usize) -> f32 {
        let n = self.cols();
        if self.uneven_columns() {
            return self.col_spec.widths_mm[k.min(n - 1)].max(10.0);
        }
        let n = n as f32;
        ((self.measure_mm() - self.column_gap_mm() * (n - 1.0)) / n).max(10.0)
    }

    /// The space after column `k`, mm
    pub fn column_gap_after(&self, k: usize) -> f32 {
        if self.uneven_columns() { self.col_spec.gaps_mm[k.min(7)] } else { self.column_gap_mm() }
    }

    /// Where column `k` starts, from the left margin, mm
    pub fn column_x(&self, k: usize) -> f32 {
        (0..k.min(self.cols() - 1)).map(|j| self.column_measure_at(j) + self.column_gap_after(j)).sum()
    }

    /// The `w:cols` element of this setup (ECMA-376 17.6.4, 17.6.3): empty for one column
    pub fn cols_xml(&self) -> String {
        let n = self.cols();
        let tw = |mm: f32| (mm * 1440.0 / 25.4).round() as i64;
        let sep = if self.col_spec.sep { r#" w:sep="1""# } else { "" };
        if n <= 1 {
            // One column has no element unless the file gave it a space or a line
            let space = if self.col_spec.gap_mm > 0.0 { format!(r#" w:space="{}""#, tw(self.col_spec.gap_mm)) } else { String::new() };
            return if space.is_empty() && sep.is_empty() { String::new() } else { format!("<w:cols{space}{sep}/>") };
        }
        if self.uneven_columns() {
            let mut s = format!(r#"<w:cols w:num="{n}"{sep} w:equalWidth="0">"#);
            for k in 0..n {
                if k + 1 < n {
                    s.push_str(&format!(r#"<w:col w:w="{}" w:space="{}"/>"#, tw(self.col_spec.widths_mm[k]), tw(self.col_spec.gaps_mm[k])));
                } else {
                    s.push_str(&format!(r#"<w:col w:w="{}"/>"#, tw(self.col_spec.widths_mm[k])));
                }
            }
            s.push_str("</w:cols>");
            s
        } else {
            format!(r#"<w:cols w:num="{n}" w:space="{}"{sep}/>"#, tw(self.column_gap_mm()))
        }
    }

    /// The columns a `w:cols` element describes: the number and the rest. `raw` is the text
    /// of the section (or of the element); no element is one column
    pub fn columns_of(raw: &str) -> (u8, ColumnSpec) {
        let Some(i) = raw.find("<w:cols") else { return (1, ColumnSpec::NONE) };
        let head_end = raw[i..].find('>').map_or(raw.len(), |e| i + e);
        let head = &raw[i..head_end];
        let attr = |t: &str, name: &str| -> Option<String> {
            let k = format!(" {name}=\"");
            let s = t.find(&k)? + k.len();
            let e = t[s..].find('"')? + s;
            Some(t[s..e].to_string())
        };
        let mm = |v: &str| v.trim().parse::<f32>().ok().map(|t| t * 25.4 / 1440.0);
        let on = |v: Option<String>, dflt: bool| v.map_or(dflt, |v| matches!(v.trim(), "1" | "true" | "on"));
        let body = if head.ends_with('/') { "" } else { raw[head_end..].split("</w:cols>").next().unwrap_or("") };
        let kids: Vec<(f32, f32)> = body.match_indices("<w:col ").take(8).map(|(a, _)| {
            let e = body[a..].find('>').map_or(body.len(), |e| a + e);
            let t = &body[a..e];
            (attr(t, "w:w").and_then(|v| mm(&v)).unwrap_or(0.0), attr(t, "w:space").and_then(|v| mm(&v)).unwrap_or(0.0))
        }).collect();
        let mut spec = ColumnSpec::NONE;
        spec.sep = on(attr(head, "w:sep"), false);
        spec.gap_mm = attr(head, "w:space").and_then(|v| mm(&v)).unwrap_or(0.0);
        let mut n = attr(head, "w:num").and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(1);
        if !on(attr(head, "w:equalWidth"), true) && !kids.is_empty() && kids.iter().all(|k| k.0 > 0.0) {
            n = kids.len() as u8;
            for (k, (w, g)) in kids.iter().enumerate() {
                spec.widths_mm[k] = *w;
                spec.gaps_mm[k] = *g;
            }
        }
        (n.clamp(1, 8), spec)
    }
}

/// The line numbering of a section (`w:lnNumType`, ECMA-376 17.6.8)
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LineNum {
    /// `w:countBy`: a number is shown on the lines that are a multiple of it; 0 (no attribute) is
    /// no line numbering
    pub count_by: u16,
    /// `w:start` as the file has it: the first line is numbered `start + 1`, as Word and
    /// Euro-Office write and read it (sdkjs `SectionLnNumType`)
    pub start: u32,
    /// `w:distance` between the numbers and the text, mm; 0 when the file gives none (the
    /// numbers then stand 360 twips from the text, 180 in a section of columns)
    pub distance_mm: f32,
    /// `w:restart`: 0 each page (the default), 1 each section, 2 continuous
    pub restart: u8,
}

impl LineNum {
    pub const NONE: LineNum = LineNum { count_by: 0, start: 0, distance_mm: 0.0, restart: 0 };

    /// The distance between the numbers and the text (mm) in a section of `columns` columns
    pub fn distance(&self, columns: usize) -> f32 {
        if self.distance_mm > 0.0 {
            self.distance_mm
        } else if columns > 1 {
            180.0 * 25.4 / 1440.0
        } else {
            360.0 * 25.4 / 1440.0
        }
    }

    /// The `w:lnNumType` element, empty for no numbering
    pub fn xml(&self) -> String {
        if self.count_by == 0 {
            return String::new();
        }
        let mut s = format!(r#"<w:lnNumType w:countBy="{}""#, self.count_by);
        if self.start > 0 {
            s.push_str(&format!(r#" w:start="{}""#, self.start));
        }
        if self.distance_mm > 0.0 {
            s.push_str(&format!(r#" w:distance="{}""#, (self.distance_mm * 1440.0 / 25.4).round() as i64));
        }
        match self.restart {
            1 => s.push_str(r#" w:restart="newSection""#),
            2 => s.push_str(r#" w:restart="continuous""#),
            _ => {}
        }
        s.push_str("/>");
        s
    }

    /// The numbering a section text (or one `w:lnNumType`) says; none without the element or
    /// without `w:countBy` (17.6.8: no numbering without it)
    pub fn of(raw: &str) -> LineNum {
        let Some(i) = raw.find("<w:lnNumType") else { return LineNum::NONE };
        let e = raw[i..].find('>').map_or(raw.len(), |e| i + e);
        let tag = &raw[i..e];
        let attr = |name: &str| -> Option<String> {
            let k = format!(" {name}=\"");
            let s = tag.find(&k)? + k.len();
            let e = tag[s..].find('"')? + s;
            Some(tag[s..e].to_string())
        };
        let count_by = attr("w:countBy").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0).clamp(0, u16::MAX as i64) as u16;
        if count_by == 0 {
            return LineNum::NONE;
        }
        LineNum {
            count_by,
            start: attr("w:start").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0).max(0) as u32,
            distance_mm: attr("w:distance").and_then(|v| v.trim().parse::<f32>().ok()).map_or(0.0, |t| t * 25.4 / 1440.0),
            restart: match attr("w:restart").as_deref() {
                Some("newSection") => 1,
                Some("continuous") => 2,
                _ => 0,
            },
        }
    }
}

/// What `w:cols` says besides the number of columns (ECMA-376 17.6.4)
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ColumnSpec {
    /// `w:space`: the space between equal columns, mm; 0 when the file gives none (the default
    /// of [`COLUMN_GAP_MM`] stands)
    pub gap_mm: f32,
    /// `w:sep`: a line between the columns
    pub sep: bool,
    /// The width of each column when they are not equal (`w:equalWidth="0"`, `w:col/@w:w`);
    /// 0 for all of them when the columns are equal
    pub widths_mm: [f32; 8],
    /// The space after each column then (`w:col/@w:space`)
    pub gaps_mm: [f32; 8],
}

impl ColumnSpec {
    pub const NONE: ColumnSpec = ColumnSpec { gap_mm: 0.0, sep: false, widths_mm: [0.0; 8], gaps_mm: [0.0; 8] };
}

pub use book::kinsoku::{KINSOKU_NO_END, KINSOKU_NO_START, KINSOKU_NO_START_STRICT};

/// **Which characters may not begin or end a line** (`w:kinsoku`, 17.3.1.16).
///
/// The default is the standard Japanese setting. A document can ask for the
/// strict one (`w:strictFirstAndLastChars`, 17.15.1.82) or give its own
/// lists (`w:noLineBreaksBefore` 17.15.1.59, `w:noLineBreaksAfter`
/// 17.15.1.58), which replace the default lists. The engine does not know the
/// language of a run, so the lists for Japanese apply to all text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KinsokuRules {
    /// `w:strictFirstAndLastChars`
    pub strict: bool,
    /// `w:noLineBreaksBefore` (Japanese): the characters that may not begin a line
    pub no_start: Option<String>,
    /// `w:noLineBreaksAfter` (Japanese): the characters that may not end a line
    pub no_end: Option<String>,
    /// The characters that may stand past the end of a line when the
    /// paragraph allows punctuation outside the margin. `None` is every
    /// character that may not begin a line (what Word does); LibreOffice
    /// hangs only 、。，． (`LineBreakHangingCharacters`)
    pub hanging: Option<String>,
    /// Also keep a line from breaking where the Unicode line breaking rules
    /// (UAX #14) allow no break. LibreOffice does this besides its lists
    /// (checked against its PDFs on 2026-11-03: 1365 characters, each as the
    /// first character after a line break and as the last before one, agree
    /// with "UAX #14 and the list"). On for text read from ODF, off for docx
    pub uax14: bool,
    /// The distance of the default tab stops (`w:defaultTabStop`, ECMA-376 17.15.1.25) in twips,
    /// when the document states one. Breaking a line needs it as it needs the rules above
    pub tab_twips: Option<i32>,
    /// A line that ends with a line break in a justified paragraph is spread over the width as well.
    /// Word does so unless the document says `w:doNotExpandShiftReturn` (ECMA-376 17.15.3.5), which
    /// Japanese documents do; an odt says `DoNotJustifyLinesWithManualBreak`
    pub spread_at_break: bool,
}

impl KinsokuRules {
    /// The distance of the default tab stops in twips
    pub fn tab_step(&self) -> i32 {
        self.tab_twips.filter(|t| *t > 0).unwrap_or(TAB_TWIPS)
    }

    /// **LibreOffice's Japanese setting**, which applies to text read from
    /// ODF. The three lists are copied as they are from
    /// `i18npool/source/localedata/data/ja_JP.xml` of the LibreOffice source
    /// (master, read 2026-11-03): `ForbiddenLineBeginCharacters`,
    /// `ForbiddenLineEndCharacters` and `LineBreakHangingCharacters`.
    ///
    /// The lists equal ECMA-376's strict setting except for ¢ (U+00A2) and £
    /// (U+00A3), where ECMA-376 has ￠ and ￡, and the backslash, which
    /// LibreOffice does not have.
    pub fn odf() -> Self {
        KinsokuRules {
            strict: false,
            no_start: Some("!%),.:;?]}¢°’”‰′″℃、。々〉》」』】〕ぁぃぅぇぉっゃゅょゎ゛゜ゝゞァィゥェォッャュョヮヵヶ・ーヽヾ！％），．：；？］｝｡｣､･ｧｨｩｪｫｬｭｮｯｰﾞﾟ¢".to_string()),
            no_end: Some("$([¥{£‘“〈《「『【〔＄（［｛｢£￥".to_string()),
            hanging: Some("、。，．".to_string()),
            uax14: true,
            tab_twips: None,
            spread_at_break: true,
        }
    }

    /// **高レベル (Word's strict level)**: also keeps small kana and the
    /// long vowel mark off the start of a line. Documents made in the app and
    /// AsciiDoc and Markdown documents use it (2026-12-22): small kana and ー
    /// are usually not placed at the start of a line. A docx keeps what its
    /// settings say.
    pub fn high() -> Self {
        KinsokuRules { strict: true, ..Default::default() }
    }

    /// Whether `c` may not begin a line
    pub fn bars_start(&self, c: char) -> bool {
        match &self.no_start {
            Some(l) => l.contains(c),
            None if self.strict => KINSOKU_NO_START_STRICT.contains(c),
            None => KINSOKU_NO_START.contains(c),
        }
    }

    /// Whether the Unicode line breaking rules (UAX #14) allow no break
    /// between `a` and `b`, where `before` is the character in front of `a`.
    /// Always `false` unless [`KinsokuRules::uax14`] is on
    pub fn uax14_joins(&self, before: Option<char>, a: char, b: char) -> bool {
        if !self.uax14 {
            return false;
        }
        // LibreOffice breaks after a hyphen that stands between digits
        // ("1234-5678" and "1,000-2,000" break after the hyphen; UAX #14
        // joins a hyphen to the digit after it, LB25). It does not when a
        // letter comes before the hyphen ("ab-12" stays whole). This is its
        // rule i#83229 in the line breaking data of i18npool; the cases are
        // checked in its PDFs by `tools/odt_mixed_compare.py` (2026-11-05)
        if a == '-' && (b.is_ascii_digit() || b == '-') && before.is_some_and(|c| c.is_ascii_digit()) {
            return false;
        }
        // A hyphen that follows a space begins a word ("Alpha -Gamma"), and LibreOffice does
        // not break after it, where UAX #14 allows it before a letter (checked in its PDFs,
        // 2026-11-06)
        if a == '-' && before == Some(' ') {
            return true;
        }
        // LibreOffice does not break after a slash in "licenses/permits", though UAX #14 allows
        // it (checked 2026-11-03); where it does is in [`KinsokuRules::uax14_joins_at`]. In
        // "山/天" it breaks before the slash, which UAX #14 forbids (26.8.3.1, 2026-12-26)
        if a == '/' {
            return true;
        }
        if b == '/' && a.is_alphanumeric() && crate::font::odf_script(a) == Some(true) {
            return false;
        }
        // A space may end a line before a character that is not ASCII: with
        // "ab" + space + 」 or ー, LibreOffice breaks at the space and the
        // space begins the next line, where UAX #14 would join the space to
        // the word before it (LB7) and keep 」 from beginning a line even
        // after the space (LB13). Before an ASCII ? or / it does keep them
        // together, as UAX #14 says
        //
        // A space does not end a line before a sign that follows a number
        // (% ¢ ‰ ″ ℃) either: "ab %" moves to the next line as a whole,
        // where UAX #14 would break at the space (checked 2026-11-05)
        if a == ' ' && matches!(b, '%' | '¢' | '‰' | '″' | '℃') {
            return true;
        }
        if a == ' ' && !b.is_ascii() {
            return false;
        }
        // A line may end before a full-width opening bracket, also after a letter or a digit
        // ("ab" + "（"), and between an ideograph and a quotation mark that opens or closes
        // (LibreOffice 26.8.3.1, 2026-12-26)
        let ideograph = |c: char| c.is_alphanumeric() && crate::font::odf_script(c) == Some(true);
        let full = |c: char| crate::font::odf_script(c) == Some(true) && KINSOKU_NO_END.contains(c);
        if a.is_alphanumeric() && full(b) || ideograph(a) && matches!(b, '“' | '‘') || matches!(a, '”' | '’') && ideograph(b) {
            return false;
        }
        let mut s = String::with_capacity(8);
        s.push(a);
        s.push(b);
        let at = a.len_utf8();
        let allowed = unicode_linebreak::linebreaks(&s)
            .any(|(i, o)| i == at && o == unicode_linebreak::BreakOpportunity::Allowed);
        !allowed
    }

    /// [`KinsokuRules::uax14_joins`] between the characters `i - 1` and `i` of a line, where
    /// `at(n)` is the character `n` and `next` the one at `i`.
    ///
    /// A slash may end a line before a letter when the line has no space ("文one/" + "two",
    /// "（https://a.jp/b/" + "c"). After a space the word goes to the next line as a whole, with
    /// the ideograph before it ([`KinsokuRules::slash_word`]). MEASURED on LibreOffice 26.8.3.1
    /// (2026-12-26) with 53 words in 22 widths: alone, between ideographs, and with spaces
    pub fn uax14_joins_at(&self, at: impl Fn(usize) -> char, i: usize, next: char) -> bool {
        if self.uax14 && at(i - 1) == '/' && next.is_ascii_alphabetic() {
            return (0..i).any(|k| at(k) == ' ');
        }
        self.uax14_joins(i.checked_sub(2).map(&at), at(i - 1), next)
    }

    /// How many characters at the end of a line go to the next one with a word that would break
    /// after a slash (see [`KinsokuRules::uax14_joins_at`]); 0 for any other end
    pub fn slash_word(&self, at: impl Fn(usize) -> char, len: usize, next: char) -> usize {
        if len == 0 || !self.uax14 || at(len - 1) != '/' || !self.uax14_joins_at(&at, len, next) || !next.is_ascii_alphabetic() {
            return 0;
        }
        let word = (0..len).rev().take_while(|&k| at(k).is_ascii() && at(k) != ' ').count();
        let before = (len - word).checked_sub(1).map(at);
        word + usize::from(before.is_some_and(|c| c != ' '))
    }

    /// Whether `c` may stand past the end of a line (hanging punctuation)
    pub fn hangs(&self, c: char) -> bool {
        match &self.hanging {
            Some(l) => l.contains(c),
            None => self.bars_start(c),
        }
    }

    /// Whether `c` may not end a line
    pub fn bars_end(&self, c: char) -> bool {
        match &self.no_end {
            Some(l) => l.contains(c),
            None => KINSOKU_NO_END.contains(c),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    /// 本文の流れ(段落と表が混ざる)
    pub blocks: Vec<Block>,
    /// The source text of the file the document was read from (Markdown, AsciiDoc), kept so
    /// that blocks that did not change are written as they were ([`crate::keep`])
    pub keep: Option<std::sync::Arc<crate::keep::SourceKeep>>,
    /// The same for a page read from an HTML file ([`crate::html_doc`])
    pub html_keep: Option<std::sync::Arc<crate::html_doc::HtmlKeep>>,
    /// The macros the file had (`book::macros`): never run, and not written by a save.
    /// Empty when the file had none
    pub macro_parts: Vec<String>,
    /// 文書の既定の書体(docx の `w:docDefaults`)。
    /// 段落側が指定していなければこれを使う
    pub font: Option<String>,
    /// **文書の既定の欧文の書体**(docx の `w:docDefaults` の `w:ascii`。
    /// Century など)。半角だけの段落(ページ番号のフッター)の行の高さは
    /// Word がこの書体で決める(Century 12pt は 14.6pt、ＭＳ 明朝なら 15.5pt)。
    /// 裁判所の訴状はフッターが 2 行で、この差が本文の最後の行を次の頁へ
    /// 押していた(2026-09-09)
    pub font_latin: Option<String>,
    /// **The document names its East Asian default face itself** (`w:eastAsia` or
    /// `w:eastAsiaTheme` of `w:docDefaults`). The face may be the same as the Western one;
    /// LibreOffice then has it as the East Asian face too, and its line heights for Japanese text
    /// are those of that face, where an odt that names none gets the Asian face of LibreOffice
    pub font_east_stated: bool,
    /// 文書の既定の字の大きさ(docx の `w:docDefaults` の `w:sz`)。
    /// run が `None` のときに効く。これも `None` なら [`DEFAULT_PT`]
    pub size_pt: Option<f32>,
    /// **The document's own text colour** (docx
    /// `w:docDefaults/w:rPrDefault/w:rPr/w:color`, ECMA-376 17.3.2.6).
    ///
    /// It reaches a run that no style gives a colour. Word's executive
    /// summary template says `595959` there, and its body text came out
    /// black (2026-09-21).
    pub color: Option<String>,
    /// **文書の既定の段落後の空き**(docx の `w:docDefaults/w:pPrDefault` の
    /// `w:spacing w:after`。pt)。段落が自分で言っていなければこれを使います。
    ///
    /// python-docx の型紙は 10pt を書きます。読まないと段落が全部くっつきます
    /// (2026-09-03)
    pub space_after_pt: Option<f32>,
    /// **文書の既定の行間の倍率**(同じく `w:spacing w:line` ÷ 240)。
    /// python-docx の型紙は 276/240 = 1.15 です
    pub line_spacing: Option<f32>,
    /// **文書の既定の揃え**(同じく `w:pPrDefault` の `w:jc`)。段落も、
    /// 段落スタイルも、表スタイルも揃えを言わないときに効きます。
    /// Word の入場券の型紙はここで中央寄せと言っていて、読まないと
    /// 表の中の字が全部左に寄っていました(2026-09-20)
    pub align: Option<Align>,
    /// **The document's default indents** (`w:docDefaults/w:pPrDefault/w:pPr/
    /// w:ind`, ECMA-376 17.3.1.12, 17.7.5.3). Only `left_twips`,
    /// `right_twips` and `first_line_twips` are used. They are the lowest
    /// layer of the paragraph indents (17.7.2): a style, a numbering level
    /// or the paragraph itself that states an indent wins over them. Word's
    /// "Write a non-fiction book" template says `w:firstLine="720"` there
    /// and indents the first line of every body paragraph by 36pt; we
    /// drew them flush left (2026-10-17)
    pub ind_default: StyleParaLook,
    /// **テーマの配色**(docx の `theme1.xml` の `a:clrScheme`)。
    /// 並びは `dk1 lt1 dk2 lt2 accent1..6 hlink folHlink` の12色です。
    ///
    /// 図形の色はこの名前(`<a:schemeClr val="accent1"/>`)で書いてあること
    /// が多く、読まないと Office の既定の色で出ます(2026-09-03)
    pub theme_colors: Vec<String>,
    /// **The widths of the theme's line styles** (`theme1.xml`'s
    /// `a:fmtScheme/a:lnStyleLst`, in pt, in the order they are written).
    ///
    /// A shape that states no `a:ln` of its own takes the entry its
    /// `wps:style/a:lnRef idx` names, counting from 1 (ECMA-376
    /// 20.1.4.1.20). Word's business report 4e493df5 says `idx="2"`, whose
    /// entry is `w="12700"` (1pt), and we drew the model's 1.5pt default
    /// (2026-09-21)
    pub theme_line_pt: Vec<f32>,
    /// 用紙の設定。無ければ既定(A4)
    pub page: Option<PageSetup>,
    /// 節の設定の原文(w:sectPr)。ヘッダーの参照などが入っているので、
    /// **理解はしないが捨てない**。保存でそのまま返す
    pub sect_raw: Option<String>,
    /// 脚注・文末脚注の**中身**(docx の `word/footnotes.xml` / `endnotes.xml`)。
    /// 本文側の印([`CharFormat::footnote`])と **id で繋がる**。
    ///
    /// **保存はここを見ない** — 部品は原本のまま持ち越されるので、
    /// ここは**紙面に出すためだけ**に読む(番号を振り、下の領域に組む)。
    /// 仕切り線の定義(`w:type="separator"` など)は本物の脚注ではないので入れない
    pub footnotes: Vec<Footnote>,
    /// **部品に既にある注の id**(種類つき)。仕切り線の定義も含む。
    /// 仕切りは `footnotes` に載せない — 本物の注ではないので — が、
    /// **id は取られている**。新しい注に番号を選ぶとき、ここを見ないとぶつかる
    pub note_ids_taken: Vec<(String, bool)>,
    /// 脚注の番号の書式(docx の `w:footnotePr/w:numFmt`)
    pub footnote_fmt: NoteNumFmt,
    /// 文末脚注の番号の書式(`w:endnotePr/w:numFmt`)。**脚注とは別**
    pub endnote_fmt: NoteNumFmt,
    /// ヘッダー(docx の headerN.xml)。全ページ同じもの(type="default")だけを持つ
    pub header: HeadFoot,
    /// フッター(docx の footerN.xml)
    pub footer: HeadFoot,
    /// ページの色 `RRGGBB`(docx の w:background)。画面も紙も同じ色に塗る
    pub page_color: Option<String>,
    /// 透かし(斜めの薄い字)。docx ではヘッダーの中の VML の図形になる
    pub watermark: Option<String>,
    /// 手描きの線(描画タブのペン)。docx では自由曲線の図形になる
    pub ink: Vec<Stroke>,
    /// **ページに貼り付く図形**(四角・楕円・矢印・チャートなど)。
    /// 本文を編集しても動きません — Word のページ固定の図形と同じです。
    ///
    /// 2026-08-29 発注者「docx の図形をやって」。それまで文書は
    /// [`Stroke`](手描きの筆)しか持てず、xlsx の側にだけ図形がありました
    pub shapes: Vec<DocShape>,
    /// **The content of the text boxes of a file, read as paragraphs and tables.**
    /// The key is the inside of the box's `w:txbxContent` as the anchor holds it
    /// (the raw XML stays the source for saving, ECMA-376 17.3.1); the blocks are
    /// what the box draws and what is edited. A box whose content is not here
    /// is drawn from [`DocShape`]'s plain text
    pub text_boxes: std::collections::BTreeMap<String, std::sync::Arc<Vec<Block>>>,
    /// Reads the inside of a `w:txbxContent` as blocks, as the file's reader read the others
    /// (its numbering and relationships); set by the reader of the file
    pub box_reader: BoxReader,
    /// The lists that the text boxes of a document that is no docx name: the number
    /// (`w:numId`) and the definition (`w:abstractNum`, with the same number)
    pub box_lists: Vec<(u32, String)>,
    /// Not used any more: the author of a change is held by the change itself
    /// ([`crate::Revision::author`]). Kept so that documents built with the field still compile
    pub track_author: Option<String>,
    /// 欧文のハイフネーション(docx の settings の autoHyphenation)。
    /// 日本語には掛からない(禁則で折る)。英語の語を音節で折って - を付ける
    pub hyphenate: bool,
    /// **句読点を詰めて行に収める**(docx の settings の
    /// `w:characterSpacingControl` が `compressPunctuation` か
    /// `compressPunctuationAndJapaneseKana`)。日本語の Word の既定で、
    /// 官公庁の様式 45 枚のうち 40 枚が持っていました(2026-09-09)。
    /// 行が行長を超えるとき、約物(、。（）「」・)の空きを字幅の 1/4 まで、
    /// 足りない分だけ比例して詰めます。詰めても入らなければ折ります
    pub compress_punct: bool,
    /// **段落の「自動」の空きを HTML 流(14pt)にしない**(docx の settings の
    /// `w:doNotUseHTMLParagraphAutoSpacing`)。立っていると「自動」は 5pt です。
    /// 使う所は [`Paragraph::auto_before`]
    pub no_html_auto_space: bool,
    /// Font kerning from this size up for the whole document (pt; the
    /// `w:kern` of `w:docDefaults`)
    pub kern: Option<f32>,
    /// **行末の空白を折り返す**(docx の settings の `w:compat/w:wrapTrailSpaces`)。
    /// 無いのが普通で、そのとき Word は行末の空白を紙の端を越えても置く。
    /// 立っていると余白の所で折る(288 枚のうち法務局の 7 枚。2026-09-09)
    pub wrap_trail_spaces: bool,
    /// The characters that may not begin or end a line ([`KinsokuRules`])
    pub kinsoku_rules: KinsokuRules,
    /// **Half-width characters take half a full-width one** (docx settings
    /// `w:compat/w:balanceSingleByteDoubleByteWidth`). Word then advances
    /// ASCII in an East Asian font by 0.5em whatever the font says: in the
    /// Nagoya loan form (ＭＳ Ｐゴシック, space 0.305em) Word drew every ASCII
    /// space at 0.5em (2026-09-19, measured in Word's PDF)
    pub balance_sbcs: bool,
    /// **節ごとのヘッダー・フッター**(2026-09-09)。鍵は節を終える段落のブロック番号
    /// (その段落の `sect` と対)。最後の節(文書の末尾の sectPr)は `header` /
    /// `footer` で持つ。JST の計画書は 13 の節がそれぞれ別のヘッダーを持ち、
    /// 前は最後の節の物を全頁に出していた
    pub sect_hf: std::collections::BTreeMap<usize, SectionHf>,
    /// **Hidden sections of an odt** (`text:section` with `text:display="none"`, or one
    /// whose condition hides it). They are not shown or printed; they are held so
    /// that saving an odt writes them back. Each stands before the block `at` of
    /// `blocks`. The position follows the edits that go through [`Document::splice_blocks`],
    /// [`Document::insert_block`] and [`Document::remove_block`]: blocks put in or taken out
    /// before a section move it, and a section stays between the same neighbours
    pub hidden_sections: Vec<HiddenSection>,
    /// **The layout settings of an odt** (the items of `ooo:configuration-settings` in its
    /// `settings.xml`: LibreOffice's compatibility options such as `AddParaTableSpacing`,
    /// `PrinterIndependentLayout`), as name, `config:type` and value. A file that LibreOffice
    /// made from a Word file carries the options of Word, and the lines and pages come out
    /// differently without them. `None` when the file has no such set: saving then writes the
    /// options LibreOffice gives a new document. Saving an odt writes the items back as they
    /// were; one that the file does not have stays missing (LibreOffice then takes the old
    /// default of that option)
    pub odf_compat: Option<Vec<(String, String, String)>>,
    /// The line grid of an odt is in LibreOffice's squared mode: `style:layout-grid-standard-mode`
    /// of the default page layout is not "true". Paragraphs and tables then start on the grid, and
    /// a character cell is as wide as the grid is high. An odt made from a docx is in standard mode
    pub odf_grid_squared: bool,
    /// **The document was read from an odt.** What the layout and the writer decide by the
    /// format it came from: contextual spacing follows LibreOffice's rule (the space below a
    /// paragraph that has the property is cut when the next one has the same named style; the
    /// space above a paragraph is cut only when it has the property and the paragraph above has
    /// it too, checked with LibreOffice 25.2), where a docx follows ECMA-376 17.3.1.9 (each
    /// paragraph's own property cuts its own space above and below next to a paragraph of the
    /// same style, whatever the neighbour says); a heading keeps the named style of the file
    /// (`Paragraph::style_id`) when it is not one of Heading 1 to 10
    pub odf_source: bool,
    /// The package of the odt the document was read from, so that a save leaves what was not
    /// edited as it was. `None` for every other document
    pub odf_pkg: Option<crate::verbatim::OdfPackage>,
    /// **The faces an odt declares** (`style:font-face`), for the slots the text uses them in.
    /// Saving an odt writes them back; a face that is not here is declared by its name only
    pub odf_fonts: Vec<FontDecl>,
    /// **The outline numbering of an odt** (`text:outline-style`), one entry per level (up to
    /// 10). Empty for a file that has none, and for a docx. The headings that
    /// [`Paragraph::outline_num`] marks are numbered by it, counted in the layout
    pub outline_num: Vec<OutlineLevel>,
    /// **The lists of a docx** (`w:num`, ECMA-376 17.9.15) by the number the paragraphs name
    /// ([`Paragraph::list_id`]), which the layout counts by ([`crate::ListCounts`])
    pub list_defs: std::collections::BTreeMap<u32, crate::ListDef>,
    /// **The drawing resources an odt defines** in its styles (gradients, hatches, fill images,
    /// line ends, dashes), which the graphic styles of its shapes name. Saving an odt writes
    /// them back, so that a shape keeps its fill and its line
    pub odf_draw_defs: Vec<OdfDrawDef>,
    /// **The language of East Asian text by default** (`style:language-asian` and
    /// `style:country-asian` of an odt's default style), as `ja-JP`. LibreOffice picks the lists
    /// of characters that may not begin or end a line by this language, so an odt that says
    /// another one (`en-US`) breaks its Japanese lines differently. `None`: not stated, and
    /// saving an odt writes `ja-JP`
    pub lang_asian: Option<String>,
    /// **The default language of a docx** (`w:docDefaults/w:rPrDefault/w:rPr/w:lang`,
    /// ECMA-376 17.3.2.20). A run that states no language, and whose styles state none, has
    /// this one ([`Document::run_lang`]). Nothing stated: American English
    pub lang_default: DocLang,
    /// **What the default style of an odt gives** to every paragraph and run
    /// (`style:default-style`, ODF 1.3 16.7), in the terms of a style: the layer under the
    /// named styles, which `theme::compose` puts a paragraph's styles on. Only an odt has it
    pub odf_default: (StyleLook, StyleParaLook),
    /// **先頭頁だけ別のヘッダー・フッター**(docx の `w:titlePg`)。最後の節の分。
    /// 真で `first_header` が無ければ、先頭頁のヘッダーは空
    pub title_pg: bool,
    /// **最初の頁に振る番号**(docx の `w:pgNumType w:start`、
    /// ECMA-376 17.6.12)。節を1つしか持たない文書の分です
    pub page_start: Option<i32>,
    pub first_header: Option<HeadFoot>,
    pub first_footer: Option<HeadFoot>,
    /// Odd and even pages have their own header and footer (see [`SectionHf::even_odd`]);
    /// the last section's
    pub even_odd: bool,
    pub even_header: Option<HeadFoot>,
    pub even_footer: Option<HeadFoot>,
    /// 文書の保護(docx の settings の documentProtection の w:edit)。
    /// Some("readOnly") なら読み取り専用。パスワード無しの保護は Word と
    /// 同じく「注意書き」— 解除のボタンで誰でも外せる(そう見せる)
    pub protection: Option<String>,
    /// 文書の情報(docx の docProps/core.xml)。作成者・タイトルなど
    pub props: CoreProps,
    /// **The name in the head of a native document**: `:書式: 名前` (the old keys
    /// `:template:` and `:テンプレート:` are read the same). Where the format is looked for is
    /// the app's business (the folder's `書式/`, then the shared folder, then the built-in
    /// default); the model only carries the name. It does not go into a docx. A value that
    /// names a Word or Excel file is the file the text fills with data, not a format: use
    /// [`Document::format_name`] to get the format.
    pub template: Option<String>,
    /// **文書の頭の属性**(AsciiDoc の `:名前: 値`)。読んだ順に持ちます。
    ///
    /// AsciiDoc の文書は頭に属性を並べます(`:author:` `:revdate:` など)。
    /// **知らない名前も捨てません** — 捨てると、普通の AsciiDoc を開いて
    /// 保存しただけで持ち主の書いたことが消えます(anchors や sect_raw と
    /// 同じ「理解はしないが捨てない」)。The format name is here too, and can also be
    /// read from [`Document::template`]
    pub attrs: Vec<(String, String)>,
    /// スタイル定義の**名乗りの一覧**(styles.xml から読んだ id・名前・種類)。
    /// 定義の本体は原文の styles.xml が持ち、保存で丸ごと持ち越される —
    /// ここは「どんなスタイルがあるか」を見せる写し(2026-08-12 発注者確定)
    pub styles: Vec<StyleInfo>,
    /// このアプリで**足した**スタイル。保存で styles.xml の末尾に追記する
    /// (core.xml と同じ「原文へ差す」外科術 — 作り直さない)
    pub styles_new: Vec<StyleInfo>,
    /// 縦書き(docx の sectPr の textDirection=tbRl)。
    /// 組みは fold_vertical が行を右からの列へ写す(K4)
    pub vertical: bool,
    /// **The file this document was read from has tracked changes**
    /// (ECMA-376 17.13.5: `w:ins`, `w:del`, `w:moveFrom`, `w:moveTo`, the
    /// `*PrChange` elements, the cell and numbering marks and the custom XML
    /// markers). The reader sets it from every part of the package, not only
    /// the body. The changes are held by the paragraphs, tables and runs
    /// ([`crate::revision`]) and written back on saving; the text of the model
    /// is the text as if the changes were accepted. The flag only says the file
    /// had some (it blocked saving until 2026-10-31)
    pub tracked_changes: bool,
    /// Settings of `word/settings.xml` that the editor reads and writes (kept in one place so that
    /// a new one does not change every literal of a `Document`)
    pub docx_settings: DocxSettings,
}

/// What a docx says in its settings that the model has to keep: recording of changes
/// (`w:trackRevisions`, ECMA-376 17.15.1.90) and the attributes of `w:documentProtection`
/// (17.15.1.29) besides the kind of editing it allows (`Document::protection`), which hold the
/// password: `w:cryptProviderType`, `w:cryptAlgorithmClass`, `w:cryptAlgorithmType`,
/// `w:cryptAlgorithmSid`, `w:cryptSpinCount`, `w:hash`, `w:salt` and the others
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocxSettings {
    /// The file asks for changes to be recorded while it is edited
    pub track_revisions: bool,
    /// The password attributes of `w:documentProtection`, as `(qualified name, value)` in the
    /// order of the file. Empty when the protection has no password
    pub protection_pw: Vec<(String, String)>,
}

/// スタイルの名乗り(styles.xml の w:style の id・名前・種類)と、その見た目。
/// kind は docx の type のまま: "paragraph" / "character" / "table" / "numbering"
///
/// **見た目を持てるのは「自分で作ったスタイル」だけ**です(2026-08-27)。
/// 原本から読んだスタイルの定義は持ち越すだけで触りません(据え置きの決め)。
/// 使う人が `add_style` で作った物に色や大きさを持たせられないと、
/// 自作のスタイルが名前だけの物になります。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// 字の見た目。**設定した物だけ**を持ちます(None は「言わない」)
    pub look: StyleLook,
    /// **表のスタイルが言う書式**(`w:type="table"` のときだけ中身が入ります)
    pub table: TableStyleLook,
    /// 元になるスタイルの `styleId`(docx の `w:basedOn`)。
    /// 書いていない物は自分で全部決めます
    pub based_on: Option<String>,
    /// スタイルの一覧に出さない(docx の `w:semiHidden`)。
    /// **使ったら出す**(`w:unhideWhenUsed`)は別に持ちます
    pub hidden: bool,
    /// 使ったら一覧に出す(docx の `w:unhideWhenUsed`)
    pub unhide_when_used: bool,
    /// 書き替えを禁じる(docx の `w:locked`)。文書を保護したときに効きます
    pub locked: bool,
    /// リボンのスタイルの一覧に出す(docx の `w:qFormat`)
    pub quick_style: bool,
    /// **その種類の既定のスタイルか**(docx の `w:style w:default="1"`)。
    ///
    /// `w:pStyle` を名乗らない段落はこれに従います。読まないと
    /// `docDefaults` に落ち、内閣府の面談の記録では表の書体が
    /// Meiryo UI ではなく ＭＳ 明朝になっていました(2026-09-01)。
    pub default: bool,
    /// 一覧に並べる順(docx の `w:uiPriority`)。小さいほど先
    pub priority: Option<i32>,
    /// 段落の見た目(docx の `w:pPr`)。字の見た目([`StyleLook`])と対です
    pub para: StyleParaLook,
    /// The style that a new paragraph takes after one of this style (docx `w:next`, ECMA-376
    /// 17.7.4.10; odt `style:next-style-name`), as a style id
    pub next: Option<String>,
    /// The outline level the style gives its paragraphs, 1 to 9 (odt `style:default-outline-level`,
    /// ODF 1.3 20.215)
    pub outline: Option<u8>,
    /// **The definition of a style that was read from an odt**, kept as the file has it. An odt's
    /// paragraphs hold the properties the styles gave them (the reader works the chain out), so
    /// the definition is carried over for the writer, the way a docx's `styles.xml` is carried
    /// over: the model does not touch it. For such a style `id` is `style:name` ("Heading_20_1"),
    /// `name` is `style:display-name` ("Heading 1"), `based_on` is `style:parent-style-name` and
    /// `next` is `style:next-style-name`. `look` and `para` stay empty
    pub odf: Option<OdfStyleDef>,
}

/// **A change to what a named style states**, as the app's `set_style` (the socket of the writer)
/// and a macro's `set_style_look` make it. Only the fields that are set change; the rest of the
/// style stays. For a style that was read from an odt the Western and the East Asian slot of the
/// size, the weight and the slant change together (the file states them apart, and a person who
/// changes "the size" means both)
#[derive(Debug, Clone, Default)]
pub struct StyleEdit {
    pub align: Option<Align>,
    pub space_before_pt: Option<f32>,
    pub space_after_pt: Option<f32>,
    pub size_pt: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// RRGGBB
    pub color: Option<String>,
    pub font: Option<String>,
    /// The tab stops of the style, counted from the margin (an empty list takes them away)
    pub tab_stops: Option<Vec<TabStop>>,
    /// The borders of the style and the room inside them (`Some(None)` takes the style's away)
    pub border: Option<Option<ParaBorder>>,
    /// The rules for the characters that may not begin or end a line
    pub kinsoku: Option<bool>,
}

impl StyleInfo {
    /// Make the change `e` in what the style states. The paragraphs and runs that stand on the
    /// style follow when the page is composed, and the file saved has the new definition
    pub fn apply_edit(&mut self, e: &StyleEdit) {
        let odf = self.odf.is_some();
        if let Some(a) = e.align {
            self.para.align = Some(a);
        }
        if let Some(v) = e.space_before_pt {
            self.para.space_before_pt = Some(v);
        }
        if let Some(v) = e.space_after_pt {
            self.para.space_after_pt = Some(v);
        }
        if let Some(v) = e.size_pt {
            self.look.size_pt = Some(v);
            if odf {
                self.look.size_asian_pt = Some(v);
            }
        }
        if let Some(b) = e.bold {
            self.look.bold = Some(b);
            if odf {
                self.look.bold_asian = Some(b);
            }
        }
        if let Some(b) = e.italic {
            self.look.italic = Some(b);
            if odf {
                self.look.italic_asian = Some(b);
            }
        }
        if e.underline.is_some() {
            self.look.underline = e.underline;
        }
        if e.strike.is_some() {
            self.look.strike = e.strike;
        }
        if let Some(c) = &e.color {
            self.look.color = Some(c.trim_start_matches('#').to_uppercase());
        }
        if let Some(f) = &e.font {
            self.look.font = Some(f.clone());
            if odf {
                self.look.font_latin = Some(f.clone());
            }
        }
        if let Some(t) = &e.tab_stops {
            self.para.tab_stops = t.clone();
        }
        if let Some(b) = e.border {
            self.para.border = b;
        }
        if let Some(k) = e.kinsoku {
            self.para.flags.kinsoku = Some(k);
        }
    }
}

/// A style of an odt as the file defines it (ODF 1.3, 16: `style:style` of the family paragraph
/// or text, `text:list-style`). The xml is the whole element, with the face names of the file
/// replaced by the families, the tab stops counted from the margin and the page-break
/// properties that belong to the master pages taken out, so that it can be written into any odt
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OdfStyleDef {
    pub xml: String,
    /// The `look` and `para` of the style as the file has them. The writer writes `xml` as it
    /// stands while the style's `look` and `para` equal these, and puts what was changed into it
    /// when they do not
    pub read_look: StyleLook,
    pub read_para: StyleParaLook,
}

/// **Word が「使ったときに作る」組み込みスタイル。**
///
/// Word の空の文書には 33 個しかスタイルが入っていませんが、リボンの
/// スタイル一覧にはもっと並んでいます。並んでいるだけの物(潜在スタイル)は、
/// **貼った瞬間に styles.xml へ書き足されます**。だから Word では
/// 「List Bullet が無いので貼れない」ということが起きません。
///
/// ここはその一覧です。名前を渡すと (styleId, w:name) を返します。
/// 知らない名前には `None` を返すので、打ち間違いは今までどおり断ります
/// (2026-08-27、python-docx と同じ台本を通すために足しました)。
pub fn latent_style(name: &str) -> Option<(&'static str, &'static str)> {
    // (styleId, w:name)。**両方 Word の綴りのまま**でないと、読み手が
    // 組み込みの物だと見てくれません
    const LATENT: &[(&str, &str)] = &[
        ("ListBullet", "List Bullet"),
        // **`…Char` は文字スタイル。** 見出しや副題に文字だけ当てる
        // ときに Word が作ります(2026-08-28、連載のサンプルで踏みました)
        ("SubtitleChar", "Subtitle Char"),
        ("TitleChar", "Title Char"),
        ("QuoteChar", "Quote Char"),
        ("IntenseQuoteChar", "Intense Quote Char"),
        ("Heading1Char", "Heading 1 Char"),
        ("Heading2Char", "Heading 2 Char"),
        ("Heading3Char", "Heading 3 Char"),
        ("Heading4Char", "Heading 4 Char"),
        ("Heading5Char", "Heading 5 Char"),
        ("Heading6Char", "Heading 6 Char"),
        ("Strong", "Strong"),
        ("Emphasis", "Emphasis"),
        ("IntenseEmphasis", "Intense Emphasis"),
        ("SubtleEmphasis", "Subtle Emphasis"),
        ("BookTitle", "Book Title"),
        ("Hyperlink", "Hyperlink"),
        ("ListBullet2", "List Bullet 2"),
        ("ListBullet3", "List Bullet 3"),
        ("ListNumber", "List Number"),
        ("ListNumber2", "List Number 2"),
        ("ListNumber3", "List Number 3"),
        ("ListParagraph", "List Paragraph"),
        ("Caption", "Caption"),
        ("Subtitle", "Subtitle"),
        ("IntenseQuote", "Intense Quote"),
        ("NoSpacing", "No Spacing"),
        ("Header", "header"),
        ("Footer", "footer"),
        ("FootnoteText", "footnote text"),
        ("TOCHeading", "TOC Heading"),
        ("TOC1", "toc 1"),
        ("TOC2", "toc 2"),
        ("TOC3", "toc 3"),
    ];
    LATENT
        .iter()
        .find(|(id, n)| name.eq_ignore_ascii_case(id) || name.eq_ignore_ascii_case(n))
        .copied()
}

/// スタイルが持つ**段落の**見た目(docx の `w:pPr`)。
///
/// 三択(入・切・言わない)です。「言わない」は、元になるスタイル
/// (`basedOn`)から受け継ぐという意味で、`false` を書くと**わざわざ切る**
/// ことになり、意味が違います。
impl StyleParaLook {
    /// Fill what this style does not state from the style it is based on.
    pub fn inherit(&mut self, parent_look: &StyleParaLook) {
        self.align = self.align.or(parent_look.align);
        self.space_before_pt = self.space_before_pt.or(parent_look.space_before_pt);
        self.space_after_pt = self.space_after_pt.or(parent_look.space_after_pt);
        self.auto_before = self.auto_before.or(parent_look.auto_before);
        self.auto_after = self.auto_after.or(parent_look.auto_after);
        self.line_spacing = self.line_spacing.or(parent_look.line_spacing);
        self.line_pt = self.line_pt.or(parent_look.line_pt);
        self.indent = self.indent.or(parent_look.indent.filter(|_| self.list_indent.is_none()));
        self.left_twips = self.left_twips.or(parent_look.left_twips.filter(|_| self.list_left_twips.is_none()));
        self.right_twips = self.right_twips.or(parent_look.right_twips);
        self.first_line_twips = self.first_line_twips.or(parent_look.first_line_twips.filter(|_| self.list_first_twips.is_none()));
        self.list_left_twips = self.list_left_twips.or(parent_look.list_left_twips);
        self.list_first_twips = self.list_first_twips.or(parent_look.list_first_twips);
        self.list_indent = self.list_indent.or(parent_look.list_indent);
        if !self.tabs_stated {
            if parent_look.tabs_stated {
                self.tab_stops = parent_look.tab_stops.clone();
                self.tabs_stated = true;
            } else if self.tab_stops.is_empty() {
                self.tab_stops = parent_look.tab_stops.clone();
            }
        }
        self.list = self.list.or(parent_look.list);
        self.list_no_tab = self.list_no_tab.or(parent_look.list_no_tab);
        self.list_color = self.list_color.take().or_else(|| parent_look.list_color.clone());
        self.list_size_pt = self.list_size_pt.or(parent_look.list_size_pt);
        self.list_jc = self.list_jc.or(parent_look.list_jc);
        self.list_fmt = self.list_fmt.or(parent_look.list_fmt);
        if self.list_id.is_none() {
            (self.list_id, self.list_level) = (parent_look.list_id, self.list_level.or(parent_look.list_level));
        }
        self.list_text = self.list_text.take().or_else(|| parent_look.list_text.clone());
        self.contextual_spacing = self.contextual_spacing.or(parent_look.contextual_spacing);
        self.keep_next = self.keep_next.or(parent_look.keep_next);
        self.keep_lines = self.keep_lines.or(parent_look.keep_lines);
        self.widow_control = self.widow_control.or(parent_look.widow_control);
        self.no_grid = self.no_grid.or(parent_look.no_grid);
        self.auto_space_de = self.auto_space_de.or(parent_look.auto_space_de);
        self.auto_space_dn = self.auto_space_dn.or(parent_look.auto_space_dn);
        self.flags = self.flags.or(parent_look.flags);
        self.border = self.border.or(parent_look.border);
        self.shade = self.shade.take().or_else(|| parent_look.shade.clone());
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleParaLook {
    /// 横の揃え。`None` は「言わない」(元になるスタイルから受け継ぐ)
    pub align: Option<Align>,
    /// 段落の前後の空き(pt)
    pub space_before_pt: Option<f32>,
    pub space_after_pt: Option<f32>,
    /// 前後の空きを「自動」にする(`w:beforeAutospacing` / `w:afterAutospacing`)。
    /// 意味は [`crate::Paragraph::auto_before`] と同じ
    pub auto_before: Option<bool>,
    pub auto_after: Option<bool>,
    /// 行間の倍率
    pub line_spacing: Option<f32>,
    /// **行の高さを pt で言う**(`w:spacing w:lineRule="exact"` / `"atLeast"`)。
    /// 意味は [`Paragraph::line_pt`] と同じ。一太郎から来た様式のスタイル
    /// (`w:line="230" w:lineRule="exact"`)が持ちます。読まないと 11.5pt の
    /// 行が書体なりの 13pt で送られ、8 頁が 11 頁になりました(2026-09-09)
    pub line_pt: Option<(f32, bool)>,
    /// 左のインデント段数(1段 = 全角2文字ぶん)
    pub indent: Option<u8>,
    /// **The style's left indent in twips** (`w:pPr/w:ind w:left`).
    ///
    /// `w:left` is a measure in twentieths of a point (ECMA-376 17.3.1.12),
    /// not a count of characters. [`indent`](Self::indent) rounds it to
    /// steps of two full-width characters, so `w:left="720"` became 4 em:
    /// 44pt under an 11pt face and 48pt under a 12pt one, where Word puts
    /// both at 36pt (2026-09-21, Word's ATS resume template). The exact
    /// value is kept here and wins.
    /// **The indent the style's numbering level brings** (`w:numPr/w:numId`
    /// into `w:lvl/w:pPr/w:ind`, ECMA-376 17.9.6), kept apart from the
    /// style's own `w:ind`. Numbering sits below the paragraph styles in the
    /// order of ECMA-376 17.7.2, and a paragraph that removes the numbering
    /// (`w:numId w:val="0"`) does not take it
    pub list_left_twips: Option<i32>,
    pub list_first_twips: Option<i32>,
    /// The same indent as a step count, for [`Self::indent`]
    pub list_indent: Option<u8>,
    pub left_twips: Option<i32>,
    /// **The style's right indent in twips** (`w:pPr/w:ind w:right`,
    /// ECMA-376 17.3.1.12). It shortens the line the same way the body's
    /// own `w:ind w:right` does. Word's ATS resume template writes it on
    /// the Normal style only, and the body wrapped 25pt too wide without
    /// it (2026-09-21).
    pub right_twips: Option<i32>,
    /// 1行目の字下げ(twip。負はぶら下げ)
    pub first_line_twips: Option<i32>,
    /// **The style's tab stops** (`w:pPr/w:tabs/w:tab w:pos`, ECMA-376
    /// 17.3.1.37 and 17.3.1.38, in twips from the left text margin).
    ///
    /// Word's ATS resume template puts the three Skills columns on a
    /// style with `w:pos="3874"` and `w:pos="7027"` and writes only
    /// `<w:tab/>` in the body, so without this the three ran together
    /// (2026-09-21).
    pub tab_stops: Vec<TabStop>,
    /// **The style states its tab stops** (an odt's `style:tab-stops`, empty or not). An empty
    /// list that is stated cancels the tab stops of the styles it stands on, where an empty list
    /// that is not stated leaves them (LibreOffice 25.2)
    pub tabs_stated: bool,
    /// **箇条書きの種類**(docx の `w:pPr/w:numPr/w:numId` を
    /// `numbering.xml` で引いた結果)。
    ///
    /// python-docx の `add_paragraph(style="List Bullet")` は本文に
    /// `w:numPr` を書きません。行頭文字も番号もスタイルの側にあります。
    /// 読まないと、箇条書きが**ただの段落**になります(2026-09-03)
    pub list: Option<ListKind>,
    /// **No tab between the mark and the text**, when the style names the
    /// list (docx `w:lvl/w:suff`, ECMA-376 17.9.28)
    pub list_no_tab: Option<bool>,
    /// **The colour of the list mark**, when the style names the list
    /// (docx `w:lvl/w:rPr/w:color`)
    pub list_color: Option<String>,
    /// **The size of the list mark**, when the style names the list
    /// (docx `w:lvl/w:rPr/w:sz`, pt)
    pub list_size_pt: Option<f32>,
    /// The alignment of the mark, when the style names the list ([`Paragraph::list_jc`])
    pub list_jc: Option<f32>,
    /// **番号の形**(`w:numFmt`、ECMA-376 17.18.59)
    pub list_fmt: Option<ListNumFmt>,
    /// **どの番号付け(`w:numPr/w:numId`)か。** 同じ番号の段落は、間に
    /// ほかの段落を挟んでも数が続きます
    pub list_id: Option<u32>,
    /// The level of the list (`w:numPr/w:ilvl`)
    pub list_level: Option<u8>,
    /// その印の字(`w:lvlText`。`●` や `1.`)。無ければ種類なりの既定
    pub list_text: Option<String>,
    /// **同じスタイルの段落が続く間は、前後の空きを入れない**
    /// (docx の `w:pPr/w:contextualSpacing`)。
    ///
    /// 箇条書きの項目どうしが離れないための指定です。読まないと、
    /// 文書の既定の「段落後 10pt」が項目ごとに入って間延びします
    /// (2026-09-03)
    pub contextual_spacing: Option<bool>,
    /// **次の段落と同じ頁に置く**(`w:keepNext`、ECMA-376 17.3.1.15)。
    /// 見出しのスタイルがよく持ちます
    pub keep_next: Option<bool>,
    /// **All the lines on one page** (`w:keepLines`, 17.3.1.14)
    pub keep_lines: Option<bool>,
    /// **1 行だけを頁の境に残さない**(`w:widowControl`、17.3.1.44)
    pub widow_control: Option<bool>,
    /// **行グリッドに合わせない**(docx の `w:pPr/w:snapToGrid w:val="0"`)。
    /// 日本語の Word のヘッダー・フッター・表の文字などのスタイルが持ちます
    /// (官公庁の様式 45 枚で 80 か所。2026-09-09)
    pub no_grid: Option<bool>,
    /// `w:autoSpaceDE` / `w:autoSpaceDN` of the style ([`Paragraph::auto_space_de`])
    pub auto_space_de: Option<bool>,
    pub auto_space_dn: Option<bool>,
    /// The line breaking rules and the direction ([`Paragraph::flags`])
    pub flags: ParaFlags,
    /// **段落の罫線**(docx の `w:pPr/w:pBdr`)。
    ///
    /// python-docx の既定の型紙では、題(`Title`)の下の線がここにあります。
    /// 本文には1文字も書いてありません
    pub border: Option<ParaBorder>,
    /// **The paragraph's band** (docx `w:pPr/w:shd w:fill`, ECMA-376
    /// 17.3.1.31), when the style names it and the paragraph does not.
    ///
    /// Word's booklet template puts the green bar behind every `Heading 1`
    /// here and writes nothing in the body (2026-09-21).
    pub shade: Option<String>,
}

/// The three languages of `w:lang` (ECMA-376 17.3.2.20), each as a tag such as `ja-JP`.
/// `None` is not stated
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocLang {
    /// `w:val`: the language of Latin text
    pub val: Option<String>,
    /// `w:eastAsia`: the language of East Asian text
    pub east_asia: Option<String>,
    /// `w:bidi`: the language of complex script text
    pub bidi: Option<String>,
}

/// スタイルが持つ字の見た目(docx の `w:rPr`)。三択(入・切・言わない)です。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleLook {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// 字の大きさ(pt)
    pub size_pt: Option<f32>,
    /// 字の色(RRGGBB)
    pub color: Option<String>,
    /// **The style states the automatic colour** (`w:color w:val="auto"`,
    /// ECMA-376 17.3.2.6), with `color` empty. It stops the colour of the
    /// styles it is based on and of the document's defaults. The Normal
    /// style of Word's engagement card says `auto` over a white
    /// `w:docDefaults`, and Word prints the text black (2026-10-16)
    pub color_auto: bool,
    /// 書体の名前
    pub font: Option<String>,
    /// **欧文の書体**(docx の `w:rFonts` の `w:ascii`。`font` は和文の
    /// `w:eastAsia`、無ければ `w:ascii`)。日本語の Word の「標準」は
    /// ascii=Century / eastAsia=ＭＳ 明朝 で、和文の run に Century を当てると
    /// 字幅が 0.7em になり 1 行の字数が 4 割増える(北陸地方整備局の注記表。
    /// 2026-09-09)。書体の無い run は字の種類でどちらかを受ける
    pub font_latin: Option<String>,
    /// 背景の塗り(RRGGBB)
    pub fill: Option<String>,
    /// All capitals (`w:caps`)
    pub caps: Option<bool>,
    /// Character spacing (`w:rPr/w:spacing`, pt per character)
    pub spacing_pt: Option<f32>,
    /// Theme font names (`w:asciiTheme` and `w:eastAsiaTheme`, such as
    /// "majorHAnsi"). The reader resolves them through theme1.xml into
    /// `font_latin` and `font`; they stay here for the record
    pub font_theme: Option<String>,
    pub font_theme_ea: Option<String>,
    /// Font kerning from this size up (pt; `w:kern`)
    pub kern: Option<f32>,
    /// The language of Latin text (`w:lang w:val`, ECMA-376 17.3.2.20), as the file writes it
    /// (`en-US` is kept: it overrides a document default of another language)
    pub lang: Option<String>,
    /// **The East Asian slot of an odt's text properties** (ODF 1.3 20.2xx
    /// `style:font-size-asian`, `style:font-weight-asian`, `style:font-style-asian`): an odt
    /// states the size, the weight and the slant of Western and of East Asian text apart. The
    /// slot of a run is its text's script. `size_pt`, `bold` and `italic` are the Western ones;
    /// `font` is the East Asian face and `font_latin` the Western one (as for a docx)
    pub size_asian_pt: Option<f32>,
    pub bold_asian: Option<bool>,
    pub italic_asian: Option<bool>,
    /// The language of East Asian text (`style:language-asian` and `style:country-asian`), as a
    /// tag such as `ja-JP`; `lang` is that of the other text
    pub lang_asian: Option<String>,
}

impl StyleLook {
    /// 何も言っていないか(何も無ければ `w:rPr` を書きません)
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// 文書の情報(core properties)。空の欄は書かない
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CoreProps {
    pub creator: String,
    pub title: String,
    pub keywords: String,
    pub subject: String,
    pub description: String,
}

/// **ページに貼り付く図形1つ。** 座標はそのページの中の mm(紙の左上が原点)。
///
/// 形・塗り・線・中の文字は [`book::SheetShape`] をそのまま使います。
/// 表と文書で図形の形が食い違わないためです — 組む所も
/// [`paper::grid`] の同じ1本を通ります。
///
/// `look` の `at` と `dx_px` / `dy_px` は**使いません**。文書の図形は
/// セルに留めるのではなく、ページの上の mm で置くからです。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DocShape {
    /// 何ページ目か(0始まり)
    pub page: usize,
    /// ページの左上からの mm
    pub x_mm: f32,
    pub y_mm: f32,
    /// 大きさ(mm)
    pub w_mm: f32,
    pub h_mm: f32,
    /// 形・塗り・線・中の文字
    pub look: book::SheetShape,
    /// **Where this drawing sits in the shape tree of its group.**
    ///
    /// A group draws its children in the order the file lists them, and
    /// that order is the z order (ECMA-376 20.1.2.2.x). 0 means "not a
    /// group's child": those keep the old layer, under the pictures. A
    /// group's children count from 1, in file order, and are drawn against
    /// the floating pictures of the same group by this number.
    pub z: i32,
    /// The blocks of the box's text when it is a text box of a file
    /// ([`Document::text_boxes`]): the page draws them as it draws the body, in place of
    /// `look.text`
    pub boxed: Option<std::sync::Arc<Vec<Block>>>,
}

/// 手描きの1筆。座標は**そのページの中**の mm(紙の左上が原点)。
/// ページに貼り付く(本文を編集しても動かない)— Word のページ固定の図形と同じ。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stroke {
    /// 何ページ目か(0始まり)
    pub page: usize,
    /// 蛍光ペンか(太く・薄く・文字の下に描く)
    pub highlighter: bool,
    /// 筆の通り道(mm)
    pub points: Vec<(f32, f32)>,
}

impl Stroke {
    /// 筆の通り道の外接する四角(mm)。`(x0, y0, x1, y1)`
    pub fn bbox(&self) -> Option<(f32, f32, f32, f32)> {
        let mut it = self.points.iter();
        let (x, y) = it.next()?;
        let (mut x0, mut y0, mut x1, mut y1) = (*x, *y, *x, *y);
        for (x, y) in it {
            x0 = x0.min(*x);
            y0 = y0.min(*y);
            x1 = x1.max(*x);
            y1 = y1.max(*y);
        }
        Some((x0, y0, x1, y1))
    }
}

/// **筆の線を SVG にする**(2026-08-18)。
///
/// ネイティブ文書(.adoc)は手描きの線を持てないので、保存のときに絵に
/// します。`image::` で置けば、HTML にも PDF にも docx にも画像として乗り、
/// 後から消せます。独自の書き方を1つも足さずに済むのが選んだ理由です。
///
/// 座標は mm。返るのは(SVG の字, 幅 mm, 高さ mm)で、線が1本も無ければ
/// `None`。太さと色は画面の筆と同じです(ペン 0.45mm の濃紺、蛍光ペン
/// 3mm の薄い黄)。
pub fn strokes_to_svg(strokes: &[&Stroke]) -> Option<(String, f32, f32)> {
    // 外接する四角。線の太さのぶんだけ外へ広げる(端が切れないように)
    let mut bb: Option<(f32, f32, f32, f32)> = None;
    for st in strokes {
        let Some((ax, ay, bx, by)) = st.bbox() else { continue };
        let half = if st.highlighter { 1.5 } else { 0.25 };
        let (ax, ay, bx, by) = (ax - half, ay - half, bx + half, by + half);
        bb = Some(match bb {
            None => (ax, ay, bx, by),
            Some((x0, y0, x1, y1)) => (x0.min(ax), y0.min(ay), x1.max(bx), y1.max(by)),
        });
    }
    let (x0, y0, x1, y1) = bb?;
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.2}mm\" height=\"{h:.2}mm\" \
viewBox=\"0 0 {w:.2} {h:.2}\">"
    );
    for st in strokes {
        if st.points.is_empty() {
            continue;
        }
        let mut d = String::new();
        for (i, (x, y)) in st.points.iter().enumerate() {
            let mark = if i == 0 { 'M' } else { 'L' };
            d.push_str(&format!("{mark}{:.2} {:.2} ", x - x0, y - y0));
        }
        let (colour, weight, alpha) = if st.highlighter {
            ("#FFE65A", 3.0, 0.35)
        } else {
            ("#1C3B52", 0.45, 1.0)
        };
        s.push_str(&format!(
            "<path d=\"{}\" fill=\"none\" stroke=\"{colour}\" stroke-width=\"{weight}\" \
stroke-opacity=\"{alpha}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            d.trim_end()
        ));
    }
    s.push_str("</svg>");
    Some((s, w, h))
}

/// ヘッダー・フッター(1節ぶん)。
///
/// **paragraphs が空 = 持っていない(または編集できない)。**
/// 空のヘッダーを表すときは、空のランを持つ段落を1つ置く —
/// この区別で「触っていない部品を保存で書き潰さない」を守る。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeadFoot {
    pub paragraphs: Vec<Paragraph>,
    /// 読み込んだ docx での部品名(`word/header1.xml` 等)。
    /// 保存で同じ部品へ書き戻す。None で paragraphs があれば新しい部品を作る
    pub part: Option<String>,
    /// **この部品に錨を下ろした図形の原文。** 段落と同じ「理解はしないが
    /// 捨てない」で、`w:drawing` を丸ごと控えます。
    ///
    /// 紙の飾り枠はここに入ります。内閣府の面談の記録は、紙の全面の
    /// 長方形をヘッダーに置いていて、前は捨てていました
    /// (2026-09-01 発注者「document_4 でも囲みが表示できていない」)。
    /// **すべての紙に出します** — ヘッダーとはそういうものです
    pub anchors: Vec<String>,
    /// For each of `anchors`, the index (among the part's paragraphs) of the
    /// paragraph that holds it. A shape placed relative to its paragraph
    /// starts below the paragraphs before it. May be shorter than `anchors`
    /// (a missing entry means the first paragraph).
    pub anchor_para: Vec<usize>,
    /// **表を持つヘッダー・フッターの中身**(2026-09-20)。`paragraphs` は
    /// 段落を平らに並べた物で、表の枠と欄の位置を持てません。表のある部品
    /// (Word のテンプレートの多くが日付・題・頁番号を 1 行の表に入れます)は
    /// ここに元のブロックをそのまま持ち、[`crate::layout_hf`] が本文と同じ
    /// 組み方で組みます。表の無い部品では空です
    pub blocks: Vec<Block>,
}

impl HeadFoot {
    pub fn has_table(&self) -> bool {
        self.blocks.iter().any(|b| matches!(b, Block::Table(_)))
    }

    /// The paragraphs of a cell (the table among those of the part, the row and the column), or
    /// with `None` those that stand outside the tables
    pub fn paras_at(&self, cell: Option<(usize, usize, usize)>) -> &[Paragraph] {
        let Some((t, r, c)) = cell else { return &self.paragraphs };
        let table = self.blocks.iter().filter_map(|b| match b { Block::Table(t) => Some(t), _ => None }).nth(t);
        table.and_then(|t| t.rows.get(r)?.get(c)).map_or(&[], |c| &c.paragraphs)
    }

    /// Changes the paragraphs [`HeadFoot::paras_at`] gives; the blocks follow them. `at` is the
    /// byte of their text where the change begins, when it is known
    pub fn edit_paras<R: Default>(&mut self, cell: Option<(usize, usize, usize)>, at: Option<usize>, f: impl FnOnce(&mut Vec<Paragraph>) -> R) -> R {
        let Some((t, r, c)) = cell else {
            let mut end = 0;
            let k = at.map(|at| {
                self.paragraphs.iter().take_while(|p| {
                    end += p.text_len() + 1;
                    end <= at
                }).count()
            });
            let out = f(&mut self.paragraphs);
            self.sync_blocks(k);
            return out;
        };
        let table = self.blocks.iter_mut().filter_map(|b| match b { Block::Table(t) => Some(t), _ => None }).nth(t);
        table.and_then(|t| t.rows.get_mut(r)?.get_mut(c)).map_or_else(R::default, |c| f(&mut c.paragraphs))
    }

    /// The blocks take the paragraphs as they are now. The tables stay between the paragraphs they
    /// stood between: those before the first paragraph that changed (`at`, else found by comparing)
    /// and those after the last one keep their neighbours
    pub fn sync_blocks(&mut self, at: Option<usize>) {
        if self.blocks.is_empty() {
            return;
        }
        let new = &self.paragraphs;
        let old: Vec<&Paragraph> = self.blocks.iter().filter_map(|b| match b { Block::Para(p) => Some(p), _ => None }).collect();
        let least = old.len().min(new.len());
        let head = (0..least).take_while(|&i| *old[i] == new[i]).count();
        let tail = (0..least - head).take_while(|&i| *old[old.len() - 1 - i] == new[new.len() - 1 - i]).count();
        if head == old.len() && head == new.len() {
            return;
        }
        let (n_old, n_new) = (old.len(), new.len());
        let mut out = Vec::with_capacity(self.blocks.len() + n_new - least);
        let (mut before, mut put) = (0, 0);
        for b in &self.blocks {
            match b {
                Block::Para(_) => before += 1,
                Block::Table(_) => {
                    let at = match at {
                        Some(k) if before <= k => before.min(n_new),
                        Some(k) => (before + n_new).saturating_sub(n_old).clamp((k + 1).min(n_new), n_new),
                        None if before >= n_old - tail => before + n_new - n_old,
                        None => before.min(n_new - tail),
                    };
                    out.extend(new[put..at.max(put)].iter().cloned().map(Block::Para));
                    put = at.max(put);
                    out.push(b.clone());
                }
            }
        }
        out.extend(new[put..].iter().cloned().map(Block::Para));
        self.blocks = out;
    }
}

/// ページ番号の印(docx の PAGE フィールド)。ヘッダー・フッターの文中に
/// この1字で置き、組むとき([`layout_hf`])にそのページの番号の字になる。
/// 私用領域の字なので普通の本文と衝突しない。
pub const PAGE_MARK: char = '\u{E000}';

/// ページ数(総頁)の印(docx の NUMPAGES フィールド)。扱いは [`PAGE_MARK`] と同じ。
pub const PAGES_MARK: char = '\u{E001}';

/// 段落の列を編集用の平文にする(区切りは改行)。セル・ヘッダーの編集で使う。
pub fn paras_text(paras: &[Paragraph]) -> String {
    paras
        .iter()
        .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Puts a line break (`w:br`, ECMA-376 17.3.3.1) into the paragraph at the byte `at` of the text
/// of `paras`. It is a line feed in a run, where the end of a paragraph is the end of a
/// [`Paragraph`]
pub fn insert_line_break(paras: &mut Vec<Paragraph>, at: usize) {
    let mut d = Document { blocks: std::mem::take(paras).into_iter().map(Block::Para).collect(), ..Default::default() };
    d.insert_line_break(at);
    *paras = d.blocks.into_iter().filter_map(|b| match b { Block::Para(p) => Some(p), Block::Table(_) => None }).collect();
}

/// [`Document::join_line_breaks`] for the paragraphs of a cell
pub fn join_line_breaks(paras: &mut Vec<Paragraph>, at: usize, frag: &Fragment) {
    let mut d = Document { blocks: std::mem::take(paras).into_iter().map(Block::Para).collect(), ..Default::default() };
    d.join_line_breaks(at, frag);
    *paras = d.blocks.into_iter().filter_map(|b| match b { Block::Para(p) => Some(p), Block::Table(_) => None }).collect();
}

/// [`set_paras_text`] for a text that was edited in one place ([`crate::Editor::last_splice`]).
/// The paragraphs of a cell are then edited as those of the body are
pub fn set_paras_text_at(paras: &mut Vec<Paragraph>, text: &str, last: Option<crate::edit::Splice>) {
    if paras_text(paras) == text {
        return;
    }
    if let (Some(s), false) = (last, paras.is_empty()) {
        let mut d = Document { blocks: std::mem::take(paras).into_iter().map(Block::Para).collect(), ..Default::default() };
        let fits = d.splice_fits(text, s);
        if fits {
            d.splice_text(s.start, s.end, &text[s.start..s.start + s.len]);
        }
        *paras = d.blocks.into_iter().filter_map(|b| match b { Block::Para(p) => Some(p), Block::Table(_) => None }).collect();
        if fits {
            return;
        }
    }
    set_paras_text(paras, text);
}

/// Puts a plain text back into paragraphs. A paragraph takes the look of the one that stood in
/// its place (the same rule as `set_body_text`)
pub fn set_paras_text(paras: &mut Vec<Paragraph>, text: &str) {
    // The same text: nothing to do. Rebuilding the paragraphs would flatten the
    // runs to one look (and lose their tracked changes) for a cell that was
    // only looked at
    if paras_text(paras) == text {
        return;
    }
    let old = std::mem::take(paras);
    let old_text = paras_text(&old);
    // The paragraphs that stand at the head and at the tail of both lists and say the same
    // are the same paragraphs; those between are paired in order
    let new_texts: Vec<&str> = text.split('\n').collect();
    let old_texts: Vec<String> = old.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
    let (n_old, n_new) = (old.len(), new_texts.len());
    let head = (0..n_old.min(n_new)).take_while(|&i| old_texts[i] == new_texts[i]).count();
    let tail = (0..n_old.min(n_new) - head).take_while(|&i| old_texts[n_old - 1 - i] == new_texts[n_new - 1 - i]).count();
    let pair = |i: usize| -> Option<usize> {
        if i < head {
            Some(i)
        } else if i >= n_new - tail {
            Some(n_old - (n_new - i))
        } else {
            (head + (i - head) < n_old - tail).then_some(head + (i - head))
        }
    };
    *paras = new_texts
        .iter()
        .copied()
        .enumerate()
        .map(|(i, s)| {
            // **A paragraph the text adds takes the look of the last one**,
            // as a paragraph made with Enter does in Word, and not the plain
            // defaults. Typing three paragraphs into the motivation cell of
            // the Tokyo Hello Work resume left the second and third at the
            // document's default size, without the cell's indent
            // (2026-09-23). What belongs to one place only (pictures, marks,
            // comments, bookmarks, a section break, a nested table) stays
            // with the paragraph it was in, as `splice_text` does
            let mut p = match pair(i).and_then(|k| old.get(k)) {
                Some(q) => q.clone(),
                None => {
                    let mut q = old.last().cloned().unwrap_or_default();
                    q.anchors = Vec::new();
                    q.images = Vec::new();
                    q.images_new = Vec::new();
                    q.comments = Vec::new();
                    q.bookmarks = Vec::new();
                    q.fields = Vec::new();
                    q.rev.deleted = Vec::new();
                    q.rev.mark = Vec::new();
                    (q.sdt_open, q.sdt_close) = (Vec::new(), 0);
                    q.sect = None;
                    q.nested = None;
                    q
                }
            };
            let (pt, font, fmt) = p
                .runs
                .first()
                .map(|r| (r.size_pt, r.font.clone(), r.fmt.clone()))
                .unwrap_or((None, None, CharFormat::default()));
            // **The runs keep their looks**: the text that is the same at the head and at the
            // tail stays in its runs, and only the changed middle is replaced. A cell of bold
            // and plain words became all bold after one typed character, when the one run
            // took the look of the first
            p.runs = match pair(i).and_then(|k| old_texts.get(k).map(|t| (k, t))) {
                Some((_, t)) if t == s => p.runs,
                Some(_) if !p.runs.is_empty() => replace_in_runs(&p.runs, s),
                _ => vec![Run { text: s.to_string(), size_pt: pt, font, fmt }],
            };
            p
        })
        .collect();
    // The bookmark marks follow the text: the change is one replacement
    // (the common head and tail of the two texts are left out)
    let (a, b, n) = crate::bookmark::diff_range(&old_text, text);
    let old_refs: Vec<&Paragraph> = old.iter().collect();
    crate::bookmark::remap_marks(&old_refs, paras, 0, a, b, n);
}

impl Document {
    /// **文書に出てくる字を全部、順に見る**(表の中も含む)。
    ///
    /// 書体を選ぶときに使います。どの文字の種類が要るかは、文中の字を
    /// 見ないと分かりません([`crate::font::for_text`])。
    pub fn texts(&self) -> impl Iterator<Item = &str> + '_ {
        self.blocks.iter().flat_map(|b| b.texts())
    }

    /// The characters of [`texts`](Self::texts)
    pub fn chars(&self) -> impl Iterator<Item = char> + '_ {
        self.texts().flat_map(|t| t.chars())
    }
    /// 段落だけを順に見る(組版は v0 では段落のみを組む)
    pub fn paragraphs(&self) -> impl Iterator<Item = &Paragraph> {
        self.blocks.iter().filter_map(|b| match b {
            Block::Para(p) => Some(p),
            Block::Table(_) => None,
        })
    }
    /// 段落を書ける形で順に見る(表は飛ばす — [`paragraphs`](Self::paragraphs)
    /// と同じ数え方なので、番号がそのまま通じる)。
    pub fn paragraphs_mut(&mut self) -> impl Iterator<Item = &mut Paragraph> {
        self.blocks.iter_mut().filter_map(|b| match b {
            Block::Para(p) => Some(p),
            Block::Table(_) => None,
        })
    }
    pub fn tables(&self) -> impl Iterator<Item = &Table> {
        self.blocks.iter().filter_map(|b| match b {
            Block::Table(t) => Some(t),
            Block::Para(_) => None,
        })
    }
    pub fn push_para(&mut self, p: Paragraph) {
        self.blocks.push(Block::Para(p));
    }

    /// Makes [`Self::text_boxes`] agree with the drawings after one was edited: the boxes whose
    /// content is not there are read, and the ones no drawing holds are dropped. Nothing happens
    /// for a document with no reader (the boxes of such a document are drawn from their plain text)
    pub fn sync_text_boxes(&mut self) {
        let Some(read) = self.box_reader.0.clone() else { return };
        let sources = self.text_box_sources();
        self.text_boxes.retain(|k, _| sources.contains(k));
        for c in sources {
            if let std::collections::btree_map::Entry::Vacant(e) = self.text_boxes.entry(c) {
                let blocks = read(e.key());
                e.insert(std::sync::Arc::new(blocks));
            }
        }
    }

    /// The inside of every `w:txbxContent` the document's drawings hold, each once: the
    /// body, the cells of its tables and its headers and footers (the drawing and the copy for
    /// older readers in `mc:Fallback` give one each). [`Document::text_boxes`] has the blocks
    /// of each
    pub fn text_box_sources(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        self.each_anchor(&mut |x| {
            for c in crate::txbx::text_box_contents(x) {
                if !out.iter().any(|o| o == c) {
                    out.push(c.to_string());
                }
            }
        });
        out
    }

    /// Every drawing the document's paragraphs hold, as its XML: the body, the cells of its
    /// tables and its headers and footers
    pub fn each_anchor(&self, f: &mut dyn FnMut(&str)) {
        let mut xmls: Vec<&str> = Vec::new();
        fn para<'a>(p: &'a Paragraph, xmls: &mut Vec<&'a str>) {
            xmls.extend(p.anchors.iter().map(String::as_str));
            xmls.extend(p.images_new.iter().filter_map(|i| i.shape.as_deref()));
        }
        fn blocks<'a>(bs: &'a [Block], xmls: &mut Vec<&'a str>) {
            for b in bs {
                match b {
                    Block::Para(p) => para(p, xmls),
                    Block::Table(t) => t.all_paragraphs().into_iter().for_each(|p| para(p, xmls)),
                }
            }
        }
        blocks(&self.blocks, &mut xmls);
        let mut parts: Vec<&HeadFoot> = vec![&self.header, &self.footer];
        parts.extend(self.first_header.iter().chain(self.first_footer.iter()));
        parts.extend(self.even_header.iter().chain(self.even_footer.iter()));
        for h in self.sect_hf.values() {
            parts.extend([&h.header, &h.footer]);
            parts.extend(h.first_header.iter().chain(h.first_footer.iter()));
            parts.extend(h.even_header.iter().chain(h.even_footer.iter()));
        }
        for hf in parts {
            xmls.extend(hf.anchors.iter().map(String::as_str));
            hf.paragraphs.iter().for_each(|p| para(p, &mut xmls));
            blocks(&hf.blocks, &mut xmls);
        }
        xmls.into_iter().for_each(f);
    }

    /// 本文を編集用のプレーンテキストにする(表は含めない)。
    /// 段落の区切りは改行。編集はこの形で行い、保存時に段落へ戻す。
    pub fn body_text(&self) -> String {
        self.paragraphs()
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// 編集後のテキストを本文へ写す。
    ///
    /// **1回の編集は、連続した1箇所の置き換え**(打鍵・削除・貼り付け・
    /// IME の確定・undo の1手、すべてそう)。だから頭と尻尾の共通部分を
    /// 除けば、その1箇所が分かる。そこだけを run の構造に写すので、
    /// **run の境(部分書式)・段落の性質・表の位置が編集で流されない**
    /// (以前の「段落番号で写す」方式は、段落の増減で下の性質がずれ、
    /// 表が末尾へ動いていた)。
    /// The named fields (`w:tag`) of the body and of the table cells as
    /// `(name, text now)`, one per field, in reading order. A field that is
    /// split over several runs counts once. Field kinds' own default tags
    /// (a tag equal to the kind name) are not names a person gave.
    pub fn sdt_values(&self) -> Vec<(String, String)> {
        fn scan(p: &Paragraph, out: &mut Vec<(String, String)>) {
            let mut i = 0;
            while i < p.runs.len() {
                let Some(sd) = p.runs[i].fmt.sdt.as_deref() else {
                    i += 1;
                    continue;
                };
                let tag = sd.tag.clone();
                let start = i;
                while i < p.runs.len() && p.runs[i].fmt.sdt.as_deref().is_some_and(|s| s.tag == tag) {
                    i += 1;
                }
                if !tag.is_empty() && tag != sd.kind.as_tag() {
                    out.push((tag, p.runs[start..i].iter().map(|r| r.text.as_str()).collect()));
                }
            }
        }
        let mut out = Vec::new();
        for b in &self.blocks {
            match b {
                Block::Para(p) => scan(p, &mut out),
                Block::Table(t) => {
                    for p in t.all_paragraphs() {
                        scan(p, &mut out);
                    }
                }
            }
        }
        out
    }

    /// 名前(`w:tag`)の付いた記入欄に字を入れる。返りは書いた欄の数。
    ///
    /// 同じ名前の欄が何か所あっても全部に書きます(表紙と2枚目に同じ欄が
    /// ある様式のため)。欄が複数の run に割れていれば、最初の run に
    /// 入れて残りは空にします。段落の中も表の中も見ます。
    pub fn set_sdt_text(&mut self, tag: &str, value: &str) -> usize {
        fn put(p: &mut Paragraph, tag: &str, value: &str) -> usize {
            let snap = p.snap_text();
            let mut n = 0;
            let mut first = true;
            for r in &mut p.runs {
                let hit = r.fmt.sdt.as_deref().is_some_and(|s| s.tag == tag);
                if !hit {
                    first = true;
                    continue;
                }
                if first {
                    r.text = value.to_string();
                    n += 1;
                    first = false;
                } else {
                    r.text.clear();
                }
            }
            p.follow_text(snap);
            n
        }
        let mut n = 0;
        for b in &mut self.blocks {
            match b {
                Block::Para(p) => n += put(p, tag, value),
                Block::Table(t) => t.for_each_paragraph_mut(&mut |p| n += put(p, tag, value)),
            }
        }
        n
    }

    pub fn set_body_text(&mut self, text: &str) {
        // The change is one replacement: the common head and tail are left out. The old text is
        // not built (a key in a long document would copy all of it): the pieces of the
        // paragraphs are compared with `text` where they stand
        let Some((a, b, n)) = self.body_diff(text) else { return };
        self.splice_text(a, b, &text[a..a + n]);
    }

    /// [`Self::set_body_text`] for a text that was edited in one place: `last` is that place
    /// ([`crate::Editor::last_splice`]). When it does not explain the whole difference (the text
    /// was changed more than once, or put in as a whole) the place is worked out from the texts
    pub fn set_body_text_at(&mut self, text: &str, last: Option<crate::edit::Splice>) {
        if let Some(s) = last.filter(|s| self.splice_fits(text, *s)) {
            // Letters put in place of the same letters change nothing
            if s.len != s.end - s.start || self.body_diff(text).is_some() {
                self.splice_text(s.start, s.end, &text[s.start..s.start + s.len]);
            }
            return;
        }
        self.set_body_text(text);
    }

    /// Whether `s` alone makes `text` out of the body text
    fn splice_fits(&self, text: &str, s: crate::edit::Splice) -> bool {
        let new = text.as_bytes();
        let pieces = self
            .paragraphs()
            .enumerate()
            .flat_map(|(i, p)| (i > 0).then_some("\n").into_iter().chain(p.runs.iter().map(|r| r.text.as_str())));
        let mut at = 0usize;
        for piece in pieces {
            let b = piece.as_bytes();
            // The part before the replaced bytes, and the part behind them
            let head = s.start.saturating_sub(at).min(b.len());
            let tail = s.end.saturating_sub(at).min(b.len());
            // (behind the replacement `at` may lie past the end of the shorter new text)
            if head > 0 && new.get(at..at + head) != Some(&b[..head]) {
                return false;
            }
            if tail < b.len() {
                let from = at + tail - s.end + s.start + s.len;
                if new.get(from..from + b.len() - tail) != Some(&b[tail..]) {
                    return false;
                }
            }
            at += b.len();
        }
        s.start <= s.end && s.end <= at && new.len() + s.end == at + s.start + s.len
            && text.is_char_boundary(s.start) && text.is_char_boundary(s.start + s.len)
    }

    /// What differs between [`body_text`](Self::body_text) and `text`, as
    /// `crate::bookmark::diff_range(&self.body_text(), text)` says it, without building the
    /// body text; `None` when they are the same
    fn body_diff(&self, text: &str) -> Option<(usize, usize, usize)> {
        // The pieces of the body text, in order: the runs, and a line feed between paragraphs
        let pieces = || {
            self.paragraphs()
                .enumerate()
                .flat_map(|(i, p)| (i > 0).then_some("\n").into_iter().chain(p.runs.iter().map(|r| r.text.as_str())))
        };
        let new = text.as_bytes();
        let old_len: usize = pieces().map(str::len).sum();
        let mut pre = 0usize;
        for piece in pieces() {
            let rest = &new[pre..];
            let piece = piece.as_bytes();
            if rest.starts_with(piece) {
                pre += piece.len();
            } else {
                pre += piece.iter().zip(rest).take_while(|(a, b)| a == b).count();
                break;
            }
        }
        if pre == old_len && pre == new.len() {
            return None;
        }
        // Both texts are valid UTF-8 and share the bytes before `pre`, so `pre` is a boundary
        // in both or in neither
        while pre > 0 && !text.is_char_boundary(pre) {
            pre -= 1;
        }
        let max_suf = (old_len - pre).min(new.len() - pre);
        let mut suf = 0usize;
        // The same pieces from the end
        let first = self.blocks.iter().position(|b| matches!(b, Block::Para(_)));
        let pieces_back = self.blocks.iter().enumerate().rev().filter_map(|(bi, b)| match b {
            Block::Para(p) => Some((bi, p)),
            Block::Table(_) => None,
        });
        let pieces_back = pieces_back.flat_map(|(bi, p)| {
            p.runs.iter().rev().map(|r| r.text.as_str()).chain((Some(bi) != first).then_some("\n"))
        });
        for piece in pieces_back {
            let piece = piece.as_bytes();
            let room = max_suf - suf;
            if room == 0 {
                break;
            }
            let tail = &new[..new.len() - suf];
            if piece.len() <= room && tail.ends_with(piece) {
                suf += piece.len();
            } else {
                let n = piece.iter().rev().zip(tail.iter().rev()).take_while(|(a, b)| a == b).count();
                suf += n.min(room);
                break;
            }
        }
        while suf > 0 && !text.is_char_boundary(new.len() - suf) {
            suf -= 1;
        }
        Some((pre, old_len - suf, new.len() - suf - pre))
    }

    /// 本文の `start..end`(バイト。段落は \n で繋いだ物差し)を `insert` で
    /// 置き換える。run の境と段落の性質を保つ、編集モデルの心臓。
    pub fn splice_text(&mut self, start: usize, end: usize, insert: &str) {
        // 段落ごとの(blocks の位置, 本文での頭, 長さ)
        let mut paras: Vec<(usize, usize, usize)> = Vec::new();
        let mut at = 0usize;
        for (bi, b) in self.blocks.iter().enumerate() {
            if let Block::Para(p) = b {
                // The paragraphs that start after the end of the replacement are not looked at
                if at > end && !paras.is_empty() {
                    break;
                }
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                paras.push((bi, at, len));
                at += len + 1;
            }
        }
        if paras.is_empty() {
            self.blocks.push(Block::Para(Paragraph {
                line_spacing: 1.0,
                runs: vec![Run { text: insert.to_string(), size_pt: None, font: None,
                                 fmt: CharFormat::default() }],
                ..Default::default()
            }));
            return;
        }
        // 置き換えの端が入る段落。段落の末尾(= \n の位置)も、その段落に数える
        let pi_of = |pos: usize| -> usize {
            paras
                .iter()
                .rposition(|(_, s, _)| *s <= pos)
                .unwrap_or(0)
        };
        let (ps, pe) = (pi_of(start), pi_of(end));
        let (bi_s, s0, _) = paras[ps];
        let (bi_e, e0, e_len) = paras[pe];
        let off_s = (start - s0).min(paras[ps].2);
        let off_e = (end - e0).min(e_len);

        let head_para = match &self.blocks[bi_s] {
            Block::Para(p) => p.clone(),
            _ => unreachable!(),
        };
        let tail_para = match &self.blocks[bi_e] {
            Block::Para(p) => p.clone(),
            _ => unreachable!(),
        };
        let (head_runs, _) = split_runs(&head_para.runs, off_s);
        let (before_end, mut tail_runs) = split_runs(&tail_para.runs, off_e);
        // A note mark holds no letters. One that stands where the replaced text ends is after
        // that text, not in it, so it stays (it was dropped with the letter before it)
        if (ps, off_s) != (pe, off_e) {
            let marks = before_end.iter().rev().take_while(|r| r.text.is_empty()).filter(|r| r.fmt.footnote.is_some());
            let mut keep: Vec<Run> = marks.cloned().collect();
            keep.reverse();
            tail_runs.splice(0..0, keep);
        }
        // 差し込む字の書式は、置き換えの直前の字のもの(無ければ直後、無ければ既定)
        // When text is replaced, the new text takes the look of the first replaced character
        // (Euro-Office does the same); a pure insertion takes the look of the character before it
        let first_replaced = (start < end)
            .then(|| {
                head_para
                    .runs
                    .iter()
                    .scan(0usize, |acc, r| {
                        let at = *acc;
                        *acc += r.text.len();
                        Some((at, r))
                    })
                    .find(|(at, r)| off_s >= *at && off_s < *at + r.text.len())
                    .map(|(_, r)| r)
            })
            .flatten();
        let (ins_pt, ins_font, ins_fmt) = first_replaced
            .or_else(|| head_runs.iter().rev().find(|r| !r.text.is_empty()))
            .or_else(|| head_para.runs.first())
            .map(|r| (r.size_pt, r.font.clone(), r.fmt.clone()))
            .unwrap_or((None, None, CharFormat::default()));
        let ins_run = |t: &str| {
            let mut fmt = ins_fmt.clone();
            // 参照(フィールド)の直後に打った字は参照の一部ではない。
            // ルビも同じ(打った字に読みは付いてこない)
            fmt.field = None;
            fmt.ruby = None;
            // Text typed inside an insertion (`w:ins`) is part of it; the old
            // properties of a reformatted run (`w:rPrChange`) are not the
            // typed text's
            fmt.rpr_change = None;
            // A check box or a radio button is its one character: what is typed before or
            // behind it is outside the control (17.5.2.31; Euro-Office does the same)
            if fmt.sdt.as_deref().is_some_and(|s| matches!(s.kind, SdtKind::Checkbox | SdtKind::Radio)) {
                fmt.sdt = None;
                fmt.sdt_raw = None;
            }
            Run { text: t.to_string(), size_pt: ins_pt, font: ins_font.clone(), fmt }
        };

        let gone: Vec<&Paragraph> = (ps..=pe)
            .filter_map(|k| match &self.blocks[paras[k].0] {
                Block::Para(p) => Some(p),
                _ => None,
            })
            .collect();
        // 新しい段落の列を組み立てる
        let segs: Vec<&str> = insert.split('\n').collect();
        let mut out: Vec<Paragraph> = Vec::new();
        if segs.len() == 1 {
            // 段落の増減なし(または段落の合流)。head + 差し込み + tail が1つに
            let mut p = head_para.clone();
            // The pictures, the drawings and the comments of the paragraphs follow their
            // text: what stands in the deleted text goes with it, what stands after it moves
            // with the text, and what the tail paragraph holds is joined to this one
            let (a, b, n) = (off_s, off_e, segs[0].len());
            if ps == pe {
                p.attach_retain(&|k, floating| {
                    if k <= a {
                        Place::At(k)
                    } else if k < b {
                        if floating { Place::At(a) } else { Place::Remove }
                    } else {
                        Place::At(k + n - (b - a))
                    }
                });
            } else {
                p.attach_retain(&|k, floating| match (k <= a, floating) {
                    (true, _) => Place::At(k),
                    (false, true) => Place::At(a),
                    (false, false) => Place::Remove,
                });
                let mut back = tail_para.clone();
                back.attach_retain(&|k, floating| {
                    if k >= b {
                        Place::At(k - b + a + n)
                    } else if floating {
                        Place::At(a + n)
                    } else {
                        Place::Remove
                    }
                });
                p.attach_join(back);
            }
            p.runs = head_runs;
            p.runs.push(ins_run(segs[0]));
            p.runs.extend(tail_runs);
            // Joined paragraphs take the properties of the first one, except when the whole of
            // the first one was deleted (an empty paragraph too): then the one that is left
            // keeps its own, as in Euro-Office
            if ps != pe && off_s == 0 && insert.is_empty() {
                let mut q = tail_para.clone();
                q.anchors = p.anchors;
                q.anchor_offs = p.anchor_offs;
                q.images = p.images;
                q.images_new = p.images_new;
                q.comments = p.comments;
                q.picture_swaps = p.picture_swaps;
                q.bookmarks = p.bookmarks;
                q.fields = p.fields;
                q.sect = p.sect;
                q.runs = p.runs;
                p = q;
            }
            if ps != pe {
                (p.sdt_open, p.sdt_close) = joined_controls(&gone);
            }
            out.push(p);
        } else {
            let mut first = head_para.clone();
            first.runs = head_runs;
            first.runs.push(ins_run(segs[0]));
            // The paragraph mark that ends the first half is a new one: the
            // tracked state of the mark stays with the second half
            first.rev.mark = Vec::new();
            // What stands after the split goes to the second half (the break at the end of a
            // section stays with it)
            let (a, b) = (off_s, off_e);
            if ps == pe {
                first.sect = None;
                // (a content control around the paragraph is around both halves)
                first.sdt_close = 0;
            }
            first.attach_retain(&|k, floating| {
                if k <= a {
                    Place::At(k)
                } else if k < b {
                    if floating { Place::At(a) } else { Place::Remove }
                } else if ps == pe {
                    Place::Remove
                } else if floating {
                    Place::At(a)
                } else {
                    Place::Remove
                }
            });
            out.push(first);
            for seg in &segs[1..segs.len() - 1] {
                let mut mid = head_para.clone();
                mid.anchors = Vec::new();
                mid.images = Vec::new();
                mid.images_new = Vec::new();
                mid.comments = Vec::new();
                mid.bookmarks = Vec::new();
                mid.fields = Vec::new();
                mid.rev.deleted = Vec::new();
                mid.rev.mark = Vec::new();
                (mid.sdt_open, mid.sdt_close) = (Vec::new(), 0);
                mid.runs = vec![ins_run(seg)];
                out.push(mid);
            }
            // 最後の段落は、置き換えの尻の段落の性質を継ぐ(Enter で割った
            // 後ろ半分が、元の段落の性質のまま残る形)
            let mut last = tail_para.clone();
            // Enter at the end of a paragraph: the new one is of the style that its style names as
            // the next one (`w:next`, ECMA-376 17.7.4.10; after a heading comes body text). A
            // style that names none, or itself, goes on, with the settings of the paragraph
            let after_end = ps == pe && off_s == paras[ps].2 && start == end && paras[ps].2 > 0;
            let next = if after_end { self.style_after(&head_para) } else { None };
            if let Some((style, style_id)) = &next {
                last = Paragraph {
                    // A file with styles of its own: the line spacing is the one of the style
                    // (the paragraphs of a cell come without the styles)
                    line_spacing: if self.styles.is_empty() && !head_para.flags.from_file { 1.0 } else { 0.0 },
                    style: *style,
                    style_id: style_id.clone(),
                    flags: ParaFlags { bidi: head_para.flags.bidi, ..Default::default() },
                    sect: tail_para.sect.clone(),
                    rev: tail_para.rev.clone(),
                    sdt_close: tail_para.sdt_close,
                    ..Default::default()
                };
                last.rev.deleted = Vec::new();
            }
            // Enter at the end of a paragraph whose mark has a look of its own (a character
            // button pressed there): the next paragraph continues in it
            let at_end = tail_runs.iter().all(|r| r.text.is_empty());
            let seg_last = segs[segs.len() - 1];
            last.runs = vec![match head_para.mark.as_deref().filter(|_| at_end) {
                _ if next.is_some() => Run { text: seg_last.to_string(), size_pt: None, font: None, fmt: CharFormat::default() },
                Some(m) => {
                    let mut r = ins_run(seg_last);
                    r.size_pt = m.size_pt;
                    r.font = m.font.clone();
                    let keep = (r.fmt.field.take(), r.fmt.ruby.take(), r.fmt.rpr_change.take());
                    r.fmt = m.fmt.clone();
                    (r.fmt.field, r.fmt.ruby, r.fmt.rpr_change) = keep;
                    r
                }
                None => ins_run(seg_last),
            }];
            last.runs.extend(tail_runs);
            {
                let base = seg_last.len();
                last.attach_retain(&|k, floating| {
                    let after = k >= b && (ps != pe || k > a);
                    if after {
                        Place::At(k - b + base)
                    } else if floating && ps != pe {
                        Place::At(base)
                    } else {
                        Place::Remove
                    }
                });
            }
            if ps == pe {
                // 1つの段落を割ったときは、控え(コメントなど)は前半にだけ残す
                // A comment goes with its text: all of them when the split is before the
                // paragraph's first character, else those whose range starts behind the split
                let whole = off_s == 0 && off_e == 0 && e_len > 0;
                let moves = |c: &Comment| whole || c.range.is_some_and(|(s, _)| s >= b);
                last.comments.retain(&moves);
                out[0].comments.retain(|c| !moves(c));
                last.bookmarks = Vec::new();
                last.fields = Vec::new();
                last.rev.deleted = Vec::new();
                last.sdt_open = Vec::new();
            } else if gone.len() > 2 {
                let (open, close) = joined_controls(&gone[1..gone.len() - 1]);
                last.sdt_open.splice(0..0, open);
                out[0].sdt_close += close;
            }
            out.push(last);
        }
        let had_text = [&head_para, &tail_para].iter().any(|p| p.runs.iter().any(|r| !r.text.is_empty()));
        for p in &mut out {
            // A paragraph left without letters keeps the look of those that were there, so that
            // what is typed next goes on in it
            let look = p.runs.first().filter(|_| p.runs.iter().all(|r| r.text.is_empty() && r.fmt.footnote.is_none())).cloned();
            normalize_runs(&mut p.runs);
            if let Some(mut r) = look {
                (r.fmt.field, r.fmt.ruby, r.fmt.ruby_kept, r.fmt.rpr_change, r.fmt.merge) = (None, None, None, None, None);
                for f in std::iter::once(&mut r.fmt).chain(p.mark.as_deref_mut().map(|m| &mut m.fmt)) {
                    self.end_link(f);
                    (f.sdt, f.sdt_raw) = (None, None);
                }
                // The line is as high as its run says, and what the file said of the mark of the
                // paragraph that was split is not what this one shows
                if had_text {
                    p.rev.mark_rpr = None;
                }
                p.runs = vec![r];
            }
        }
        // The bookmark marks of the paragraphs the replacement touched follow
        // the text ([`crate::bookmark::remap_marks`])
        {
            let old_paras: Vec<&Paragraph> = (ps..=pe)
                .filter_map(|k| match &self.blocks[paras[k].0] {
                    Block::Para(p) => Some(p),
                    _ => None,
                })
                .collect();
            crate::bookmark::remap_marks(&old_paras, &mut out, s0, start, end, insert.len());
        }
        // 置き換えの範囲に挟まっていた表などは、後ろへ避けて残す(消さない)
        let kept: Vec<Block> = self.blocks[bi_s..=bi_e]
            .iter()
            .filter(|b| !matches!(b, Block::Para(_)))
            .cloned()
            .collect();
        let mut new_blocks: Vec<Block> = out.into_iter().map(Block::Para).collect();
        new_blocks.extend(kept);
        self.splice_blocks(bi_s..bi_e + 1, new_blocks);
    }

    /// See the function of the same name
    pub fn insert_line_break(&mut self, at: usize) {
        // A letter first, so that everything that stands at a place in the text moves with it
        const PLACE: &str = "\u{1}";
        self.splice_text(at, at, PLACE);
        for p in self.paragraphs_mut() {
            for r in &mut p.runs {
                if r.text.contains(PLACE) {
                    r.text = r.text.replace(PLACE, "\n");
                    return;
                }
            }
        }
    }

    /// Text pasted at `at` was split into paragraphs at every line feed. The line feeds inside a
    /// paragraph of `frag` are line breaks (`w:br`) again
    pub fn join_line_breaks(&mut self, at: usize, frag: &Fragment) {
        const PLACE: &str = "\u{1}";
        let mut pos = at;
        let mut breaks = Vec::new();
        for p in &frag.paras {
            for r in &p.runs {
                breaks.extend(r.text.match_indices('\n').map(|(i, _)| pos + i));
                pos += r.text.len();
            }
            pos += 1;
        }
        if breaks.is_empty() || self.body_text().get(at..pos - 1) != Some(frag.text().as_str()) {
            return;
        }
        for b in breaks {
            // (one byte for one byte: the other places stay)
            self.splice_text(b, b + 1, PLACE);
        }
        for r in self.paragraphs_mut().flat_map(|p| &mut p.runs).filter(|r| r.text.contains(PLACE)) {
            r.text = r.text.replace(PLACE, "\n");
        }
    }

    /// A link ends with its text, and so does the look of a link: takes both out of `f`
    pub fn end_link(&self, f: &mut CharFormat) {
        let was = f.link.is_some() || f.link_attrs.is_some();
        (f.link, f.link_attrs) = (None, None);
        if was && f.style_id.as_deref().is_some_and(|i| self.styles.iter().any(|s| s.id == i && s.name.eq_ignore_ascii_case("hyperlink"))) {
            f.style_id = None;
        }
    }

    /// The style of the paragraph that Enter at the end of `p` makes, when it is another one than
    /// that of `p`: (the role, the id in the file)
    fn style_after(&self, p: &Paragraph) -> Option<(ParaStyle, Option<String>)> {
        let info = p.style_id.as_ref().and_then(|id| self.styles.iter().find(|s| s.kind == "paragraph" && &s.id == id));
        let Some(own) = info else {
            // A document without style definitions of its own (AsciiDoc, Markdown, a new one)
            return matches!(p.style, ParaStyle::Title | ParaStyle::Heading(_)).then_some((ParaStyle::Body, None));
        };
        let next = own.next.as_ref().filter(|n| **n != own.id)?;
        let next = self.styles.iter().find(|s| s.kind == "paragraph" && &s.id == next)?;
        // The paragraphs of the document that have the style say what role it has
        let role = if next.default { ParaStyle::Body } else { self.paragraphs().find(|q| q.style_id.as_ref() == Some(&next.id)).map_or(ParaStyle::Body, |q| q.style) };
        Some((role, (!next.default).then(|| next.id.clone())))
    }

    /// Replace the blocks in `range` by `new`, and move the hidden sections of an odt
    /// ([`Document::hidden_sections`]) so that each stays between the same neighbours.
    /// Every edit that adds or takes out blocks of the body goes through this (or
    /// [`Document::insert_block`] / [`Document::remove_block`]), not through `blocks` directly
    pub fn splice_blocks(&mut self, range: std::ops::Range<usize>, new: Vec<Block>) {
        let (from, removed, added) = (range.start, range.end - range.start, new.len());
        self.blocks.splice(range, new);
        self.shift_hidden_sections(from, removed, added);
    }

    /// Put a block in before the block `at` (`at == blocks.len()` appends)
    pub fn insert_block(&mut self, at: usize, block: Block) {
        self.splice_blocks(at..at, vec![block]);
    }

    /// Puts whole blocks (paragraphs and tables) into the body at the byte `at` of the body
    /// text: before the paragraph the caret is at the start of (or in an empty one), after it at
    /// its end, and in the middle the paragraph is split around them. Returns the byte of the body
    /// text where the caret goes: the start of what follows the blocks
    pub fn paste_blocks(&mut self, at: usize, blocks: &[Block]) -> Option<usize> {
        if blocks.is_empty() {
            return None;
        }
        let mut pos = 0usize;
        let mut found = None;
        for (bi, b) in self.blocks.iter().enumerate() {
            if let Block::Para(p) = b {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                if at <= pos + len {
                    found = Some((bi, at - pos, len, pos));
                    break;
                }
                pos += len + 1;
            }
        }
        let (bi, off, len, start) = found?;
        let Block::Para(cur) = self.blocks[bi].clone() else { return None };
        let added: usize = blocks
            .iter()
            .map(|b| match b {
                Block::Para(p) => p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1,
                _ => 0,
            })
            .sum();
        let caret = if len == 0 || off == 0 {
            self.splice_blocks(bi..bi, blocks.to_vec());
            start + added
        } else if off == len {
            self.splice_blocks(bi + 1..bi + 1, blocks.to_vec());
            start + len + 1 + added
        } else {
            let (l, r) = split_runs(&cur.runs, off);
            let mut left = cur.clone();
            left.runs = l;
            normalize_runs(&mut left.runs);
            let mut right = cur;
            right.runs = r;
            normalize_runs(&mut right.runs);
            // What belongs to a place stays with the first half, a section break with the second
            right.anchors = Vec::new();
            right.images = Vec::new();
            right.comments = Vec::new();
            right.bookmarks = Vec::new();
            right.fields = Vec::new();
            // The pictures after the split go with the second half
            right.images_new = Vec::new();
            for im in std::mem::take(&mut left.images_new) {
                if im.off != usize::MAX && im.off > off {
                    let mut im = im;
                    im.off -= off;
                    right.images_new.push(im);
                } else {
                    left.images_new.push(im);
                }
            }
            left.sect = None;
            let mut new = vec![Block::Para(left)];
            new.extend(blocks.iter().cloned());
            new.push(Block::Para(right));
            self.splice_blocks(bi..bi + 1, new);
            start + off + 1 + added
        };
        Some(caret.min(self.body_text().len()))
    }

    /// Puts a copied stretch of the body in at the byte `at` of the body text: its first paragraph
    /// goes on the text before the place and its last one on the text behind it, as they were cut
    /// out of a text themselves. What stands alone on its side (the place is at the start or the
    /// end of a paragraph) keeps its own look. Returns the byte where the caret goes
    pub fn paste_range(&mut self, at: usize, blocks: &[Block]) -> Option<usize> {
        let (mut pos, mut found) = (0usize, None);
        for (bi, b) in self.blocks.iter().enumerate() {
            if let Block::Para(p) = b {
                if at <= pos + p.text_len() {
                    found = Some((bi, at - pos, p.text_len()));
                    break;
                }
                pos += p.text_len() + 1;
            }
        }
        let (bi, off, len) = found?;
        let mut caret = self.paste_blocks(at, blocks)?;
        let is_para = |b: Option<&Block>| matches!(b, Some(Block::Para(_)));
        if len == 0 {
            // The empty paragraph is behind what was pasted. It goes, and the end of a section it
            // holds stays; behind a table a paragraph is needed
            let behind = bi + blocks.len();
            let bare = matches!(&self.blocks[behind], Block::Para(p) if p.anchors.is_empty() && p.images.is_empty() && p.images_new.is_empty() && p.nested.is_none());
            if !bare && is_para(blocks.last()) && matches!(&self.blocks[behind], Block::Para(p) if p.nested.is_none()) {
                // What hangs on it goes to the end of the last pasted paragraph
                self.splice_text(caret - 1, caret, "");
                return Some(caret - 1);
            }
            if bare && is_para(blocks.last()) {
                if let Block::Para(mut p) = self.remove_block(behind) {
                    if let Block::Para(q) = &mut self.blocks[behind - 1] {
                        q.sect = p.sect.take();
                    }
                }
                caret = caret.saturating_sub(1);
            }
            return Some(caret.min(self.body_text().len()));
        }
        // The last pasted paragraph and the text behind the place
        if off < len && is_para(blocks.last()) {
            self.splice_text(caret - 1, caret, "");
            caret -= 1;
        } else if off == len {
            // The caret stands at the end of what was pasted, not in the next paragraph
            caret = (at + 1 + blocks.iter().map(|b| if let Block::Para(p) = b { p.text_len() + 1 } else { 0 }).sum::<usize>()).saturating_sub(is_para(blocks.last()) as usize);
        }
        // The first one and the text before it
        if off > 0 && is_para(blocks.first()) {
            self.splice_text(at, at + 1, "");
            caret -= 1;
        }
        Some(caret.min(self.body_text().len()))
    }

    /// Take the block `at` out
    pub fn remove_block(&mut self, at: usize) -> Block {
        let b = self.blocks.remove(at);
        self.shift_hidden_sections(at, 1, 0);
        b
    }

    /// `removed` blocks from `from` were replaced by `added` blocks. A section before the
    /// replaced blocks stays; one after them moves by the difference; one that stood between
    /// the replaced blocks goes after what replaced them. Blocks put in at the place a section
    /// stands before go in front of the block it stands before, so the section moves with it
    fn shift_hidden_sections(&mut self, from: usize, removed: usize, added: usize) {
        for h in &mut self.hidden_sections {
            if h.at < from || (h.at == from && removed > 0) {
                continue;
            }
            h.at = if h.at >= from + removed { h.at - removed + added } else { from + added };
        }
    }

    /// 平文の中の位置(バイト)から、何番目の段落かを出す。
    pub fn para_range(&self, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
        let mut at = 0usize;
        let (mut first, mut last) = (usize::MAX, 0usize);
        for (i, p) in self.paragraphs().enumerate() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            let end = at + len;
            // 空の選択(カーソルだけ)でも、その段落は対象にする
            if range.start <= end && range.end >= at {
                first = first.min(i);
                last = last.max(i);
            }
            at = end + 1; // 改行1つぶん
        }
        if first == usize::MAX { 0..0 } else { first..last + 1 }
    }

    /// 選択範囲の run に手を入れる(部分書式の心臓)。
    /// 範囲の境で run を割り、中の run にだけ f を掛ける。
    /// 端が字の途中に掛かっていたら、その字はまるごと含める。
    /// 選んだ範囲を**脚注にする**。その字を注の本文へ移し、跡に
    /// **印だけの run**(字を持たない)を残す。返すのは置いた印。
    ///
    /// **段落をまたぐ範囲は受けない**(None を返す)。注は文の中の一点に付く
    /// ものなので、またいだ範囲をどう畳むかに正解が無い —
    /// 決められないことを黙って決めない。
    ///
    /// 番号は組むときに出てくる順で振るので、ここでは決めない。
    pub fn make_footnote(
        &mut self,
        range: std::ops::Range<usize>,
        endnote: bool,
    ) -> Option<FootnoteRef> {
        let body = self.body_text();
        let mut start = range.start.min(body.len());
        while start > 0 && !body.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = range.end.min(body.len());
        while end < body.len() && !body.is_char_boundary(end) {
            end += 1;
        }
        if start >= end {
            return None;
        }
        // どの段落に入っているか。またいでいたら受けない
        let mut at = 0usize;
        let mut hit: Option<(usize, usize, usize)> = None; // (ブロック番号, 段落内 start, end)
        for (bi, b) in self.blocks.iter().enumerate() {
            let Block::Para(p) = b else { continue };
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            let (ps, pe) = (at, at + len);
            at = pe + 1;
            if start >= ps && end <= pe {
                hit = Some((bi, start - ps, end - ps));
                break;
            }
            if start < pe && end > pe {
                return None; // 段落をまたいでいる
            }
        }
        let (bi, ls, le) = hit?;
        let Some(Block::Para(p)) = self.blocks.get_mut(bi) else { return None };

        let (left, rest) = split_runs(&p.runs, ls);
        let (mid, right) = split_runs(&rest, le - ls);
        if mid.iter().all(|r| r.text.is_empty()) {
            return None; // 字が無い(印だけを注にはできない)
        }
        let pt = p.runs.first().and_then(|r| r.size_pt);

        // 移した字が注の本文になる。段落は1つ
        let note_para = Paragraph {
            runs: mid,
            line_spacing: 1.0,
            ..Default::default()
        };
        let fr = self.add_footnote(endnote, vec![note_para]);

        // 跡に印だけを置く
        let Some(Block::Para(p)) = self.blocks.get_mut(bi) else { return None };
        let mut runs = left;
        runs.push(Run {
            text: String::new(),
            size_pt: pt,
            font: None,
            fmt: CharFormat {
                footnote: Some(fr.clone()),
                ..Default::default()
            },
        });
        runs.extend(right);
        p.runs = runs;
        normalize_runs(&mut p.runs);
        Some(fr)
    }

    fn apply_runs(&mut self, range: std::ops::Range<usize>, f: impl Fn(&mut Run)) {
        let body = self.body_text();
        let mut start = range.start.min(body.len());
        while start > 0 && !body.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = range.end.min(body.len());
        while end < body.len() && !body.is_char_boundary(end) {
            end += 1;
        }
        apply_runs_in(self.paragraphs_mut(), start..end, &f);
    }

    /// Changes every run of the body text between the bytes of `range` (paragraphs joined by a
    /// line feed, tables left out), splitting runs at the ends. The caller says what a run
    /// changes: its look, its size or its font.
    pub fn apply_run_range(&mut self, range: std::ops::Range<usize>, f: impl Fn(&mut Run)) {
        self.apply_runs(range, f);
    }

    /// Calls `f` for every run that holds a character of `range` of the body text.
    pub fn visit_runs(&self, range: std::ops::Range<usize>, f: &mut dyn FnMut(&Run)) {
        visit_runs_in(self.paragraphs(), range, f);
    }

    /// [`Self::visit_runs`] with the paragraph each run is in
    pub fn visit_runs_p(&self, range: std::ops::Range<usize>, f: &mut dyn FnMut(&Paragraph, &Run)) {
        visit_paras_runs_in(self.paragraphs(), range, f);
    }

    /// The run of the body text that the caret at `pos` takes its look from: the one before the
    /// caret, the first of the paragraph at its start.
    pub fn run_at_pos(&self, pos: usize) -> Option<&Run> {
        self.run_at(pos)
    }

    /// 選択範囲の文字書式を変える。**選択の字にだけ掛かる**(run を割る)。
    /// 選択が空(カーソルだけ)のときは、その段落まるごと — 従来の作法。
    pub fn apply_char_format(
        &mut self,
        range: std::ops::Range<usize>,
        f: impl Fn(&mut CharFormat),
    ) {
        if range.start < range.end {
            self.apply_runs(range, |r| f(&mut r.fmt));
            return;
        }
        let target = self.para_range(range);
        for (i, b) in self.blocks.iter_mut().filter(|b| matches!(b, Block::Para(_))).enumerate() {
            if !target.contains(&i) {
                continue;
            }
            if let Block::Para(p) = b {
                for r in &mut p.runs {
                    f(&mut r.fmt);
                }
            }
        }
    }

    /// 選択範囲の文字の大きさを変える(選択の字にだけ。空なら段落まるごと)。
    ///
    /// 上限と下限を持つ — **際限なく大きく/小さくできると事故になる**
    /// (0pt にすると本文が消え、原因が分からなくなる)。
    pub fn apply_size(&mut self, range: std::ops::Range<usize>, f: impl Fn(f32) -> f32) {
        // 手で大きさを変えた瞬間から「指定あり」になる(Word と同じ)。
        // 無指定の run は文書の既定を出発点にする
        let base = self.base_pt();
        if range.start < range.end {
            self.apply_runs(range, |r| r.size_pt = Some(f(r.pt(base)).clamp(4.0, 400.0)));
            return;
        }
        let target = self.para_range(range);
        for (i, b) in self.blocks.iter_mut().filter(|b| matches!(b, Block::Para(_))).enumerate() {
            if !target.contains(&i) {
                continue;
            }
            if let Block::Para(p) = b {
                for r in &mut p.runs {
                    r.size_pt = Some(f(r.pt(base)).clamp(4.0, 400.0));
                }
            }
        }
    }

    /// 選択範囲の文字の大きさを指定し直す(選択の字にだけ。空なら段落まるごと)。
    /// `None` は**指定を外す** — 文書の既定に従う字に戻る(標準スタイルの形)。
    pub fn set_size(&mut self, range: std::ops::Range<usize>, pt: Option<f32>) {
        let v = pt.map(|p| p.clamp(4.0, 400.0));
        if range.start < range.end {
            self.apply_runs(range, |r| r.size_pt = v);
            return;
        }
        let target = self.para_range(range);
        for (i, b) in self.blocks.iter_mut().filter(|b| matches!(b, Block::Para(_))).enumerate() {
            if !target.contains(&i) {
                continue;
            }
            if let Block::Para(p) = b {
                for r in &mut p.runs {
                    r.size_pt = v;
                }
            }
        }
    }

    /// 選択範囲の書体を変える(選択の字にだけ。空なら段落まるごと)。
    pub fn apply_font(&mut self, range: std::ops::Range<usize>, name: Option<String>) {
        if range.start < range.end {
            self.apply_runs(range, |r| r.font = name.clone());
            return;
        }
        let target = self.para_range(range);
        for (i, b) in self.blocks.iter_mut().filter(|b| matches!(b, Block::Para(_))).enumerate() {
            if !target.contains(&i) {
                continue;
            }
            if let Block::Para(p) = b {
                for r in &mut p.runs {
                    r.font = name.clone();
                }
            }
        }
    }

    /// 範囲に相互参照を付ける(挿した値の run を参照にする)・外す。
    pub fn apply_field(&mut self, range: std::ops::Range<usize>, field: Option<RefField>) {
        self.apply_runs(range, |r| r.fmt.field = field.clone());
    }

    /// 本文の中の参照を数え、値を計算し直す。`value(名前, ページか)` が
    /// 新しい値を返す(計算できなければ None = 触らない)。
    /// 返り値は書き換えた数。**run の text を直に書き換える**ので、
    /// 編集中の平文を持つ側(writer)は呼んだ後に同期し直すこと。
    pub fn refresh_fields(
        &mut self,
        value: impl Fn(&str, bool) -> Option<String>,
    ) -> usize {
        self.refresh_fields_in(None, value)
    }

    /// [`Self::refresh_fields`] for the references that touch `range` only.
    /// `range` is a range of bytes of [`Self::body_text`]; a reference touches
    /// it when its result and the range share a byte or meet at an end, so a
    /// caret at the edge of a result is in it. `None` is every reference
    pub fn refresh_fields_in(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        value: impl Fn(&str, bool) -> Option<String>,
    ) -> usize {
        let mut n = 0usize;
        let mut at = 0usize;
        for b in &mut self.blocks {
            let Block::Para(p) = b else { continue };
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            let snap = p.snap_text();
            let mut run_at = at;
            for r in &mut p.runs {
                let (r0, r1) = (run_at, run_at + r.text.len());
                run_at = r1;
                let Some(f) = &r.fmt.field else { continue };
                if range.as_ref().is_some_and(|g| r1 < g.start || g.end < r0) {
                    continue;
                }
                if let Some(v) = value(&f.name, f.page) {
                    if v != r.text {
                        r.text = v;
                        n += 1;
                    }
                }
            }
            p.follow_field_text(snap);
            at += len + 1;
        }
        n
    }

    /// Whether a field is at `range` (bytes of [`Self::body_text`]; a caret is
    /// an empty range): a cross reference, a field with its marks in the
    /// paragraph, or a line of a table of contents. A field touches the range
    /// as [`Self::refresh_fields_in`] says
    pub fn field_in(&self, range: std::ops::Range<usize>) -> bool {
        let mut at = 0usize;
        for p in self.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            let touches = |a: usize, b: usize| !(at + b < range.start || range.end < at + a);
            if touches(0, len) {
                if p.toc || matches!(p.style, ParaStyle::Toc(_)) {
                    return true;
                }
                let mut run_at = 0usize;
                for r in &p.runs {
                    let r1 = run_at + r.text.len();
                    if r.fmt.field.is_some() && touches(run_at, r1) {
                        return true;
                    }
                    run_at = r1;
                }
                if p.field_spans().iter().any(|f| f.has_result && touches(f.from, f.to)) {
                    return true;
                }
            }
            at += len + 1;
        }
        false
    }

    /// 選択範囲(の頭)の位置にある run。書式の表示・読み取りの元。
    fn run_at(&self, pos: usize) -> Option<&Run> {
        let mut at = 0usize;
        for p in self.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            if pos <= at + len {
                let off = pos - at;
                // カーソルの**直前の字**の run(打つとその書式になる、の慣習)。
                // 段落の頭では最初の run
                let mut racc = 0usize;
                for r in &p.runs {
                    let rend = racc + r.text.len();
                    if off <= rend && (off > racc || racc == 0) {
                        return Some(r);
                    }
                    racc = rend;
                }
                return p.runs.first();
            }
            at += len + 1;
        }
        None
    }

    /// いま選択範囲の文字の大きさ(表示用に解決済み — 無指定なら文書の既定)。
    pub fn size_at(&self, range: std::ops::Range<usize>) -> Option<f32> {
        self.run_at(range.start).map(|r| r.pt(self.base_pt()))
    }

    /// 選択範囲の字の大きさ。**下敷きの大きさを外から渡します。**
    ///
    /// [`size_at`](Self::size_at) は文書自身の大きさしか下敷きにできません。
    /// テンプレートが決めた大きさは文書の中に無いので、それを見せたい所
    /// (リボンの大きさの欄など)はこちらを使ってください。渡さないと、
    /// 言語ごとに変えた大きさが画面に出ません(2026-08-26)。
    pub fn size_at_with(&self, range: std::ops::Range<usize>, base: f32) -> f32 {
        self.run_at(range.start).map(|r| r.pt(base)).unwrap_or(base)
    }

    /// The font name the run at the caret asks for (`None` when it states none)
    pub fn font_at(&self, range: std::ops::Range<usize>) -> Option<String> {
        self.run_at(range.start).and_then(|r| r.font.clone())
    }

    /// 選択範囲にかかる段落の性質(箇条書き・インデント・行間)を変える。
    pub fn apply_para(&mut self, range: std::ops::Range<usize>, f: impl Fn(&mut Paragraph)) {
        let target = self.para_range(range);
        for (i, b) in self.blocks.iter_mut().filter(|b| matches!(b, Block::Para(_))).enumerate() {
            if target.contains(&i) {
                if let Block::Para(p) = b {
                    f(p);
                }
            }
        }
    }

    /// いま選択範囲の段落の性質。
    pub fn para_at(&self, range: std::ops::Range<usize>) -> Option<&Paragraph> {
        let target = self.para_range(range);
        self.paragraphs().nth(target.start)
    }

    /// 選択範囲にかかる段落の揃えを変える。
    pub fn apply_align(&mut self, range: std::ops::Range<usize>, align: Align) {
        let target = self.para_range(range);
        for (i, b) in self.blocks.iter_mut().filter(|b| matches!(b, Block::Para(_))).enumerate() {
            if target.contains(&i) {
                if let Block::Para(p) = b {
                    p.align = align;
                }
            }
        }
    }

    /// いま選択範囲が太字か(ボタンを押した状態に見せるため)。
    /// カーソルの位置の run の書式を返す。
    pub fn char_format_at(&self, range: std::ops::Range<usize>) -> CharFormat {
        // **選んでいるときは、選んだ字の書式を返します。**
        //
        // `run_at` は「カーソルの直前の字」を返します。カーソルが1点のときは
        // それが正しい(打つとその書式になる、という慣習)のですが、範囲を
        // 選んでいるときに使うと、**選んだ字の1つ手前**を見てしまいます。
        //
        // そのせいで、太字の語を選んで太字のボタンを押しても外れませんでした
        // (手前の字が太字でないので「いまは太字でない」と判断し、また
        // 太字を掛けていた)。2026-08-17 発注者「書式設定が戻せない」。
        if range.start != range.end {
            if let Some(r) = self.run_from(range.start) {
                return r.fmt.clone();
            }
        }
        self.run_at(range.start).map(|r| r.fmt.clone()).unwrap_or_default()
    }

    /// The run that **starts with** the character at `pos` (unlike `run_at`, not the one before).
    fn run_from(&self, pos: usize) -> Option<&Run> {
        let mut at = 0usize;
        for p in self.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            // A start before `at` is the break of the previous paragraph: no run starts there.
            if pos >= at && pos < at + len {
                let off = pos - at;
                let mut racc = 0usize;
                for r in &p.runs {
                    let rend = racc + r.text.len();
                    if off < rend {
                        return Some(r);
                    }
                    racc = rend;
                }
            }
            at += len + 1;
        }
        None
    }

    /// いま選択範囲の揃え。
    pub fn align_at(&self, range: std::ops::Range<usize>) -> Align {
        let target = self.para_range(range);
        self.paragraphs().nth(target.start).map(|p| p.align).unwrap_or_default()
    }

    /// Tidy-up after loading: drop empty runs and join adjacent runs that have the
    /// same formatting (all paragraphs in the body, table cells, headers and
    /// footers).
    /// Editing in Word splits runs even when the formatting is the same (proofing,
    /// rsid).
    /// The main purpose is to keep the model small. It also guards against a
    /// template's {{差し込み口}} merge field looking split to other tools. We ran
    /// docxtpl 0.20 and saw that it joins many of those splits by itself, but we do
    /// not rely on that.
    /// Runs with different formatting are not joined (formatting is left as it is,
    /// as decided).
    pub fn heal_runs(&mut self) {
        fn heal(p: &mut Paragraph) {
            normalize_runs(&mut p.runs);
        }
        for b in &mut self.blocks {
            match b {
                Block::Para(p) => heal(p),
                Block::Table(t) => t.for_each_paragraph_mut(&mut |p| heal(p)),
            }
        }
        self.header.paragraphs.iter_mut().for_each(heal);
        self.footer.paragraphs.iter_mut().for_each(heal);
    }

    /// カーソル位置の記入欄(sdt)が本文のどこからどこまでかを返す。
    /// 太字などで run が割れていても、同じ欄が続く限り一つに繋げる。
    /// 欄でない場所なら None。名前の付け替え(欄まるごと)に使う
    pub fn sdt_range_at(&self, pos: usize) -> Option<std::ops::Range<usize>> {
        let mut at = 0usize;
        for p in self.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            if pos <= at + len {
                // 段の中の run を(始まり, 終わり, 欄)の列に開く
                let mut spans = Vec::new();
                let mut s = at;
                for r in &p.runs {
                    spans.push((s, s + r.text.len(), r.fmt.sdt.as_deref()));
                    s += r.text.len();
                }
                // 直前の字の run(run_at と同じ慣習)。段落の頭では最初の run
                let i = spans
                    .iter()
                    .position(|&(s0, e0, _)| pos <= e0 && (pos > s0 || s0 == at))?;
                let want = spans[i].2?;
                let (mut s0, mut e0) = (spans[i].0, spans[i].1);
                for &(s1, _, sd) in spans[..i].iter().rev() {
                    if sd == Some(want) {
                        s0 = s1;
                    } else {
                        break;
                    }
                }
                for &(_, e1, sd) in &spans[i + 1..] {
                    if sd == Some(want) {
                        e0 = e1;
                    } else {
                        break;
                    }
                }
                return Some(s0..e0);
            }
            at += len + 1;
        }
        None
    }
}

/// run の列を byte で二つに割る(境に掛かる run はそこで切る)。
/// The runs of a paragraph after its text was changed to `new`: the text that the two have
/// in common at the head and at the tail stays in its runs, and the text between is one run
/// with the look of the character before it (the first character after it, when the change is
/// at the start)
fn replace_in_runs(runs: &[Run], new: &str) -> Vec<Run> {
    let old: String = runs.iter().map(|r| r.text.as_str()).collect();
    let mut pre = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
    let max = old.len().min(new.len()) - pre;
    let mut suf = old.chars().rev().zip(new.chars().rev()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
    suf = suf.min(max);
    while !old.is_char_boundary(old.len() - suf) || !new.is_char_boundary(new.len() - suf) {
        suf -= 1;
    }
    while !old.is_char_boundary(pre) || !new.is_char_boundary(pre) {
        pre -= 1;
    }
    let (head, _) = split_runs(runs, pre);
    let (_, tail) = split_runs(runs, old.len() - suf);
    let mid = &new[pre..new.len() - suf];
    let like = head
        .iter()
        .rev()
        .find(|r| !r.text.is_empty())
        .or_else(|| tail.iter().find(|r| !r.text.is_empty()))
        .or_else(|| runs.first())
        .cloned();
    let mut out = head;
    if !mid.is_empty() {
        let mut r = like.unwrap_or(Run { text: String::new(), size_pt: None, font: None, fmt: CharFormat::default() });
        r.text = mid.to_string();
        // What was typed is not part of a field or a ruby, and not of a tracked reformatting
        r.fmt.field = None;
        r.fmt.ruby = None;
        r.fmt.rpr_change = None;
        out.push(r);
    }
    out.extend(tail);
    normalize_runs(&mut out);
    out
}

/// Changes the runs of `paras` (paragraphs joined by a line feed) that lie in `range`,
/// splitting runs at its ends. `range` must lie on character boundaries.
pub fn apply_runs_in<'a>(
    paras: impl IntoIterator<Item = &'a mut Paragraph>,
    range: std::ops::Range<usize>,
    f: &dyn Fn(&mut Run),
) {
    let mut at = 0usize;
    for p in paras {
        let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
        let (ps, pe) = (at, at + len);
        at = pe + 1;
        if pe < range.start || ps > range.end {
            continue;
        }
        let ls = range.start.saturating_sub(ps).min(len);
        let le = range.end.saturating_sub(ps).min(len);
        if ls >= le {
            continue;
        }
        let (left, rest) = split_runs(&p.runs, ls);
        let (mut mid, right) = split_runs(&rest, le - ls);
        for r in &mut mid {
            f(r);
        }
        p.runs = left;
        p.runs.extend(mid);
        p.runs.extend(right);
        normalize_runs(&mut p.runs);
    }
}

/// Calls `f` for the runs of `paras` that hold a character of `range` (see [`apply_runs_in`]).
pub fn visit_runs_in<'a>(
    paras: impl IntoIterator<Item = &'a Paragraph>,
    range: std::ops::Range<usize>,
    f: &mut dyn FnMut(&Run),
) {
    visit_paras_runs_in(paras, range, &mut |_, r| f(r));
}

/// [`visit_runs_in`] with the paragraph each run is in.
pub fn visit_paras_runs_in<'a>(
    paras: impl IntoIterator<Item = &'a Paragraph>,
    range: std::ops::Range<usize>,
    f: &mut dyn FnMut(&Paragraph, &Run),
) {
    let mut at = 0usize;
    for p in paras {
        let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
        let (ps, pe) = (at, at + len);
        at = pe + 1;
        if pe <= range.start || ps >= range.end {
            continue;
        }
        let mut racc = ps;
        for r in &p.runs {
            let rend = racc + r.text.len();
            if rend > range.start && racc < range.end && !r.text.is_empty() {
                f(p, r);
            }
            racc = rend;
        }
    }
}

/// The run that the caret at `pos` takes its look from (see [`Document::run_at_pos`]).
pub fn run_at_in<'a>(paras: impl IntoIterator<Item = &'a Paragraph>, pos: usize) -> Option<&'a Run> {
    let mut at = 0usize;
    for p in paras {
        let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
        if pos <= at + len {
            let off = pos - at;
            let mut racc = 0usize;
            for r in &p.runs {
                let rend = racc + r.text.len();
                if off <= rend && (off > racc || racc == 0) {
                    return Some(r);
                }
                racc = rend;
            }
            return p.runs.first();
        }
        at += len + 1;
    }
    None
}

/// A piece of text copied with its looks: the paragraphs it touches, cut to the copied part,
/// with their runs (links, sizes, fonts) and the paragraph format. Pictures, comments,
/// bookmarks and fields belong to a place and are not carried.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fragment {
    pub paras: Vec<Paragraph>,
    /// The copy began at the start of its first paragraph
    pub starts_at_head: bool,
    /// The copy ended at the end of its last paragraph
    pub ends_at_tail: bool,
}

impl Fragment {
    /// The text of the piece, paragraphs joined by a line feed (what goes on the clipboard)
    pub fn text(&self) -> String {
        paras_text(&self.paras)
    }
}

/// Cuts the bytes `range` (paragraphs joined by a line feed) out of `paras` as a [`Fragment`]
pub fn fragment_in<'a>(paras: impl IntoIterator<Item = &'a Paragraph>, range: std::ops::Range<usize>) -> Fragment {
    let mut out = Fragment::default();
    let mut at = 0usize;
    for p in paras {
        let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
        let (ps, pe) = (at, at + len);
        at = pe + 1;
        if pe < range.start || ps > range.end {
            continue;
        }
        let ls = range.start.saturating_sub(ps).min(len);
        let le = range.end.saturating_sub(ps).min(len);
        let (_, rest) = split_runs(&p.runs, ls);
        let (mut mid, _) = split_runs(&rest, le - ls);
        normalize_runs(&mut mid);
        let mut q = p.clone();
        q.runs = mid;
        q.anchors = Vec::new();
        q.anchor_offs = Default::default();
        q.images = Vec::new();
        q.images_new = Vec::new();
        // The pictures that stand in the copied part come along, as pictures of the program's
        // own (the original's drawing XML belongs to its place and is not carried)
        for im in p.images.iter().chain(p.images_new.iter()) {
            if let Some(c) = carry_picture(im, ls, le, len) {
                q.images_new.push(c);
            }
        }
        q.comments = Vec::new();
        q.bookmarks = Vec::new();
        q.fields = Vec::new();
        q.rev.deleted = Vec::new();
        q.rev.mark = Vec::new();
        q.sect = None;
        q.nested = None;
        if out.paras.is_empty() {
            out.starts_at_head = ls == 0;
        }
        out.ends_at_tail = le == len;
        out.paras.push(q);
    }
    out
}

impl Paragraph {
    /// Text that goes into another document keeps the colours it is shown in: the names of the
    /// theme colours they came from (ECMA-376 17.18.97) mean other colours under the theme there
    pub fn forget_theme_colours(&mut self) {
        self.runs.iter_mut().for_each(|r| [&mut r.fmt.color_kept, &mut r.fmt.u_kept].into_iter().for_each(drop_theme));
        drop_theme(&mut self.rev.shd_kept);
        if let Some(t) = &mut self.nested {
            t.forget_theme_colours();
        }
    }
}

impl Table {
    /// [`Paragraph::forget_theme_colours`] of the cells and all in them
    pub fn forget_theme_colours(&mut self) {
        for c in self.rows.iter_mut().flatten() {
            drop_theme(&mut c.shade_kept);
            c.paragraphs.iter_mut().for_each(Paragraph::forget_theme_colours);
        }
    }
}

fn drop_theme(kept: &mut Option<Box<KeptAttrs>>) {
    if let Some(k) = kept {
        k.attrs.retain(|(n, _)| !n.starts_with("w:theme"));
        if k.attrs.is_empty() {
            *kept = None;
        }
    }
}

/// The content controls around the paragraphs `gone` once these are one: the ones that open
/// before it and how many end after it. A control that lies wholly inside goes, but one of the
/// first paragraph stays around it (when nothing opens later that would end in its place)
fn joined_controls(gone: &[&Paragraph]) -> (Vec<std::sync::Arc<SdtRaw>>, u32) {
    // (the control, and whether the first paragraph opened it)
    let mut open: Vec<(std::sync::Arc<SdtRaw>, bool)> = Vec::new();
    let mut whole: Vec<std::sync::Arc<SdtRaw>> = Vec::new();
    let mut close = 0;
    for (i, p) in gone.iter().enumerate() {
        open.extend(p.sdt_open.iter().map(|r| (r.clone(), i == 0)));
        for _ in 0..p.sdt_close {
            match open.pop() {
                Some((r, true)) => whole.insert(0, r),
                Some(_) => {}
                None => close += 1,
            }
        }
    }
    if open.iter().all(|(_, first)| *first) {
        close += whole.len() as u32;
        (open.into_iter().map(|x| x.0).chain(whole).collect(), close)
    } else {
        (open.into_iter().map(|x| x.0).collect(), close)
    }
}

/// Makes a paragraph that is copied away from its place a paragraph of its own: what belongs to
/// a place (the drawing XML, comments, bookmarks, fields, tracked changes, a section break) is
/// left behind, and the pictures it shows become pictures of the program's own
pub fn detach_for_copy(p: &mut Paragraph) {
    let own: Vec<InlineImage> = p.images.iter().chain(p.images_new.iter()).filter_map(|im| carry_picture(im, 0, usize::MAX - 1, usize::MAX - 1)).collect();
    p.images = Vec::new();
    p.images_new = own;
    p.anchors = Vec::new();
    p.anchor_offs = Default::default();
    p.comments = Vec::new();
    p.bookmarks = Vec::new();
    p.fields = Vec::new();
    p.rev.deleted = Vec::new();
    p.rev.mark = Vec::new();
    p.sect = None;
    p.sdt_open = Vec::new();
    p.sdt_close = 0;
}

impl Table {
    /// The rows `rows` of the table (and only the cells in `cols` of them) as a table of its own,
    /// for Copy. A part of a table that is read from a file holds the rows themselves
    pub fn copy_part(&self, rows: std::ops::Range<usize>, cols: Option<std::ops::Range<usize>>) -> Table {
        let mut t = self.clone();
        let whole = rows.start == 0 && rows.end >= self.rows.len() && cols.is_none();
        t.marks = Vec::new();
        t.revs = Vec::new();
        fn pick<T>(v: &mut Vec<T>, keep: &std::ops::Range<usize>) {
            let mut i = 0usize;
            v.retain(|_| {
                i += 1;
                keep.contains(&(i - 1))
            });
        }
        pick(&mut t.rows, &rows);
        pick(&mut t.row_mm, &rows);
        pick(&mut t.row_exact, &rows);
        pick(&mut t.row_keep, &rows);
        pick(&mut t.row_jc, &rows);
        pick(&mut t.row_hrule, &rows);
        pick(&mut t.row_pr_ex, &rows);
        pick(&mut t.row_pr_raw, &rows);
        if let Some(cols) = cols {
            // The columns are those of the grid; a cell that reaches out of them is cut to them
            for row in &mut t.rows {
                let mut at = 0usize;
                row.retain_mut(|c| {
                    let own = at..at + c.span();
                    at = own.end;
                    let left = own.end.min(cols.end).saturating_sub(own.start.max(cols.start));
                    if left > 0 && left < own.len() {
                        c.col_span = left as u8;
                        c.tcw = None;
                    }
                    left > 0
                });
            }
            pick(&mut t.col_mm, &cols);
            pick(&mut t.col_ratio, &cols);
            t.width_mm = None;
            t.width_pct = None;
            t.rel_width_pct = None;
        }
        if !whole {
            t.external = None;
        }
        for row in &mut t.rows {
            for cell in row {
                for p in &mut cell.paragraphs {
                    detach_for_copy(p);
                }
            }
        }
        t
    }
}

/// The picture `im` of a paragraph of `len` bytes when it stands in the part `from..to` of it,
/// moved to the start of the part. A drawn shape (no picture bytes) is not carried
fn carry_picture(im: &InlineImage, from: usize, to: usize, len: usize) -> Option<InlineImage> {
    if im.shape.is_some() || (im.bytes.is_empty() && im.src.is_none() && im.tex.is_none()) {
        return None;
    }
    let mut c = im.clone();
    if im.off == usize::MAX {
        // A floating picture is anchored at the start of its paragraph (Word anchors it where
        // it was inserted, which is almost always there): it comes along when the copy begins
        // at the start of the paragraph, whether all of the text or only the head is selected
        let _ = (to, len);
        return (from == 0).then_some(c);
    }
    if im.off < from || im.off > to || (im.off == to && to < len && from < to) {
        return None;
    }
    c.off = im.off - from;
    Some(c)
}

/// Puts the pictures of `frag` into text that was pasted at the byte `at` of `paras`, and
/// nothing else (a document that cannot hold the looks, such as an .adoc)
pub fn paste_pictures_in(paras: &mut [&mut Paragraph], at: usize, frag: &Fragment) {
    let mut starts = Vec::with_capacity(paras.len());
    let mut a = 0usize;
    for p in paras.iter() {
        starts.push(a);
        a += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
    }
    let mut pos = at;
    for fp in &frag.paras {
        let flen: usize = fp.runs.iter().map(|r| r.text.len()).sum();
        let Some(i) = starts.iter().rposition(|s| *s <= pos) else { break };
        let off = pos - starts[i];
        for im in &fp.images_new {
            let mut c = im.clone();
            if c.off != usize::MAX {
                c.off += off;
            }
            paras[i].images_new.push(c);
        }
        pos += flen + 1;
    }
}

/// Puts the looks of `frag` over text that was pasted at the byte `at` of `paras` (the text
/// must be the characters of the fragment; a paragraph that differs is left as it is). The
/// paragraph format goes to the paragraphs that the paste started: not the first, which
/// goes on in the paragraph it was pasted into, unless the copy began at the start of its
/// paragraph and that one was empty (`into_empty`), or the whole paragraph was copied and it was
/// pasted at the start of one; and not the last when the copy ended inside one.
pub fn paste_fragment_in(paras: &mut [&mut Paragraph], at: usize, frag: &Fragment, into_empty: bool) {
    let mut starts = Vec::with_capacity(paras.len());
    let mut a = 0usize;
    for p in paras.iter() {
        starts.push(a);
        a += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
    }
    let n = frag.paras.len();
    let mut pos = at;
    for (k, fp) in frag.paras.iter().enumerate() {
        let flen: usize = fp.runs.iter().map(|r| r.text.len()).sum();
        let Some(i) = starts.iter().rposition(|s| *s <= pos) else { break };
        let off = pos - starts[i];
        let dp = &mut *paras[i];
        let dlen: usize = dp.runs.iter().map(|r| r.text.len()).sum();
        if off + flen > dlen {
            break;
        }
        let (left, rest) = split_runs(&dp.runs, off);
        let (mid, right) = split_runs(&rest, flen);
        let mid_text: String = mid.iter().map(|r| r.text.as_str()).collect();
        let frag_text: String = fp.runs.iter().map(|r| r.text.as_str()).collect();
        if mid_text != frag_text {
            break;
        }
        let mut runs = left;
        runs.extend(fp.runs.iter().cloned());
        runs.extend(right);
        normalize_runs(&mut runs);
        let with_format = if k == 0 {
            frag.starts_at_head && (into_empty || (off == 0 && n > 1))
        } else {
            k < n - 1 || frag.ends_at_tail
        };
        if with_format {
            let mut np = fp.clone();
            np.anchors = std::mem::take(&mut dp.anchors);
            np.images = std::mem::take(&mut dp.images);
            // The pictures the paragraph had stay; the copied ones are added below
            np.images_new = std::mem::take(&mut dp.images_new);
            np.comments = std::mem::take(&mut dp.comments);
            np.bookmarks = std::mem::take(&mut dp.bookmarks);
            np.fields = std::mem::take(&mut dp.fields);
            np.rev = std::mem::take(&mut dp.rev);
            np.sect = dp.sect.take();
            np.nested = dp.nested.take();
            *dp = np;
        }
        dp.runs = runs;
        for im in &fp.images_new {
            let mut c = im.clone();
            if c.off != usize::MAX {
                c.off += off;
            }
            dp.images_new.push(c);
        }
        pos += flen + 1;
    }
}

impl Document {
    /// The body text `range` as a [`Fragment`] (for Copy and Cut inside the app)
    pub fn fragment(&self, range: std::ops::Range<usize>) -> Fragment {
        fragment_in(self.paragraphs(), range)
    }

    /// Puts the pictures of `frag` into text pasted at `at` (see [`paste_pictures_in`])
    pub fn paste_pictures(&mut self, at: usize, frag: &Fragment) {
        let mut paras: Vec<&mut Paragraph> = self.paragraphs_mut().collect();
        paste_pictures_in(&mut paras, at, frag);
    }

    /// Puts the looks of `frag` on text pasted at `at` (see [`paste_fragment_in`])
    pub fn paste_fragment(&mut self, at: usize, frag: &Fragment, into_empty: bool) {
        let mut paras: Vec<&mut Paragraph> = self.paragraphs_mut().collect();
        paste_fragment_in(&mut paras, at, frag, into_empty);
    }
}

pub(super) fn split_runs(runs: &[Run], byte: usize) -> (Vec<Run>, Vec<Run>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut at = 0usize;
    for r in runs {
        let end = at + r.text.len();
        if end <= byte {
            left.push(r.clone());
        } else if at >= byte {
            right.push(r.clone());
        } else {
            let cut = byte - at;
            let mut a = r.clone();
            a.text = r.text[..cut].to_string();
            let mut b = r.clone();
            b.text = r.text[cut..].to_string();
            // 参照(フィールド)の中を割った = 手で書き換えた。
            // 半分ずつが参照を名乗ると更新で二重になるので、普通の字に降ろす。
            // ルビも同じ(半分の基底に同じ読みが二重に付くのを防ぐ)
            a.fmt.field = None;
            b.fmt.field = None;
            a.fmt.ruby = None;
            b.fmt.ruby = None;
            left.push(a);
            right.push(b);
        }
        at = end;
    }
    (left, right)
}

/// 空の run を除き、同じ書式の隣り合う run を繋ぐ(編集で際限なく増やさない)。
/// 全部空なら、空の run を1つ残す(空の段落の形)。
pub(super) fn normalize_runs(runs: &mut Vec<Run>) {
    // 字を全部消しても、段落は自分の大きさを覚えている(指定があれば)
    let keep_pt = runs.first().and_then(|r| r.size_pt);
    let mut out: Vec<Run> = Vec::new();
    for r in runs.drain(..) {
        // **脚注の印だけは、字が無くても残す。** ここで落とすと、
        // 読めていても編集や組版を一度通っただけで印が消える
        if r.text.is_empty() && r.fmt.footnote.is_none() {
            continue;
        }
        match out.last_mut() {
            Some(last)
                if last.size_pt == r.size_pt && last.font == r.font && last.fmt == r.fmt =>
            {
                last.text.push_str(&r.text);
            }
            _ => out.push(r),
        }
    }
    if out.is_empty() {
        out.push(Run { text: String::new(), size_pt: keep_pt, font: None,
                       fmt: CharFormat::default() });
    }
    *runs = out;
}

impl Document {
    /// 脚注(`endnote` が真なら文末脚注)を足し、本文に置く**印**を返す。
    ///
    /// **id は既にある物と衝突しない値を選ぶ。** docx は
    /// `footnotes.xml` と `endnotes.xml` を別々に番号付けするので、
    /// 衝突を見るのは**同じ種類の中だけ**でよい。
    /// 番号(1・2・i・ii)は組むときに出てくる順で振るので、ここでは決めない。
    ///
    /// 返した印を run の `fmt.footnote` に入れれば、その位置が注の位置になる。
    pub fn add_footnote(&mut self, endnote: bool, paragraphs: Vec<Paragraph>) -> FootnoteRef {
        let mut n = 1u32;
        while self.footnotes.iter().any(|f| f.endnote == endnote && f.id == n.to_string())
            || self
                .note_ids_taken
                .iter()
                .any(|(id, e)| *e == endnote && *id == n.to_string())
        {
            n += 1;
        }
        let id = n.to_string();
        self.footnotes.push(Footnote {
            id: id.clone(),
            endnote,
            paragraphs,
            added: true, edited: false,
        });
        FootnoteRef { id, endnote }
    }

    /// 平文から文書を作る。字の大きさは**指定しない**(文書の既定に従う)。
    /// ここで数を入れると、作っただけの文書が「大きさ指定つき」になる
    pub fn plain(text: &str) -> Document {
        Document {
            blocks: text
                .split('\n')
                .map(|p| Block::Para(Paragraph {
                    line_spacing: 1.0,
                    runs: vec![Run { text: p.to_string(), size_pt: None, font: None, fmt: Default::default() }],
                    ..Default::default() }))
                .collect(),
            ..Default::default()
        }
    }

    /// 画面・紙に写すときの、この文書の基準の大きさ(pt)。
    /// docDefaults にあればそれ、無ければ [`DEFAULT_PT`]
    pub fn base_pt(&self) -> f32 {
        self.size_pt.unwrap_or(DEFAULT_PT)
    }

    /// Whether the space before the first paragraph of a page is added: an odt says no with
    /// `AddParaTableSpacingAtStart` false in its settings, any other document yes
    pub fn space_at_page_start(&self) -> bool {
        !self.odf_source
            || !self.odf_compat.as_ref().is_some_and(|c| c.iter().any(|(n, _, v)| n == "AddParaTableSpacingAtStart" && v == "false"))
    }

    /// Whether the body text of every page but the first starts without the space above its first
    /// paragraph, after a break too: an odt whose settings have `TabOverSpacing` and not
    /// `TabOverMargin`, which LibreOffice writes for a docx of Word 2013 or later
    /// (sw/source/core/layout/calcmove.cxx, SwFrame::IsCollapseUpper)
    pub fn odf_collapses_page_heads(&self) -> bool {
        let on = |name: &str| self.odf_compat.as_ref().is_some_and(|c| c.iter().any(|(n, _, v)| n == name && v == "true"));
        self.odf_source && on("TabOverSpacing") && !on("TabOverMargin")
    }

    /// Whether the document has the definition of this paragraph style
    pub fn defines_para_style(&self, id: &str) -> bool {
        self.styles.iter().chain(&self.styles_new).any(|s| s.id == id && s.kind == "paragraph")
    }

    /// The style id that a paragraph takes with a role. An odt names its styles by the names
    /// LibreOffice gives them; a heading there names none (the role says it), as the reader
    /// leaves it. In other documents the role is enough
    pub fn role_style(&self, role: ParaStyle) -> Option<String> {
        if !self.odf_source {
            return None;
        }
        let id = match role {
            ParaStyle::Body => return Some("Standard".into()),
            ParaStyle::Title => "Title",
            ParaStyle::Quote => "Quotations",
            _ => return None,
        };
        self.defines_para_style(id).then(|| id.to_string())
    }

    /// Whether the space below the last paragraph of a header or footer belongs to its height:
    /// `HeaderSpacingBelowLastPara` of an odt
    pub fn odf_space_below_header(&self) -> bool {
        self.odf_source && self.odf_compat.as_ref().is_some_and(|c| c.iter().any(|(n, _, v)| n == "HeaderSpacingBelowLastPara" && v == "true"))
    }

    /// Whether the empty paragraph between a table and the end of the cell it stands in takes no
    /// room: `CollapseEmptyCellPara` of an odt, on unless the settings turn it off
    pub fn odf_collapses_cell_ends(&self) -> bool {
        let off = |c: &Vec<(String, String, String)>| c.iter().any(|(n, _, v)| n == "CollapseEmptyCellPara" && v == "false");
        self.odf_source && !self.odf_compat.as_ref().is_some_and(off)
    }

    /// 段落の「自動」の空き(pt)。[`Paragraph::auto_before`] を見てください
    pub fn auto_space_pt(&self) -> f32 {
        if self.no_html_auto_space { 5.0 } else { 14.0 }
    }

    /// **段落スタイルが言う字の大きさ(pt)。**
    ///
    /// docx は3段で決めます。run の `w:rPr` が一番強く、次が段落スタイルの
    /// `w:rPr`、最後が `docDefaults` です。真ん中を読んでいなかったので、
    /// 内閣府の調査票が 12pt ではなく 11pt で組まれていました
    /// (2026-09-01。本文のスタイル Body Text が `w:sz 24` を言っています)。
    ///
    /// 元になるスタイル(`w:basedOn`)をたどります。輪になっている定義でも
    /// 止まるよう、たどる回数を限ります。
    pub fn style_pt(&self, id: Option<&str>) -> Option<f32> {
        self.style_look(id, |l| l.size_pt)
    }

    /// **段落スタイルが言う書体の名前。** 決め方は [`Document::style_pt`] と
    /// 同じです。この文書は Normal が「ＭＳ 明朝」と言っていて、run は
    /// 何も言っていません。行送りは原本の書体で決まるので、ここが引けないと
    /// 書体から高さを出せません。
    pub fn style_font(&self, id: Option<&str>) -> Option<String> {
        self.style_look(id, |l| l.font.clone())
    }

    /// **The language of Latin text of a run** (`w:lang w:val`, ECMA-376 17.3.2.20), by the
    /// order of the standard: what the run says, then its character style, its paragraph
    /// style (each with the styles it is based on) and `w:docDefaults`. `None`: none of them
    /// says, which is American English for the names of a date.
    ///
    /// `own` is [`CharFormat::lang`]. `char_style` is the run's `w:rStyle`, `para_style` the
    /// paragraph's `w:pStyle` (`None` takes the default paragraph style).
    pub fn run_lang(&self, own: Option<&str>, char_style: Option<&str>, para_style: Option<&str>) -> Option<String> {
        own.map(str::to_string)
            .or_else(|| char_style.and_then(|c| self.style_lang(Some(c))))
            .or_else(|| self.style_lang(para_style))
            .or_else(|| self.lang_default.val.clone())
    }

    /// The language of Latin text a style states, through the styles it is based on
    /// (`None` takes the default paragraph style)
    pub fn style_lang(&self, id: Option<&str>) -> Option<String> {
        self.style_look(id, |l| l.lang.clone())
    }

    /// スタイルの欧文の書体([`StyleLook::font_latin`])
    pub fn style_font_latin(&self, id: Option<&str>) -> Option<String> {
        self.style_look(id, |l| l.font_latin.clone())
    }

    /// **スタイル定義を1つにまとめる。** 元になるスタイル(`w:basedOn`)を
    /// たどり、手前のスタイルが言っていない所だけ先のスタイルで埋めます。
    ///
    /// この文書がその名前のスタイルを持っていなければ `None` です。
    /// テンプレートを重ねてよいかどうかの判断にも使います
    /// ([`crate::theme::compose`])。
    pub fn style_bundle(&self, id: &str) -> Option<(StyleLook, StyleParaLook)> {
        // (The layout reads the styles of a docx here; an odt's paragraphs are laid out from what
        // `theme::compose` made of them, and its styles are asked by `style_chain`)
        if self.odf_source {
            return None;
        }
        self.style_chain(id)
    }

    /// [`Document::style_bundle`] for any document: the definition of a style with the styles
    /// it is based on put under it
    pub fn style_chain(&self, id: &str) -> Option<(StyleLook, StyleParaLook)> {
        let draw =
            |i: &str| self.styles.iter().chain(self.styles_new.iter()).find(|s| s.id == i);
        let mut lk = StyleLook::default();
        let mut pl = StyleParaLook::default();
        let mut now_at = id;
        let mut was_found = false;
        for _ in 0..16 {
            let Some(s) = draw(now_at) else { break };
            was_found = true;
            lk.bold = lk.bold.or(s.look.bold);
            lk.italic = lk.italic.or(s.look.italic);
            lk.underline = lk.underline.or(s.look.underline);
            lk.strike = lk.strike.or(s.look.strike);
            lk.size_pt = lk.size_pt.or(s.look.size_pt);
            if lk.color.is_none() && !lk.color_auto {
                lk.color = s.look.color.clone();
                lk.color_auto = s.look.color_auto;
            }
            lk.font = lk.font.clone().or_else(|| s.look.font.clone());
            lk.font_latin = lk.font_latin.clone().or_else(|| s.look.font_latin.clone());
            lk.fill = lk.fill.clone().or_else(|| s.look.fill.clone());
            lk.caps = lk.caps.or(s.look.caps);
            lk.spacing_pt = lk.spacing_pt.or(s.look.spacing_pt);
            lk.kern = lk.kern.or(s.look.kern);
            lk.lang = lk.lang.clone().or_else(|| s.look.lang.clone());
            lk.lang_asian = lk.lang_asian.clone().or_else(|| s.look.lang_asian.clone());
            lk.size_asian_pt = lk.size_asian_pt.or(s.look.size_asian_pt);
            lk.bold_asian = lk.bold_asian.or(s.look.bold_asian);
            lk.italic_asian = lk.italic_asian.or(s.look.italic_asian);
            pl.align = pl.align.or(s.para.align);
            pl.space_before_pt = pl.space_before_pt.or(s.para.space_before_pt);
            pl.space_after_pt = pl.space_after_pt.or(s.para.space_after_pt);
            pl.auto_before = pl.auto_before.or(s.para.auto_before);
            pl.auto_after = pl.auto_after.or(s.para.auto_after);
            // 倍率と pt は 1 組。子がどちらかを言っていれば親の物は受け継がない
            if pl.line_spacing.is_none() && pl.line_pt.is_none() {
                pl.line_spacing = s.para.line_spacing;
                pl.line_pt = s.para.line_pt;
            }
            // (The indents of the list a style names come before those of the style it is based on;
            // the order of 17.7.2 is applied style by style, as Euro-Office does)
            pl.indent = pl.indent.or(s.para.indent.filter(|_| pl.list_indent.is_none()));
            pl.left_twips = pl.left_twips.or(s.para.left_twips.filter(|_| pl.list_left_twips.is_none()));
            pl.right_twips = pl.right_twips.or(s.para.right_twips);
            pl.first_line_twips = pl.first_line_twips.or(s.para.first_line_twips.filter(|_| pl.list_first_twips.is_none()));
            pl.list_left_twips = pl.list_left_twips.or(s.para.list_left_twips);
            pl.list_first_twips = pl.list_first_twips.or(s.para.list_first_twips);
            pl.list_indent = pl.list_indent.or(s.para.list_indent);
            // (An odt style's list is already the whole of what it has, and a style that states
            // the list, an empty one too, is the last word)
            if !pl.tabs_stated {
                if s.para.tabs_stated {
                    pl.tab_stops = s.para.tab_stops.clone();
                    pl.tabs_stated = true;
                } else if pl.tab_stops.is_empty() {
                    pl.tab_stops = s.para.tab_stops.clone();
                }
            }
            pl.list = pl.list.or(s.para.list);
            pl.list_no_tab = pl.list_no_tab.or(s.para.list_no_tab);
            pl.list_color = pl.list_color.clone().or_else(|| s.para.list_color.clone());
            pl.list_size_pt = pl.list_size_pt.or(s.para.list_size_pt);
            pl.list_jc = pl.list_jc.or(s.para.list_jc);
            pl.list_fmt = pl.list_fmt.or(s.para.list_fmt);
            if pl.list_id.is_none() {
                (pl.list_id, pl.list_level) = (s.para.list_id, pl.list_level.or(s.para.list_level));
            }
            pl.list_text = pl.list_text.clone().or_else(|| s.para.list_text.clone());
            pl.contextual_spacing = pl.contextual_spacing.or(s.para.contextual_spacing);
            pl.keep_next = pl.keep_next.or(s.para.keep_next);
            pl.keep_lines = pl.keep_lines.or(s.para.keep_lines);
            pl.widow_control = pl.widow_control.or(s.para.widow_control);
            pl.no_grid = pl.no_grid.or(s.para.no_grid);
            pl.auto_space_de = pl.auto_space_de.or(s.para.auto_space_de);
            pl.auto_space_dn = pl.auto_space_dn.or(s.para.auto_space_dn);
            pl.flags = pl.flags.or(s.para.flags);
            pl.border = pl.border.or(s.para.border);
            pl.shade = pl.shade.clone().or_else(|| s.para.shade.clone());
            match s.based_on.as_deref() {
                Some(o) => now_at = o,
                None => break,
            }
        }
        was_found.then_some((lk, pl))
    }

    /// The definition of the style a paragraph follows: the one it names, else the default
    /// paragraph style of the file (`w:style w:default="1"`, ECMA-376 17.7.4.17)
    pub fn para_chain(&self, p: &Paragraph) -> Option<(StyleLook, StyleParaLook)> {
        match p.style_id.as_deref() {
            Some(id) => self.style_chain(id),
            None => {
                let s = self.styles.iter().chain(self.styles_new.iter()).find(|s| s.default && s.kind == "paragraph")?;
                self.style_chain(&s.id)
            }
        }
    }

    /// スタイルの見た目を、元になるスタイル(`w:basedOn`)をたどって引く。
    /// 輪になっている定義でも止まるよう、たどる回数を限ります。
    fn style_look<T>(&self, id: Option<&str>, find_in: impl Fn(&StyleLook) -> Option<T>) -> Option<T> {
        if self.odf_source {
            return None;
        }
        let draw =
            |i: &str| self.styles.iter().chain(self.styles_new.iter()).find(|s| s.id == i);
        // **名乗らない段落は、その種類の既定のスタイル**に従います
        let defaults = || {
            self.styles
                .iter()
                .chain(self.styles_new.iter())
                .find(|s| s.default && s.kind == "paragraph")
                .map(|s| s.id.as_str())
        };
        let mut now_at = match id {
            Some(i) => i,
            None => defaults()?,
        };
        for _ in 0..16 {
            let s = draw(now_at)?;
            if let Some(v) = find_in(&s.look) {
                return Some(v);
            }
            now_at = s.based_on.as_deref()?;
        }
        None
    }
}

// ---------- 紙面(組んだ結果) ----------

/// 置かれた1文字。座標は紙の左上原点・mm。
#[derive(Debug, Clone)]
pub struct Cell {
    pub ch: char,
    pub x_mm: f32,
    pub w_mm: f32,
    pub size_pt: f32,
    /// 段落の頭からのバイト位置。**カーソルはこの値で本文と結ぶ**
    /// (行の文字数で数えると、折り返しや落とした空白でずれる)
    pub off: usize,
    /// この字の書式。**画面も紙も同じものを見る**ので、
    /// 太字や色が片方だけ出ることが起きない
    pub fmt: CharFormat,
    /// この字の書体(run の指定。None は文書の既定)。
    /// 行の中で書体が混ざっても、描く側が連なりごとに切り替えられる
    pub font: Option<String>,
    /// The kerning laid into `w_mm` after this character (mm, negative
    /// closes the next one up). The print ends a stretch of text here, so
    /// the next character stands where the layout put it
    pub kern_mm: f32,
}

/// The characters of a [`Line`]. Cloning shares them, and a change copies them first, so
/// that copying a whole [`Sheet`] (the screen keeps one beside the one it stacks into pages)
/// does not copy every character of a long document
#[derive(Debug, Clone, Default)]
pub struct Cells(std::sync::Arc<CellsInner>);

/// The characters and what is worked out from them once for all the layouts that share them
#[derive(Debug, Default)]
struct CellsInner {
    v: Vec<Cell>,
    /// The largest size of the characters (`f32` bits), or `u32::MAX` when not worked out
    max_size: std::sync::atomic::AtomicU32,
}

impl Clone for CellsInner {
    fn clone(&self) -> CellsInner {
        CellsInner { v: self.v.clone(), max_size: std::sync::atomic::AtomicU32::new(u32::MAX) }
    }
}

impl std::ops::Deref for Cells {
    type Target = Vec<Cell>;
    fn deref(&self) -> &Vec<Cell> {
        &self.0.v
    }
}

impl std::ops::DerefMut for Cells {
    fn deref_mut(&mut self) -> &mut Vec<Cell> {
        let inner = std::sync::Arc::make_mut(&mut self.0);
        *inner.max_size.get_mut() = u32::MAX;
        &mut inner.v
    }
}

impl From<Vec<Cell>> for Cells {
    fn from(v: Vec<Cell>) -> Cells {
        Cells(std::sync::Arc::new(CellsInner { v, max_size: std::sync::atomic::AtomicU32::new(u32::MAX) }))
    }
}

impl FromIterator<Cell> for Cells {
    fn from_iter<I: IntoIterator<Item = Cell>>(i: I) -> Cells {
        Cells::from(i.into_iter().collect::<Vec<Cell>>())
    }
}

impl<'a> IntoIterator for &'a Cells {
    type Item = &'a Cell;
    type IntoIter = std::slice::Iter<'a, Cell>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.v.iter()
    }
}

impl<'a> IntoIterator for &'a mut Cells {
    type Item = &'a mut Cell;
    type IntoIter = std::slice::IterMut<'a, Cell>;
    fn into_iter(self) -> Self::IntoIter {
        let inner = std::sync::Arc::make_mut(&mut self.0);
        *inner.max_size.get_mut() = u32::MAX;
        inner.v.iter_mut()
    }
}

impl IntoIterator for Cells {
    type Item = Cell;
    type IntoIter = std::vec::IntoIter<Cell>;
    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl Cells {
    /// The characters as a plain vector (copied only when they are shared)
    pub fn into_vec(self) -> Vec<Cell> {
        std::sync::Arc::try_unwrap(self.0).unwrap_or_else(|a| (*a).clone()).v
    }

    /// The largest `size_pt` of the characters (0 for none). Worked out once and kept with the
    /// characters, which a long document's pagination asks of every line
    pub fn max_size_pt(&self) -> f32 {
        use std::sync::atomic::Ordering::Relaxed;
        let bits = self.0.max_size.load(Relaxed);
        if bits != u32::MAX {
            return f32::from_bits(bits);
        }
        let m = self.0.v.iter().map(|c| c.size_pt).fold(0.0f32, f32::max);
        self.0.max_size.store(m.to_bits(), Relaxed);
        m
    }
}

#[derive(Debug, Clone)]
pub struct Line {
    pub cells: Cells,
    pub y_mm: f32, // ベースライン
    /// 本文由来か。**表のセルの行は false** —
    /// カーソルや変換下線の位置合わせは本文の行だけを数える
    pub from_body: bool,
    /// この行の頭が、本文(段落を \n で繋いだもの)の何バイト目か。
    /// 表の行では**セルの文章**の中の位置
    pub byte0: usize,
    /// 表のセル由来なら (表の番号, 行, 列)
    pub cell: Option<(usize, usize, usize)>,
    /// **どの段落の行か。** 本文の段落の頭のバイト位置で、同じ値の行は
    /// 1 つの段落です。頁の境で 1 行だけを残さない決め(`w:widowControl`、
    /// ECMA-376 17.3.1.44)と、次の段落と同じ頁に置く決め(`w:keepNext`、
    /// 17.3.1.15)に要ります。本文以外の行は `usize::MAX` です
    pub para0: usize,
    /// その段落が `w:keepNext` か
    pub keep_next: bool,
    /// The paragraph keeps all its lines on one page (`w:keepLines`,
    /// ECMA-376 17.3.1.14)
    pub keep_lines: bool,
    /// その段落で「1 行だけを境に残さない」が効くか(`w:widowControl`。
    /// Word の既定は入で、`w:val="0"` と書いたときだけ切れます)
    pub widow: bool,
    /// Where this line's text starts (mm from the text area's left).
    /// A line with no characters has no `Cell` to ask, so without this
    /// the caret in an empty table cell fell back to the text area's
    /// left and stood outside the table (2026-09-21).
    pub x0_mm: f32,
    /// **描くときに字を下げる量(mm)。** `y_mm` は行の箱の上から
    /// [`BASE_UP_MM`](crate::BASE_UP_MM) の所(頁割りやカーソルの物差し)で、
    /// 字はそこからこれだけ下に描く。Word は行の箱の余り(`atLeast` の指定と
    /// 字の高さの差)を字の**上**に置くので、見出しのように箱が高い行ほど
    /// 字が下がる(2026-09-08、Word の PDF と並べて測った。16pt の見出しで
    /// 11pt、本文で 4pt)。行間 1.5 の余りは Word も下に置くので、そこは下げない
    pub dip_mm: f32,
    /// **The space this line's paragraph asked for above it** (mm).
    ///
    /// Only a paragraph's first line carries it; every other line is 0. In the table cells of an
    /// odt every line has the one of its paragraph (see `paginate_full` in the paper crate).
    /// A page that starts at an explicit break keeps this space, so the
    /// paginator has to know how much of the height above the line is it
    /// (`w:spacing w:before`, ECMA-376 17.3.1.33)
    pub before_mm: f32,
    /// How far below [`Line::y_mm`] a line without letters needs room on its page: an empty
    /// paragraph may be lower than a line of text. `None` goes by the letters. A line of an odt
    /// whose height does not go by its letters has it too, without the padding of its cell
    pub foot_mm: Option<f32>,
    /// **行の頭にある印のセルの数**(箇条書きの「・」や番号、脚注の番号。
    /// 2026-09-11)。印は本文の字ではなく、`off` は 0 のまま入っている。
    /// キャレットや選択の位置を出すときは、この数だけ飛ばして本文の字を見る。
    /// 前は印のセルも見ていたので、項目の頭のキャレットが「・」の左に立ち、
    /// 空の項目では本文の位置に立たなかった
    pub head: usize,
}

impl Line {
    /// この行が本文の何バイト目までを含むか(行末の改行は含まない)。
    ///
    /// 行の中の字は連続しているとは限らない(折り返しで空白が落ちる)ので、
    /// 最後の字の段落内位置から出す。頭の印は数えない
    pub fn byte_end(&self) -> usize {
        let body = self.body_cells();
        let base = body.iter().map(|c| c.off).min().unwrap_or(0);
        // Deleted text of a tracked change (drawn, but not in the text) does
        // not count: the line ends at its last character of the text
        body.iter()
            .rev()
            .find(|c| !c.fmt.is_deleted_text())
            .map(|c| self.byte0 + (c.off + c.ch.len_utf8()) - base)
            .unwrap_or(self.byte0)
    }

    /// 本文の字のセル(頭の印を除く)
    pub fn body_cells(&self) -> &[Cell] {
        &self.cells[self.head.min(self.cells.len())..]
    }

    /// 行頭から `upto` バイト目に立つ字のセル(頭の印は見ない)。
    /// 行末なら None
    pub fn cell_at(&self, upto: usize) -> Option<&Cell> {
        let body = self.body_cells();
        let base = body.iter().map(|c| c.off).min().unwrap_or(0);
        body.iter().find(|c| c.off - base >= upto && !c.fmt.is_deleted_text())
    }

    /// 行頭から `upto` バイト目のキャレットの x(行の座標 mm)。
    /// 行末(空の項目なら印の直後)は最後のセルの右端
    pub fn x_at(&self, upto: usize) -> f32 {
        self.cell_at(upto)
            .map(|c| c.x_mm)
            .or_else(|| self.cells.last().map(|c| c.x_mm + c.w_mm))
            .unwrap_or(self.x0_mm)
    }
}

impl Line {
    pub fn text(&self) -> String {
        self.cells.iter().map(|c| c.ch).collect()
    }
    pub fn width_mm(&self) -> f32 {
        self.cells.iter().map(|c| c.w_mm).sum()
    }
}

/// **一本の罫線**(表の罫線と、段落の囲み)。
///
/// **太さを持ちます**(2026-09-21)。前は座標だけだったので、どの線も
/// 同じ太さで引いていました。Word の請求書の型紙(`0644da1f`)は表スタイルの
/// `w:tblStylePr w:type="lastRow"` に `w:bottom w:sz="18"`(2.25pt)を書き、
/// ほかの罫線は 0.5pt です(ECMA-376 17.4.67)。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rule {
    /// [x1, y1, x2, y2] mm
    pub at: [f32; 4],
    /// 太さ(pt)。0 は引く側の既定
    pub pt: f32,
    /// 色。`None` は黒(docx の `w:color="auto"`)
    pub rgb: Option<[u8; 3]>,
    /// How the line is broken up (`w:val` of ECMA-376 17.18.2 ST_Border):
    /// 0 solid, otherwise a [`BorderPen::dash`] kind (with [`ODF_DASH`] in an odt)
    pub dash: u8,
}

/// **`RRGGBB` を 3 つの数にする。** `auto` と空は `None` です
pub fn hex3(v: &str) -> Option<[u8; 3]> {
    let v = v.trim();
    if v.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(v, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

impl Rule {
    /// **`double` と `triple` を、細い線の並びに開く。**
    ///
    /// ECMA-376 17.18.2 の `double` は 2 本、`triple` は 3 本で、線と線の
    /// 間は線と同じ太さです。`pt` はその全部が占める幅なので、1 本の太さは
    /// `pt / (2n - 1)` になります。縦の罫線は横に並べます。
    pub fn expand(self, n: u8) -> Vec<Rule> {
        let n = n.max(1) as usize;
        if n == 1 || self.pt <= 0.0 {
            return vec![self];
        }
        let thin = self.pt / (2 * n - 1) as f32;
        let mm = thin * 25.4 / 72.0;
        // A vertical rule (a table's left or right edge, or a paragraph's) is
        // set side by side; a horizontal one is set below
        let is_vertical = (self.at[0] - self.at[2]).abs() < 1e-4;
        (0..n)
            .map(|i| {
                let d = mm * 2.0 * i as f32;
                let at = if is_vertical {
                    [self.at[0] + d, self.at[1], self.at[2] + d, self.at[3]]
                } else {
                    [self.at[0], self.at[1] + d, self.at[2], self.at[3] + d]
                };
                Rule { at, pt: thin, rgb: self.rgb, dash: self.dash }
            })
            .collect()
    }
}

impl Rule {
    /// 太さを言わない線(引く側の既定で引く)
    pub fn new(at: [f32; 4]) -> Self {
        Self { at, pt: 0.0, rgb: None, dash: 0 }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Sheet {
    pub lines: Vec<Line>,
    /// 縦書きか。真なら vert_x が行ごとの「列の左肩の x(絶対 mm)」を持ち、
    /// Cell.x_mm は「上からの距離」の意味になる。描く側は1字ずつ置く
    pub vertical: bool,
    pub vert_x: Vec<f32>,
    /// On a vertical page: the width (mm) of the column of each line, which is the line height of
    /// its paragraph (a 54 pt title takes a wider column than the body). A glyph is centred in it.
    /// 0 for a ruby line, whose glyphs stand at `vert_x` as they are, and -1 for a line that is
    /// not folded at all (a line of a table cell, which stays horizontal where the layout put it)
    pub vert_w: Vec<f32>,
    /// On a vertical page, before folding: `(y_mm, line height)` of the lines the layout pushed,
    /// which `fold_vertical` turns into column widths
    pub vert_lh: Vec<(f32, f32)>,
    /// ここで新しいページを始める、という y(巻物の座標)。
    /// 紙に写す側([`paper`]相当)がこれを見て強制的に頁を割る
    pub breaks: Vec<f32>,
    /// The pages (top and bottom, in the coordinate of `breaks`) whose text was cut into columns:
    /// what stands in them fits, and the pagination cuts them nowhere else (`fold_columns_at`)
    pub folded_pages: Vec<(f32, f32)>,
    /// 引く線(表の罫線)。画面も紙も、これをそのまま引く
    pub rules: Vec<Rule>,
    /// **塗る四角**(セルの背景・表の帯)。([x, y, 幅, 高さ] mm, RRGGBB)。
    ///
    /// **罫線より先に敷きます** — 後にすると線を塗り潰します。
    /// 文書の表はまだ使いませんが、表計算の紙面が同じ形に載るために
    /// 要ります(2026-08-27 発注者「文書の方の grid と同じでないですか」)。
    pub fills: Vec<([f32; 4], String)>,
    /// **見出しの行を持つ表の番号。** 表が頁をまたぐとき、次の頁の頭に
    /// 見出しの行を繰り返します(2026-08-27 発注者「タイトル行の繰り返しも
    /// 同じものがあるはず」)。`Table::header_row` は模型に在り、adoc も
    /// HTML も docx も見ていましたが、**紙だけが見ていません**でした
    pub header_tables: Vec<usize>,
    /// **頁の境で割らない表の行**((表の番号, 行)。docx の `w:cantSplit`)。
    /// 頁割りがこれを見て、入り切らない行を丸ごと次の紙へ送る(2026-09-09)
    pub keep_rows: Vec<(usize, usize)>,
    /// Rows of an odt that are higher than their text (`style:min-row-height`). One goes to the next
    /// page whole when its text would fit on this page and its height would not; when the text does
    /// not fit either, it breaks between its lines (MEASURED on LibreOffice 26.8.3.1, 2026-12-26)
    pub roomy_rows: Vec<(usize, usize)>,
    /// The sheet is laid out from an ODF file: a table row breaks across pages between the
    /// lines of its cells (and between the rows of a table inside it), as LibreOffice does,
    /// unless it is in `keep_rows`; a docx row that fits a page goes to the next one whole
    pub odf_source: bool,
    /// The document's default font (the font of a character with none of its own), so that the
    /// pagination can ask the face how far below its baseline a line's box reaches
    pub base_font: Option<String>,
    /// 表のセルの当たり判定(クリックでセルを選ぶため)
    pub cell_boxes: Vec<CellBox>,
    /// 置いた画像(実体, [x, 上端y, 幅, 高さ] mm)。画面も紙もこれを見る。
    /// The third is the picture's fill rectangle ([`InlineImage::fill`]): the
    /// picture is stretched to it and cut to the box
    pub images: Vec<(std::sync::Arc<Vec<u8>>, [f32; 4], Option<[f32; 4]>)>,
    /// Inline shapes placed like images: (raw drawing XML, [x, top, w, h] mm)
    pub inline_shapes: Vec<InlineShape>,
    /// Floating pictures (`wp:anchor` + `wp:wrapNone`), placed by the paper
    /// side after pagination; drawn like `images`, never part of a line.
    ///
    /// The third number is the picture's place in the shape tree of its
    /// group, the same number [`DocShape::z`] carries, so a group's
    /// pictures and shapes are drawn in file order.
    ///
    /// The fourth is the box to clip to, when the picture is stretched to a
    /// fill rectangle bigger than the shape that holds it (`a:fillRect`,
    /// ECMA-376 20.1.8.30); the part outside the shape's box is not drawn.
    ///
    /// See [`FloatImage`] for the rest.
    pub float_images: Vec<FloatImage>,
    /// Where each paragraph that carries anchored drawings starts:
    /// (anchor XML, x of the text in mm, y of the first line's box top plus
    /// BASE_UP_MM). Body paragraphs and table cells alike; the paper side
    /// places the floating shapes from here (2026-09-19)
    pub anchors_at: Vec<(String, f32, f32)>,
    /// For an anchor of `anchors_at` (by its XML): how far (mm) the lines above its paragraph
    /// pushed the paragraph down, which the drawing does not follow (it stays where the paragraph
    /// stood; Word 16.0). The paper side takes it off the paragraph's y
    pub anchor_keep: std::collections::HashMap<String, f32>,
    /// For a docx drawing aligned on its line (by its XML): the height (mm) of the line that
    /// holds the anchor, as it stood before the text wrapped. `anchors_at` has that line's y
    pub anchor_line_h: std::collections::HashMap<String, f32>,
    /// For an ODF drawing aligned on its paragraph (by its XML): the height (mm) of the paragraph
    /// after its text wrapped, which the drawing was placed by
    pub anchor_para_h: std::collections::HashMap<String, f32>,
    /// The sizes of the text boxes that are as big as their text, by the XML of the
    /// anchor ([`crate::wrap::text_box_sizes`]), headers and footers included
    pub box_sizes: std::collections::HashMap<String, crate::wrap::BoxSize>,
    /// The drawings that lie over the empty paragraphs of an odt, while it is laid out
    pub covers: crate::wrap::Covers,
    /// **紙面の下に出す脚注**。組み上がった行を、印のある本文の行の y と
    /// 一緒に持つ。どのページに載るかは折る側([`paper`] の頁割り)が決める —
    /// **脚注の高さは本文に使える高さを削る**ので、頁割りと切り離せない
    pub notes: Vec<NoteBlock>,
    /// The endnotes, which stand after the body: the index in [`Document::footnotes`] and the
    /// lines of [`Sheet::lines`] that are its text
    pub end_notes: Vec<(usize, std::ops::Range<usize>)>,
    /// **節ごとの用紙**。「この y(巻物の座標)から先はこの用紙」の並びで、
    /// y の昇順。節が1つだけの文書では**空**にしてある — 空なら今までどおり
    /// 呼ぶ側の用紙1つで折ればよい、という約束(既存の道を変えないため)。
    /// 節の切れ目は必ず [`Sheet::breaks`] にも入るので、折る側は
    /// 「頁が変わった所で用紙を引き直す」だけでよい
    pub sect_pages: Vec<(f32, PageSetup)>,
    /// `sect_pages` と同じ並びで、その節のヘッダー・フッター。`None` は文書の物
    /// (最後の節)を使う
    pub sect_hfs: Vec<Option<SectionHf>>,
    /// For each of `sect_hfs`, the key of the part in [`Document::sect_hf`] it was taken from
    pub sect_hf_keys: Vec<Option<usize>>,
    /// **How each section numbers its pages** (`w:pgNumType`, ECMA-376
    /// 17.6.12), in the order the sections start, with the height at which
    /// each starts. Unlike `sect_pages` this holds every section, also a
    /// continuous one that starts in the middle of a page and does not change
    /// the paper. Empty when the document has one section
    pub num_sects: Vec<NumSect>,
    /// `Document::page_start`: the number the first page carries when `num_sects` is empty
    pub page_start: Option<i32>,
}

/// The numbering of the pages of a section (`w:pgNumType`, ECMA-376 17.6.12)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumSect {
    /// The height (the scroll's coordinate) where the section starts
    pub at: f32,
    /// `w:start`: the number the section's first page carries. `None` carries
    /// on from the page before
    pub start: Option<i32>,
    /// `w:fmt`
    pub fmt: NoteNumFmt,
    /// The section begins a page of its own (not a continuous one that goes on
    /// in the page): `at` is the break, and the page is the first one whose
    /// first line is at or after it. Otherwise the page is the one that holds `at`
    pub new_page: bool,
    /// The geometry of the section: its paper, margins and columns. The columns are folded
    /// section by section from it (`fold_columns_at`, ECMA-376 17.6.4, 17.6.22)
    pub page: PageSetup,
}

impl Sheet {
    /// Moves what stands at `y` (mm) and below it by `by`; a box or a line that reaches over `y`
    /// becomes that much longer or shorter. Going up, it takes the room above `y`, which holds
    /// nothing but such boxes and lines
    pub fn stretch(&mut self, y: f32, by: f32) {
        let at = |v: f32| match v >= y - 0.01 {
            true => v + by,
            false => v.min(y + by.min(0.0)),
        };
        let span = |r: &mut [f32; 4]| (r[1], r[3]) = (at(r[1]), at(r[1] + r[3]) - at(r[1]));
        let top = |r: &mut [f32; 4]| r[1] = at(r[1]);
        self.lines.iter_mut().for_each(|l| l.y_mm = at(l.y_mm));
        self.breaks.iter_mut().for_each(|b| *b = at(*b));
        self.folded_pages.iter_mut().for_each(|(a, b)| (*a, *b) = (at(*a), at(*b)));
        self.rules.iter_mut().for_each(|r| (r.at[1], r.at[3]) = (at(r.at[1]), at(r.at[3])));
        self.fills.iter_mut().for_each(|(r, _)| span(r));
        for b in &mut self.cell_boxes {
            (b.top_mm, b.h_mm) = (at(b.top_mm), at(b.top_mm + b.h_mm) - at(b.top_mm));
        }
        for (_, r, clip) in &mut self.images {
            top(r);
            clip.iter_mut().for_each(top);
        }
        self.inline_shapes.iter_mut().for_each(|(_, r, _)| top(r));
        for f in &mut self.float_images {
            top(&mut f.rect);
            f.clip.iter_mut().for_each(top);
        }
        self.anchors_at.iter_mut().for_each(|(_, _, y)| *y = at(*y));
        self.notes.iter_mut().for_each(|n| n.at_y = at(n.at_y));
        self.sect_pages.iter_mut().for_each(|(y, _)| *y = at(*y));
        self.num_sects.iter_mut().for_each(|n| n.at = at(n.at));
    }

    /// 巻物の高さ `y` に効いている用紙。`sect_pages` が空なら None
    /// (節が1つ = 呼ぶ側の用紙をそのまま使う)。
    pub fn setup_at(&self, y: f32) -> Option<PageSetup> {
        let mut cur = None;
        for (at, pg) in &self.sect_pages {
            if y >= *at - 0.01 {
                cur = Some(*pg);
            } else {
                break;
            }
        }
        cur
    }
}

/// 紙面の下に出す脚注ひとつぶん(組み上がった形)。
#[derive(Debug, Clone, Default)]
pub struct NoteBlock {
    /// The note, as its index in [`Document::footnotes`]
    pub no: usize,
    /// **印のある本文の行の y**(巻物)。この行が載るページの下に出す
    pub at_y: f32,
    /// 組み上がった行。`y_mm` は**この脚注の中の相対**(0 から下へ)
    pub lines: Vec<Line>,
    /// 高さ(mm)
    pub h_mm: f32,
    /// The column of the page the note stands in, when the text of its mark is in columns: Word
    /// puts a note under the column that holds its mark. `None` is a note of the full width
    pub col: Option<usize>,
    /// Where that column begins, from the left margin (mm)
    pub x_mm: f32,
    /// The width the note was laid out for (mm)
    pub w_mm: f32,
}

/// The space between the text and the notes at the foot of a page (mm); the line that parts them
/// stands in its middle
pub const NOTE_GAP_MM: f32 = 3.0;

/// Where the notes of one page stand, in heights counted from the bottom margin upwards
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotePlaces {
    /// The note (its index in [`Sheet::notes`]) and its top above the bottom margin (mm)
    pub notes: Vec<(usize, f32)>,
    /// The lines that part the notes from the text: `(x from the left margin, height above the
    /// bottom margin, the width of the notes under it)`
    pub seps: Vec<(f32, f32, f32)>,
}

impl Sheet {
    /// Where the notes `idx` of a page stand. The notes of the full width are at the very bottom;
    /// the notes of columns stand above them, each under its own column
    pub fn note_places(&self, idx: &[usize]) -> NotePlaces {
        let mut out = NotePlaces::default();
        let mut cols: Vec<Option<usize>> = Vec::new();
        for i in idx {
            if let Some(n) = self.notes.get(*i) {
                if !cols.contains(&n.col) {
                    cols.push(n.col);
                }
            }
        }
        // (`None` sorts before the columns)
        cols.sort_unstable();
        let mut foot = 0.0f32;
        for col in cols {
            let of = |i: &&usize| self.notes.get(**i).is_some_and(|n| n.col == col);
            let total: f32 = idx.iter().filter(of).map(|i| self.notes[*i].h_mm).sum();
            let mut top = foot + total;
            if let Some(n) = idx.iter().find(of).map(|i| &self.notes[*i]) {
                out.seps.push((n.x_mm, top + NOTE_GAP_MM * 0.5, n.w_mm));
            }
            for i in idx.iter().filter(of) {
                out.notes.push((*i, top));
                top -= self.notes[*i].h_mm;
            }
            if col.is_none() {
                foot = total + NOTE_GAP_MM;
            }
        }
        out
    }
}

/// 表のセル1つぶんの場所。
#[derive(Debug, Clone, Copy)]
pub struct CellBox {
    pub table: usize,
    pub row: usize,
    pub col: usize,
    pub x_mm: f32,
    pub top_mm: f32,
    pub w_mm: f32,
    pub h_mm: f32,
    /// The space between the bottom of the cell's text and the bottom of the cell: the cell's
    /// padding below, which a line of the cell has to leave free at the foot of a page when the
    /// row breaks there (LibreOffice: the print area of a cell excludes its padding)
    pub pad_below_mm: f32,
    /// The room above the text of the cell: its padding, and in an odt the line above its row
    pub pad_above_mm: f32,
}

/// 番号をカタカナにする(ア・イ・ウ…)。**事務の様式の3段目**です。
///
/// 五十音の 45 字を順に使い、それより多いときは「ア1」のように数を足します
/// (使い切って番号が消えるより、重ならないほうがましです)。
fn katakana(nth: usize) -> String {
    const KANA_A: [&str; 45] = [
        "ア", "イ", "ウ", "エ", "オ", "カ", "キ", "ク", "ケ", "コ",
        "サ", "シ", "ス", "セ", "ソ", "タ", "チ", "ツ", "テ", "ト",
        "ナ", "ニ", "ヌ", "ネ", "ノ", "ハ", "ヒ", "フ", "ヘ", "ホ",
        "マ", "ミ", "ム", "メ", "モ", "ヤ", "ユ", "ヨ",
        "ラ", "リ", "ル", "レ", "ロ", "ワ", "ヲ",
    ];
    match nth / KANA_A.len() {
        0 => KANA_A[nth].to_string(),
        round_of => format!("{}{}", KANA_A[nth % KANA_A.len()], round_of),
    }
}

/// Built-in paragraph style names that were renamed on 2026-12-18 (the word 塊 became ブロック).
/// This is the one place that lists them. Readers of a format (`書式/*.toml`), a docx or an odt
/// pass the name through [`canonical_style_name`], so files that still use an old name get the
/// same look as the new name. Writers always use the new names.
pub const OLD_STYLE_NAMES: &[(&str, &str)] = &[
    ("塊の区切り", "ブロックの区切り"),
    ("塊の中", "ブロックの中"),
    ("塊の題", "ブロックの題"),
    ("コードの塊", "コードブロック"),
    ("例の塊", "例のブロック"),
    ("字のまま出す塊", "字のまま出すブロック"),
    ("傍注の塊", "サイドバー"),
    ("覚え書きの塊", "覚え書きのブロック"),
    ("そのまま通す塊", "そのまま通すブロック"),
    ("詩の塊", "詩のブロック"),
    ("註記の塊", "註記のブロック"),
    ("ヒントの塊", "ヒントのブロック"),
    ("重要の塊", "重要のブロック"),
    ("警告の塊", "警告のブロック"),
    ("注意の塊", "注意のブロック"),
];

/// The current name of a paragraph style: an old name from [`OLD_STYLE_NAMES`] becomes the new
/// one, any other name is returned as it is.
pub fn canonical_style_name(name: &str) -> &str {
    OLD_STYLE_NAMES.iter().find(|(old, _)| *old == name).map_or(name, |(_, new)| new)
}

#[cfg(test)]
mod key_cost_tests {
    use super::*;

    fn para(runs: &[&str]) -> Block {
        Block::Para(Paragraph {
            runs: runs
                .iter()
                .map(|t| Run { text: t.to_string(), size_pt: None, font: None, fmt: CharFormat::default() })
                .collect(),
            ..Default::default()
        })
    }

    /// The difference found without building the body text is the one found with it
    #[test]
    fn body_diff_is_what_diff_range_says_of_the_body_text() {
        let mut d = Document::default();
        d.blocks = vec![
            para(&["abc", "def"]),
            para(&[]),
            para(&["日本語の", "文章です"]),
            Block::Table(Table::default()),
            para(&["あいう"]),
            para(&["end"]),
        ];
        let old = d.body_text();
        let mut texts = vec![
            old.clone(),
            String::new(),
            "x".to_string(),
            old.replacen("def", "dXef", 1),
            old.replacen("日本語", "日本", 1),
            old.replacen("あいう", "あいえう", 1),
            old.replacen('\n', "", 1),
            old.replacen('\n', "\n\n", 1),
            format!("{old}z"),
            format!("z{old}"),
            old.replace("end", "en"),
            old.replace("あ", "ぃ"),
        ];
        // One character changed at every place, and one taken out
        let chars: Vec<(usize, char)> = old.char_indices().collect();
        for &(i, c) in &chars {
            let mut t = old.clone();
            t.replace_range(i..i + c.len_utf8(), "語");
            texts.push(t);
            let mut t = old.clone();
            t.replace_range(i..i + c.len_utf8(), "");
            texts.push(t);
            let mut t = old.clone();
            t.insert(i, 'é');
            texts.push(t);
        }
        for t in &texts {
            let want = if *t == old { None } else { Some(crate::bookmark::diff_range(&old, t)) };
            assert_eq!(d.body_diff(t), want, "old {old:?} new {t:?}");
        }
        // A document with no paragraph says the same as the empty text
        let mut e = Document::default();
        e.blocks = vec![Block::Table(Table::default())];
        assert_eq!(e.body_diff(""), None);
        assert_eq!(e.body_diff("ab"), Some(crate::bookmark::diff_range("", "ab")));
    }

    /// The place of a deletion is taken from the editor also when the last paragraph is empty: of
    /// several empty paragraphs the one at the caret goes, not the last of them
    #[test]
    fn a_deletion_among_empty_paragraphs_takes_the_one_at_the_caret() {
        let para = |t: &str, k: u32| {
            Block::Para(Paragraph {
                left_twips: k as i32,
                runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: CharFormat::default() }],
                ..Default::default()
            })
        };
        for last in ["", "x", "end"] {
            let texts = ["a", "", "", "", "", last];
            let mut d = Document { blocks: texts.iter().zip(1..).map(|(t, k)| para(t, k)).collect(), ..Default::default() };
            let mut ed = crate::Editor::new(&d.body_text());
            ed.move_to(2, false);
            ed.delete();
            d.set_body_text_at(ed.text(), ed.last_splice());
            let left: Vec<i32> = d.paragraphs().map(|p| p.left_twips).collect();
            assert_eq!(left, [1, 3, 4, 5, 6], "last paragraph {last:?}");
        }
    }

    /// Typing through `set_body_text` still gives the document the text
    #[test]
    fn set_body_text_gives_the_document_the_text() {
        let mut d = Document::default();
        d.blocks = vec![para(&["abc", "def"]), Block::Table(Table::default()), para(&["日本語"])];
        for t in ["abXcdef\n日本語", "abcdef\n日本", "abcdef\n日本語\nnew", "abcdef", "", "q\nw\ne"] {
            d.set_body_text(t);
            assert_eq!(d.body_text(), t);
        }
    }

    /// Enter before a commented paragraph, or before the commented words of one, leaves the
    /// comment with its text
    #[test]
    fn a_comment_goes_with_its_text_when_the_paragraph_is_split() {
        let cases = [
            ("Before\n\nsome words", 2, Some((0, 10)), None),
            ("Before\n\nsome words", 2, None, None),
            ("Before\nsome \nwords", 2, Some((5, 10)), Some((0, 5))),
            ("Before\nsome \nwords", 1, Some((0, 4)), None),
        ];
        for (text, holder, range, _) in cases {
            let mut d = Document::default();
            d.blocks = vec![para(&["Before"]), para(&["some words"])];
            let Block::Para(p) = &mut d.blocks[1] else { unreachable!() };
            p.comments = vec![Comment { text: "c".into(), range, ..Default::default() }];
            d.set_body_text(text);
            let held: Vec<usize> = d.paragraphs().enumerate().filter(|(_, p)| !p.comments.is_empty()).map(|(i, _)| i).collect();
            assert_eq!(held, vec![holder], "{text:?} {range:?}");
        }
    }

    /// The largest size kept with the characters follows the characters
    #[test]
    fn the_largest_size_of_a_line_follows_its_cells() {
        let cell = |pt: f32| Cell {
            ch: 'a', x_mm: 0.0, w_mm: 1.0, size_pt: pt, off: 0, fmt: CharFormat::default(), font: None, kern_mm: 0.0,
        };
        let mut cells: Cells = vec![cell(10.0), cell(14.0)].into();
        assert_eq!(cells.max_size_pt(), 14.0);
        // A copy shares the characters and the answer; a change in one is not seen in the other
        let mut copy = cells.clone();
        assert_eq!(copy.max_size_pt(), 14.0);
        copy[1].size_pt = 9.0;
        assert_eq!(copy.max_size_pt(), 10.0);
        assert_eq!(cells.max_size_pt(), 14.0);
        cells.push(cell(20.0));
        assert_eq!(cells.max_size_pt(), 20.0);
        for c in &mut cells {
            c.size_pt = 7.0;
        }
        assert_eq!(cells.max_size_pt(), 7.0);
        assert_eq!(Cells::default().max_size_pt(), 0.0);
    }
}

/// The 16 highlight colours of Euro-Office's palette with the `w:highlight` value each one is
/// written as (ECMA-376 17.18.40 ST_HighlightColor), in the order of its palette
pub const HIGHLIGHT_COLOURS: [(&str, &str); 16] = [
    ("yellow", "FFFF00"),
    ("green", "00FF00"),
    ("cyan", "00FFFF"),
    ("magenta", "FF00FF"),
    ("blue", "0000FF"),
    ("red", "FF0000"),
    ("darkBlue", "00008B"),
    ("darkCyan", "008B8B"),
    ("darkGreen", "006400"),
    ("darkMagenta", "800080"),
    ("darkRed", "8B0000"),
    ("darkYellow", "808000"),
    ("white", "FFFFFF"),
    ("lightGray", "D3D3D3"),
    ("darkGray", "A9A9A9"),
    ("black", "000000"),
];

/// The `w:highlight` name of a highlight that is held as a name or as `RRGGBB`. `None` for a
/// colour the 16 do not have (a file of ours that wrote the colour as it was, or a paste)
pub fn highlight_name(v: &str) -> Option<&'static str> {
    let v = v.trim_start_matches('#');
    HIGHLIGHT_COLOURS.iter().find(|(n, h)| *n == v || h.eq_ignore_ascii_case(v)).map(|(n, _)| *n)
}

/// The colour `RRGGBB` of a highlight held as a name or as `RRGGBB`
pub fn highlight_hex(v: &str) -> Option<String> {
    if let Some((_, h)) = HIGHLIGHT_COLOURS.iter().find(|(n, _)| *n == v) {
        return Some(h.to_string());
    }
    let h = v.trim_start_matches('#');
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_uppercase())
}

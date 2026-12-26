//! **テンプレート(テーマ)** — スタイル名 → 書式の表+ページ設定。
//!
//! 発注者 2026-08-16(DESIGN「本文とテンプレートを分ける」): 本文は意味だけ、
//! 見た目はテンプレートが持つ。画面は常に「本文×テンプレート」の合成。
//! Word の失敗(直接書式が同じくらい簡単なら誰もスタイルを使わない)を
//! 設計で防ぎ、HTML 変換(本文×テンプレート = HTML×CSS)を成り立たせる。
//!
//! - 形は TOML の部分集合。**読み手は自前**(settings.toml・rpc の JSON と
//!   同じ流儀 — 依存を増やさない)。節 `[スタイル.見出し1]` と
//!   `キー = 値`(文字列・数・真偽)だけで、入れ子の表や配列は受けない
//! - キーは**日本語と英語の両方**を受ける(リボンの名乗り `札`/`label` と
//!   同じ前例)。AI が生成する成果物なので、どちらで書かれても読める
//! - [`compose`] が意味だけの [`Document`] の**写し**に書式を流し込む。
//!   一方通行 — 写しから意味を推測して戻すことはしない

use crate::doc::{Align, Block, Document, PageSetup, ParaStyle};

/// スタイル1つの書式。`None`/`false` は「テンプレートは指定しない」
/// (文書の既定に従う)。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleDef {
    /// スタイル名。役割の分は固定名(本文・見出し1〜3・引用)。
    /// 利用者が新設した分は自由な名前で、段落の `style_id` が名指す
    pub name: String,
    pub size_pt: Option<f32>,
    pub font: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// 文字色 `RRGGBB`
    pub color: Option<String>,
    /// 段落の背景色 `RRGGBB`(docx の網かけ)
    pub shade: Option<String>,
    pub align: Option<Align>,
    pub space_before_pt: f32,
    pub space_after_pt: f32,
    /// 行間の倍率。`None` は指定なし
    pub line_spacing: Option<f32>,
    /// **1行目の字下げ**(全角の文字数)。日本語の本文は1字下げるのが普通。
    /// `None` は指定なし。負の値(ぶら下げ)は受けない
    pub first_line_chars: Option<f32>,
}

/// **組み方** — 媒体の違いはここに集まる(発注者 2026-08-16
/// 「テンプレートだけ変更すれば Web やアプリビルダーも作れる。横幅可変・
/// ページ区切りなし。PowerPoint は文字がページを跨がらない。それだけのこと」)。
///
/// | 媒体 | 横幅 | 区切り | 跨ぎ |
/// |---|---|---|---|
/// | 紙(docx / PDF) | 固定(mm) | ページ | 跨ぐ |
/// | Web / アプリ | **可変**(窓の幅) | **なし**(1本の流れ) | — |
/// | 発表(スライド) | 固定 | **節**(見出し1 ごと) | **跨がない** |
///
/// 3値とも 2026-08-17 に入った。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Break {
    /// 紙のように、入る分で折る
    #[default]
    Page,
    /// 折らない(1本の長い流れ = Web)
    None,
    /// **節ごとに1枚**(見出し1 で改める = 発表)
    Section,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Setting {
    /// 横幅が窓に従う(紙の幅を使わない)
    pub fluid: bool,
    /// 区切り方
    pub br: Break,
    /// **字が枚を跨がない**(入りきらない段落は丸ごと次へ送る)。
    /// 発表の資料の作法 — 1つの文が2枚に割れると読めない
    pub keep: bool,
}

impl Setting {
    /// 折らない(Web の流し組み)
    pub fn endless(&self) -> bool {
        self.br == Break::None
    }
    /// 節ごとに1枚(発表)
    pub fn per_section(&self) -> bool {
        self.br == Break::Section
    }
}

/// その言語だけの、文書の既定。`[文書.ko]` のような節で書きます。
///
/// `None` は「この言語では言わない」で、`[文書]` の分がそのまま効きます。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LangDoc {
    pub font: Option<String>,
    pub size_pt: Option<f32>,
    /// その言語の既定の用紙(幅 mm, 高さ mm)。**アメリカだけレターです**
    /// (2026-08-30 発注者)。他の言語は A4 なので、書かなければ `None` です
    pub paper_mm: Option<(f32, f32)>,
}

/// 用紙の名前を mm に直す。**読む側と書く側で同じ表を見ます**
pub fn youshi_mm(na: &str) -> Option<(f32, f32)> {
    match na {
        "A4" => Some((210.0, 297.0)),
        "A4横" | "A4 landscape" => Some((297.0, 210.0)),
        "A3" => Some((297.0, 420.0)),
        "B5" => Some((182.0, 257.0)),
        // アメリカの標準の用紙。8.5 × 11 インチ
        "レター" | "Letter" => Some((215.9, 279.4)),
        _ => None,
    }
}

/// mm を用紙の名前に戻す。**[`youshi_mm`] と往復できます**
pub fn youshi_na(wh: (f32, f32)) -> &'static str {
    for na in ["A4", "A4横", "A3", "B5", "レター"] {
        if youshi_mm(na) == Some(wh) {
            return na;
        }
    }
    "A4"
}

fn youshi_error(na: &str) -> String {
    format!("知らない用紙: {na}(A4 / A4横 / A3 / B5 / レター)")
}

/// テンプレート。文書の頭の `:template: 名前` が名指す実体。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Theme {
    /// 組み方(紙 / Web)。既定は紙
    pub setting: Setting,
    /// 文書の既定の書体(`[文書]` の `書体`)
    pub font: Option<String>,
    /// 文書の既定の字の大きさ(`[文書]` の `大きさ`)
    pub size_pt: Option<f32>,
    /// **言語ごとの `[文書]`**(`[文書.ko]`)。
    ///
    /// 発注者 2026-08-26「PCやディレクトリーの標準テンプレートには、
    /// フォントやサイズが言語によって違うことを考慮しないといけない」。
    ///
    /// 書体が言語で違うのは字が無いからです。大きさも違います —
    /// 日本語の本文は 10.5pt、英語は 11pt、ベトナム語の公文書は 13pt が
    /// 普通で、同じ数字にすると読みにくくなります。
    ///
    /// 中身は (言語の札, その言語の既定)。[`for_language`](Theme::for_language)
    /// が畳みます。
    pub lang_docs: Vec<(String, LangDoc)>,
    /// ページ設定(`[ページ]`)。`None` はテンプレートが指定しない
    pub page: Option<PageSetup>,
    /// 記入欄の送り先(`[送り先]`)。アプリの形で書き出すときに使います。
    /// **どこへ送るかも見た目と同じくテンプレートの持ち物**です — 同じ
    /// 記入用紙を、試験の宛先と本番の宛先で使い分けられます
    pub submit: Option<Submit>,
    /// ページの飾り(`[ページ]` の中)。**ページの飾りは見た目なので
    /// テンプレートの持ち物です**(2026-08-18)。前は文書の側にしか無く、
    /// adoc で保存すると消えていました。
    ///
    /// ヘッダーとフッターの中では `{ページ}` と `{ページ数}` がその頁の
    /// 数字になります。
    pub header: Option<String>,
    pub footer: Option<String>,
    pub watermark: Option<String>,
    /// ページの色 `RRGGBB`
    pub page_color: Option<String>,
    /// 縦書き(右の列から左へ)
    pub vertical: bool,
    pub styles: Vec<StyleDef>,
    /// **様式(セル)**。申請書のような枠の書類の形です(2026-08-18)。
    /// 中身は本文のラベル付きリスト(`項目:: 値`)が持ち、ここは枠だけを
    /// 持ちます。結び付けは名前で取ります
    pub forms: Vec<Form>,
}

/// 様式(セル)1つ。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Form {
    pub name: String,
    pub rows: Vec<FormRow>,
}

/// 様式の1行。`セル` に項目の名前を並べ、`幅` があれば桁の比になります。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormRow {
    /// この行に並べる項目の名前
    pub cells: Vec<String>,
    /// 桁の幅の比。空なら等分
    pub widths: Vec<f32>,
}

/// 記入した内容の送り先。
#[derive(Debug, Clone, PartialEq)]
pub struct Submit {
    /// 送り先(`action`)
    pub action: String,
    /// 送り方。`"post"` か `"get"`
    pub method: String,
    /// 送るボタンの文字
    pub label: String,
}

impl Default for Submit {
    fn default() -> Self {
        Self { action: String::new(), method: "post".into(), label: "送信".into() }
    }
}

impl Theme {
    /// 名前でスタイルを引く
    pub fn style(&self, name: &str) -> Option<&StyleDef> {
        let name = crate::doc::canonical_style_name(name);
        self.styles.iter().find(|s| s.name == name)
    }

    /// その言語に当たる `[文書.xx]`。
    ///
    /// 探し方は札そのもの(`pt-br`)が先で、無ければ言語だけ(`pt`)です。
    /// ブラジルの分を書いてあればそちらを、書いていなければポルトガル語の
    /// 分を使う、ということです。
    pub fn lang_doc(&self, lang: &str) -> Option<&LangDoc> {
        let base = lang.split('-').next().unwrap_or(lang);
        self.lang_docs
            .iter()
            .find(|(t, _)| t.eq_ignore_ascii_case(lang))
            .or_else(|| self.lang_docs.iter().find(|(t, _)| t.eq_ignore_ascii_case(base)))
            .map(|(_, d)| d)
    }

    /// いま画面が使っている言語で畳んだ写し。
    ///
    /// **重ねる前に、段ごとに畳んでください。** 先に重ねると、綴りの
    /// テンプレートが `[文書.en]` でしか大きさを言っていないとき、その
    /// 大きさが下の段の大きさに埋められて効かなくなります。
    pub fn for_current_language(&self) -> Theme {
        self.for_language(&crate::font::default_language())
    }

    /// **その言語の分を畳んだ写し。**
    ///
    /// `[文書.ko]` に書いてあることで `[文書]` を上書きします。使う側は
    /// これを通してから `font` と `size_pt` を見てください。
    pub fn for_language(&self, lang: &str) -> Theme {
        let mut th = self.clone();
        if let Some(d) = self.lang_doc(lang) {
            if d.font.is_some() {
                th.font = d.font.clone();
            }
            if d.size_pt.is_some() {
                th.size_pt = d.size_pt;
            }
            // **用紙も言語で変わります。** アメリカ英語だけレターです
            // (2026-08-30 発注者「en は、イギリスとアメリカの2つにして」)
            if let Some((w, h)) = d.paper_mm {
                let p = th.page.get_or_insert_with(crate::doc::PageSetup::default);
                (p.w_mm, p.h_mm) = (w, h);
            }
        }
        th
    }

    /// 役割に対応する固定のスタイル名
    pub fn role_name(style: ParaStyle) -> Option<&'static str> {
        match style {
            ParaStyle::Body => Some("本文"),
            ParaStyle::Title => Some("表題"),
            ParaStyle::Quote => Some("引用"),
            ParaStyle::Heading(1) => Some("見出し1"),
            ParaStyle::Heading(2) => Some("見出し2"),
            ParaStyle::Heading(3) => Some("見出し3"),
            ParaStyle::Heading(4) => Some("見出し4"),
            ParaStyle::Heading(5) => Some("見出し5"),
            ParaStyle::Heading(_) => Some("見出し6"),
            // 目次・図表目次の行は「目次の更新」が作る物 — テンプレートの
            // スタイルでは(まだ)着せ替えない
            ParaStyle::Toc(_) | ParaStyle::Tof => None,
        }
    }
}

/// **同梱の既定のテンプレート。** 今までの新規文書の見た目
/// (writer の `set_para_style` が焼き付けていた 16/13/11.5pt 太字)を
/// そのまま写した物 — 既定テーマでの合成は、直接書式の時代と同じ紙面に
/// なる(段階Aの門番)。TOML の字で持つのは、**形式そのものを毎回
/// 通す**ため — 同梱だけ Rust の直書きだと、読み手の穴に気づけない
pub const DEFAULT_TOML: &str = r#"# aiseed office の既定のテンプレート

# **本文の大きさは言語で違います**(2026-08-26 発注者)。同じ 11pt でも、
# 日本語は大きく見え、ベトナム語は記号が潰れます。それぞれの国で
# 普通とされている大きさを既定にします。
#
# 書体はここでは決めません。機械にある物から選ぶので(typeset::font の
# default_family)、テンプレートに名前を書くとかえって外れます。
[文書]
大きさ = 10.5

# 英語・ドイツ語などラテン文字の言語。Word の既定が 11pt
#
# **英語は国まで名乗ります**(2026-08-30 発注者)。アメリカだけ用紙が
# レター(8.5 × 11 インチ)で、イギリスは他と同じ A4 です
[文書.en-us]
大きさ = 11
用紙 = "レター"
[文書.en-gb]
大きさ = 11
[文書.de]
大きさ = 11
[文書.es]
大きさ = 11
[文書.fr]
大きさ = 11
[文書.it]
大きさ = 11
[文書.id]
大きさ = 11
[文書.pt]
大きさ = 11
[文書.pt-br]
大きさ = 11
[文書.tr]
大きさ = 11
[文書.ru]
大きさ = 11

# ベトナム語の公文書は 13pt(声調の記号が二重に付くので、小さいと潰れます)
[文書.vi]
大きさ = 13

# 韓国語は 10pt
[文書.ko]
大きさ = 10

# 中国語は簡体が五号(10.5pt)、繁体は 12pt
[文書.zh]
大きさ = 10.5
[文書.zh-tw]
大きさ = 12

[スタイル.表題]
大きさ = 20
太字 = true
後の空き = 10

[スタイル.見出し1]
大きさ = 16
太字 = true

[スタイル.見出し2]
大きさ = 13
太字 = true

[スタイル.見出し3]
大きさ = 11.5
太字 = true

[スタイル.引用]
斜体 = true
色 = "444444"

# The styles Euro-Office's new document also lists in its gallery (sdkjs default-styles.js:
# NoSpacing, Subtitle, IntenseQuote, ListParagraph). Only what a style here can say is set:
# the borders and the indents of Intense Quote and List Paragraph have no field.
[スタイル.行間詰め]
行間 = 1.0

[スタイル.副題]
大きさ = 14
色 = "595959"

[スタイル.明確な引用]
斜体 = true
色 = "0F4761"
揃え = "中央"
前の空き = 18
後の空き = 18

[スタイル.リスト段落]

# **本家の AsciiDoc の書き方の見た目。** うちでは編集できませんが、
# 開いたときに「そういう塊だ」と分かるように既定を置きます
[スタイル.註記]
太字 = true
背景色 = "FFF6E0"

# 註記の仲間(TIP: / IMPORTANT: / WARNING: / CAUTION:)。
# 印ごとに別のスタイルなので、色を分けられます
[スタイル.ヒント]
太字 = true
背景色 = "E8F6EC"

[スタイル.重要]
太字 = true
背景色 = "FFF0F0"

[スタイル.警告]
太字 = true
色 = "9C2B2B"
背景色 = "FFF0F0"

[スタイル.注意]
太字 = true
背景色 = "FFF6E0"

[スタイル.ブロックの区切り]
色 = "8A8A8A"

[スタイル.ブロックの中]
書体 = "Noto Sans Mono CJK JP"

# 塊の種類ごとの見た目(2026-09-03)。名前は読み手が付けます
[スタイル.コードブロック]
書体 = "Noto Sans Mono CJK JP"
背景色 = "F4F6F8"

[スタイル.字のまま出すブロック]
書体 = "Noto Sans Mono CJK JP"

# 字下げの段落(頭が空白の段落。字のまま組む物)
[スタイル.字下げ]
書体 = "Noto Sans Mono CJK JP"

[スタイル.そのまま通すブロック]
書体 = "Noto Sans Mono CJK JP"
色 = "8A8A8A"

[スタイル.例のブロック]
背景色 = "FBFBF3"

[スタイル.サイドバー]
背景色 = "EEF3F6"

[スタイル.詩のブロック]
斜体 = true

[スタイル.註記のブロック]
背景色 = "FFF6E0"

[スタイル.ヒントのブロック]
背景色 = "E8F6EC"

[スタイル.重要のブロック]
背景色 = "FFF0F0"

[スタイル.警告のブロック]
色 = "9C2B2B"
背景色 = "FFF0F0"

[スタイル.注意のブロック]
背景色 = "FFF6E0"

# 行の中の等幅(`字`)。ブロックの中と同じ書体にします
[スタイル.等幅]
書体 = "Noto Sans Mono CJK JP"

[スタイル.ブロックの題]
太字 = true
色 = "444444"

[スタイル.説明のリスト]
太字 = true

[スタイル.取り込み]
色 = "8A8A8A"
斜体 = true

[スタイル.チェック]
色 = "1B6E3C"

[スタイル.見出し4]
大きさ = 11
太字 = true

[スタイル.見出し5]
大きさ = 10.5
太字 = true

# Heading 6 of Euro-Office has no size of its own (the body size) and is grey (595959)
[スタイル.見出し6]
大きさ = 10.5
太字 = true
色 = "595959"

# 塊に掛かる指定の行([source,python] など)。うちでは編集できませんが、
# 掛かっている塊が分かるように薄く出します
[スタイル.指定の行]
色 = "8A8A8A"

[スタイル.横の区切り線]
色 = "8A8A8A"

[スタイル.覚え書き]
色 = "9AA0A6"
斜体 = true
"#;

/// 既定のテンプレートを読む(壊れていたらそれは不具合 — panic でよい)
pub fn default_theme() -> Theme {
    // **いまの言語の分まで畳んで返します。** 呼ぶ側は「同梱の既定」と
    // 思って使うので、そこで言語を考えろというのは無理があります
    parse(DEFAULT_TOML)
        .expect("同梱の既定テンプレートが読めない")
        .for_current_language()
}

/// The folder, inside a document's folder and inside the settings folder, that holds the
/// formats (`書式/通知文.toml`).
///
/// A **format** (書式) is the look of a document: it has a name and lives in the folder of the
/// documents that use it (DESIGN, "テンプレートと書式を分ける", 2026-12-14). A document only sees
/// the formats of its own folder. The formats that are handed out or shared live in
/// `~/.config/aiseed-office/書式/`, and a copy is put into the folder of a document that names one.
pub const FORMAT_DIR: &str = "書式";

/// The name a document without `:書式:` uses: `書式/標準.toml` of its folder.
pub const STANDARD: &str = "標準";

/// The file the folder and the machine used before formats had names (`テンプレート.toml`).
/// It is still read, as `書式/標準.toml`.
const OLD_STANDARD_FILE: &str = "テンプレート.toml";

/// The file name of a format, with the purpose it is for (`通知文-印刷.toml`)
fn format_file_name(name: &str, purpose: Option<&str>) -> String {
    match purpose {
        Some(p) => format!("{name}-{p}.toml"),
        None => format!("{name}.toml"),
    }
}

/// Where a format of a folder is written: `<dir>/書式/<name>.toml`
/// (`<dir>/書式/<name>-<purpose>.toml` for a purpose such as `印刷` or `web`).
pub fn format_file(dir: &std::path::Path, name: &str, purpose: Option<&str>) -> std::path::PathBuf {
    dir.join(FORMAT_DIR).join(format_file_name(name, purpose))
}

/// The files that can hold a format in a folder, best first.
///
/// For a name: `書式/<name>.toml`, then the old `<name>.toml` beside the document (which has no
/// purpose variants). Without a name: `書式/標準.toml`, then the old `テンプレート.toml`
/// (`テンプレート-印刷.toml` for a purpose).
pub fn folder_candidates(
    dir: &std::path::Path,
    name: Option<&str>,
    purpose: Option<&str>,
) -> Vec<std::path::PathBuf> {
    match name {
        Some(n) => {
            let mut v = vec![format_file(dir, n, purpose)];
            if purpose.is_none() {
                v.push(dir.join(format_file_name(n, None)));
            }
            v
        }
        None => {
            let old = match purpose {
                Some(p) => format!("テンプレート-{p}.toml"),
                None => OLD_STANDARD_FILE.to_string(),
            };
            vec![format_file(dir, STANDARD, purpose), dir.join(old)]
        }
    }
}

/// The format file of a folder that exists (the first of [`folder_candidates`])
pub fn find_in_folder(
    dir: &std::path::Path,
    name: Option<&str>,
    purpose: Option<&str>,
) -> Option<std::path::PathBuf> {
    folder_candidates(dir, name, purpose).into_iter().find(|p| p.is_file())
}

/// The shared format of a name: `<config>/書式/<name>.toml`, then the old
/// `<config>/templates/<name>.toml`. `config_dir` is `~/.config/aiseed-office`.
pub fn find_shared(
    config_dir: &std::path::Path,
    name: &str,
    purpose: Option<&str>,
) -> Option<std::path::PathBuf> {
    let file = format_file_name(name, purpose);
    [config_dir.join(FORMAT_DIR).join(&file), config_dir.join("templates").join(&file)]
        .into_iter()
        .find(|p| p.is_file())
}

/// Where the standard of this machine is written (`<config>/書式/標準.toml`)
pub fn standard_file(config_dir: &std::path::Path) -> std::path::PathBuf {
    format_file(config_dir, STANDARD, None)
}

/// The standard of this machine that exists: `<config>/書式/標準.toml`, then the old
/// `<config>/テンプレート.toml`.
///
/// **The standard is three levels** (2026-08-26): the document says it itself, the folder's
/// format says it, or the machine's standard says it (here). A lower level fills in what the
/// upper one does not say; when nothing says it, the built-in default does.
pub fn find_standard(config_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    [standard_file(config_dir), config_dir.join(OLD_STANDARD_FILE)]
        .into_iter()
        .find(|p| p.is_file())
}

/// テンプレートを1つ、重ねずにそのまま読む。無い・壊れているなら `None`。
///
/// **その段が自分で何を言っているかを見るため**に要ります。重ねた後の
/// テンプレートでは、下の段の言い分が上の段の言い分に見えてしまいます。
/// 「書式の標準」の画面は、どの段が効いているかを見せるのが役目なので、
/// そこでは重ねる前を使います。
pub fn read_theme(at: &std::path::Path) -> Option<Theme> {
    parse(&std::fs::read_to_string(at).ok()?).ok()
}

/// テンプレートの字に、節とキーを1つ書き入れた字を返す。
///
/// **人が手で書いた行を残します。** 読んで組み直すと、注釈も並び順も
/// 消えてしまいます。テンプレートは手で書く物なので、それは困ります。
///
/// - その節にそのキーがあれば、**その行だけ**書き替えます
/// - 節はあってキーが無ければ、節の終わりに足します
/// - 節が無ければ、末尾に節ごと足します
///
/// `値` は TOML の値としてそのまま書きます。文字列なら `"…"` で囲んだ字を
/// 渡してください。
pub fn put(src: &str, section: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {value}");
    let mut out: Vec<String> = Vec::new();
    let mut in_section = false;
    let mut done = false;
    let mut saw_section = false;
    for l in src.lines() {
        let t = l.trim();
        if let Some(name) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            // 目当ての節から出るところ。まだ書けていなければここで足す
            if in_section && !done {
                out.push(line.clone());
                done = true;
            }
            in_section = name.trim() == section;
            saw_section |= in_section;
            out.push(l.to_string());
            continue;
        }
        if in_section && !done {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim() == key {
                    out.push(line.clone());
                    done = true;
                    continue;
                }
            }
        }
        out.push(l.to_string());
    }
    if !done {
        if !saw_section {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push(format!("[{section}]"));
        }
        out.push(line);
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// テンプレートの字から、節の中のキーを1行だけ消した字を返す。
///
/// [`put`] と対です。太字を外したときに `太字 = true` の行が残っていては
/// 困るので、無い物は行ごと消します。節やキーが無ければ何もしません。
pub fn drop_key(src: &str, section: &str, key: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut in_section = false;
    for l in src.lines() {
        let t = l.trim();
        if let Some(name) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_section = name.trim() == section;
            out.push(l);
            continue;
        }
        if in_section {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim() == key {
                    continue;
                }
            }
        }
        out.push(l);
    }
    let mut s = out.join("\n");
    if src.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// 節の名前を書き替えた字を返す(`[スタイル.旧]` → `[スタイル.新]`)。
///
/// 中の行は触りません。節が無ければそのまま返します。
pub fn rename_section(src: &str, from: &str, to: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for l in src.lines() {
        let t = l.trim();
        if let Some(name) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if name.trim() == from {
                out.push(format!("[{to}]"));
                continue;
            }
        }
        out.push(l.to_string());
    }
    let mut s = out.join("\n");
    if src.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// スタイル1つの節の名前(`スタイル.名前`)。
pub fn style_section(name: &str) -> String {
    format!("スタイル.{name}")
}

/// スタイル1つを字に書き入れた字を返す。
///
/// 持っている項目は [`put`] で書き、持っていない項目は [`drop_key`] で
/// 消します。人が手で書いた注釈と並び順は残ります。
pub fn put_style(src: &str, def: &StyleDef) -> String {
    let section = style_section(&def.name);
    let lines = style_lines(def);
    let mut s = src.to_string();
    for key in STYLE_KEYS {
        match lines.iter().find(|(k, _)| k == key) {
            Some((_, v)) => s = put(&s, &section, key, v),
            None => s = drop_key(&s, &section, key),
        }
    }
    // 何も持たないスタイルでも、節だけは残します(名前を選べるように)
    if lines.is_empty() && !s.lines().any(|l| l.trim() == format!("[{section}]")) {
        if !s.is_empty() && !s.ends_with('\n') {
            s.push('\n');
        }
        if !s.is_empty() {
            s.push('\n');
        }
        s.push_str(&format!("[{section}]\n"));
    }
    s
}

/// `[スタイル.名前]` に書けるキーの並び。[`put_style`] と [`write`] が
/// 同じ表を見ます
const STYLE_KEYS: &[&str] = &[
    "大きさ", "書体", "太字", "斜体", "下線", "色", "背景色", "揃え",
    "前の空き", "後の空き", "行間", "字下げ",
];

/// スタイル1つを `キー = 値` の並びにする。**指定の無い項目は出しません**
fn style_lines(d: &StyleDef) -> Vec<(&'static str, String)> {
    let mut v: Vec<(&'static str, String)> = Vec::new();
    if let Some(n) = d.size_pt {
        v.push(("大きさ", num(n)));
    }
    if let Some(f) = &d.font {
        v.push(("書体", format!("{f:?}")));
    }
    if d.bold {
        v.push(("太字", "true".into()));
    }
    if d.italic {
        v.push(("斜体", "true".into()));
    }
    if d.underline {
        v.push(("下線", "true".into()));
    }
    if let Some(c) = &d.color {
        v.push(("色", format!("{c:?}")));
    }
    if let Some(c) = &d.shade {
        v.push(("背景色", format!("{c:?}")));
    }
    if let Some(a) = d.align {
        let k = match a {
            Align::Left => "左",
            Align::Center => "中央",
            Align::Right => "右",
            Align::Justify => "両端",
            Align::Distribute => "均等",
        };
        v.push(("揃え", format!("{k:?}")));
    }
    if d.space_before_pt != 0.0 {
        v.push(("前の空き", num(d.space_before_pt)));
    }
    if d.space_after_pt != 0.0 {
        v.push(("後の空き", num(d.space_after_pt)));
    }
    if let Some(l) = d.line_spacing {
        v.push(("行間", num(l)));
    }
    if let Some(f) = d.first_line_chars {
        v.push(("字下げ", num(f)));
    }
    v
}

/// 書式を直すときの、**書き先の元**。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// いま着ているファイルをその場で書き替える
    InPlace,
    /// 配られたファイルの写しを作る(中身はそのファイルから)
    CopyOf(std::path::PathBuf),
    /// 同梱の既定の写しを作る
    CopyOfBuiltIn,
}

/// 書式を直すときの書き先。
///
/// 手引き「配られたテンプレートは書き替わりません」の決めそのものです。
/// 書き先はいつも開いている文書の隣で、元がそこに無ければ写しを作ります。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// 書くファイル
    pub at: std::path::PathBuf,
    /// その中身の元
    pub origin: Origin,
}

impl Target {
    /// 写しを作るか
    pub fn copies(&self) -> bool {
        self.origin != Origin::InPlace
    }
}

/// Decides where a format is written.
///
/// - `format_name` is the name in the head of the text (`:書式: 名前`). The file is
///   `書式/名前.toml` in the document's folder; without a name it is `書式/標準.toml`.
/// - `tmpl_path` is where the format that is worn now was read from. `None` means the standard
///   of this machine or the built-in default.
/// - `user_template` is the standard file of this machine (only when it exists). It comes
///   before the built-in default as the source of a copy.
pub fn write_target(
    doc_dir: &std::path::Path,
    format_name: Option<&str>,
    tmpl_path: Option<&std::path::Path>,
    user_template: Option<&std::path::Path>,
) -> Target {
    let at = format_file(doc_dir, format_name.unwrap_or(STANDARD), None);
    let origin = match tmpl_path {
        Some(p) if p == at => Origin::InPlace,
        Some(p) => Origin::CopyOf(p.to_path_buf()),
        None => match user_template {
            Some(u) => Origin::CopyOf(u.to_path_buf()),
            None => Origin::CopyOfBuiltIn,
        },
    };
    Target { at, origin }
}

/// A theme with every level below it filled in: the standard of this machine, then the built-in
/// default. Languages are not folded, so a copy keeps what it says for each language.
///
/// A copy of a format is written from this. It then decides the look by itself and does not
/// depend on the shared file it came from or on the standard of this machine.
pub fn complete(top: Theme, config_dir: &std::path::Path) -> Theme {
    let machine = find_standard(config_dir).and_then(|p| read_theme(&p)).unwrap_or_default();
    let builtin = parse(DEFAULT_TOML).expect("the built-in default format does not read");
    merge(merge(top, machine), builtin)
}

/// Reads the text of the source of a copy and writes it complete (see [`complete`]).
fn complete_text(src: &str, config_dir: &std::path::Path) -> Result<String, String> {
    Ok(write(&complete(parse(src)?, config_dir)))
}

/// Reads the text of the origin, writes the text `f` makes of it to the target, and returns
/// the written text.
///
/// A copy is written complete (see [`complete`]). When a copy is made and the target already
/// exists, nothing is written: what is there is a format that could not be read, and covering
/// it silently would lose the clue for fixing it. The folder `書式` is created when needed.
pub fn rewrite(
    t: &Target,
    config_dir: &std::path::Path,
    f: impl FnOnce(&str) -> String,
) -> Result<String, String> {
    let base = match &t.origin {
        Origin::InPlace => std::fs::read_to_string(&t.at).map_err(|e| e.to_string())?,
        Origin::CopyOf(p) => {
            if t.at.exists() {
                return Err(format!("{} は既にあるのに読めていません", t.at.display()));
            }
            complete_text(&std::fs::read_to_string(p).map_err(|e| e.to_string())?, config_dir)?
        }
        Origin::CopyOfBuiltIn => {
            if t.at.exists() {
                return Err(format!("{} は既にあるのに読めていません", t.at.display()));
            }
            DEFAULT_TOML.to_string()
        }
    };
    let fresh = f(&base);
    // Check that it reads before writing: a text that does not read would say the format
    // cannot be read the next time the document is opened
    parse(&fresh)?;
    if let Some(d) = t.at.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&t.at, &fresh).map_err(|e| e.to_string())?;
    Ok(fresh)
}

/// Puts a copy of the format `name` into `<dir>/書式/` when the folder has none, and returns the
/// files written (none when the folder already has the format or nothing has it to copy).
///
/// The source is the shared format (`<config>/書式/`, then the old `<config>/templates/`), or
/// else the format of the folder the document came from (`from_dir`, for Save As into another
/// folder). The purpose variants (`-印刷`, `-web`) are copied with it. A copy is written
/// complete (see [`complete`]) and is not changed when the shared file changes later.
pub fn put_copy(
    dir: &std::path::Path,
    name: &str,
    config_dir: &std::path::Path,
    from_dir: Option<&std::path::Path>,
) -> Result<Vec<std::path::PathBuf>, String> {
    let mut made = Vec::new();
    if find_in_folder(dir, Some(name), None).is_some() {
        return Ok(made);
    }
    for purpose in [None, Some("印刷"), Some("web")] {
        let source = find_shared(config_dir, name, purpose).or_else(|| {
            let d = from_dir.filter(|d| *d != dir)?;
            find_in_folder(d, Some(name), purpose)
        });
        let Some(source) = source else { continue };
        let at = format_file(dir, name, purpose);
        if at.exists() {
            continue;
        }
        let text = std::fs::read_to_string(&source).map_err(|e| format!("{}: {e}", source.display()))?;
        let fresh = complete_text(&text, config_dir).map_err(|e| format!("{}: {e}", source.display()))?;
        std::fs::create_dir_all(dir.join(FORMAT_DIR)).map_err(|e| e.to_string())?;
        std::fs::write(&at, fresh).map_err(|e| e.to_string())?;
        made.push(at);
    }
    Ok(made)
}

/// Whether two format files give the same look.
///
/// Compared **after both are read and written complete** (see [`complete`]), not byte by byte.
/// A copy that was put into a folder is written complete, so it never equals the partial file it
/// came from byte for byte, and comments, order and spacing do not change the look. A file that
/// cannot be read counts as different.
pub fn same_look(a: &std::path::Path, b: &std::path::Path, config_dir: &std::path::Path) -> bool {
    let text = |p: &std::path::Path| std::fs::read_to_string(p).ok().and_then(|t| complete_text(&t, config_dir).ok());
    match (text(a), text(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// The first name of the form `<name>-2`, `<name>-3`, ... that has no format in `dir`
pub fn free_name(dir: &std::path::Path, name: &str) -> String {
    (2..)
        .map(|n| format!("{name}-{n}"))
        .find(|c| find_in_folder(dir, Some(c), None).is_none())
        .expect("an unbounded range has a free name")
}

/// Copies the format file `source` to `<dir>/書式/<new_name>.toml`, with the purpose variants
/// (`-印刷`, `-web`) that lie beside it. The copy is written complete (see [`complete`]).
/// Returns the files written. Nothing is overwritten: a target that exists is an error.
pub fn put_copy_as(
    dir: &std::path::Path,
    new_name: &str,
    source: &std::path::Path,
    config_dir: &std::path::Path,
) -> Result<Vec<std::path::PathBuf>, String> {
    let stem = source.file_stem().and_then(|s| s.to_str()).ok_or("the format has no name")?;
    let side = source.parent().ok_or("the format has no folder")?;
    let mut made = Vec::new();
    for purpose in [None, Some("印刷"), Some("web")] {
        let from = match purpose {
            None => source.to_path_buf(),
            Some(_) => side.join(format_file_name(stem, purpose)),
        };
        if !from.is_file() {
            continue;
        }
        let at = format_file(dir, new_name, purpose);
        if at.exists() {
            return Err(format!("{} exists already", at.display()));
        }
        let text = std::fs::read_to_string(&from).map_err(|e| format!("{}: {e}", from.display()))?;
        let fresh = complete_text(&text, config_dir).map_err(|e| format!("{}: {e}", from.display()))?;
        std::fs::create_dir_all(dir.join(FORMAT_DIR)).map_err(|e| e.to_string())?;
        std::fs::write(&at, fresh).map_err(|e| e.to_string())?;
        made.push(at);
    }
    Ok(made)
}

/// The settings folder of this machine (`~/.config/aiseed-office`), where the shared formats
/// (`書式/`) and the standard of this machine live. One definition for the app and Python.
pub fn config_dir() -> std::path::PathBuf {
    book::lang::settings_path()
        .parent()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// What the search for the format file of a document found
#[derive(Debug, Clone)]
pub enum Lookup {
    /// The file was found and read. The theme has the standard of this machine laid under it
    /// (what the format does not say is filled in by the format the person always uses).
    Found { theme: Box<Theme>, at: std::path::PathBuf },
    /// The file was found but could not be read or parsed. It does not fall back silently:
    /// the caller says what is wrong
    Broken { at: std::path::PathBuf, error: String },
    /// No file
    Missing,
}

/// The format file a document sees, for the name it gives (`None`: no name) and the purpose
/// (`None`, `"web"`, `"印刷"`, `"docx"`).
///
/// **A document sees only the formats of its own folder.** The search goes through `dirs` in
/// order (the folder of the document; for a new document made from a template, the folder of
/// the template too), and only then the shared folder (`<config>/書式/`, then the old
/// `<config>/templates/`), which is searched for a name only.
pub fn find_format(
    dirs: &[&std::path::Path],
    name: Option<&str>,
    purpose: Option<&str>,
    config_dir: &std::path::Path,
) -> Option<std::path::PathBuf> {
    dirs.iter()
        .find_map(|d| find_in_folder(d, name, purpose))
        .or_else(|| name.and_then(|n| find_shared(config_dir, n, purpose)))
}

/// Finds the format file (see [`find_format`]) and reads it
pub fn lookup(
    dirs: &[&std::path::Path],
    name: Option<&str>,
    purpose: Option<&str>,
    config_dir: &std::path::Path,
) -> Lookup {
    let Some(at) = find_format(dirs, name, purpose, config_dir) else { return Lookup::Missing };
    let src = match std::fs::read_to_string(&at) {
        Ok(s) => s,
        // A file that cannot be read is treated as not found, as the app always did
        Err(_) => return Lookup::Missing,
    };
    match parse(&src) {
        Ok(th) => Lookup::Found { theme: Box::new(merge(th.for_current_language(), user_theme(config_dir))), at },
        Err(error) => Lookup::Broken { at, error },
    }
}

/// **The one lookup of the format of a document** (the app and `officework.doc` both call it).
///
/// `folder` is the folder of the document, `name` the name in its head (`:書式:`), `purpose`
/// `None` for the format itself or `"web"`, `"印刷"`, `"docx"` for the variant used when the
/// document is written to that kind of file. Returns the theme and the file it was read from.
///
/// - Without a purpose: the format `書式/<name>.toml` of the folder (`書式/標準.toml` without a
///   name), then the shared one. When none is found, or it is broken, the standard of this
///   machine and then the built-in default; the file is `None`.
/// - With a purpose: the variant (`書式/<name>-<purpose>.toml`), found the same way. **A variant
///   does not lie over its base format**: it is laid over the standard of this machine only, so
///   it says the whole look by itself. When there is no variant (or it is broken), the result is
///   what the format itself gives and the file is `None`.
pub fn resolve(
    folder: Option<&std::path::Path>,
    name: Option<&str>,
    purpose: Option<&str>,
) -> (Theme, Option<std::path::PathBuf>) {
    resolve_in(&folder.into_iter().collect::<Vec<_>>(), name, purpose, &config_dir())
}

/// [`resolve`] with the folders to search and the settings folder given
pub fn resolve_in(
    dirs: &[&std::path::Path],
    name: Option<&str>,
    purpose: Option<&str>,
    config_dir: &std::path::Path,
) -> (Theme, Option<std::path::PathBuf>) {
    if purpose.is_some() {
        if let Lookup::Found { theme, at } = lookup(dirs, name, purpose, config_dir) {
            return (*theme, Some(at));
        }
        let (th, _) = resolve_in(dirs, name, None, config_dir);
        return (th, None);
    }
    match lookup(dirs, name, None, config_dir) {
        Lookup::Found { theme, at } => (*theme, Some(at)),
        _ => (user_theme(config_dir), None),
    }
}

/// The purposes of the variants of a format that are written beside it
const VARIANTS: [&str; 3] = ["web", "印刷", "docx"];

/// The base name of a format file (`通知文` for `通知文.toml`), or `None` for a variant
/// (`通知文-web.toml`, `-印刷`, `-docx`) and for a file that is not a format
fn base_name(file: &std::path::Path) -> Option<String> {
    if file.extension().and_then(|e| e.to_str()) != Some("toml") {
        return None;
    }
    let stem = file.file_stem()?.to_str()?;
    if stem.starts_with('.') || VARIANTS.iter().any(|v| stem.ends_with(&format!("-{v}"))) {
        return None;
    }
    Some(stem.to_string())
}

fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter_map(|e| base_name(&e.path()))
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// The names of the formats of a folder (`<folder>/書式/*.toml`), without the variants.
/// `標準` comes first **always**: a document without a name uses it, and the folder
/// that has no such file uses the standard of this machine.
pub fn folder_format_names(folder: &std::path::Path) -> Vec<String> {
    let mut v = names_in(&folder.join(FORMAT_DIR));
    v.retain(|n| n != STANDARD);
    v.insert(0, STANDARD.to_string());
    v
}

/// The names of the shared formats (`<config>/書式/`, and the old `<config>/templates/`),
/// without the variants. `標準` is first when the machine has a standard file.
pub fn shared_format_names() -> Vec<String> {
    shared_format_names_in(&config_dir())
}

/// [`shared_format_names`] with the settings folder given
pub fn shared_format_names_in(config_dir: &std::path::Path) -> Vec<String> {
    let mut v = names_in(&config_dir.join(FORMAT_DIR));
    for n in names_in(&config_dir.join("templates")) {
        if !v.contains(&n) {
            v.push(n);
        }
    }
    v.sort_by_key(|n| (n != STANDARD, n.to_lowercase()));
    v
}

/// The purposes of the variants that exist for the format `name` in a folder, in the order
/// `web`, `印刷`, `docx`
pub fn format_variants(folder: &std::path::Path, name: &str) -> Vec<String> {
    VARIANTS
        .iter()
        .filter(|p| find_in_folder(folder, Some(name), Some(p)).is_some())
        .map(|p| p.to_string())
        .collect()
}

/// Makes the variant of the format `name` for `purpose` (`"web"` or `"印刷"`) in
/// `<folder>/書式/`. Returns the file written; an existing variant is an error and nothing is
/// overwritten.
///
/// The base format (the folder's, else the shared one, else the standard of this machine) is
/// copied as a file that says the whole look by itself (see [`complete`]), because a variant
/// does not lie over its base. The web variant also says `[組み方] 横幅 = "可変"`: the width
/// follows the window.
pub fn make_variant(
    folder: &std::path::Path,
    name: &str,
    purpose: &str,
) -> Result<std::path::PathBuf, String> {
    make_variant_in(folder, name, purpose, &config_dir())
}

/// [`make_variant`] with the settings folder given
pub fn make_variant_in(
    folder: &std::path::Path,
    name: &str,
    purpose: &str,
    config_dir: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    let purpose = match purpose {
        "web" => "web",
        "印刷" | "print" => "印刷",
        other => return Err(format!("unknown purpose of a format: {other} (web or 印刷)")),
    };
    check_name(name)?;
    let at = format_file(folder, name, Some(purpose));
    if at.exists() {
        return Err(format!("{} exists already", at.display()));
    }
    let base = find_format(&[folder], Some(name), None, config_dir);
    let top = match base {
        Some(p) => {
            let src = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            parse(&src).map_err(|e| format!("{}: {e}", p.display()))?
        }
        // `標準` with no file in the folder has the standard of this machine; another name
        // that is not found has nothing to copy
        None if name == STANDARD => Theme::default(),
        None => return Err(format!("no format named {name}")),
    };
    let mut th = complete(top, config_dir);
    if purpose == "web" {
        th.setting.fluid = true;
    }
    std::fs::create_dir_all(folder.join(FORMAT_DIR)).map_err(|e| e.to_string())?;
    std::fs::write(&at, write(&th)).map_err(|e| e.to_string())?;
    Ok(at)
}

/// Copies the format `from` (the folder's, else the shared one) to `<folder>/書式/<to>.toml`
/// with its variants. The copy says the whole look by itself. Returns the files written.
/// A name that exists already is an error and nothing is overwritten.
pub fn copy_format(folder: &std::path::Path, from: &str, to: &str) -> Result<Vec<std::path::PathBuf>, String> {
    copy_format_in(folder, from, to, &config_dir())
}

/// [`copy_format`] with the settings folder given
pub fn copy_format_in(
    folder: &std::path::Path,
    from: &str,
    to: &str,
    config_dir: &std::path::Path,
) -> Result<Vec<std::path::PathBuf>, String> {
    check_name(to)?;
    if find_in_folder(folder, Some(to), None).is_some() || format_file(folder, to, None).exists() {
        return Err(format!("a format named {to} exists already"));
    }
    match find_format(&[folder], Some(from), None, config_dir) {
        Some(src) => put_copy_as(folder, to, &src, config_dir),
        None if from == STANDARD => {
            // The standard of this machine (or the built-in default) as a file of the folder
            let at = format_file(folder, to, None);
            std::fs::create_dir_all(folder.join(FORMAT_DIR)).map_err(|e| e.to_string())?;
            std::fs::write(&at, write(&complete(Theme::default(), config_dir))).map_err(|e| e.to_string())?;
            Ok(vec![at])
        }
        None => Err(format!("no format named {from}")),
    }
}

/// A format name is a file name: it must not be empty or have a path in it
pub fn check_name(name: &str) -> Result<(), String> {
    let bad = name.trim().is_empty()
        || name != name.trim()
        || name.starts_with('.')
        || name.contains(['/', '\\', ':', '\0']);
    if bad {
        return Err(format!("not a name for a format: {name:?}"));
    }
    Ok(())
}

/// The standard format of this machine; the built-in default when there is none.
///
/// **It does not stop when the file is broken.** The file is written by hand, and an app that
/// does not open because of a typo would be a trouble. It falls back to the default then.
pub fn user_theme(config_dir: &std::path::Path) -> Theme {
    // Each level is folded to the current language before they are stacked, so a standard that
    // only says the size under `[文書.en]` works on an English screen
    let default_of = default_theme().for_current_language();
    match find_standard(config_dir).and_then(|p| read_theme(&p)) {
        Some(th) => merge(th.for_current_language(), default_of),
        None => default_of,
    }
}

/// 2つのテンプレートを重ねる。**上が言っていないことだけ下から取ります**。
pub fn merge(mut top: Theme, below: Theme) -> Theme {
    // What the upper level says for every language beats what the lower level says for one
    // language: folded to any language, the upper level's value must win
    let (says_font, says_size, says_page) = (top.font.is_some(), top.size_pt.is_some(), top.page.is_some());
    if top.font.is_none() {
        top.font = below.font;
    }
    if top.size_pt.is_none() {
        top.size_pt = below.size_pt;
    }
    if top.page.is_none() {
        top.page = below.page;
    }
    if top.header.is_none() {
        top.header = below.header;
    }
    if top.footer.is_none() {
        top.footer = below.footer;
    }
    if top.watermark.is_none() {
        top.watermark = below.watermark;
    }
    // The per-language parts are stacked by tag. The upper part of the same tag wins; when it
    // only says the font, the size comes from below
    for (tag, mut d) in below.lang_docs {
        if says_font {
            d.font = None;
        }
        if says_size {
            d.size_pt = None;
        }
        if says_page {
            d.paper_mm = None;
        }
        if d.font.is_none() && d.size_pt.is_none() && d.paper_mm.is_none() {
            continue;
        }
        match top.lang_docs.iter_mut().find(|(t, _)| *t == tag) {
            Some((_, u)) => {
                if u.font.is_none() {
                    u.font = d.font;
                }
                if u.size_pt.is_none() {
                    u.size_pt = d.size_pt;
                }
            }
            None => top.lang_docs.push((tag, d)),
        }
    }
    // スタイルは**名前で重ねます**。上に同じ名前があればそちらが勝ちます
    for d in below.styles {
        if !top.styles.iter().any(|x| x.name == d.name) {
            top.styles.push(d);
        }
    }
    top
}

/// TOML(部分集合)からテンプレートを読む。
/// 知らない節・知らないキーは**黙って捨てずに** Err で言う — テンプレートは
/// 人と AI が書く物で、綴りの間違いに黙ると「効かない」だけが残る
/// 行の後ろの覚え書き(`#` から行末まで)を落とす。囲みの中の `#` は残す。
fn strip_note(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

/// **1つの読み単位にまとめた行**を返します。返りは(元の行番号, 中身)。
///
/// 覚え書き(`#` から行末)を落とし、空行を捨てます。値が `[` や `{` で
/// 開いたまま行が終わったら、閉じるまで次の行を繋ぎます — 様式のセルは
/// 配列で書くので、1つの値が何行にもまたがります(2026-08-18)。
fn logical_lines(src: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut cont: Option<(usize, String)> = None;
    for (ln, raw) in src.lines().enumerate() {
        let line = strip_note(raw).trim();
        if line.is_empty() && cont.is_none() {
            continue;
        }
        match &mut cont {
            Some((_, s)) => {
                s.push(' ');
                s.push_str(line);
            }
            None => cont = Some((ln, line.to_string())),
        }
        let (begin_at, s) = cont.as_ref().expect("いま入れた");
        if balances(s) {
            out.push((*begin_at, s.clone()));
            cont = None;
        }
    }
    if let Some(x) = cont {
        out.push(x); // 閉じていない — 値を読むところで指摘が出ます
    }
    out
}

/// `[` `{` と `]` `}` の数が釣り合っているか(囲みの中の字は数えません)
fn balances(s: &str) -> bool {
    let mut depth = 0i32;
    let mut boxed = false;
    for c in s.chars() {
        match c {
            '"' => boxed = !boxed,
            '[' | '{' if !boxed => depth += 1,
            ']' | '}' if !boxed => depth -= 1,
            _ => {}
        }
    }
    depth <= 0
}

/// **日本語のキーを `"…"` で囲んでから**ライブラリに渡します。
///
/// TOML の決まりでは、囲まないキーに使えるのは英数字と `-` `_` だけです。
/// うちのテンプレートはキーも日本語なので、そのままでは読んでもらえません
/// (2026-08-18 に実際に通して分かりました)。**書き方は変えません** —
/// 渡す直前にここで囲みます。
///
/// 直すのは `{ セル = […] }` のような値の中のキーだけです。囲みの中
/// (`"…"`)は字なので触りません。
fn quote_key(v: &str) -> String {
    let b: Vec<char> = v.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    let mut boxed = false;
    while i < b.len() {
        let c = b[i];
        if c == '"' {
            boxed = !boxed;
            out.push(c);
            i += 1;
            continue;
        }
        if boxed || !(c.is_alphanumeric() && !c.is_ascii()) {
            out.push(c);
            i += 1;
            continue;
        }
        // 日本語で始まる語。後ろが `=` ならキーなので囲む
        let mut j = i;
        while j < b.len() && (b[j].is_alphanumeric() || b[j] == '_' || b[j] == '-') {
            j += 1;
        }
        let mut k = j;
        while k < b.len() && b[k] == ' ' {
            k += 1;
        }
        let word: String = b[i..j].iter().collect();
        if k < b.len() && b[k] == '=' {
            out.push('"');
            out.push_str(&word);
            out.push('"');
        } else {
            out.push_str(&word);
        }
        i = j;
    }
    out
}

/// ライブラリの指摘は何行にもなるので、1行にまとめます。
/// 出すのは最初の1文だけで、場所はこちらの「N 行目」で言います
fn to_one_line(s: &str) -> String {
    s.lines().next().unwrap_or("").trim().to_string()
}

pub fn parse(src: &str) -> Result<Theme, String> {
    let mut th = Theme::default();
    // いま居る節。None = 頭(節の外)
    enum Sec {
        Submit,
        Setting,
        Doc,
        LangDoc(usize),
        Page,
        Style(usize),
        Form(usize),
    }
    let mut cur: Option<Sec> = None;
    for (ln, line) in logical_lines(src) {
        let line = line.as_str();
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let name = name.trim();
            cur = Some(if name == "送り先" || name.eq_ignore_ascii_case("submit") {
                th.submit.get_or_insert_with(Default::default);
                Sec::Submit
            } else if name == "組み方" || name.eq_ignore_ascii_case("layout") {
                Sec::Setting
            } else if name == "文書" || name.eq_ignore_ascii_case("document") {
                Sec::Doc
            } else if let Some(tag) = name
                .strip_prefix("文書.")
                .or_else(|| name.strip_prefix("document."))
            {
                // **言語ごとの [文書]**(2026-08-26)。同じ節を2回書いたら
                // 後の行が勝つよう、既にある分に足します
                let tag = tag.trim().to_string();
                let i = match th.lang_docs.iter().position(|(t, _)| *t == tag) {
                    Some(i) => i,
                    None => {
                        th.lang_docs.push((tag, LangDoc::default()));
                        th.lang_docs.len() - 1
                    }
                };
                Sec::LangDoc(i)
            } else if name == "ページ" || name.eq_ignore_ascii_case("page") {
                Sec::Page
            } else if let Some(sn) = name
                .strip_prefix("スタイル.")
                .or_else(|| name.strip_prefix("style."))
            {
                th.styles.push(StyleDef { name: crate::doc::canonical_style_name(sn.trim()).to_string(), ..Default::default() });
                Sec::Style(th.styles.len() - 1)
            } else if let Some(fname) = name
                .strip_prefix("様式.")
                .or_else(|| name.strip_prefix("form."))
            {
                th.forms.push(Form { name: fname.trim().to_string(), rows: Vec::new() });
                Sec::Form(th.forms.len() - 1)
            } else {
                return Err(format!("{} 行目: 知らない節 [{name}](文書 / ページ / スタイル.名前)", ln + 1));
            });
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("{} 行目: 「キー = 値」の形ではありません: {line}", ln + 1));
        };
        let (k, v) = (k.trim(), v.trim());
        // **値の文法はライブラリに読ませます**(2026-08-18)。文字列の
        // 中の \" や、配列・`{ }` の入れ子まで自分で読むと、不具合の方が
        // 多くなります。節とキーの読みはこちらに残します — TOML の素の
        // キーは英数字だけと決まっていて、日本語のキーが通らないためです
        let value = |v: &str| -> Result<toml_edit::Value, String> {
            quote_key(v)
                .parse::<toml_edit::Value>()
                .map_err(|e| format!("{} 行目: 値が読めません: {}", ln + 1, to_one_line(&e.to_string())))
        };
        let s = |v: &str| -> Result<String, String> {
            value(v)?
                .as_str()
                .map(|x| x.to_string())
                .ok_or_else(|| format!("{} 行目: 文字列は \"…\" で囲みます: {v}", ln + 1))
        };
        let n = |v: &str| -> Result<f32, String> {
            let x = value(v)?;
            x.as_float()
                .map(|f| f as f32)
                .or_else(|| x.as_integer().map(|f| f as f32))
                .ok_or_else(|| format!("{} 行目: 数で書いてください: {v}", ln + 1))
        };
        let b = |v: &str| -> Result<bool, String> {
            value(v)?
                .as_bool()
                .ok_or_else(|| format!("{} 行目: true か false で書いてください: {v}", ln + 1))
        };
        match &cur {
            None => return Err(format!("{} 行目: 節の外にキーがあります: {k}", ln + 1)),
            Some(Sec::Submit) => {
                let v2 = s(v)?;
                let sub = th.submit.get_or_insert_with(Default::default);
                match k {
                    "宛先" | "action" => sub.action = v2,
                    "送り方" | "method" => {
                        let m = v2.to_ascii_lowercase();
                        if m != "post" && m != "get" {
                            return Err(format!("{} 行目: 送り方は post か get: {m}", ln + 1));
                        }
                        sub.method = m;
                    }
                    "ボタン" | "label" => sub.label = v2,
                    _ => return Err(format!("{} 行目: [送り先] の知らないキー: {k}", ln + 1)),
                }
            }
            Some(Sec::Setting) => match k {
                "横幅" | "width" => {
                    th.setting.fluid = match s(v)?.as_str() {
                        "可変" | "fluid" => true,
                        "固定" | "fixed" => false,
                        other => return Err(format!("{} 行目: 横幅は 可変 か 固定: {other}", ln + 1)),
                    }
                }
                "区切り" | "break" => {
                    th.setting.br = match s(v)?.as_str() {
                        "なし" | "none" => Break::None,
                        "ページ" | "page" => Break::Page,
                        "節" | "section" => Break::Section,
                        other => {
                            return Err(format!(
                                "{} 行目: 区切りは ページ / なし / 節: {other}",
                                ln + 1
                            ))
                        }
                    }
                }
                "跨ぎ" | "keep" => {
                    // **裏返して読む** — 「跨ぎ = false」が「跨がない」
                    th.setting.keep = !b(v)?;
                }
                _ => return Err(format!("{} 行目: [組み方] の知らないキー: {k}", ln + 1)),
            },
            Some(Sec::Doc) => match k {
                "書体" | "font" => th.font = Some(s(v)?),
                "大きさ" | "size" => th.size_pt = Some(n(v)?),
                _ => return Err(format!("{} 行目: [文書] の知らないキー: {k}", ln + 1)),
            },
            Some(Sec::LangDoc(i)) => {
                let (tag, d) = &mut th.lang_docs[*i];
                match k {
                    "書体" | "font" => d.font = Some(s(v)?),
                    "大きさ" | "size" => d.size_pt = Some(n(v)?),
                    "用紙" | "paper" => {
                        let na = s(v)?;
                        d.paper_mm = Some(
                            youshi_mm(&na)
                                .ok_or_else(|| format!("{} 行目: {}", ln + 1, youshi_error(&na)))?,
                        );
                    }
                    _ => {
                        return Err(format!(
                            "{} 行目: [文書.{tag}] の知らないキー: {k}(書体 / 大きさ / 用紙)",
                            ln + 1
                        ))
                    }
                }
            }
            Some(Sec::Page) => {
                let p = th.page.get_or_insert_with(PageSetup::default);
                match k {
                    "用紙" | "paper" => {
                        let na = s(v)?;
                        let (w, h) = youshi_mm(&na)
                            .ok_or_else(|| format!("{} 行目: {}", ln + 1, youshi_error(&na)))?;
                        (p.w_mm, p.h_mm) = (w, h);
                    }
                    "余白" | "margin" => {
                        let m = n(v)?;
                        (p.left_mm, p.right_mm, p.top_mm, p.bottom_mm) = (m, m, m, m);
                    }
                    "段組み" | "columns" => p.columns = n(v)? as u8,
                    // ページの飾り。**見た目なのでテンプレートの持ち物**
                    "ヘッダー" | "header" => th.header = Some(s(v)?),
                    "フッター" | "footer" => th.footer = Some(s(v)?),
                    "透かし" | "watermark" => th.watermark = Some(s(v)?),
                    "ページの色" | "page_color" => th.page_color = Some(s(v)?),
                    "縦書き" | "vertical" => th.vertical = b(v)?,
                    _ => return Err(format!("{} 行目: [ページ] の知らないキー: {k}", ln + 1)),
                }
            }
            Some(Sec::Style(i)) => {
                let d = &mut th.styles[*i];
                match k {
                    "大きさ" | "size" => d.size_pt = Some(n(v)?),
                    "書体" | "font" => d.font = Some(s(v)?),
                    "太字" | "bold" => d.bold = b(v)?,
                    "斜体" | "italic" => d.italic = b(v)?,
                    "下線" | "underline" => d.underline = b(v)?,
                    "色" | "color" => d.color = Some(s(v)?),
                    // **リボンは「段落の背景色」と呼んでいる**ので、そちらを
                    // 正しい書き方にします。「帯」は前に書いたテンプレートが
                    // 読めなくならないように受け続けます
                    "背景色" | "網かけ" | "帯" | "shade" => d.shade = Some(s(v)?),
                    "揃え" | "align" => {
                        d.align = Some(match s(v)?.as_str() {
                            "左" | "left" => Align::Left,
                            "中央" | "center" => Align::Center,
                            "右" | "right" => Align::Right,
                            "両端" | "justify" => Align::Justify,
                            "均等" | "distribute" => Align::Distribute,
                            other => return Err(format!("{} 行目: 知らない揃え: {other}", ln + 1)),
                        });
                    }
                    "前の空き" | "space_before" => d.space_before_pt = n(v)?,
                    "後の空き" | "space_after" => d.space_after_pt = n(v)?,
                    "行間" | "line_spacing" => d.line_spacing = Some(n(v)?),
                    // 1行目の字下げ。**全角の文字数で書く** — 「1字下げ」と
                    // 言うとおりに書けるのが大事で、pt や mm では言い直しになる
                    "字下げ" | "first_line" => d.first_line_chars = Some(n(v)?.max(0.0)),
                    _ => return Err(format!("{} 行目: [スタイル] の知らないキー: {k}", ln + 1)),
                }
            }
            Some(Sec::Form(i)) => {
                let name = th.forms[*i].name.clone();
                match k {
                    "行" | "rows" => th.forms[*i].rows = read_grid(&value(v)?, &name, ln)?,
                    _ => return Err(format!("{} 行目: [様式.{name}] の知らないキー: {k}", ln + 1)),
                }
            }
        }
    }
    for f in &th.forms {
        if f.rows.is_empty() {
            return Err(format!("[様式.{}] に 行 がありません", f.name));
        }
    }
    Ok(th)
}

/// 様式の `行 = [ { セル = […], 幅 = […] }, … ]` を読む。
fn read_grid(v: &toml_edit::Value, name: &str, ln: usize) -> Result<Vec<FormRow>, String> {
    let line_no = |i: usize| format!("{} 行目: [様式.{name}] の {} 行目", ln + 1, i + 1);
    let Some(array_of) = v.as_array() else {
        return Err(format!("{} 行目: [様式.{name}] の 行 は配列で書いてください", ln + 1));
    };
    let mut out = Vec::new();
    for (i, line) in array_of.iter().enumerate() {
        let Some(tbl) = line.as_inline_table() else {
            return Err(format!(
                "{}は {{ セル = [\"項目の名前\"] }} の形で書いてください",
                line_no(i)
            ));
        };
        let mut r = FormRow::default();
        for (k, v) in tbl.iter() {
            match k {
                "セル" | "cells" => {
                    let Some(a) = v.as_array() else {
                        return Err(format!("{}の セル は配列で書いてください", line_no(i)));
                    };
                    for c in a.iter() {
                        let Some(s) = c.as_str() else {
                            return Err(format!(
                                "{}の セル には項目の名前を \"…\" で書いてください",
                                line_no(i)
                            ));
                        };
                        r.cells.push(s.to_string());
                    }
                }
                "幅" | "widths" => {
                    let Some(a) = v.as_array() else {
                        return Err(format!("{}の 幅 は配列で書いてください", line_no(i)));
                    };
                    for c in a.iter() {
                        let n = c
                            .as_float()
                            .or_else(|| c.as_integer().map(|x| x as f64))
                            .ok_or_else(|| format!("{}の 幅 は数で書いてください", line_no(i)))?;
                        r.widths.push(n as f32);
                    }
                }
                _ => return Err(format!("{}の知らないキー: {k}", line_no(i))),
            }
        }
        if r.cells.is_empty() {
            return Err(format!("{}に セル がありません", line_no(i)));
        }
        out.push(r);
    }
    Ok(out)
}

/// テンプレート → TOML(正規形)。**AI と人が読み書きする物**なので、
/// キーは日本語で書き、並びは [`parse`] が読む順に揃える。
/// 門番は `parse(write(x)) == x`(往復)
pub fn write(th: &Theme) -> String {
    let mut s = String::new();
    if th.setting != Setting::default() {
        s.push_str("[組み方]\n");
        if th.setting.fluid {
            s.push_str("横幅 = \"可変\"\n");
        }
        match th.setting.br {
            Break::None => s.push_str("区切り = \"なし\"\n"),
            Break::Section => s.push_str("区切り = \"節\"\n"),
            Break::Page => {}
        }
        if th.setting.keep {
            s.push_str("跨ぎ = false\n");
        }
        s.push('\n');
    }
    if th.font.is_some() || th.size_pt.is_some() {
        s.push_str("[文書]\n");
        if let Some(f) = &th.font {
            s.push_str(&format!("書体 = {f:?}\n"));
        }
        if let Some(n) = th.size_pt {
            s.push_str(&format!("大きさ = {}\n", num(n)));
        }
        s.push('\n');
    }
    // **言語ごとの分も書き出します**(2026-08-26)。書かないと、保存し直した
    // ときに言語の分が消えます
    for (tag, d) in &th.lang_docs {
        if d.font.is_none() && d.size_pt.is_none() && d.paper_mm.is_none() {
            continue;
        }
        s.push_str(&format!("[文書.{tag}]\n"));
        if let Some(f) = &d.font {
            s.push_str(&format!("書体 = {f:?}\n"));
        }
        if let Some(n) = d.size_pt {
            s.push_str(&format!("大きさ = {}\n", num(n)));
        }
        if let Some(wh) = d.paper_mm {
            s.push_str(&format!("用紙 = {:?}\n", youshi_na(wh)));
        }
        s.push('\n');
    }
    // **ページの飾りだけのテンプレートもある**ので、用紙が無くても節を出す
    let has_deco = th.header.is_some()
        || th.footer.is_some()
        || th.watermark.is_some()
        || th.page_color.is_some()
        || th.vertical;
    if th.page.is_some() || has_deco {
        s.push_str("[ページ]\n");
        let default_of = crate::doc::PageSetup::default();
        let p = th.page.as_ref().unwrap_or(&default_of);
        let paper = if th.page.is_none() { None } else { match (p.w_mm, p.h_mm) {
            (297.0, 210.0) => Some("A4横"),
            (297.0, 420.0) => Some("A3"),
            (182.0, 257.0) => Some("B5"),
            (210.0, 297.0) => Some("A4"),
            _ => None,
        }};
        if let Some(k) = paper {
            s.push_str(&format!("用紙 = {k:?}\n"));
        }
        // 4辺が同じときだけ「余白」で書ける(違う値は今の器が持てない)
        if th.page.is_some()
            && p.left_mm == p.right_mm
            && p.left_mm == p.top_mm
            && p.left_mm == p.bottom_mm
        {
            s.push_str(&format!("余白 = {}\n", num(p.left_mm)));
        }
        if p.columns > 1 {
            s.push_str(&format!("段組み = {}\n", p.columns));
        }
        if let Some(h) = &th.header {
            s.push_str(&format!("ヘッダー = {h:?}\n"));
        }
        if let Some(f) = &th.footer {
            s.push_str(&format!("フッター = {f:?}\n"));
        }
        if let Some(w) = &th.watermark {
            s.push_str(&format!("透かし = {w:?}\n"));
        }
        if let Some(c) = &th.page_color {
            s.push_str(&format!("ページの色 = {c:?}\n"));
        }
        if th.vertical {
            s.push_str("縦書き = true\n");
        }
        s.push('\n');
    }
    // 様式(セル)。**行の並びが意味そのもの**なので、書いた順に出します
    for f in &th.forms {
        s.push_str(&format!("[様式.{}]\n行 = [\n", f.name));
        for r in &f.rows {
            let grid_cell: Vec<String> = r.cells.iter().map(|c| format!("\"{c}\"")).collect();
            s.push_str(&format!("  {{ セル = [{}]", grid_cell.join(", ")));
            if !r.widths.is_empty() {
                let widths: Vec<String> = r.widths.iter().map(|w| num(*w)).collect();
                s.push_str(&format!(", 幅 = [{}]", widths.join(", ")));
            }
            s.push_str(" },\n");
        }
        s.push_str("]\n\n");
    }
    for d in &th.styles {
        s.push_str(&format!("[{}]\n", style_section(&d.name)));
        for (k, v) in style_lines(d) {
            s.push_str(&format!("{k} = {v}\n"));
        }
        s.push('\n');
    }
    while s.ends_with("\n\n") {
        s.pop();
    }
    s
}

/// 数を素直に書く(整数は小数点を出さない — 人が読む物なので)
fn num(v: f32) -> String {
    if (v - v.round()).abs() < 0.005 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    }
}

/// **合成** — 意味だけの文書の写しに、テンプレートの書式を流し込む。
///
/// 返った写しは `layout` にそのまま渡せる(組版エンジンは無傷)。
/// 一方通行: 写しを保存には使わない(保存は意味の側)。
///
/// 流し込みの規則 — **本文が指定していない所だけ埋める**(run の
/// `size_pt: None` の意味論と同じ)。ネイティブ文書は見た目の欄が常に
/// 空なので全部テンプレートから来るが、互換の文書に掛けても直接書式を
/// 潰さない。
/// テンプレートに書いたヘッダー・フッターの字 → 段落。
///
/// `{ページ}` と `{ページ数}` は、その頁の数字になる印に変えます
/// (docx の PAGE / NUMPAGES と同じ物)。
fn deco_para(s: &str) -> crate::doc::Paragraph {
    let text = s
        .replace("{ページ数}", &crate::doc::PAGES_MARK.to_string())
        .replace("{ページ}", &crate::doc::PAGE_MARK.to_string());
    let mut p = crate::doc::Paragraph { line_spacing: 1.0, ..Default::default() };
    p.runs.push(crate::doc::Run {
        text,
        size_pt: None,
        font: None,
        fmt: Default::default(),
    });
    p
}

/// **文書ぜんたいに掛かる分だけ**テンプレートを合成する。
/// 書体・字の大きさ・用紙・ヘッダー・フッター・透かし・ページの色・縦書き。
///
/// 段落の書式は入れません。docx で書き出すときは、段落の見た目を
/// `styles.xml` の側が持つので、こちらだけを合成します
/// (`ooxml::write_with_theme` と対になっています)。
pub fn compose_page(out: &mut Document, theme: &Theme) {
    if out.font.is_none() {
        out.font = theme.font.clone();
    }
    if out.size_pt.is_none() {
        out.size_pt = theme.size_pt;
    }
    if out.page.is_none() {
        out.page = theme.page;
    }
    // **ページの飾りはテンプレートが持ちます**(2026-08-18)。文書が自分で
    // 持っていれば(docx から来た文書)そちらが勝ちます — 受け取った物を
    // 黙って別の見た目にしないためです
    if out.header.paragraphs.is_empty() {
        if let Some(h) = &theme.header {
            out.header.paragraphs = vec![deco_para(h)];
        }
    }
    if out.footer.paragraphs.is_empty() {
        if let Some(f) = &theme.footer {
            out.footer.paragraphs = vec![deco_para(f)];
        }
    }
    if out.watermark.is_none() {
        out.watermark = theme.watermark.clone();
    }
    if out.page_color.is_none() {
        out.page_color = theme.page_color.clone();
    }
    if theme.vertical {
        out.vertical = true;
    }
    // **桁の割合を mm に直します**(2026-08-18)。adoc は幅を比で言うので、
    // 紙の幅が決まるここで初めて mm になります。docx から読んだ表は
    // すでに mm を持っているので、割合は空で素通りします
    let line_len = out.page.map(|p| p.measure_mm()).unwrap_or(170.0);
    for b in &mut out.blocks {
        let Block::Table(t) = b else { continue };
        widths_from_ratio(t, line_len);
    }
}

/// The column widths in mm from the shares (`[cols="1,3"]`) for a table that is `width` mm wide,
/// and those of the tables in its cells for the inside of the cell. A table without shares keeps
/// its widths
pub fn widths_from_ratio(t: &mut crate::doc::Table, width: f32) {
    // The left and right margins of a cell that states none (`w:tblCellMar`: 0.19 cm in Word)
    const MARGINS_MM: f32 = 3.8;
    let sum: f32 = t.col_ratio.iter().sum();
    if sum > 0.0 {
        t.col_mm = t.col_ratio.iter().map(|v| v / sum * width).collect();
    }
    let ncols = t.rows.iter().map(|r| r.iter().map(|c| c.span()).sum::<usize>()).max().unwrap_or(0).max(1);
    let widths = if t.col_mm.len() == ncols { t.col_mm.clone() } else { vec![width / ncols as f32; ncols] };
    for row in &mut t.rows {
        let mut k = 0;
        for c in row {
            let end = (k + c.span()).min(ncols);
            for n in c.paragraphs.iter_mut().filter_map(|p| p.nested.as_deref_mut()) {
                widths_from_ratio(n, (widths[k.min(end)..end].iter().sum::<f32>() - MARGINS_MM).max(1.0));
            }
            k = end;
        }
    }
}

/// **本文のラベル付きリストを、様式(セル)の表にします**(2026-08-18)。
///
/// 文書の頭に `:様式: 申請書` と書き、テンプレートに `[様式.申請書]` が
/// あるときだけ効きます。中身(`項目:: 値`)とセルの結び付けは**名前で取ります**
/// — 順番で取ると、項目を1つ足しただけで全部ずれます。
///
/// 返りは利用者に見せる言葉です。**対応の付かない項目と、埋まらないセルは
/// 必ず言います**。黙って落とすと、空欄の申請書ができあがります。
pub fn apply_forms(out: &mut Document, theme: &Theme) -> Vec<String> {
    let Some(name) = out
        .attrs
        .iter()
        .find(|(k, _)| k == "様式" || k == "form")
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
    else {
        return Vec::new();
    };
    let Some(form) = theme.forms.iter().find(|f| f.name == name) else {
        return vec![format!("様式「{name}」がテンプレートにありません")];
    };

    // 本文のラベル付きリストを集める(名前 → 値)。並びは書いた順
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut src_place: Vec<usize> = Vec::new();
    for (i, b) in out.blocks.iter().enumerate() {
        let Block::Para(p) = b else { continue };
        if p.style_id.as_deref() != Some("説明のリスト") {
            continue;
        }
        let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
        if let Some((name, value)) = text.split_once(":: ") {
            entries.push((name.trim().to_string(), value.trim().to_string()));
            src_place.push(i);
        }
    }
    if src_place.is_empty() {
        return vec![format!("様式「{name}」を使う本文がありません(`項目:: 値` で書きます)")];
    }

    // セルを組む。1つのセルは「項目の名前」と「値」の2つのセットになります
    let mut used: Vec<String> = Vec::new();
    let mut says: Vec<String> = Vec::new();
    // **セルは 100 桁の格子**で組みます(2026-08-18)。
    //
    // 行ごとにセルの数が違うのが様式の普通の姿です(1行目は1つ、2行目は2つ)。
    // 表の桁は1組しか持てないので、100 の格子を敷いて、各セルが占める桁数で
    // 幅を表します。100 は百分率と同じなので、`幅 = [30, 70]` がそのまま
    // 30 桁と 70 桁になります
    const GRID: u16 = 100;
    let mut rows: Vec<Vec<crate::doc::Cellbox>> = Vec::new();
    for r in &form.rows {
        let mut content: Vec<(String, String)> = Vec::new();
        for c in &r.cells {
            let value = entries.iter().find(|(n, _)| n == c).map(|(_, v)| v.clone());
            if value.is_none() {
                says.push(format!("セル「{c}」に入れる項目が本文にありません"));
            } else {
                used.push(c.clone());
            }
            content.push((c.clone(), value.unwrap_or_default()));
        }
        // この行のセルの数(名前と値で2つずつ)
        let n = content.len() * 2;
        let widths = split_cols(&r.widths, n, GRID);
        let mut row = Vec::new();
        for (i, (name, value)) in content.iter().enumerate() {
            row.push(cell_width(name, widths[i * 2]));
            row.push(cell_width(value, widths[i * 2 + 1]));
        }
        rows.push(row);
    }
    // 格子はぜんぶ同じ幅(1%)。幅はセルの占める桁数で表しています
    let ratio: Vec<f32> = Vec::new();
    for (n, _) in &entries {
        if !used.contains(n) {
            says.push(format!("項目「{n}」に対応するセルが様式にありません"));
        }
    }

    // 表に置き換える。**ラベル付きリストは消します**(二重に出さないため)
    let insert_at = src_place[0];
    let t = crate::doc::Table { rows, col_ratio: ratio, ..Default::default() };
    for i in src_place.iter().rev() {
        out.blocks.remove(*i);
    }
    out.blocks.insert(insert_at, Block::Table(t));
    says
}

/// **幅の指定を、格子の桁数に割ります。**
///
/// `幅` が無ければ等分します。数が足りない・多いときは、書いた分だけ使って
/// 残りを等分します。合計は必ず格子の数にします(端数は最後のセルに寄せます)
fn split_cols(widths: &[f32], n: usize, grid: u16) -> Vec<u8> {
    if n == 0 {
        return Vec::new();
    }
    let mut w: Vec<f32> = (0..n)
        .map(|i| widths.get(i).copied().filter(|x| *x > 0.0).unwrap_or(0.0))
        .collect();
    // 書いていない分は、残りを等分する
    let wrote: f32 = w.iter().sum();
    let gap = w.iter().filter(|x| **x <= 0.0).count();
    if gap > 0 {
        let rest = (grid as f32 - wrote).max(gap as f32);
        for x in w.iter_mut().filter(|x| **x <= 0.0) {
            *x = rest / gap as f32;
        }
    }
    let sum: f32 = w.iter().sum();
    let mut out: Vec<u8> = w
        .iter()
        .map(|x| ((x / sum * grid as f32).round() as i64).clamp(1, 255) as u8)
        .collect();
    // 端数で合計がずれるので、最後のセルで帳尻を合わせます
    let delta = grid as i64 - out.iter().map(|x| *x as i64).sum::<i64>();
    if let Some(last) = out.last_mut() {
        *last = (*last as i64 + delta).clamp(1, 255) as u8;
    }
    out
}

/// セル1つ(字と、占める桁数)
fn cell_width(text: &str, cols: u8) -> crate::doc::Cellbox {
    let mut c = grid_cell(text);
    c.col_span = cols;
    c
}

/// セル1つ(字を1つ入れたセル)
fn grid_cell(text: &str) -> crate::doc::Cellbox {
    crate::doc::Cellbox {
        paragraphs: vec![crate::doc::Paragraph {
            line_spacing: 1.0,
            runs: vec![crate::doc::Run {
                text: text.to_string(),
                size_pt: None,
                font: None,
                fmt: Default::default(),
            }],
            ..Default::default()
        }],
        ..Default::default()
    }
}

// 「文書自身のスタイル定義を段落に流し込む」関数はここに在りましたが、
// 別の場所に移り、説明だけが残っていました(clippy の empty_line_after_doc_comments)

/// **表のスタイルと、セルの中の段落の書式を当てる。**
///
/// 条件は重ねて効きます。後から当てた物が勝ちます。順は docx の決めで、
/// 弱い方から: 表全体 → 帯(列) → 帯(行) → 最初の列 / 最後の列 →
/// 見出し行 / 最後の行。四隅は行と列の条件が重なった所です。
///
/// 帯の番号は**見出し行を除いて**数えます。`w:tblStyleRowBandSize` が
/// 何行ごとかを言います(既定は1行)。
///
/// セルの中の段落には、段落スタイル → 表スタイル → 文書の既定の順で
/// 当てます。**先に当てた物が勝ち**、後の層は空いている所だけ埋めます。
#[allow(clippy::type_complexity)]
fn hyou_style_wo_ateru(
    t: &mut crate::doc::Table,
    ts: Option<&crate::doc::TableStyleLook>,
    jibun: &[(String, crate::doc::StyleLook, crate::doc::StyleParaLook)],
    kitei: Option<&(crate::doc::StyleLook, crate::doc::StyleParaLook)>,
    doc_after: Option<f32>,
    doc_line: Option<f32>,
    doc_yose: Option<crate::doc::Align>,
    auto_pt: f32,
    odf_source: bool,
    hyou_style: &std::collections::BTreeMap<String, crate::doc::TableStyleLook>,
) {
    // 罫線とセルの余白は、表が自分で言っていなければスタイルの物
    if let Some(ts) = ts {
        if t.style_borders_unset {
            if let Some(b) = ts.borders {
                t.borders = b;
            }
        }
        if t.cell_mar_mm.is_none() {
            t.cell_mar_mm = ts.cell_mar_mm;
        }
    }
    let look = t.look;
    let gyou = t.rows.len();
    let obi_g = ts.map(|x| x.row_band.max(1) as usize).unwrap_or(1);
    let obi_r = ts.map(|x| x.col_band.max(1) as usize).unwrap_or(1);
    // 見出し行と最後の行は帯の勘定に入りません
    let atama = if look.first_row { 1 } else { 0 };
    let oshiri = if look.last_row { 1 } else { 0 };
    for ri in 0..gyou {
        let retsu = t.rows[ri].len();
        for ci in 0..retsu {
            let mut shade: Option<String> = None;
            let mut bold: Option<bool> = None;
            let mut caps: Option<bool> = None;
            let mut iro: Option<String> = None;
            let mut ookisa: Option<f32> = None;
            let mut kei: Option<crate::doc::CellBorders> = None;
            let mut tate: Option<book::VAlign> = None;
            let mut pl = crate::doc::StyleParaLook::default();
            if let Some(ts) = ts {
                let mut tsumi: Vec<&crate::doc::TableCond> = vec![&ts.base];
                if !look.no_v_band {
                    let hidari = if look.first_col { 1 } else { 0 };
                    if ci >= hidari {
                        let n = (ci - hidari) / obi_r;
                        tsumi.push(if n.is_multiple_of(2) { &ts.band1_v } else { &ts.band2_v });
                    }
                }
                if !look.no_h_band && ri >= atama && ri + oshiri < gyou {
                    let n = (ri - atama) / obi_g;
                    tsumi.push(if n.is_multiple_of(2) { &ts.band1_h } else { &ts.band2_h });
                }
                if look.first_col && ci == 0 {
                    tsumi.push(&ts.first_col);
                }
                if look.last_col && ci + 1 == retsu {
                    tsumi.push(&ts.last_col);
                }
                if look.first_row && ri == 0 {
                    tsumi.push(&ts.first_row);
                }
                if look.last_row && ri + 1 == gyou {
                    tsumi.push(&ts.last_row);
                }
                for c in tsumi {
                    if c.shade.is_some() {
                        shade = c.shade.clone();
                    }
                    if c.bold.is_some() {
                        bold = c.bold;
                    }
                    if c.caps.is_some() {
                        caps = c.caps;
                    }
                    if c.color.is_some() {
                        iro = c.color.clone();
                    }
                    if c.size_pt.is_some() {
                        ookisa = c.size_pt;
                    }
                    if c.cell_borders.is_some() {
                        kei = c.cell_borders;
                    }
                    if c.v_align.is_some() {
                        tate = c.v_align;
                    }
                    if c.para.space_after_pt.is_some() {
                        pl.space_after_pt = c.para.space_after_pt;
                    }
                    if c.para.space_before_pt.is_some() {
                        pl.space_before_pt = c.para.space_before_pt;
                    }
                    if c.para.line_spacing.is_some() {
                        pl.line_spacing = c.para.line_spacing;
                    }
                    if c.para.line_pt.is_some() {
                        pl.line_pt = c.para.line_pt;
                    }
                    if c.para.align.is_some() {
                        pl.align = c.para.align;
                    }
                }
            }
            let cell = &mut t.rows[ri][ci];
            // **入れ子の表**にも同じ手順を掛けます(中の表のスタイルで)
            for para in cell.paragraphs.iter_mut() {
                if let Some(naka) = para.nested.as_deref_mut() {
                    let ts2 = naka.style.as_deref().and_then(|id| hyou_style.get(id)).cloned();
                    hyou_style_wo_ateru(naka, ts2.as_ref(), jibun, kitei, doc_after, doc_line, doc_yose, auto_pt, odf_source, hyou_style);
                }
            }
            // The band's vertical alignment, for a cell that states none
            if let Some(v) = tate.filter(|_| !cell.valign_itta) {
                cell.valign = v;
            }
            // A cell that states its own fill, even "no fill", keeps it
            if cell.shade.is_none() && !cell.shade_itta {
                cell.shade = shade;
            }
            // **The rules the band draws round its cells** (`w:tblStylePr` /
            // `w:tcPr/w:tcBorders`, ECMA-376 17.4.67 and 17.7.6). A side the
            // cell states itself wins. Word's invoice template 0644da1f puts
            // a `double` top and a 2.25pt bottom on its `lastRow` band, where
            // every other rule of that table is 0.5pt (2026-09-21)
            if let Some(k) = kei {
                let b = &mut cell.borders;
                if b.top.is_none() {
                    b.top = k.top;
                    b.top_pt = k.top_pt;
                    b.top_lines = k.top_lines;
                    b.top_rgb = k.top_rgb;
                }
                if b.bottom.is_none() {
                    b.bottom = k.bottom;
                    b.bottom_pt = k.bottom_pt;
                    b.bottom_lines = k.bottom_lines;
                    b.bottom_rgb = k.bottom_rgb;
                }
                if b.left.is_none() {
                    b.left = k.left;
                    b.left_pt = k.left_pt;
                    b.left_lines = k.left_lines;
                    b.left_rgb = k.left_rgb;
                }
                if b.right.is_none() {
                    b.right = k.right;
                    b.right_pt = k.right_pt;
                    b.right_lines = k.right_lines;
                    b.right_rgb = k.right_rgb;
                }
            }
            let n = cell.paragraphs.len();
            let ids: Vec<Option<String>> =
                cell.paragraphs.iter().map(|p| tsuzuki_style(p, odf_source)).collect();
            // Whether each paragraph has contextual spacing; the space is cut
            // after the loop, when every paragraph has its own
            let mut tsuzuki_no: Vec<bool> = Vec::with_capacity(n);
            for pi in 0..n {
                let para = &mut cell.paragraphs[pi];
                // 1. 段落スタイル(名乗っていなければ、その種類の既定)
                let tsuzuki;
                let mut yose_itta = pl.align.is_some();
                if let Some((_, lk, spl)) = para
                    .style_id
                    .as_deref()
                    .and_then(|id| jibun.iter().find(|(k, _, _)| k == id))
                {
                    jibun_wo_ateru(para, lk, spl, jibun);
                    tsuzuki = para.contextual_spacing.or(spl.contextual_spacing) == Some(true);
                    yose_itta |= spl.align.is_some();
                } else if let Some((lk, spl)) = kitei {
                    jibun_wo_ateru(para, lk, spl, jibun);
                    tsuzuki = para.contextual_spacing.or(spl.contextual_spacing) == Some(true);
                    yose_itta |= spl.align.is_some();
                } else {
                    // A style the document does not define (an odt keeps the property
                    // on the paragraph itself)
                    tsuzuki = para.contextual_spacing == Some(true);
                }
                tsuzuki_no.push(tsuzuki);
                kitei_no_yose(para, yose_itta, doc_yose);
                // **The table style's own alignment and indent** (its `w:pPr`
                // and the `w:pPr` of the `w:tblStylePr` band that applies,
                // ECMA-376 17.7.6). They sit under the paragraph style
                // (17.7.2), so they reach a paragraph that names none and
                // whose style names none. The cells were read and thrown
                // away until 2026-09-21.
                //
                // Word's invoice template 0644da1f centres its header row
                // only through `w:tblStylePr w:type="firstRow"`, and holds
                // its cell text off the rules with `w:ind w:left="115"
                // w:right="115"` on the style itself; `w:tblCellMar` is 0 on
                // all four sides there.
                if para.align == crate::doc::Align::Left && !para.align_itta {
                    if let Some(a) = pl.align {
                        para.align = a;
                    }
                }
                if para.ind_open(0) {
                    para.left_twips = pl.left_twips.unwrap_or(0);
                }
                if para.ind_open(1) {
                    para.right_twips = pl.right_twips.unwrap_or(0);
                }
                // 2. 表スタイルの段落の書式、3. 文書の既定。
                //
                // **表スタイルが「0」と言うのも指定です。** `.or()` で繋ぐと、
                // `Some(0.0)` はそこで止まり、文書の既定は入りません。
                // 分けて書くと 0 が「言っていない」に見えてしまい、表の中の
                // 段落に文書の既定の空きが入って行が高くなります(2026-09-03)
                if para.space_after_pt == 0.0 && !para.after_itta {
                    para.space_after_pt = pl.space_after_pt.or(doc_after).unwrap_or(0.0);
                }
                if para.space_before_pt == 0.0 && !para.before_itta {
                    para.space_before_pt = pl.space_before_pt.unwrap_or(0.0);
                }
                if para.line_spacing <= 0.0 && para.line_pt.is_none() {
                    if pl.line_pt.is_some() {
                        para.line_pt = pl.line_pt;
                    } else {
                        para.line_spacing = pl.line_spacing.or(doc_line).unwrap_or(0.0);
                    }
                }
                // 「自動」の空きは、セルの最初の段落の前と最後の段落の後が 0
                jidou_no_aki(para, pi == 0, pi + 1 == n, auto_pt);
                // 字は表スタイルの条件から
                for r in &mut para.runs {
                    if bold == Some(true) {
                        r.fmt.bold = true;
                    }
                    if caps == Some(true) {
                        r.fmt.caps = true;
                    }
                    if r.fmt.color.is_none() && !r.fmt.itta.color {
                        r.fmt.color.clone_from(&iro);
                    }
                    // The band's own size reaches a run that names none
                    // (`w:tblStylePr` / `w:rPr/w:sz`, ECMA-376 17.7.6)
                    if r.size_pt.is_none() {
                        r.size_pt = ookisa;
                    }
                }
            }
            for (para, (mae, tsugi)) in
                cell.paragraphs.iter_mut().zip(tsuzuki_no_kiri(&ids, &tsuzuki_no, odf_source))
            {
                if mae {
                    para.space_before_pt = 0.0;
                }
                if tsugi {
                    para.space_after_pt = 0.0;
                }
            }
        }
    }
}

/// **The styles of an odt under its paragraphs and runs.** The reader of an odt leaves a
/// paragraph or a run only what its own automatic style says over its named styles
/// (`odt` crate, `layers.rs`); this puts the styles under it, in the order of LibreOffice
/// (ODF 1.3, 16.2): the character style, the paragraph style with the styles it is based on, the
/// default style of paragraphs. What a layer gives, a paragraph or a run that says it itself keeps
/// (`Paragraph::align_itta`, `CharFormat::itta` and the like; a value that is not zero or not
/// empty says itself).
///
/// What is layered: of a paragraph the alignment, the space above and below, the line height and
/// the three indents (one group: a paragraph that states one states all); of a run the weight,
/// the slant, the underline, the strike-through, the colour, the size and the face, each for the
/// script of the run's text (an odt states the Western and the East Asian text apart; where it
/// states no East Asian one anywhere, the Western one is used).
struct OdfLayers {
    styles: std::collections::BTreeMap<String, (crate::doc::StyleLook, crate::doc::StyleParaLook)>,
    default: (crate::doc::StyleLook, crate::doc::StyleParaLook),
    /// The language of East Asian text that the document's default style gives; a run does not
    /// hold it (nor American English for the other text)
    lang_asian: Option<String>,
}

impl OdfLayers {
    fn new(doc: &Document) -> OdfLayers {
        let styles = doc
            .styles
            .iter()
            .filter(|s| s.odf.is_some() && matches!(s.kind.as_str(), "paragraph" | "character"))
            .filter_map(|s| doc.style_chain(&s.id).map(|m| (s.id.clone(), m)))
            .collect();
        OdfLayers { styles, default: doc.odf_default.clone(), lang_asian: doc.lang_asian.clone() }
    }

    /// Put the styles under every paragraph of the document (the body, the tables, the headers
    /// and footers and the notes)
    fn apply_all(&self, doc: &mut Document) {
        fn blocks(l: &OdfLayers, bs: &mut [Block]) {
            for b in bs {
                match b {
                    Block::Para(p) => {
                        l.para(p);
                        if let Some(t) = p.nested.as_deref_mut() {
                            t.for_each_paragraph_mut(&mut |q| l.para(q));
                        }
                    }
                    Block::Table(t) => t.for_each_paragraph_mut(&mut |q| l.para(q)),
                }
            }
        }
        fn paras(l: &OdfLayers, ps: &mut [crate::doc::Paragraph]) {
            for p in ps {
                l.para(p);
                if let Some(t) = p.nested.as_deref_mut() {
                    t.for_each_paragraph_mut(&mut |q| l.para(q));
                }
            }
        }
        blocks(self, &mut doc.blocks);
        // A header or footer of an odt is made of blocks; its paragraphs are a copy of them, and
        // both get the styles (the blocks are what is measured and drawn)
        fn part(l: &OdfLayers, h: &mut crate::doc::HeadFoot) {
            paras(l, &mut h.paragraphs);
            blocks(l, &mut h.blocks);
        }
        part(self, &mut doc.header);
        part(self, &mut doc.footer);
        for h in [&mut doc.first_header, &mut doc.first_footer, &mut doc.even_header, &mut doc.even_footer].into_iter().flatten() {
            part(self, h);
        }
        for s in doc.sect_hf.values_mut() {
            part(self, &mut s.header);
            part(self, &mut s.footer);
            for h in [&mut s.first_header, &mut s.first_footer, &mut s.even_header, &mut s.even_footer].into_iter().flatten() {
                part(self, h);
            }
        }
        for n in &mut doc.footnotes {
            paras(self, &mut n.paragraphs);
        }
    }

    /// The paragraph and character styles of one paragraph: the paragraph style it names (a
    /// heading with no name is of "Heading N"; no name at all is "Standard")
    fn para(&self, para: &mut crate::doc::Paragraph) {
        // (A paragraph with no name is one the reader made up for a drawing or a break, not a
        // paragraph of the file)
        crate::layout::cut_odf_runs(para);
        let Some(id) = tsuzuki_style(para, true) else { return };
        // (A file with no Standard style has the default style under its paragraphs alone)
        let none: (crate::doc::StyleLook, crate::doc::StyleParaLook) = Default::default();
        let (lk, pl) = match self.styles.get(&id) {
            Some(s) => (&s.0, &s.1),
            None if id == "Standard" => (&none.0, &none.1),
            None => return,
        };
        let (dl, dp) = (&self.default.0, &self.default.1);
        if !para.align_itta {
            if let Some(a) = pl.align.or(dp.align) {
                para.align = a;
                para.align_itta = true;
            }
        }
        if !para.before_itta {
            if let Some(v) = pl.space_before_pt.or(dp.space_before_pt) {
                para.space_before_pt = v;
                para.before_itta = true;
            }
        }
        if !para.after_itta {
            if let Some(v) = pl.space_after_pt.or(dp.space_after_pt) {
                para.space_after_pt = v;
                para.after_itta = true;
            }
        }
        if para.line_spacing <= 0.0 && para.line_pt.is_none() && !para.line_itta {
            let (ls, lp) = if pl.line_spacing.is_some() || pl.line_pt.is_some() { (pl.line_spacing, pl.line_pt) } else { (dp.line_spacing, dp.line_pt) };
            if lp.is_some() {
                para.line_pt = lp;
            } else if let Some(v) = ls.filter(|v| (v - 1.0).abs() > 0.001) {
                para.line_spacing = v;
            }
        }
        if !para.ind_itta {
            para.left_twips = pl.left_twips.or(dp.left_twips).unwrap_or(0);
            para.right_twips = pl.right_twips.or(dp.right_twips).unwrap_or(0);
            para.first_line_twips = pl.first_line_twips.or(dp.first_line_twips).unwrap_or(0);
        }
        // The tab stops are one list; the line breaking rules are items of their own
        if !para.tabs_itta {
            para.tab_stops = if pl.tab_stops.is_empty() && !pl.tabs_stated { dp.tab_stops.clone() } else { pl.tab_stops.clone() };
            para.tab_stops.retain(|t| !para.tab_clears.contains(&t.twips));
        }
        para.flags = para.flags.or(pl.flags).or(dp.flags);
        if para.auto_space_de.is_none() && para.auto_space_dn.is_none() {
            para.auto_space_de = pl.auto_space_de.or(dp.auto_space_de);
            para.auto_space_dn = pl.auto_space_dn.or(dp.auto_space_dn);
        }
        // (The spacing is on when nothing says otherwise: the page does not need the "on")
        para.auto_space_de = para.auto_space_de.filter(|v| !*v);
        para.auto_space_dn = para.auto_space_dn.filter(|v| !*v);
        // The borders and the room inside them are one item
        if !para.border_itta {
            if let Some(b) = pl.border.or(dp.border) {
                para.border = b;
                para.boxed = b.top && b.bottom && b.left && b.right;
            }
        }
        let bare = para.runs.iter().all(|r| r.text.is_empty());
        // The mark of a list item (or of a numbered heading) looks as the paragraph's mark does
        let mut label = (para.list != crate::ListKind::None || para.outline_num).then(|| {
            let of = |asian: bool| {
                let plain = || crate::doc::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() };
                let mut r = para.mark.as_deref().cloned().unwrap_or_else(plain);
                r.text.clear();
                if r.fmt.itta.asian != asian {
                    r.font = None;
                }
                let said = r.fmt.itta.whole;
                r.fmt.itta.whole = false;
                r.fmt.itta.asian = asian;
                r.fmt.itta.bold |= said;
                r.fmt.itta.italic |= said;
                r.fmt.itta.color |= said;
                r
            };
            Box::new([of(false), of(true)])
        });
        let labels = label.iter_mut().flat_map(|l| l.iter_mut());
        for r in para.runs.iter_mut().chain(para.mark.as_deref_mut()).chain(labels).filter(|r| !r.fmt.itta.whole) {
            let ck = r.fmt.style_id.as_deref().and_then(|c| self.styles.get(c)).map(|(l, _)| l);
            let asian = r.fmt.itta.asian;
            // The nearest layer that states it: the character style, the paragraph style, the default
            let pick = |f: fn(&crate::doc::StyleLook) -> Option<bool>, fa: fn(&crate::doc::StyleLook) -> Option<bool>| -> bool {
                let west = || ck.and_then(f).or(f(lk)).or(f(dl));
                if asian {
                    ck.and_then(fa).or(fa(lk)).or(fa(dl)).or_else(west)
                } else {
                    west()
                }
                .unwrap_or(false)
            };
            if !r.fmt.itta.bold {
                r.fmt.bold = pick(|l| l.bold, |l| l.bold_asian);
            }
            if !r.fmt.itta.italic {
                r.fmt.italic = pick(|l| l.italic, |l| l.italic_asian);
            }
            if !r.fmt.itta.underline {
                r.fmt.underline = ck.and_then(|l| l.underline).or(lk.underline).or(dl.underline).unwrap_or(false);
            }
            if !r.fmt.itta.strike {
                r.fmt.strike = ck.and_then(|l| l.strike).or(lk.strike).or(dl.strike).unwrap_or(false);
            }
            if r.fmt.color.is_none() && !r.fmt.itta.color {
                // The nearest layer that states a colour or the automatic colour; the automatic
                // one stops the colour of the layers below (`style:use-window-font-color`, which
                // LibreOffice draws black), the default style's too
                let said = |l: &&crate::doc::StyleLook| l.color.is_some() || l.color_auto;
                if let Some(l) = ck.filter(said).or(Some(lk).filter(said)).or(Some(dl).filter(said)) {
                    r.fmt.color = l.color.clone();
                    r.fmt.itta.color = l.color.is_none();
                }
            }
            if r.size_pt.is_none() {
                let west = || ck.and_then(|l| l.size_pt).or(lk.size_pt).or(dl.size_pt);
                r.size_pt = if asian { ck.and_then(|l| l.size_asian_pt).or(lk.size_asian_pt).or(dl.size_asian_pt).or_else(west) } else { west() };
            }
            if r.font.is_none() {
                r.font = if asian {
                    ck.and_then(|l| l.font.clone()).or_else(|| lk.font.clone()).or_else(|| dl.font.clone())
                } else {
                    ck.and_then(|l| l.font_latin.clone()).or_else(|| lk.font_latin.clone()).or_else(|| dl.font_latin.clone())
                };
            }
            if bare && asian && para.odf_empty_face.is_none() {
                para.odf_empty_face = lk.font_latin.clone().or_else(|| dl.font_latin.clone()).filter(|f| !f.is_empty());
            }
            // (A face that names no family says no face)
            if r.font.as_deref() == Some("") {
                r.font = None;
            }
            // The language of the text in the run's script; a run holds the default's too only
            // where it says it over a style
            if r.fmt.lang.is_none() {
                let tag = if asian {
                    ck.and_then(|l| l.lang_asian.clone()).or_else(|| lk.lang_asian.clone()).or_else(|| dl.lang_asian.clone()).filter(|t| self.lang_asian.as_deref() != Some(t.as_str()))
                } else {
                    ck.and_then(|l| l.lang.clone()).or_else(|| lk.lang.clone()).or_else(|| dl.lang.clone()).filter(|t| t != "en-US" && t != "en")
                };
                r.fmt.lang = tag;
            }
        }
        // (LibreOffice draws no underline or strike through a list mark)
        for r in label.iter_mut().flat_map(|l| l.iter_mut()) {
            r.fmt.underline = false;
            r.fmt.strike = false;
        }
        para.odf_label = label;
    }
}

/// **A copy of an odt's document with its styles put into its paragraphs and runs**, as they are
/// composed for the page (without a template). For what reads the paragraphs of an odt as they
/// stand, such as writing a docx, where the styles of the odt do not exist
pub fn flatten_odf(doc: &Document) -> Document {
    let mut out = doc.clone();
    if doc.odf_source {
        OdfLayers::new(doc).apply_all(&mut out);
    }
    out
}

/// The style that [`tsuzuki_no_kiri`] compares a paragraph by: the style it names. A heading of
/// an odt that names none is of "Heading N" (the reader leaves the name out when it is that
/// style, as the role says it)
fn tsuzuki_style(p: &crate::doc::Paragraph, odf: bool) -> Option<String> {
    match (&p.style_id, p.style) {
        (Some(id), _) => Some(id.clone()),
        (None, crate::doc::ParaStyle::Heading(n)) if odf => Some(format!("Heading_20_{n}")),
        _ => None,
    }
}

/// **Cut the space between paragraphs of one style** (`w:contextualSpacing`, ECMA-376
/// 17.3.1.9; `style:contextual-spacing` of an odt). `ids` are the styles the paragraphs name
/// and `flags` whether each has the property (its own, or its style's). Two paragraphs are
/// of one style when both name the same one.
///
/// The paragraph's space below goes when the next one is of its style. The space above goes
/// when the one above is of its style, and for an odt (`odf`) also has the property:
/// LibreOffice leaves the space above a paragraph when the one above does not have it
/// (checked on a document of its own, 2026-11-04). The docx rule lets the paragraph's own
/// property decide, whatever the neighbour has.
///
/// The screen and the paper both come here, through [`compose`]
fn tsuzuki_no_kiri(ids: &[Option<String>], flags: &[bool], odf: bool) -> Vec<(bool, bool)> {
    let onaji = |i: usize, j: usize| ids.get(j).is_some_and(|o| *o == ids[i] && o.is_some());
    let flag = |i: usize| flags.get(i).copied().unwrap_or(false);
    (0..ids.len())
        .map(|i| {
            if !flag(i) {
                return (false, false);
            }
            let mae = i > 0 && onaji(i, i - 1) && (!odf || flag(i - 1));
            (mae, onaji(i, i + 1))
        })
        .collect()
}

/// **文書の既定を、まだ言っていない段落へ入れる**(docx の `w:docDefaults`)。
///
/// スタイルより下の層なので、スタイルを当てた後に呼びます。
/// **「自動」の前後の空きを値に直す**([`crate::Paragraph::auto_before`])。
///
/// Word は本文で `auto_pt`(14pt か 5pt)、表のセルの最初の段落の前・最後の
/// 段落の後・文書の先頭の段落の前は 0 にします。解いたら旗を下ろします
fn jidou_no_aki(para: &mut crate::doc::Paragraph, first: bool, last: bool, auto_pt: f32) {
    if para.auto_before == Some(true) {
        para.space_before_pt = if first { 0.0 } else { auto_pt };
    }
    if para.auto_after == Some(true) {
        para.space_after_pt = if last { 0.0 } else { auto_pt };
    }
    para.auto_before = None;
    para.auto_after = None;
}

fn bunsho_no_kitei(
    para: &mut crate::doc::Paragraph,
    after_pt: Option<f32>,
    line: Option<f32>,
) {
    if para.space_after_pt == 0.0 && !para.after_itta {
        para.space_after_pt = after_pt.unwrap_or(0.0);
    }
    if para.line_spacing <= 0.0 && para.line_pt.is_none() {
        para.line_spacing = line.unwrap_or(0.0);
    }
}

/// **文書の既定の揃え**(`w:docDefaults/w:pPrDefault` の `w:jc`)を当てる。
/// 段落も、段落スタイルも、表スタイルも揃えを言っていないときだけ効きます
/// (`said` がそれを言います)
fn kitei_no_yose(para: &mut crate::doc::Paragraph, said: bool, yose: Option<crate::doc::Align>) {
    if said || para.align_itta || para.align != crate::doc::Align::Left {
        return;
    }
    if let Some(a) = yose {
        para.align = a;
    }
}

/// **The document's default indents go under the style's and the numbering
/// level's** (ECMA-376 17.7.2: the document defaults are the lowest layer).
/// A value is taken only where neither the style chain nor the numbering
/// level of the paragraph says one; a stated 0 counts as stated
fn ind_default_under(pl: &mut crate::doc::StyleParaLook, d: &crate::doc::StyleParaLook) {
    if pl.first_line_twips.is_none() && pl.list_first_twips.is_none() {
        pl.first_line_twips = d.first_line_twips;
    }
    if pl.left_twips.is_none() && pl.list_left_twips.is_none() {
        pl.left_twips = d.left_twips;
    }
    if pl.right_twips.is_none() {
        pl.right_twips = d.right_twips;
    }
    // The flags of `w:pPrDefault` (kinsoku, wordWrap, overflowPunct, ...)
    pl.flags = pl.flags.or(d.flags);
}

/// A step of the indent and a list made here, as a docx says them: 420 twips a step (`w:ind`,
/// `w:lvl`). The layout has two characters of the paragraph for a step, which is the same at
/// 10.5pt only: a title of 72pt stood 60pt further right than in the file
/// Runs before the styles are put on (a step is an indent of the paragraph's own, and wins over the
/// one of its style) and for lists after it
fn steps_in_twips(para: &mut crate::doc::Paragraph) {
    if para.left_twips != 0 || para.list_preset().is_some() {
        return;
    }
    if para.list == crate::ListKind::None {
        para.left_twips = para.indent as i32 * 420;
    } else if para.list_id.is_none_or(crate::is_own_list_id) && para.ind_open(0) && para.ind_open(2) {
        para.left_twips = (para.indent as i32 + 1) * 420;
        para.first_line_twips = -420;
    }
}

fn jibun_wo_ateru(
    para: &mut crate::doc::Paragraph,
    lk: &crate::doc::StyleLook,
    pl: &crate::doc::StyleParaLook,
    jibun: &[(String, crate::doc::StyleLook, crate::doc::StyleParaLook)],
) {
    // 揃えは、段落が既定(左)のままのときだけスタイルの物にします。
    // docx は「左」と「言わない」を書き分けないので、ここは見分けられません
    if para.align == crate::doc::Align::Left {
        if let Some(a) = pl.align {
            para.align = a;
        }
    }
    // 段落が自分で書いた 0 はスタイルに勝つ(`before_itta`)
    if para.space_before_pt == 0.0 && !para.before_itta {
        // A style that gives a value, even 0, has decided: the document
        // default (`docDefaults`) fills in only what no style says. Word's
        // resume template has Normal after=0 over docDefaults after=12pt,
        // and every body line used to sit 12pt lower than Word's (2026-09-19)
        para.space_before_pt = pl.space_before_pt.unwrap_or(0.0);
        para.before_itta |= pl.space_before_pt.is_some();
    }
    if para.space_after_pt == 0.0 && !para.after_itta {
        para.space_after_pt = pl.space_after_pt.unwrap_or(0.0);
        para.after_itta |= pl.space_after_pt.is_some();
    }
    // **頁の割り方の指定もスタイルから受け継ぎます。** 見出しのスタイルは
    // `w:keepNext` をよく持ちます(ECMA-376 17.3.1.15)
    // Three-valued (17.7.2): the paragraph's own value, even an explicit off, wins
    para.keep_next = para.keep_next.or(pl.keep_next);
    para.keep_lines = para.keep_lines.or(pl.keep_lines);
    if para.widow_control.is_none() {
        para.widow_control = pl.widow_control;
    }
    // 「自動」の旗は属性ごとに受け継ぐ。段落が `w:before` の値だけ書いて
    // 旗を書かなくても、スタイルが自動ならその段落も自動です
    if para.auto_before.is_none() {
        para.auto_before = pl.auto_before;
    }
    if para.auto_after.is_none() {
        para.auto_after = pl.auto_after;
    }
    if para.line_spacing <= 0.0 && para.line_pt.is_none() {
        if pl.line_pt.is_some() {
            para.line_pt = pl.line_pt;
        } else {
            para.line_spacing = pl.line_spacing.unwrap_or(0.0);
        }
    }
    // The style's "do not snap to the line grid" reaches a paragraph that does
    // not say; a paragraph that states `snapToGrid` on keeps it on
    para.no_grid = para.no_grid.or(pl.no_grid);
    // A paragraph that does not say takes the style's automatic spacing
    para.auto_space_de = para.auto_space_de.or(pl.auto_space_de);
    para.auto_space_dn = para.auto_space_dn.or(pl.auto_space_dn);
    // The line breaking rules and the direction: the paragraph's own, then
    // the style's, then the document default (ECMA-376 17.7.2)
    para.flags = para.flags.or(pl.flags);
    // 段落自身が `w:ind` を言っていれば、スタイルの字下げは当てない(0 も指定)
    // The numbering level's indent counts only below the style's own
    // `w:ind` (ECMA-376 17.7.2), and not at all when the paragraph removes
    // the numbering (`w:numId w:val="0"`, 17.9.19)
    let dan = !para.list_off;
    // The steps of a list item are its level: the style's indent is a place, not a level, and an
    // item counted at another level took its number from 1 again
    if para.indent == 0 && !para.ind_itta && para.list == crate::ListKind::None {
        para.indent = pl.indent.or(pl.list_indent.filter(|_| dan)).unwrap_or(0);
    }
    // A list made here (no list of the file) has the indents of its numbering, which come before the
    // indents of the style: `w:numPr` stands in the paragraph itself (17.7.2), and so the file
    // that is written reads
    let made_here = para.list != crate::ListKind::None && para.list_id.is_none_or(|n| crate::preset_of_list_id(n).is_some());
    // The style's own `w:ind w:left` in twips, which is exact where the
    // step count is not (ECMA-376 17.3.1.12)
    let open = [0, 1, 2].map(|k| para.ind_open(k));
    if open[0] && !made_here {
        para.left_twips = pl.left_twips.or(pl.list_left_twips.filter(|_| dan)).unwrap_or(0);
    }
    // The style's own `w:ind w:right`, which shortens the line
    if open[1] {
        para.right_twips = pl.right_twips.unwrap_or(0);
    }
    if open[2] && !made_here {
        para.first_line_twips = pl.first_line_twips.or(pl.list_first_twips.filter(|_| dan)).unwrap_or(0);
    }
    // The style's tab stops, when the paragraph lists none of its own
    // (ECMA-376 17.3.1.38)
    if para.tab_stops.is_empty() {
        para.tab_stops = pl.tab_stops.clone();
        para.tab_stops.retain(|t| !para.tab_clears.contains(&t.twips));
    }
    // **スタイルの罫線。** python-docx の型紙は、題(`Title`)の下の線を
    // スタイルに書きます。本文には1文字もありません(2026-09-03)
    // A paragraph that states its borders, even to say `none` on every side,
    // keeps its own (ECMA-376 17.3.1.24)
    if !para.border.aru() && !para.border.stated() {
        if let Some(b) = pl.border {
            para.border = b;
        }
    }
    // **The style's band** (`w:pPr/w:shd`, ECMA-376 17.3.1.31). Word's
    // booklet template puts the green bar behind `Heading 1` in the style
    // and writes nothing in the body (2026-09-21)
    if para.shade.is_none() {
        para.shade = pl.shade.clone();
    }
    // **スタイルの箇条書き。** `add_paragraph(style="List Bullet")` は
    // 本文に `w:numPr` を書きません。行頭文字も番号もスタイルの側です
    // A paragraph that removes the numbering (`w:numId w:val="0"`) takes
    // none of the style's
    if let Some(k) = pl.list.filter(|_| !para.list_off) {
        if para.list == crate::doc::ListKind::None {
            para.list = k;
        }
        // **印の細かい所は、段落が言っていなければスタイルから取ります。**
        // 前は「段落がまだ種類を持っていないとき」だけ中へ入っていたので、
        // 種類が先に決まっている段落(目次の行など)が何も受け取れません
        // でした(2026-09-22)
        if para.list_text.is_none() {
            para.list_text = pl.list_text.clone();
        }
        // What the level puts between the mark and the text
        // (`w:suff`, ECMA-376 17.9.28)
        if let Some(v) = pl.list_no_tab {
            para.list_no_tab = v;
        }
        if para.list_jc == 0.0 {
            para.list_jc = pl.list_jc.unwrap_or(0.0);
        }
        if para.list_size_pt.is_none() {
            para.list_size_pt = pl.list_size_pt;
        }
        if para.list_color.is_none() {
            para.list_color = pl.list_color.clone();
        }
        // 番号の形(`w:numFmt`)
        if para.list_fmt.is_none() {
            para.list_fmt = pl.list_fmt;
        }
        // **どの番号付けか**(`w:numId`)。これが無いと、間にほかの段落を
        // 挟むたびに数が 1 に戻ります。Word の事業計画の型紙 e22e6b47 の
        // 目次は `TOC1` が `w:numId="4"` を名乗り、間の `TOC2` を挟んで
        // I. II. III. と続きます
        if para.list_id.is_none() {
            para.list_id = pl.list_id;
            // (a paragraph may state the level alone)
            if para.list_level.is_none() && para.list_id.is_some() {
                para.list_level = Some(crate::ListLevel { level: pl.list_level.unwrap_or(0), indent_at_read: para.indent });
            }
        }
    }
    crate::layout::cut_typed_runs(para);
    for r in &mut para.runs {
        // **The character style the run names** (`w:rStyle`, ECMA-376
        // 17.3.2.29). It sits between the paragraph style and the run's
        // own `w:rPr` (ECMA-376 17.7.2), so what it says wins over the
        // paragraph style here.
        //
        // Word's PDFs agree on the size. In 19ba3d6b the run "by" names
        // `w:rStyle w:val="Author1"` (`w:sz w:val="24"`) inside a Title1
        // paragraph (`w:sz w:val="56"`), and Word draws it at 12pt; the
        // Author3 case in the same file draws at 14pt inside a 48pt
        // paragraph. In 5543cb47 a run naming Heading2Char (`w:sz
        // w:val="44"`) in a NoSpacing paragraph draws at 22pt.
        //
        // The table of contents of e22e6b47 looks like a counter-example,
        // because its entries name `w:rStyle w:val="Hyperlink"` (`w:sz
        // w:val="26"`) and Word draws them at the TOC1 and TOC2 sizes.
        // It is not one: every page number Word draws there is one higher
        // than the `w:t` stored in the field result, so Word updated the
        // `TOC` field before printing and drew runs it had just built,
        // not the runs in document.xml (2026-09-21).
        // A paragraph that is a table of contents keeps its runs' `w:rStyle`
        // in the model, but the layout leaves it out: Word rebuilds the
        // field before it prints and draws runs of its own
        // ([`crate::doc::Paragraph::toc`])
        let ck = r
            .fmt
            .style_id
            .as_deref()
            .filter(|_| !para.toc)
            .and_then(|id| jibun.iter().find(|(k, _, _)| k == id))
            .map(|(_, l, _)| l);
        let moji = |f: fn(&crate::doc::StyleLook) -> Option<bool>| ck.and_then(f);
        if r.size_pt.is_none() {
            r.size_pt = ck.and_then(|c| c.size_pt).or(lk.size_pt);
        }
        if r.font.is_none() {
            // The East Asian blocks take the style's `w:eastAsia` font,
            // the rest its `w:ascii` one (ECMA-376 17.3.2.26). A subtitle whose theme
            // fonts differ was drawn in the body font (2026-09-19)
            // A style that names only an East Asian face leaves ASCII to
            // the document's `w:ascii` default (Word's resume: Heading 1
            // is Source Sans Pro in Word, not the heading theme font)
            let wabun = crate::font::east_asian_text(&r.text, false);
            // A run that holds both kinds of character and whose own character
            // style names no face takes no face here. Giving the whole run
            // the East Asian one drew the Latin words of "Heading 1 見出し1"
            // in the Japanese face; the layout copy is cut into one piece per
            // slot afterwards ([`crate::cut_mixed_runs`]) and each piece takes
            // the paragraph style's face for its slot
            // (ECMA-376 17.3.2.26)
            let mixed = ck.is_none_or(|c| c.font.is_none() && c.font_latin.is_none())
                && crate::font::split_by_slot(&r.text, false).len() > 1;
            let (ea, latin) = match ck {
                Some(c) if c.font.is_some() || c.font_latin.is_some() => {
                    (c.font.clone().or_else(|| lk.font.clone()),
                     c.font_latin.clone().or_else(|| lk.font_latin.clone()))
                }
                _ => (lk.font.clone(), lk.font_latin.clone()),
            };
            if !mixed {
                r.font = if wabun { ea } else { latin };
            }
        }
        // **`w:b`, `w:i`, `w:caps` are toggle properties** (ECMA-376
        // 17.7.3): the paragraph style's value and the character style's
        // value combine with XOR, not with OR. Word's ATS resume has a
        // bold Heading 1 with an Italics character style that says both
        // `w:b` and `w:i`, and Word draws the company name in Calibri
        // Italic, not in Calibri Bold Italic (2026-09-21).
        //
        // **A value the run states itself is used as it stands** (ECMA-376
        // 17.7.3), so it is not folded into the toggle. Word's business
        // report 7e53ee0d writes `<w:rStyle w:val="SubtitleChar"/><w:b
        // w:val="0"/>` on its `[Date]` and draws it in Calibri, not in
        // Calibri Bold (2026-09-21)
        if !r.fmt.itta.bold {
            r.fmt.bold |= lk.bold.unwrap_or(false) ^ moji(|c| c.bold).unwrap_or(false);
        }
        if !r.fmt.itta.italic {
            r.fmt.italic |= lk.italic.unwrap_or(false) ^ moji(|c| c.italic).unwrap_or(false);
        }
        r.fmt.caps |= lk.caps.unwrap_or(false) ^ moji(|c| c.caps).unwrap_or(false);
        // `w:u` is not a toggle: the nearer value wins
        if !r.fmt.itta.underline {
            r.fmt.underline |= moji(|c| c.underline).or(lk.underline).unwrap_or(false);
        }
        if r.fmt.spacing_pt == 0.0 {
            r.fmt.spacing_pt = ck.and_then(|c| c.spacing_pt).or(lk.spacing_pt).unwrap_or(0.0);
        }
        if r.fmt.kern.is_none() {
            r.fmt.kern = ck.and_then(|c| c.kern).or(lk.kern);
        }
        // A run that states its colour keeps it, `auto` included
        // (ECMA-376 17.3.2.6). The placeholders of Word's letterhead name
        // the grey Placeholder Text style and say `auto` themselves, and
        // Word draws them in black (2026-09-29)
        if r.fmt.color.is_none() && !r.fmt.itta.color {
            // The nearer style that states a colour wins, `auto` included
            let (iro, auto) = match ck.filter(|c| c.color.is_some() || c.color_auto) {
                Some(c) => (c.color.clone(), c.color_auto),
                None => (lk.color.clone(), lk.color_auto),
            };
            r.fmt.color = iro;
            // A style's `auto` counts as the run stating it, so the
            // document's default colour does not reach the run
            r.fmt.itta.color = r.fmt.color.is_none() && auto;
        }
    }
}

pub fn compose(doc: &Document, theme: &Theme) -> Document {
    let mut out = doc.clone();
    compose_page(&mut out, theme);
    // The title of a table is drawn as a paragraph above it. It goes at the end of the blocks
    // while the styles are put on, so that it gets the look of a block title like any paragraph,
    // and moves into its table when that is done (the blocks keep their numbers)
    let n_blocks = out.blocks.len();
    let titled: Vec<usize> = out.blocks.iter().enumerate()
        .filter(|(_, b)| matches!(b, Block::Table(t) if t.float_y_mm.is_none() && t.title.as_deref().is_some_and(|s| !s.trim().is_empty())))
        .map(|(i, _)| i)
        .collect();
    for &i in &titled {
        if let Block::Table(t) = &out.blocks[i] {
            let p = crate::doc::Paragraph::for_table_title(t.title.as_deref().unwrap_or_default());
            out.blocks.push(Block::Para(p));
        }
    }
    // An odt's paragraphs hold what they say themselves over their styles: the styles go under them
    // first, and what follows sees whole paragraphs, as it always did
    if doc.odf_source {
        OdfLayers::new(doc).apply_all(&mut out);
    }
    // **文書が自分でスタイル定義を持っていれば、そちらが正です**(2026-09-01)。
    //
    // docx は `styles.xml` を一緒に持ってきます。そこにある見出しの大きさ・
    // 色・揃えを、こちらのテンプレートで上書きしていました。内閣府の
    // document_4 は見出しが 20pt・中央揃え・色付きなのに、うちの
    // テンプレートの 16pt・左揃え・黒で出ていました。
    // Every style a paragraph names, in the body and inside tables. Table
    // paragraphs used to be left out, so a "Title" used only in a table
    // cell fell back to Normal and its 36pt became 10pt (2026-09-19,
    // Word's nursing resume template)
    let jibun: Vec<(String, crate::doc::StyleLook, crate::doc::StyleParaLook)> = out
        .blocks
        .iter()
        .flat_map(|b| match b {
            crate::doc::Block::Para(p) => vec![p],
            crate::doc::Block::Table(t) => t.all_paragraphs(),
        })
        // The character styles the runs name (`w:rStyle`, ECMA-376
        // 17.3.2.29) go in the same list as the paragraph styles, so the
        // run loop can look them up by id
        .flat_map(|p| {
            let mut v: Vec<Option<String>> = vec![p.style_id.clone()];
            v.extend(p.runs.iter().map(|r| r.fmt.style_id.clone()));
            v
        })
        .flatten()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        // The paragraphs of an odt already hold what their styles gave them (the reader works
        // the chain out), and the styles it carries (`StyleInfo::odf`) have no look of their own
        .filter(|_| !doc.odf_source)
        .filter_map(|id| out.style_matome(&id).map(|(l, p)| (id, l, p)))
        .map(|(id, l, mut p)| {
            ind_default_under(&mut p, &doc.ind_default);
            (id, l, p)
        })
        .collect();
    // **文書の既定(層1)。** `w:docDefaults` が言う段落後の空きと行間です。
    // スタイルより下の層なので、スタイルを当てた後に、まだ言っていない所へ
    // 入れます。段落が自分で言っていればそちらが勝ちます。
    //
    // **表示用の写しにだけ当てます。** 元の模型に焼き付けると、開いて保存した
    // だけで、元は書いていなかった `w:spacing` が全部の段落に付きます
    // (2026-09-03 発注者)
    let doc_after = doc.space_after_pt;
    let doc_line = doc.line_spacing;
    let doc_yose = doc.align;
    // **名乗らない段落が従う、その種類の既定のスタイル**(docx の
    // `w:style w:default="1"`)。表のセルの中の段落はこれで決まります
    let kitei_no_style = out
        .styles
        .iter()
        .chain(out.styles_new.iter())
        .find(|s| s.default && s.kind == "paragraph")
        .map(|s| s.id.clone())
        .and_then(|id| out.style_matome(&id))
        .map(|(l, mut p)| {
            ind_default_under(&mut p, &doc.ind_default);
            (l, p)
        });
    if !doc.styles.is_empty() && !doc.odf_source {
        let mut own = |p: &mut crate::doc::Paragraph| {
            if p.list == crate::ListKind::None && p.indent > 0 && p.left_twips == 0 {
                steps_in_twips(p);
                p.state_indent(&[0]);
            }
        };
        for b in out.blocks.iter_mut() {
            match b {
                Block::Para(p) => own(p),
                Block::Table(t) => t.for_each_paragraph_mut(&mut own),
            }
        }
    }
    // **Paragraphs of one style next to each other** (`w:contextualSpacing`; a list is closed
    // up by it, 2026-09-03). The styles the paragraphs name and whether each has the property
    // are kept here, and the space is cut after the loop that gives the paragraphs their own
    let tsuzuki_ids: Vec<Option<String>> = out
        .blocks
        .iter()
        .map(|b| match b {
            crate::doc::Block::Para(p) => tsuzuki_style(p, doc.odf_source),
            _ => None,
        })
        .collect();
    let mut tsuzuki_no: Vec<bool> = vec![false; tsuzuki_ids.len()];
    // **表のスタイルと、セルの中の段落。**
    //
    // 順は docx の層のとおりです。強い方から:
    //   段落自身の指定 → 段落スタイル → 表スタイルの `w:pPr` → 文書の既定
    //
    // 前は表スタイルを当てた後に文書の既定を入れていて、表スタイルが
    // 「段落後 0」と言っているのに文書の既定の 10pt が入り、行が高く
    // なっていました(2026-09-03)。
    //
    // **表示用の写しにだけ当てます。** 元の模型に焼き付けると、開いて保存
    // しただけで、元は書いていなかった `w:shd` が全部のセルに付きます
    //
    // **A table style is based on another one** (`w:basedOn`, ECMA-376
    // 17.7.6), so what it does not state comes from the style it names,
    // and in the end from the default table style.
    let hyou_moto: Vec<&crate::doc::StyleInfo> =
        out.styles.iter().chain(out.styles_new.iter()).filter(|s| s.kind == "table").collect();
    let tsunageru = |id: &str| -> crate::doc::TableStyleLook {
        let mut ima = id;
        let mut out = crate::doc::TableStyleLook::default();
        for _ in 0..16 {
            let Some(s) = hyou_moto.iter().find(|s| s.id == ima) else { break };
            out.tsugu(&s.table);
            match s.based_on.as_deref() {
                Some(o) => ima = o,
                None => break,
            }
        }
        out
    };
    let hyou_style: std::collections::BTreeMap<String, crate::doc::TableStyleLook> = hyou_moto
        .iter()
        .filter(|s| !s.table.is_empty())
        .map(|s| (s.id.clone(), tsunageru(&s.id)))
        .collect();
    // **A table that names no style still follows the default table style.**
    //
    // `w:style w:type="table" w:default="1"` (Word calls it "Normal Table")
    // carries the `w:tblCellMar` a table starts from: 108 twips left and
    // right, 0 top and bottom (ECMA-376 17.7.6, 17.4.42). We fell back to a
    // fixed 1.4mm, so cell text sat 0.5mm left of Word's (2026-09-21).
    let kitei_hyou: Option<crate::doc::TableStyleLook> = out
        .styles
        .iter()
        .chain(out.styles_new.iter())
        .find(|s| s.kind == "table" && s.default)
        .map(|s| s.table.clone());
    for block in out.blocks.iter_mut() {
        let crate::doc::Block::Table(t) = block else { continue };
        let ts = t
            .style
            .as_deref()
            .and_then(|id| hyou_style.get(id))
            .cloned()
            .or_else(|| kitei_hyou.clone());
        hyou_style_wo_ateru(
            t,
            ts.as_ref(),
            &jibun,
            kitei_no_style.as_ref(),
            doc_after,
            doc_line,
            doc_yose,
            doc.auto_space_pt(),
            doc.odf_source,
            &hyou_style,
        );
    }
    for (bi, block) in out.blocks.iter_mut().enumerate() {
        let crate::doc::Block::Para(para) = block else { continue };
        if let Some((_, lk, pl)) = para
            .style_id
            .as_deref()
            .and_then(|id| jibun.iter().find(|(i, _, _)| i == id))
        {
            jibun_wo_ateru(para, lk, pl, &jibun);
            kitei_no_yose(para, pl.align.is_some(), doc_yose);
            tsuzuki_no[bi] = para.contextual_spacing.or(pl.contextual_spacing) == Some(true);
            bunsho_no_kitei(para, doc_after, doc_line);
            jidou_no_aki(para, bi == 0, false, doc.auto_space_pt());
            continue;
        }
        // A paragraph that names no style follows the default paragraph
        // style (Normal), as a cell paragraph already did. Without this the
        // document defaults filled in its spacing: Word's resume has an
        // unstyled empty paragraph before its table, Normal says after=0,
        // docDefaults say 12pt, and the table sat 12pt too low (2026-09-19)
        let mut yose_itta = false;
        if para.style_id.is_none() {
            if let Some((lk, pl)) = kitei_no_style.as_ref() {
                jibun_wo_ateru(para, lk, pl, &jibun);
                yose_itta = pl.align.is_some();
            }
        }
        kitei_no_yose(para, yose_itta, doc_yose);
        bunsho_no_kitei(para, doc_after, doc_line);
        jidou_no_aki(para, bi == 0, false, doc.auto_space_pt());
        // A style the document does not define (an odt keeps the property on the paragraph)
        tsuzuki_no[bi] = para.contextual_spacing == Some(true);
        // A paragraph of an odt on a style that the file defines looks as that style says: a
        // heading that is not bold there stays so (the template made it bold). The template is
        // for the styles the file does not have
        if doc.odf_source && tsuzuki_style(para, true).is_some_and(|id| doc.defines_para_style(&id)) {
            continue;
        }
        // A style named by the paragraph (style_id) wins over the fixed name of its role: what
        // the user made is used by its name
        let def = para
            .style_id
            .as_deref()
            .and_then(|id| theme.style(id))
            .or_else(|| Theme::role_name(para.style).and_then(|n| theme.style(n)));
        let Some(def) = def else { continue };
        if let Some(a) = def.align {
            para.align = a;
        }
        if para.shade.is_none() {
            para.shade = def.shade.clone();
        }
        if para.space_before_pt == 0.0 && !para.before_itta {
            para.space_before_pt = def.space_before_pt;
        }
        if para.space_after_pt == 0.0 && !para.after_itta {
            para.space_after_pt = def.space_after_pt;
        }
        if let Some(ls) = def.line_spacing {
            if para.line_spacing <= 0.0 {
                para.line_spacing = ls;
            }
        }
        // 1行目の字下げ。**全角の文字数 × その段落の字の大きさ**で twips に。
        // 本文が自分で持っていれば(docx 由来)そちらが勝つ
        if para.first_line_twips == 0 {
            if let Some(chars) = def.first_line_chars {
                let pt = def.size_pt.or(theme.size_pt).unwrap_or(crate::DEFAULT_PT);
                para.first_line_twips = (chars * pt * 20.0).round() as i32;
            }
        }
        for r in &mut para.runs {
            if r.size_pt.is_none() {
                r.size_pt = def.size_pt;
            }
            if r.font.is_none() {
                r.font = def.font.clone();
            }
            r.fmt.bold |= def.bold;
            r.fmt.italic |= def.italic;
            r.fmt.underline |= def.underline;
            if r.fmt.color.is_none() && !r.fmt.itta.color {
                r.fmt.color = def.color.clone();
            }
        }
    }
    for (block, (mae, tsugi)) in
        out.blocks.iter_mut().zip(tsuzuki_no_kiri(&tsuzuki_ids, &tsuzuki_no, doc.odf_source))
    {
        let crate::doc::Block::Para(para) = block else { continue };
        if mae {
            para.space_before_pt = 0.0;
        }
        if tsugi {
            para.space_after_pt = 0.0;
        }
    }
    // **文字単位のスタイル**(2026-08-16)。段落のを流し込んだ後に掛ける —
    // 字に付いた名前の方が、段落の名前より内側にあるので勝つ。
    // 段落だけの項目(背景色・揃え・空き・行間)は字には効かない
    for block in &mut out.blocks {
        let Block::Para(para) = block else { continue };
        for r in &mut para.runs {
            let Some(name) = r.fmt.style_id.clone() else { continue };
            let Some(def) = theme.style(&name) else { continue };
            if let Some(s) = def.size_pt {
                r.size_pt = Some(s);
            }
            if def.font.is_some() {
                r.font = def.font.clone();
            }
            r.fmt.bold |= def.bold;
            r.fmt.italic |= def.italic;
            r.fmt.underline |= def.underline;
            if def.color.is_some() {
                r.fmt.color = def.color.clone();
            }
        }
    }
    // **1節=1枚**(発表の組み方。2026-08-17)。見出し1 の前で必ず改める。
    //
    // 印は**写しの側**に付ける — 意味の正本は「ここが節の頭だ」としか
    // 言っておらず、そこで紙を改めるかはテンプレートの決め。
    // 組んだ後に頁の境を足すのではなく**折り手に折らせる**(docx の
    // `w:pageBreakBefore` と同じ道)。後から境だけ足すと行の位置は
    // 巻物のまま動かず、境の手前の余白ぶんが前の枚に取り残される
    // (2026-08-17、実機で1枚目が見出しだけになって見つけた)
    if theme.setting.per_section() {
        for block in &mut out.blocks {
            let Block::Para(para) = block else { continue };
            if para.style == crate::doc::ParaStyle::Heading(1) {
                para.page_break_before = true;
            }
        }
    }
    // **The document's own text colour** (`w:docDefaults`, ECMA-376 17.3.2.6)
    // reaches a run that neither the run nor any style gives a colour. It goes
    // on last, under everything the styles said. Word's executive summary
    // template says `595959`, and its body text came out black (2026-09-21)
    if let Some(iro) = doc.color.clone() {
        fn nuru(blocks: &mut [Block], iro: &str) {
            for b in blocks.iter_mut() {
                match b {
                    Block::Para(p) => hitotsu(p, iro),
                    Block::Table(t) => {
                        for row in t.rows.iter_mut() {
                            for cell in row.iter_mut() {
                                for p in cell.paragraphs.iter_mut() {
                                    hitotsu(p, iro);
                                }
                            }
                        }
                    }
                }
            }
        }
        fn hitotsu(p: &mut crate::doc::Paragraph, iro: &str) {
            for r in p.runs.iter_mut() {
                // A run that states `auto`, itself or through its style,
                // keeps it (ECMA-376 17.3.2.6)
                if r.fmt.color.is_none() && !r.fmt.itta.color {
                    r.fmt.color = Some(iro.to_string());
                }
            }
            if let Some(naka) = p.nested.as_deref_mut() {
                for row in naka.rows.iter_mut() {
                    for cell in row.iter_mut() {
                        for q in cell.paragraphs.iter_mut() {
                            hitotsu(q, iro);
                        }
                    }
                }
            }
        }
        nuru(&mut out.blocks, &iro);
    }
    if !doc.styles.is_empty() && !doc.odf_source {
        for b in out.blocks.iter_mut() {
            match b {
                Block::Para(p) => steps_in_twips(p),
                Block::Table(t) => t.for_each_paragraph_mut(&mut steps_in_twips),
            }
        }
    }
    // **Font kerning of the document default** (`w:docDefaults`, ECMA-376
    // 17.3.2.19) reaches every run no style or run gave one
    if let Some(k) = out.kern {
        let mut fill = |p: &mut crate::doc::Paragraph| {
            for r in p.runs.iter_mut() {
                if r.fmt.kern.is_none() {
                    r.fmt.kern = Some(k);
                }
            }
        };
        for b in out.blocks.iter_mut() {
            match b {
                Block::Para(p) => fill(p),
                Block::Table(t) => t.for_each_paragraph_mut(&mut fill),
            }
        }
    }
    let made = out.blocks.split_off(n_blocks);
    for (i, b) in titled.into_iter().zip(made) {
        if let (Block::Table(t), Block::Para(p)) = (&mut out.blocks[i], b) {
            t.title_para = Some(Box::new(p));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Paragraph, Run};

    fn meaning_only_doc() -> Document {
        let h = Paragraph {
            style: ParaStyle::Heading(1),
            runs: vec![Run { text: "題".into(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        let b = Paragraph {
            runs: vec![Run {
                text: "本文の字。".into(),
                size_pt: None,
                font: None,
                fmt: Default::default(),
            }],
            ..Default::default()
        };
        Document {
            blocks: vec![crate::doc::Block::Para(h), crate::doc::Block::Para(b)],
            ..Default::default()
        }
    }

    /// **様式(セル)**(2026-08-18)。中身は本文が持ち、枠だけをここに置く
    #[test]
    fn a_form_reads_and_round_trips() {
        let src = "[様式.申請書]\n行 = [\n  { セル = [\"申請日\"], 幅 = [30, 70] },\n  { セル = [\"部署\", \"氏名\"] },\n]\n";
        let th = parse(src).expect("読めない");
        assert_eq!(th.forms.len(), 1);
        assert_eq!(th.forms[0].name, "申請書");
        assert_eq!(th.forms[0].rows.len(), 2);
        assert_eq!(th.forms[0].rows[0].cells, vec!["申請日"]);
        assert_eq!(th.forms[0].rows[0].widths, vec![30.0, 70.0]);
        assert_eq!(th.forms[0].rows[1].cells, vec!["部署", "氏名"]);
        assert_eq!(write(&th), src, "往復で崩れた");
    }

    /// 値の文法はライブラリが読む。**日本語のキーは囲んでから渡す** —
    /// TOML の決まりでは、囲まないキーは英数字だけだから
    #[test]
    fn values_under_japanese_keys_read() {
        let th = parse("[様式.甲]\n行 = [{ セル = [\"あ\"] }]\n").expect("読めない");
        assert_eq!(th.forms[0].rows[0].cells, vec!["あ"]);
        // 囲みの中の `セル =` は字なので触らない
        assert_eq!(quote_key("\"セル = 1\""), "\"セル = 1\"");
    }

    fn form_doc() -> (Document, Theme) {
        let (doc, _) = crate::adoc::parse_full(
            "= 休暇申請書\n:様式: 申請書\n\n申請日:: 8月18日\n部署:: 総務課\n氏名:: 山田太郎\n",
        )
        .expect("本文が読めない");
        let th = parse(
            "[様式.申請書]\n行 = [\n  { セル = [\"申請日\"], 幅 = [30, 70] },\n  { セル = [\"部署\", \"氏名\"] },\n]\n",
        )
        .expect("様式が読めない");
        (doc, th)
    }

    #[test]
    fn a_form_binds_to_the_body_by_name() {
        let (mut doc, th) = form_doc();
        let says = apply_forms(&mut doc, &th);
        assert!(says.is_empty(), "何か言われた: {says:?}");
        let t = doc.tables().next().expect("セルにならない");
        assert_eq!(t.rows.len(), 2);
        // 1つのセルは「名前」と「値」の2つ。幅は 100 桁の格子で表す
        let text = |c: &crate::doc::Cellbox| -> String {
            c.paragraphs.iter().flat_map(|p| p.runs.iter()).map(|r| r.text.as_str()).collect()
        };
        assert_eq!(text(&t.rows[0][0]), "申請日");
        assert_eq!(text(&t.rows[0][1]), "8月18日");
        assert_eq!(t.rows[0][0].span(), 30, "幅の指定が効いていない");
        assert_eq!(t.rows[0][1].span(), 70);
        // 幅を書いていない行は等分(4つで 100)
        assert_eq!(t.rows[1].iter().map(|c| c.span()).sum::<usize>(), 100);
        // **本文は `項目:: 値` のまま残らない**(セルに置き換わる)
        assert!(
            !doc.paragraphs().any(|p| p.style_id.as_deref() == Some("説明のリスト")),
            "ラベル付きリストが二重に残った"
        );
    }

    #[test]
    fn unmatched_items_and_unfilled_cells_are_reported() {
        let (_, th) = form_doc();
        let (mut doc, _) = crate::adoc::parse_full(
            "= 題\n:様式: 申請書\n\n申請日:: 8月18日\n電話:: 03-0000-0000\n",
        )
        .unwrap();
        let says = apply_forms(&mut doc, &th);
        assert!(says.iter().any(|s| s.contains("セル「部署」")), "{says:?}");
        assert!(says.iter().any(|s| s.contains("項目「電話」")), "{says:?}");
    }

    #[test]
    fn with_no_form_name_nothing_happens() {
        let (_, th) = form_doc();
        let (mut doc, _) = crate::adoc::parse_full("= 題\n\n項目:: 値\n").unwrap();
        assert!(apply_forms(&mut doc, &th).is_empty());
        assert!(doc.tables().next().is_none(), "様式と言っていないのにセルにした");
    }

    #[test]
    fn form_errors_are_reported_in_japanese() {
        let e = parse("[様式.甲]\n行 = 1\n").unwrap_err();
        assert!(e.contains("配列で書いてください"), "{e}");
        let e = parse("[様式.甲]\n").unwrap_err();
        assert!(e.contains("行 がありません"), "{e}");
        let e = parse("[様式.甲]\n行 = [{ 枡 = [\"あ\"] }]\n").unwrap_err();
        assert!(e.contains("知らないキー"), "{e}");
    }

    #[test]
    fn the_default_theme_reproduces_the_old_direct_formatting() {
        // **段階Aの門番。** writer の set_para_style が焼き付けていた
        // 16/13/11.5pt 太字と同じ値が、合成から出ること
        let d = compose(&meaning_only_doc(), &default_theme());
        let ps: Vec<&Paragraph> = d.paragraphs().collect();
        assert_eq!(ps[0].runs[0].size_pt, Some(16.0), "見出し1は16pt");
        assert!(ps[0].runs[0].fmt.bold, "見出し1は太字");
        assert_eq!(ps[1].runs[0].size_pt, None, "本文は既定のまま(焼き付けない)");
        assert!(!ps[1].runs[0].fmt.bold);
    }

    #[test]
    fn composing_leaves_the_source_document_alone() {
        let d = meaning_only_doc();
        let _ = compose(&d, &default_theme());
        let ps: Vec<&Paragraph> = d.paragraphs().collect();
        assert_eq!(ps[0].runs[0].size_pt, None, "意味の側は意味のまま");
    }

    #[test]
    fn direct_formatting_is_not_crushed() {
        // 互換の文書に掛けても、本文が指定した見た目が勝つ
        let mut d = meaning_only_doc();
        if let crate::doc::Block::Para(p) = &mut d.blocks[0] {
            p.runs[0].size_pt = Some(22.0);
        }
        let out = compose(&d, &default_theme());
        let ps: Vec<&Paragraph> = out.paragraphs().collect();
        assert_eq!(ps[0].runs[0].size_pt, Some(22.0), "直接の 22pt が残る");
    }

    #[test]
    fn a_named_style_beats_the_role() {
        let mut th = default_theme();
        th.styles.push(StyleDef {
            name: "注意書き".into(),
            color: Some("C7433F".into()),
            ..Default::default()
        });
        let mut d = meaning_only_doc();
        if let crate::doc::Block::Para(p) = &mut d.blocks[1] {
            p.style_id = Some("注意書き".into());
        }
        let out = compose(&d, &th);
        let ps: Vec<&Paragraph> = out.paragraphs().collect();
        assert_eq!(ps[1].runs[0].fmt.color.as_deref(), Some("C7433F"));
    }

    #[test]
    fn a_character_style_wins_inside_a_paragraph_style() {
        let mut th = default_theme();
        // **既定のテンプレートに無い名前を使います。** 「注意」は
        // 2026-08-18 に註記の仲間として既定に入ったので、同じ名前だと
        // 既定の方が先に見つかり、この試験の意味が消えます
        th.styles.push(StyleDef {
            name: "強め".into(),
            color: Some("C7433F".into()),
            size_pt: Some(14.0),
            ..Default::default()
        });
        let mut d = meaning_only_doc();
        if let crate::doc::Block::Para(p) = &mut d.blocks[0] {
            // 見出し1(16pt)の中の1語だけ「強め」
            p.runs[0].fmt.style_id = Some("強め".into());
        }
        let out = compose(&d, &th);
        let ps: Vec<&Paragraph> = out.paragraphs().collect();
        assert_eq!(ps[0].runs[0].size_pt, Some(14.0), "字の名前が段落の名前に負けた");
        assert_eq!(ps[0].runs[0].fmt.color.as_deref(), Some("C7433F"));
        assert!(ps[0].runs[0].fmt.bold, "段落の太字は残る(字の側が外していない)");
    }

    #[test]
    fn an_unknown_key_is_not_swallowed() {
        assert!(parse("[スタイル.x]\n大きき = 16\n").is_err(), "綴りの間違いに黙ると「効かない」だけが残る");
        assert!(parse("[謎の節]\n").is_err());
        assert!(parse("大きさ = 16\n").is_err(), "節の外のキー");
    }

    #[test]
    fn japanese_and_english_keys_read_the_same() {
        let ja = parse("[スタイル.見出し1]\n大きさ = 16\n太字 = true\n").unwrap();
        let en = parse("[style.見出し1]\nsize = 16\nbold = true\n").unwrap();
        assert_eq!(ja, en);
    }

    #[test]
    fn a_template_round_trips() {
        // **門番**: 書いて読むと同じ物になる(AI が書いた物も、画面が
        // 足したスタイルも、同じ表を通る)
        let src = "[文書]\n大きさ = 11\n\n[ページ]\n用紙 = \"B5\"\n余白 = 15\n\n\
                   [スタイル.見出し1]\n大きさ = 20\n太字 = true\n色 = \"1B6E3C\"\n後の空き = 8\n";
        let th = parse(src).unwrap();
        let back = write(&th);
        assert_eq!(parse(&back).unwrap(), th, "往復で崩れた:\n{back}");
    }

    #[test]
    fn layout_values_round_trip() {
        let th = parse("[組み方]\n横幅 = \"可変\"\n区切り = \"なし\"\n").unwrap();
        assert!(th.setting.fluid && th.setting.endless());
        // 発表の組み方(1節=1枚・跨がない)
        let s = parse("[組み方]\n区切り = \"節\"\n跨ぎ = false\n").unwrap();
        assert!(s.setting.per_section() && s.setting.keep);
        assert_eq!(parse(&write(&s)).unwrap(), s, "発表の組み方が往復しない");
        assert_eq!(parse(&write(&th)).unwrap(), th);
        // 既定(紙)は書かない — 空の節を増やさない
        assert_eq!(write(&Theme::default()), "");
        assert!(parse("[組み方]\n横幅 = \"なんとなく\"\n").is_err(), "知らない値に黙った");
    }

    #[test]
    fn per_language_document_sections_read_and_round_trip() {
        let th = parse(
            "[文書]\n書体 = \"IPA明朝\"\n大きさ = 10.5\n\
             [文書.en]\n書体 = \"Liberation Serif\"\n大きさ = 11\n\
             [文書.vi]\n大きさ = 13\n",
        )
        .unwrap();
        // 日本語(言語の分が無い)は [文書] のまま
        let ja = th.for_language("ja");
        assert_eq!(ja.font.as_deref(), Some("IPA明朝"));
        assert_eq!(ja.size_pt, Some(10.5));
        // 英語は書体も大きさも上書き
        let en = th.for_language("en");
        assert_eq!(en.font.as_deref(), Some("Liberation Serif"));
        assert_eq!(en.size_pt, Some(11.0));
        // ベトナム語は大きさだけ言っているので、書体は [文書] から
        let vi = th.for_language("vi");
        assert_eq!(vi.font.as_deref(), Some("IPA明朝"), "言っていない分まで上書きした");
        assert_eq!(vi.size_pt, Some(13.0));
        // 札そのものが無ければ言語だけで引く(pt-br → pt)
        let pt = parse("[文書.pt]\n大きさ = 11\n").unwrap();
        assert_eq!(pt.for_language("pt-br").size_pt, Some(11.0));
        // 書き出して読み直しても同じ
        assert_eq!(parse(&write(&th)).unwrap(), th, "往復で言語の分が消えた:\n{}", write(&th));
    }

    #[test]
    fn merging_stacks_the_per_language_parts_by_tag() {
        let top = parse("[文書.en]\n書体 = \"Georgia\"\n").unwrap();
        let below = parse("[文書.en]\n書体 = \"Arial\"\n大きさ = 11\n[文書.ko]\n大きさ = 10\n").unwrap();
        let m = merge(top, below);
        let en = m.for_language("en");
        assert_eq!(en.font.as_deref(), Some("Georgia"), "上の書体が負けた");
        assert_eq!(en.size_pt, Some(11.0), "上が言っていない大きさを下から取れていない");
        assert_eq!(m.for_language("ko").size_pt, Some(10.0), "下だけにある札が消えた");
    }

    #[test]
    fn writing_a_key_keeps_the_hand_written_lines() {
        let from = "# 自分で書いた注釈\n[文書]\n大きさ = 12\n\n[ページ]\n余白 = 20\n";
        // 節はあってキーが無い — 節の終わりに足す
        let a = put(from, "文書", "書体", "\"IPA明朝\"");
        assert!(a.contains("# 自分で書いた注釈"), "注釈が消えた:\n{a}");
        assert!(a.contains("余白 = 20"), "他の節が消えた:\n{a}");
        let th = parse(&a).unwrap();
        assert_eq!(th.font.as_deref(), Some("IPA明朝"));
        assert_eq!(th.size_pt, Some(12.0), "元からあった大きさが消えた");
        // 同じキーをもう一度 — 増やさずに書き替える
        let b = put(&a, "文書", "書体", "\"IPAexゴシック\"");
        assert_eq!(b.matches("書体 =").count(), 1, "同じキーが2行になった:\n{b}");
        assert_eq!(parse(&b).unwrap().font.as_deref(), Some("IPAexゴシック"));
        // 節ごと無い — 末尾に足す
        let c = put(from, "文書.ko", "書体", "\"NanumGothic\"");
        assert_eq!(
            parse(&c).unwrap().for_language("ko").font.as_deref(),
            Some("NanumGothic"),
        );
        // 空のファイルから
        let d = put("", "文書.ja", "書体", "\"IPA明朝\"");
        assert_eq!(parse(&d).unwrap().for_language("ja").font.as_deref(), Some("IPA明朝"));
    }

    #[test]
    fn the_page_section_reads() {
        let th = parse("[ページ]\n用紙 = \"B5\"\n余白 = 15\n").unwrap();
        let p = th.page.unwrap();
        assert_eq!((p.w_mm, p.h_mm), (182.0, 257.0));
        assert_eq!(p.left_mm, 15.0);
    }

    /// 太字を外したら `太字 = true` の行が消える。他の行は残る
    #[test]
    fn dropping_a_key_removes_only_that_line() {
        let from = "[スタイル.註記]\n# 注釈\n太字 = true\n色 = \"333333\"\n\n[スタイル.本文]\n太字 = true\n";
        let a = drop_key(from, "スタイル.註記", "太字");
        assert!(a.contains("# 注釈"), "注釈が消えた:\n{a}");
        assert!(a.contains("色 = \"333333\""));
        assert_eq!(a.matches("太字 = true").count(), 1, "別の節の行まで消えた:\n{a}");
        assert!(!parse(&a).unwrap().style("註記").unwrap().bold);
        // 無いキーを消しても字は変わらない
        assert_eq!(drop_key(from, "スタイル.註記", "斜体"), from);
    }

    /// スタイル1つを書き入れる。**持っていない項目は行ごと消える**
    #[test]
    fn putting_a_style_writes_and_clears_its_keys() {
        let from = "# 上の注釈\n[文書]\n大きさ = 11\n\n[スタイル.見出し1]\n大きさ = 16\n太字 = true\n";
        let def = StyleDef {
            name: "見出し1".into(),
            size_pt: Some(18.0),
            align: Some(Align::Center),
            ..Default::default()
        };
        let a = put_style(from, &def);
        assert!(a.contains("# 上の注釈"), "注釈が消えた:\n{a}");
        let th = parse(&a).unwrap();
        let d = th.style("見出し1").unwrap();
        assert_eq!(d.size_pt, Some(18.0));
        assert_eq!(d.align, Some(Align::Center));
        assert!(!d.bold, "外した太字が残った:\n{a}");
        assert_eq!(th.size_pt, Some(11.0), "他の節が消えた");
        // 無い節は末尾に足す
        let b = put_style(from, &StyleDef { name: "註記".into(), italic: true, ..Default::default() });
        assert!(parse(&b).unwrap().style("註記").unwrap().italic, "{b}");
        // 何も持たないスタイルでも節は残る
        let c = put_style("", &StyleDef { name: "空".into(), ..Default::default() });
        assert!(parse(&c).unwrap().style("空").is_some(), "{c}");
        // write と同じ表を見ている(往復)
        let th2 = parse(&write(&th)).unwrap();
        assert_eq!(th2.style("見出し1"), th.style("見出し1"));
    }

    #[test]
    fn renaming_a_section_keeps_its_lines() {
        let from = "[スタイル.見た目1]\n大きさ = 14\n\n[スタイル.見た目2]\n太字 = true\n";
        let a = rename_section(from, "スタイル.見た目1", "スタイル.小見出し");
        let th = parse(&a).unwrap();
        assert_eq!(th.style("小見出し").unwrap().size_pt, Some(14.0));
        assert!(th.style("見た目1").is_none());
        assert!(th.style("見た目2").unwrap().bold, "別の節が変わった");
        assert_eq!(rename_section(from, "スタイル.無い", "スタイル.何か"), from);
    }

    /// Where a format is written: always `書式/<name>.toml` of the document's folder, and a
    /// handed-out format is copied there instead of being changed
    #[test]
    fn write_target_follows_the_handout_rule() {
        let dir = std::path::Path::new("/綴り");
        let here = dir.join("書式").join("標準.toml");
        // The format of the folder is worn: it is written in place
        let t = write_target(dir, None, Some(&here), None);
        assert_eq!(t, Target { at: here.clone(), origin: Origin::InPlace });
        assert!(!t.copies());
        // The shared format is worn: a copy of the same name in the folder
        let far = std::path::Path::new("/home/x/.config/aiseed-office/書式/社内標準.toml");
        let t = write_target(dir, Some("社内標準"), Some(far), None);
        assert_eq!(t.at, dir.join("書式").join("社内標準.toml"));
        assert_eq!(t.origin, Origin::CopyOf(far.to_path_buf()));
        // The old file of the folder is worn: it is copied to the new place
        let old = dir.join("テンプレート.toml");
        let t = write_target(dir, None, Some(&old), None);
        assert_eq!(t.at, here);
        assert_eq!(t.origin, Origin::CopyOf(old));
        // Nothing is worn: the standard of this machine if there is one, else the built-in default
        let user = std::path::Path::new("/home/x/.config/aiseed-office/書式/標準.toml");
        let t = write_target(dir, None, None, Some(user));
        assert_eq!(t.origin, Origin::CopyOf(user.to_path_buf()));
        let t = write_target(dir, None, None, None);
        assert_eq!(t.origin, Origin::CopyOfBuiltIn);
        assert_eq!(t.at, here);
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("theme-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Make a copy and edit it. The original does not change, and the copy is complete
    #[test]
    fn rewrite_copies_then_edits_and_leaves_the_original() {
        let tmp = scratch("rewrite");
        let config = tmp.join("設定");
        let handout_dir = config.join("書式");
        let doc_dir = tmp.join("綴り");
        std::fs::create_dir_all(&handout_dir).unwrap();
        std::fs::create_dir_all(&doc_dir).unwrap();
        let handout = handout_dir.join("社内標準.toml");
        let original = "# handed out\n[スタイル.本文]\n大きさ = 10.5\n";
        std::fs::write(&handout, original).unwrap();
        let t = write_target(&doc_dir, Some("社内標準"), Some(&handout), None);
        let def = StyleDef { name: "本文".into(), size_pt: Some(12.0), ..Default::default() };
        rewrite(&t, &config, |src| put_style(src, &def)).unwrap();
        assert_eq!(std::fs::read_to_string(&handout).unwrap(), original, "the handed-out file changed");
        assert_eq!(t.at, doc_dir.join("書式").join("社内標準.toml"));
        let th = read_theme(&t.at).expect("the copy does not read");
        assert_eq!(th.style("本文").unwrap().size_pt, Some(12.0));
        assert!(th.style("見出し1").is_some(), "the copy lacks the built-in styles: it is not complete");
        // The second time the copy is written in place
        let t2 = write_target(&doc_dir, Some("社内標準"), Some(&t.at), None);
        assert_eq!(t2.origin, Origin::InPlace);
        let def2 = StyleDef { name: "本文".into(), size_pt: Some(13.0), ..Default::default() };
        rewrite(&t2, &config, |src| put_style(src, &def2)).unwrap();
        assert_eq!(read_theme(&t.at).unwrap().style("本文").unwrap().size_pt, Some(13.0));
        // A copy of the built-in default reads too
        let t3 = write_target(&doc_dir, None, None, None);
        rewrite(&t3, &config, |src| put_style(src, &def)).unwrap();
        let th3 = read_theme(&t3.at).expect("the copy of the default does not read");
        assert_eq!(th3.style("本文").unwrap().size_pt, Some(12.0));
        assert!(th3.style("見出し1").is_some(), "the default styles are not in the copy");
        // Nothing is written over a file that exists and could not be read
        let broken_dir = tmp.join("壊れ");
        std::fs::create_dir_all(broken_dir.join("書式")).unwrap();
        std::fs::write(broken_dir.join("書式/標準.toml"), "[知らない節]\n").unwrap();
        let t4 = write_target(&broken_dir, None, None, None);
        assert!(rewrite(&t4, &config, |s| s.to_string()).is_err());
        assert_eq!(std::fs::read_to_string(broken_dir.join("書式/標準.toml")).unwrap(), "[知らない節]\n");
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// The lookup of a folder: a named format, the standard, and every old form
    #[test]
    fn a_folder_finds_its_formats_by_name_and_the_old_forms() {
        let tmp = scratch("find");
        let d = tmp.join("a");
        std::fs::create_dir_all(d.join("書式")).unwrap();
        let touch = |p: std::path::PathBuf| std::fs::write(p, "[文書]\n大きさ = 11\n").unwrap();
        // Two formats in one folder, each found by its own name
        touch(d.join("書式/通知文.toml"));
        touch(d.join("書式/報告書.toml"));
        assert_eq!(find_in_folder(&d, Some("通知文"), None), Some(d.join("書式/通知文.toml")));
        assert_eq!(find_in_folder(&d, Some("報告書"), None), Some(d.join("書式/報告書.toml")));
        assert_eq!(find_in_folder(&d, Some("無い"), None), None);
        // Without a name: 書式/標準.toml, else the old テンプレート.toml
        assert_eq!(find_in_folder(&d, None, None), None);
        touch(d.join("テンプレート.toml"));
        assert_eq!(find_in_folder(&d, None, None), Some(d.join("テンプレート.toml")));
        touch(d.join("書式/標準.toml"));
        assert_eq!(find_in_folder(&d, None, None), Some(d.join("書式/標準.toml")));
        // The old form beside the document, by name; the new place wins
        touch(d.join("旧.toml"));
        assert_eq!(find_in_folder(&d, Some("旧"), None), Some(d.join("旧.toml")));
        touch(d.join("書式/旧.toml"));
        assert_eq!(find_in_folder(&d, Some("旧"), None), Some(d.join("書式/旧.toml")));
        // Purpose variants
        touch(d.join("テンプレート-印刷.toml"));
        assert_eq!(find_in_folder(&d, None, Some("印刷")), Some(d.join("テンプレート-印刷.toml")));
        touch(d.join("書式/通知文-web.toml"));
        assert_eq!(find_in_folder(&d, Some("通知文"), Some("web")), Some(d.join("書式/通知文-web.toml")));
        // Another folder does not see this folder's formats
        let other = tmp.join("b");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(find_in_folder(&other, Some("通知文"), None), None);
        assert_eq!(find_in_folder(&other, None, None), None);
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Same look means the same thing once both are read and written complete: a copy made by
    /// `put_copy` equals its partial source, a changed size does not
    #[test]
    fn same_look_compares_what_the_formats_say_and_a_copy_can_be_renamed() {
        let tmp = scratch("samelook");
        let c = tmp.join("設定");
        std::fs::create_dir_all(&c).unwrap();
        let a = tmp.join("a");
        let b = tmp.join("b");
        std::fs::create_dir_all(a.join("書式")).unwrap();
        std::fs::create_dir_all(b.join("書式")).unwrap();
        std::fs::write(a.join("書式/通知文.toml"), "[スタイル.見出し1]\n大きさ = 26\n").unwrap();
        // The copy put into b is written complete: not byte-equal, but the same look
        put_copy(&b, "通知文", &c, Some(&a)).unwrap();
        let (fa, fb) = (a.join("書式/通知文.toml"), b.join("書式/通知文.toml"));
        assert_ne!(std::fs::read_to_string(&fa).unwrap(), std::fs::read_to_string(&fb).unwrap());
        assert!(same_look(&fa, &fb, &c));
        // A comment and the order do not matter either
        std::fs::write(&fb, format!("# a note\n{}", std::fs::read_to_string(&fb).unwrap())).unwrap();
        assert!(same_look(&fa, &fb, &c));
        // A different size does
        std::fs::write(&fb, "[スタイル.見出し1]\n大きさ = 30\n").unwrap();
        assert!(!same_look(&fa, &fb, &c));
        // A broken file is different
        std::fs::write(&fb, "[ない節]\n").unwrap();
        assert!(!same_look(&fa, &fb, &c));
        // The copy under another name takes the first free `-2`, `-3`
        assert_eq!(free_name(&b, "通知文"), "通知文-2");
        let made = put_copy_as(&b, &free_name(&b, "通知文"), &fa, &c).unwrap();
        assert_eq!(made, vec![b.join("書式/通知文-2.toml")]);
        assert_eq!(free_name(&b, "通知文"), "通知文-3");
        assert!(same_look(&fa, &b.join("書式/通知文-2.toml"), &c));
        // What lies under the old name is untouched
        assert!(std::fs::read_to_string(&fb).unwrap().contains("[ない節]"));
        // Nothing is overwritten
        assert!(put_copy_as(&b, "通知文-2", &fa, &c).is_err());
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// The shared formats and the standard of the machine, new and old places
    #[test]
    fn the_config_folder_has_shared_formats_and_the_standard() {
        let tmp = scratch("shared");
        let c = tmp.join("設定");
        std::fs::create_dir_all(c.join("書式")).unwrap();
        std::fs::create_dir_all(c.join("templates")).unwrap();
        assert_eq!(find_shared(&c, "配布", None), None);
        std::fs::write(c.join("templates/配布.toml"), "[文書]\n大きさ = 12\n").unwrap();
        assert_eq!(find_shared(&c, "配布", None), Some(c.join("templates/配布.toml")), "the old place is not read");
        std::fs::write(c.join("書式/配布.toml"), "[文書]\n大きさ = 13\n").unwrap();
        assert_eq!(find_shared(&c, "配布", None), Some(c.join("書式/配布.toml")));
        assert_eq!(find_standard(&c), None);
        std::fs::write(c.join("テンプレート.toml"), "[文書]\n大きさ = 14\n").unwrap();
        assert_eq!(find_standard(&c), Some(c.join("テンプレート.toml")));
        assert_eq!(user_theme(&c).size_pt, Some(14.0));
        std::fs::write(c.join("書式/標準.toml"), "[文書]\n大きさ = 15\n").unwrap();
        assert_eq!(find_standard(&c), Some(c.join("書式/標準.toml")));
        assert_eq!(user_theme(&c).size_pt, Some(15.0));
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// A copy from the shared folder is complete and does not follow the shared file afterwards
    #[test]
    fn put_copy_writes_a_complete_independent_copy() {
        let tmp = scratch("copy");
        let c = tmp.join("設定");
        let d = tmp.join("綴り");
        std::fs::create_dir_all(c.join("書式")).unwrap();
        std::fs::create_dir_all(&d).unwrap();
        // The shared format says only the size of the body; the machine standard says the paper
        std::fs::write(c.join("書式/通知文.toml"), "[スタイル.本文]\n大きさ = 12\n").unwrap();
        std::fs::write(c.join("書式/通知文-印刷.toml"), "[スタイル.本文]\n大きさ = 9\n").unwrap();
        std::fs::write(c.join("書式/標準.toml"), "[ページ]\n用紙 = \"B5\"\n余白 = 15\n").unwrap();
        let made = put_copy(&d, "通知文", &c, None).unwrap();
        assert_eq!(made, vec![d.join("書式/通知文.toml"), d.join("書式/通知文-印刷.toml")]);
        let th = read_theme(&d.join("書式/通知文.toml")).unwrap();
        assert_eq!(th.style("本文").unwrap().size_pt, Some(12.0));
        assert!(th.page.is_some(), "the machine standard is not in the copy: it is not complete");
        assert!(th.style("見出し1").is_some(), "the built-in styles are not in the copy");
        // Change the shared file and the machine standard: the copy does not follow
        std::fs::write(c.join("書式/通知文.toml"), "[スタイル.本文]\n大きさ = 20\n").unwrap();
        std::fs::write(c.join("書式/標準.toml"), "[ページ]\n用紙 = \"A3\"\n").unwrap();
        let again = read_theme(&d.join("書式/通知文.toml")).unwrap();
        assert_eq!(again, th);
        // Putting it again writes nothing (the folder has the format)
        assert!(put_copy(&d, "通知文", &c, None).unwrap().is_empty());
        // A name nobody has: nothing is made
        assert!(put_copy(&d, "無い", &c, None).unwrap().is_empty());
        // Save As into another folder takes the format of the folder the document came from
        let e = tmp.join("別");
        std::fs::create_dir_all(&e).unwrap();
        let made = put_copy(&e, "通知文", &tmp.join("空"), Some(&d)).unwrap();
        assert_eq!(made.len(), 2);
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// 蒸留した結果を書いて開き直す。**docx → adoc + toml → 同じ見た目**
    #[test]
    fn a_distilled_docx_reopens_from_adoc_and_toml() {
        use crate::doc::{Paragraph, Run};
        let mut doc = Document::default();
        let big = Run { text: "題".into(), size_pt: Some(20.0), font: None, fmt: Default::default() };
        let plain = Run { text: "本文の字。".into(), size_pt: Some(10.5), font: None, fmt: Default::default() };
        doc.blocks.push(Block::Para(Paragraph { runs: vec![big], ..Default::default() }));
        for _ in 0..3 {
            doc.blocks.push(Block::Para(Paragraph { runs: vec![plain.clone()], ..Default::default() }));
        }
        let (mut meaning, th, rep) = crate::distill::distill(&doc);
        // 本文は文書の既定(`[文書]` の大きさ)になり、題だけがスタイルになる
        assert_eq!(rep.styles, 1);
        meaning.template = Some("報告書".into());
        let tmp = std::env::temp_dir().join(format!("theme-distill-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::create_dir_all(tmp.join("書式")).unwrap();
        std::fs::write(tmp.join("書式/報告書.toml"), write(&th)).unwrap();
        std::fs::write(tmp.join("報告書.adoc"), crate::adoc::write(&meaning)).unwrap();
        // 開き直す
        let text = std::fs::read_to_string(tmp.join("報告書.adoc")).unwrap();
        let (again, _) = crate::adoc::parse_full(&text).expect("本文が読めない");
        assert_eq!(again.template.as_deref(), Some("報告書"));
        let th2 = read_theme(&tmp.join("書式/報告書.toml")).expect("テンプレートが読めない");
        let shown = compose(&again, &th2);
        let sizes: Vec<Option<f32>> =
            shown.paragraphs().map(|p| p.runs.first().and_then(|r| r.size_pt)).collect();
        assert_eq!(sizes[0], Some(20.0), "題の大きさが戻らない");
        assert_eq!(sizes[1], None, "本文に大きさが焼き付いた");
        assert_eq!(th2.size_pt, Some(10.5), "本文の大きさが戻らない");
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Style names renamed on 2026-12-18 (塊 -> ブロック): a format that still uses an old name
    /// gives the same look to the new name, and a paragraph that still carries an old name is
    /// found by the new one.
    #[test]
    fn old_block_style_names_are_still_read() {
        let th = parse("[スタイル.コードの塊]\n背景色 = \"112233\"\n\n[スタイル.塊の題]\n太字 = true\n").expect("parse");
        let code = th.style("コードブロック").expect("the new name finds the old section");
        assert_eq!(code.name, "コードブロック");
        assert_eq!(code.shade.as_deref(), Some("112233"));
        assert!(th.style("コードの塊").is_some(), "an old name still finds it");
        assert!(th.style("ブロックの題").is_some());
        for (old, new) in crate::doc::OLD_STYLE_NAMES {
            assert_eq!(crate::doc::canonical_style_name(old), *new);
            assert_eq!(crate::doc::canonical_style_name(new), *new);
        }
        // The default format writes the new names only
        assert!(default_theme().styles.iter().all(|s| !s.name.contains('塊')));
    }
}

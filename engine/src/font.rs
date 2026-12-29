//! フォント — **文書が名前で指定し、機械にある実体を探して結び付ける。**
//!
//! office のフォントはアプリの好みではなく**文書の設定**である。
//! docx なら `w:rFonts`、xlsx なら `<font><name>` に名前が入っている。
//! だからここがやるのは2つだけ:
//!
//!   1. この機械にどんなフォントがあるか数える([`list`]) — リボンの一覧になる
//!   2. 名前から実体を引く([`resolve`]) — 文書が指定した書体を出す
//!
//! **同梱はしない。** 実行ファイルに埋め込むと、それはフォントを配ることになる。
//!
//! 文書が指定した書体がこの機械に無いときは [`fallback`] に落ちるが、
//! **落ちたことは黙らない**(別の書体で出したなら、そう言う必要がある)。
//!
//! 「アプリの好みで優先順を決める」形にしていた時期があるが、それは誤り。
//! office のフォントは利用者が選び、文書が覚えているもの。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// 使えるフォント1つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    /// 書体の名前。文書に書かれるのはこれ(日本語名があればそちら)
    pub name: String,
    /// 英語(ASCII)の書体名。**画面の絞り込みで日本語名と両方引くための副名。**
    /// [`name`] が既に ASCII のときは同じ字。ASCII 名が無い書体では [`name`] と同じ
    pub ascii: String,
    pub path: PathBuf,
    /// ttc(まとめ)の中の何番目か
    pub index: u32,
    /// 日本語の字を持っているか
    pub japanese: bool,
    /// 漢字を持っているか(中国語もこれで見ます)
    pub han: bool,
    /// ハングルを持っているか
    pub hangul: bool,
    /// キリル文字を持っているか
    pub cyrillic: bool,
    /// ラテン文字を、記号つきまで持っているか(ä é などが要る言語のため)
    pub latin: bool,
    /// ベトナム語の字を持っているか。ラテン文字ですが、記号が二重に付く
    /// 字(ế など)は持っていない書体が多いので別に見ます
    pub vietnamese: bool,
    /// 太字・斜体でない、素の書体か
    pub regular: bool,
    /// Bold face of its family (OS/2 or head says so)
    pub bold: bool,
    /// Italic (or oblique) face of its family
    pub italic: bool,
    /// Typographic family name (name id 16), or the ASCII name when the font
    /// has none. Faces of one family share it even when their own names
    /// differ ("High Tower Text" and "High Tower Text Bold")
    pub group: String,
    /// **How heavy the face is** (OS/2 `usWeightClass`: 300 light, 400
    /// regular, 600 semibold, 700 bold).
    ///
    /// The screen asks the window system for a family and a weight, not for
    /// a face. Word's cloud fonts give every face of a family the same
    /// typographic family name, so "Avenir Next LT Pro Light" and
    /// "Avenir Next LT Pro Demi" are both drawn from the family "Avenir
    /// Next LT Pro" and only the weight tells them apart. Asking by the
    /// face's own name found no family at all and the screen fell back,
    /// drawing a 48pt Light title in a heavy face (2026-09-21).
    pub weight: u16,
}

impl Family {
    /// この書体でその言語の字が組めるか。
    pub fn covers(&self, s: Script) -> bool {
        match s {
            Script::Japanese => self.japanese,
            Script::Korean => self.hangul,
            // **簡体と繁体は字の有無では分けられません。** Noto の SC は
            // 繁体の字も持っていますし、その逆もあります。どちらを使うかは
            // 下の名前の一覧で決めて、ここは漢字が組めるかだけを見ます
            Script::SimplifiedChinese | Script::TraditionalChinese => self.han,
            Script::Cyrillic => self.cyrillic,
            Script::Vietnamese => self.vietnamese,
            Script::Latin => self.latin,
        }
    }
}

/// 標準の書体を選ぶときの、言語のまとまり。
///
/// **標準の書体は OS と言語で変わります**(2026-08-26 発注者)。同じ
/// 「何も指定していない文書」でも、日本語の人には日本語の書体を、韓国語の
/// 人にはハングルの書体を出さないと豆腐になります。OS でも変わるのは、
/// その OS の人が見慣れた書体が違うからです(Windows は游ゴシック、
/// Mac はヒラギノ、Linux は Noto)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Japanese,
    Korean,
    SimplifiedChinese,
    TraditionalChinese,
    Cyrillic,
    Vietnamese,
    Latin,
}

/// True when Word draws this character with the `w:eastAsia` face rather
/// than the `w:ascii` / `w:hAnsi` one (ECMA-376 17.3.2.26, the ranges Word
/// uses, as MS-OI29500 Part 1 17.3.2.26 sets them out).
///
/// `hint` is `w:rFonts w:hint="eastAsia"`. Without it only the blocks that
/// are East Asian by themselves take that face; with it the ambiguous
/// blocks (punctuation, arrows, symbols) take it too.
///
/// "Not ASCII" was the test before 2026-09-21. That sent EN DASH (U+2013)
/// to the East Asian face, and Word's ATS resume templates, whose Normal
/// style names `w:eastAsia="Arial"`, drew the date range in Calibri while
/// we drew it in Arial. General Punctuation is a High ANSI block unless
/// the hint says otherwise.
///
/// The exceptions the table ties to the run's language (Chinese Traditional
/// or Simplified) are left out, because the run's language does not reach
/// here.
pub fn east_asian_slot(c: char, hint: bool) -> bool {
    let u = c as u32;
    // Blocks that take the East Asian face whatever the hint says
    let always = matches!(u,
        0x1100..=0x11ff      // Hangul Jamo
        | 0x2f00..=0x2fdf    // Kangxi Radicals
        | 0x2ff0..=0x2fff    // Ideographic Description Characters
        | 0x3000..=0x303f    // CJK Symbols and Punctuation
        | 0x3040..=0x309f    // Hiragana
        | 0x30a0..=0x30ff    // Katakana
        | 0x3100..=0x312f    // Bopomofo
        | 0x3130..=0x318f    // Hangul Compatibility Jamo
        | 0x3190..=0x319f    // Kanbun
        | 0x3200..=0x32ff    // Enclosed CJK Letters and Months
        | 0x3300..=0x33ff    // CJK Compatibility
        | 0x3400..=0x4dbf    // CJK Unified Ideographs Extension A
        | 0x4e00..=0x9faf    // CJK Unified Ideographs
        | 0xa000..=0xa48f    // Yi Syllables
        | 0xa490..=0xa4cf    // Yi Radicals
        | 0xac00..=0xd7af    // Hangul Syllables
        | 0xf900..=0xfaff    // CJK Compatibility Ideographs
        | 0xfe30..=0xfe4f    // CJK Compatibility Forms
        | 0xfe50..=0xfe6f    // Small Form Variants
        | 0xff00..=0xffef    // Halfwidth and Fullwidth Forms
    );
    if always {
        return true;
    }
    if !hint {
        return false;
    }
    // Blocks that take the East Asian face only under `w:hint="eastAsia"`
    matches!(u,
        0x02b0..=0x02ff      // Spacing Modifier Letters
        | 0x0300..=0x036f    // Combining Diacritical Marks
        | 0x0370..=0x03cf    // Greek
        | 0x0400..=0x04ff    // Cyrillic
        | 0x2000..=0x206f    // General Punctuation
        | 0x2070..=0x209f    // Superscripts and Subscripts
        | 0x20a0..=0x20cf    // Currency Symbols
        | 0x20d0..=0x20ff    // Combining Diacritical Marks for Symbols
        | 0x2100..=0x214f    // Letter-like Symbols
        | 0x2150..=0x218f    // Number Forms
        | 0x2190..=0x21ff    // Arrows
        | 0x2200..=0x22ff    // Mathematical Operators
        | 0x2300..=0x23ff    // Miscellaneous Technical
        | 0x2400..=0x243f    // Control Pictures
        | 0x2440..=0x245f    // Optical Character Recognition
        | 0x2460..=0x24ff    // Enclosed Alphanumerics
        | 0x2500..=0x257f    // Box Drawing
        | 0x2580..=0x259f    // Block Elements
        | 0x25a0..=0x25ff    // Geometric Shapes
        | 0x2600..=0x26ff    // Miscellaneous Symbols
        | 0x2700..=0x27bf    // Dingbats
        | 0x2e80..=0x2eff    // CJK Radicals Supplement
        | 0xe000..=0xf8ff    // Private Use Area
        | 0xfb00..=0xfb1c    // Alphabetic Presentation Forms, first part
    ) || matches!(u,
        // Latin-1 Supplement, the characters the table names one by one
        0xa1 | 0xa4 | 0xa7 | 0xa8 | 0xaa | 0xad | 0xaf
        | 0xb0..=0xb4 | 0xb6..=0xba | 0xbc..=0xbf | 0xd7 | 0xf7
    )
}

/// True when any character of the text takes the `w:eastAsia` face.
/// A run carries one face in this model, so the East Asian one wins as
/// soon as one character asks for it.
pub fn east_asian_text(text: &str, hint: bool) -> bool {
    text.chars().any(|c| east_asian_slot(c, hint))
}

/// Cuts a text into pieces that each take one face slot, as (piece, true
/// for the `w:eastAsia` face). A space sticks to the piece before it, so
/// that a word keeps its trailing space (ECMA-376 17.3.2.26). The reader
/// (`split_by_face`) and the layout (`resolve_run_fonts`) share this rule.
pub fn split_by_slot(text: &str, hint: bool) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for c in text.chars() {
        let wa = east_asian_slot(c, hint);
        match out.last_mut() {
            Some((s, w)) if *w == wa || c == ' ' => s.push(c),
            _ => out.push((c.to_string(), wa)),
        }
    }
    out
}

/// The script LibreOffice gives a character of an odt: `Some(true)` East Asian, `Some(false)`
/// Western (the complex scripts too), `None` weak, which goes with the text around it. By Unicode
/// blocks as its break iterator has them, checked character by character with LibreOffice 26.8.3
/// (2026-12-25): a tab and a line break are Western, a space, quotation marks, dashes, arrows and
/// shapes are weak. The marks of a page number and of the number of pages are Western like the
/// digits that stand for them
pub fn odf_script(c: char) -> Option<bool> {
    let u = c as u32;
    match u {
        1 | 2 | 0x20 | 0xa0 | 0x2c7 | 0x2ca | 0x2cb | 0x2d9 => None,
        0x0000..=0x02ff | 0x0370..=0x10ff => Some(false),
        // (combining marks)
        0x0300..=0x036f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff => None,
        0x1100..=0x11ff => Some(true),
        0x1200..=0x1fff => Some(false),
        // (the Kelvin, Ohm and Angstrom signs are letters)
        0x2126 | 0x212a | 0x212b => Some(false),
        0x2000..=0x2bff | 0x2e00..=0x2e7f => None,
        0x2c00..=0x2dff => Some(false),
        0x2e80..=0xa4cf | 0xa960..=0xa97f | 0xac00..=0xd7ff => Some(true),
        0xa4d0..=0xabff | 0xfb00..=0xfdff | 0xfe70..=0xfefe => Some(false),
        0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xffef => Some(true),
        // ([`crate::PAGE_MARK`] and [`crate::PAGES_MARK`])
        0xe000 | 0xe001 => Some(false),
        0x1b000..=0x1b16f | 0x20000..=0x3ffff => Some(true),
        0x10000..=0x1cfff | 0x1e000..=0x1efff => Some(false),
        _ => None,
    }
}

/// Cuts the texts of the runs of one paragraph of an odt into pieces of one script each, as
/// (piece, true for East Asian). A weak character goes with the one before it, those at the start
/// of the paragraph with the first that is not weak, and with none the text is East Asian. The
/// flag of a run is `style:script-type="asian"`: its weak characters are East Asian
pub fn odf_pieces(runs: &[(&str, bool)]) -> Vec<Vec<(String, bool)>> {
    let script = |c: char, hint: bool| odf_script(c).or(hint.then_some(true));
    let mut now = runs.iter().flat_map(|(t, h)| t.chars().map(|c| script(c, *h))).find_map(|s| s).unwrap_or(true);
    runs.iter()
        .map(|(t, hint)| {
            let mut out: Vec<(String, bool)> = Vec::new();
            for c in t.chars() {
                now = script(c, *hint).unwrap_or(now);
                match out.last_mut() {
                    Some((s, a)) if *a == now => s.push(c),
                    _ => out.push((c.to_string(), now)),
                }
            }
            out
        })
        .collect()
}

/// 画面の言語の札から、書体を選ぶときのまとまりを決めます。
/// 知らない札はラテン文字として扱います。
pub fn script_of(lang: &str) -> Script {
    match lang.split('-').next().unwrap_or(lang) {
        "ja" => Script::Japanese,
        "ko" => Script::Korean,
        "zh" => {
            // zh-tw と zh-hk は繁体、ただの zh は簡体
            if lang.eq_ignore_ascii_case("zh-tw") || lang.eq_ignore_ascii_case("zh-hk") {
                Script::TraditionalChinese
            } else {
                Script::SimplifiedChinese
            }
        }
        "ru" | "uk" | "bg" | "sr" => Script::Cyrillic,
        "vi" => Script::Vietnamese,
        _ => Script::Latin,
    }
}

/// 探す場所。
///
/// **Linux では置き場を決め打ちにしません**(2026-08-28 発注者「書体の
/// 置き場が決め打ちというのはおかしい」)。どこに書体があるかを決めるのは
/// fontconfig で、それは配布版や利用者の設定で変わります。この機械でも
/// `/usr/share/texmf/…` の下に 4 か所あり、決め打ちでは拾えていませんでした。
///
/// 順に、fontconfig の設定 → OS ごとの既定 → 利用者の置き場 →
/// `OFFICE_FONT_DIR` を見ます。同じ所は後で1回に畳みます。
fn dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fontconfig_dirs();
    // OS ごとの既定。**fontconfig の無い機種のための物**です。
    // /system/fonts は Android(Noto CJK が標準で居る)。iOS は mac と同じ
    // /System/Library/Fonts。スマホは wheel(PEP 730/738)で Python から
    // エンジンを使う道があるので、探索先に最初から入れておく(2026-08-13)
    v.extend(
        ["/usr/share/fonts", "/usr/local/share/fonts",
         "/Library/Fonts", "/System/Library/Fonts", "/system/fonts",
         "C:\\Windows\\Fonts"]
            .iter()
            .map(PathBuf::from),
    );
    if let Ok(h) = std::env::var("HOME") {
        v.push(PathBuf::from(&h).join(".fonts"));
        v.push(PathBuf::from(&h).join(".local/share/fonts"));
        v.push(PathBuf::from(&h).join("Library/Fonts"));
        // Fonts Office downloaded on demand (Source Sans Pro, Aptos, ...).
        // Word's own templates use them, and Word embeds them in its PDFs
        // (2026-09-19)
        v.push(PathBuf::from(&h).join("Library/Group Containers/UBF8T346G9.Office/FontCache/4/CloudFonts"));
    }
    // XDG の置き場(`XDG_DATA_DIRS` は `:` 区切り)
    for base in xdg_data_dirs() {
        v.push(base.join("fonts"));
    }
    if let Ok(d) = std::env::var("OFFICE_FONT_DIR") {
        v.push(PathBuf::from(d));
    }
    // **Mac の Office が同梱する書体**(2026-09-09)。Word・Excel のアプリの中に
    // Century など 280 本があり、Word はこれで組む。同じ書体で測れば置き替えの
    // 幅の違いが消える(ＭＳ 明朝・ゴシックはこの中にも無い — それは梅で代える)
    for app in ["Microsoft Word", "Microsoft Excel", "Microsoft PowerPoint"] {
        v.push(PathBuf::from(format!("/Applications/{app}.app/Contents/Resources/DFonts")));
        v.push(PathBuf::from(format!("/Applications/{app}.app/Contents/Resources/Fonts")));
    }
    // **同じ所を2度走査しない。** 走査は再帰なので、重なると目に見えて遅くなります
    let mut looked = std::collections::HashSet::new();
    v.retain(|p| looked.insert(p.clone()));
    v
}

/// `XDG_DATA_HOME` と `XDG_DATA_DIRS`(既定は `~/.local/share` と
/// `/usr/local/share:/usr/share`)
fn xdg_data_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    match std::env::var("XDG_DATA_HOME") {
        Ok(d) if !d.is_empty() => v.push(PathBuf::from(d)),
        _ => {
            if let Ok(h) = std::env::var("HOME") {
                v.push(PathBuf::from(h).join(".local/share"));
            }
        }
    }
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    v.extend(dirs.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    v
}

/// **fontconfig の設定に書いてある置き場。**
///
/// `<dir>` の行だけを見ます。XML の解釈はしません — 置き場を知りたい
/// だけなので、`<dir…>…</dir>` を拾えば足ります。`prefix="xdg"` は
/// `XDG_DATA_HOME` からの相対、頭の `~` は `HOME` です。
///
/// 設定が無い機械(mac・Windows・Android)では空を返し、下の既定に任せます。
fn fontconfig_dirs() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = vec![PathBuf::from("/etc/fonts/fonts.conf")];
    // conf.d の断片。配布版が texlive などの置き場をここで足します
    if let Ok(rd) = std::fs::read_dir("/etc/fonts/conf.d") {
        let mut candidates_dir: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "conf"))
            .collect();
        candidates_dir.sort();
        files.extend(candidates_dir);
    }
    if let Ok(h) = std::env::var("HOME") {
        let cfg = std::env::var("XDG_CONFIG_HOME")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&h).join(".config"));
        files.push(cfg.join("fontconfig/fonts.conf"));
        files.push(PathBuf::from(&h).join(".fonts.conf"));
    }

    let mut out = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        for (attr, body) in dir_tags(&text) {
            let body = body.trim();
            if body.is_empty() {
                continue;
            }
            let p = if attr.contains(r#"prefix="xdg""#) {
                let Some(base) = xdg_data_dirs().into_iter().next() else { continue };
                base.join(body)
            } else if let Some(rest) = body.strip_prefix("~/") {
                let Ok(h) = std::env::var("HOME") else { continue };
                PathBuf::from(h).join(rest)
            } else {
                PathBuf::from(body)
            };
            out.push(p);
        }
    }
    out
}

/// `<dir …>…</dir>` を (属性, 中身) で拾う
fn dir_tags(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("<dir") {
        rest = &rest[i + 4..];
        // `<dirs>` のような別の名前は飛ばす
        if !rest.starts_with(|c: char| c == '>' || c.is_whitespace()) {
            continue;
        }
        let Some(j) = rest.find('>') else { break };
        let attr = &rest[..j];
        rest = &rest[j + 1..];
        let Some(k) = rest.find("</dir>") else { break };
        out.push((attr, &rest[..k]));
        rest = &rest[k + 6..];
    }
    out
}

/// この機械にあるフォント。**リボンのフォント一覧はこれ。**
///
/// 名前はファイル名ではなく、フォント自身が持っている書体名から取る
/// (`ipaexg.ttf` ではなく「IPAexゴシック」と出す)。
pub fn list() -> &'static [Family] {
    static CACHE: OnceLock<Vec<Family>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut out = all().to_vec();
        out.dedup_by(|a, b| a.name == b.name);
        out
    })
}

/// Every face found on this machine, the bold and italic ones included.
/// [`list`] keeps only the first face of each family name, so the screen
/// cannot find a bold face through it (2026-09-20).
pub fn all() -> &'static [Family] {
    static CACHE: OnceLock<Vec<Family>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut out: Vec<Family> = Vec::new();
        for d in dirs() {
            if may_block(&d) {
                out.extend(scan_guarded(&d, GUARDED_SCAN_LIMIT));
            } else {
                scan(&d, &mut out, 0);
            }
        }
        // Drop faces whose name starts with `.`. They are macOS's internal
        // fonts (`.Hiragino Kaku Gothic Interface` and so on), hidden from
        // font pickers. When one was chosen, its name went into the xlsx's
        // default font and Excel could not find it (2026-09-08)
        out.retain(|f| !f.name.starts_with('.'));
        // Within one family name, the regular face comes first. Taking the
        // first one in plain name order returned the Bold face when
        // "BIZ UDPゴシック" was asked for
        out.sort_by(|a, b| a.name.cmp(&b.name).then(b.regular.cmp(&a.regular)));
        out.dedup_by(|a, b| {
            a.name == b.name && a.path == b.path && a.index == b.index
        });
        out
    })
}

/// Every face of one family, by the family's name. The regular face comes
/// first, then the bold, italic and bold italic ones. The screen registers
/// all of them so it can draw a bold run bold (2026-09-20); one face per
/// family left bold text looking regular while the PDF was right.
pub fn faces(name: &str) -> Vec<&'static Family> {
    let Some(head) = resolve(name) else { return Vec::new() };
    let mut out: Vec<&'static Family> = all()
        .iter()
        .filter(|f| f.name == head.name || f.group == head.group)
        .collect();
    // The regular face first, so a caller that registers them in order
    // gives the screen the plain face to fall back on
    out.sort_by_key(|f| (!f.regular, f.italic, f.bold));
    // The same face often sits in several directories (arialbd.ttf three
    // times here). One copy of each weight and style is enough
    let mut seen = Vec::new();
    out.retain(|f| {
        let key = (f.name.clone(), f.bold, f.italic, f.regular);
        if seen.contains(&key) {
            return false;
        }
        seen.push(key);
        true
    });
    out
}

/// How long a folder that may block gets to answer (2026-09-30).
const GUARDED_SCAN_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Folders whose reading can wait forever. On macOS, reading another app's
/// Group Container can raise a privacy prompt ("... would like to access
/// data from other apps"). Until someone answers it, `opendir` and `open`
/// block, and the first font scan hung every test, the app and the Python
/// engine (2026-09-30).
fn may_block(dir: &Path) -> bool {
    dir.components().any(|c| c.as_os_str() == "Group Containers")
}

/// Folders that did not answer in time. They are skipped for the rest of
/// the process, so a later scan does not wait on them again.
static SKIPPED_DIRS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Scans `dir` on a separate thread and gives up after `limit`. When the
/// folder does not answer in time, it returns nothing and remembers the
/// folder in [`SKIPPED_DIRS`]. The blocked thread is left behind; it ends
/// on its own if the prompt is ever answered.
fn scan_guarded(dir: &Path, limit: std::time::Duration) -> Vec<Family> {
    if SKIPPED_DIRS.lock().is_ok_and(|s| s.iter().any(|p| p == dir)) {
        return Vec::new();
    }
    let owned = dir.to_path_buf();
    let found = run_with_timeout(limit, move || {
        let mut out = Vec::new();
        scan(&owned, &mut out, 0);
        out
    });
    match found {
        Some(v) => v,
        None => {
            if let Ok(mut s) = SKIPPED_DIRS.lock() {
                s.push(dir.to_path_buf());
            }
            Vec::new()
        }
    }
}

/// Runs `f` on a separate thread and waits at most `limit` for its result.
/// `None` when it did not finish in time (or panicked); the thread is then
/// detached and keeps running.
fn run_with_timeout<T: Send + 'static>(
    limit: std::time::Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("font-scan".into())
        .spawn(move || {
            let _ = tx.send(f());
        });
    if spawned.is_err() {
        return None;
    }
    rx.recv_timeout(limit).ok()
}

fn scan(dir: &Path, out: &mut Vec<Family>, depth: usize) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            scan(&p, out, depth + 1);
            continue;
        }
        let ext = p.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase());
        if !matches!(ext.as_deref(), Some("ttf") | Some("otf") | Some("ttc")) {
            continue;
        }
        let Ok(data) = std::fs::read(&p) else { continue };
        let n = ttf_parser::fonts_in_collection(&data).unwrap_or(1);
        for i in 0..n {
            if let Some(f) = read_family(&data, i, &p) {
                out.push(f);
            }
        }
    }
}

/// フォント自身が名乗っている書体名を読む。
fn read_family(data: &[u8], index: u32, path: &Path) -> Option<Family> {
    let face = ttf_parser::Face::parse(data, index).ok()?;
    // name_id 1 = 書体名。日本語名があればそちらを採る(画面に出すのは人が読む名前)
    let mut ascii: Option<String> = None;
    let mut local: Option<String> = None;
    // name_id 16 = typographic family. A bold face often names itself
    // "Foo Bold" in name_id 1 and "Foo" here, and that is the name macOS
    // groups the family by, so keep it to find a family's other faces
    let mut group: Option<String> = None;
    for n in face.names() {
        if n.name_id == 16 {
            if let Some(s) = n.to_string() {
                if !s.is_empty() {
                    group.get_or_insert(s);
                }
            }
            continue;
        }
        if n.name_id != 1 {
            continue;
        }
        let Some(s) = n.to_string() else { continue };
        if s.is_empty() {
            continue;
        }
        if s.is_ascii() {
            ascii.get_or_insert(s);
        } else {
            local.get_or_insert(s);
        }
    }
    // 画面に出すのは人が読む名前(日本語名があればそちら)。**英語名も捨てない** —
    // 絞り込みで「Yu Gothic」と打っても「游ゴシック」に当てるため、副名として持つ
    let name = local.clone().or_else(|| ascii.clone())?;
    let ascii_name = ascii.unwrap_or_else(|| name.clone());
    // どの言語の字を組めるか。**代表の1字が引ければ足りる**とみなします。
    // 全部の字を数えると走査が重くなりますし、この判定は「標準の書体を
    // 選ぶ」ためだけに使う物なので、それで足ります
    let han = face.glyph_index('日').is_some();
    let japanese = face.glyph_index('あ').is_some() && han;
    let hangul = face.glyph_index('한').is_some();
    let cyrillic = face.glyph_index('Ж').is_some();
    let latin = face.glyph_index('A').is_some() && face.glyph_index('é').is_some();
    let vietnamese = latin && face.glyph_index('ế').is_some();
    // **「標準」だけでは足りません。** BIZ UD ゴシックの Bold は
    // OS/2 の標準の旗も立てていて(2026-08-28 に実物で確認)、標準の顔と
    // 見分けが付きません。太字と斜体でないことも見ます
    let regular = face.is_regular() && !face.is_bold() && !face.is_italic();
    let bold = face.is_bold();
    let italic = face.is_italic();
    let group = group.unwrap_or_else(|| ascii_name.clone());
    let weight = face.weight().to_number();
    Some(Family {
        name,
        ascii: ascii_name,
        path: path.to_path_buf(),
        index,
        japanese,
        han,
        hangul,
        cyrillic,
        latin,
        vietnamese,
        regular,
        bold,
        italic,
        group,
        weight,
    })
}

/// 名前から実体を引く。**文書が指定した書体を出すための道。**
///
/// 完全一致で見つからなければ、大文字小文字と空白を無視して探す
/// (「MS ゴシック」「MSゴシック」の揺れを吸う)。
pub fn resolve(name: &str) -> Option<&'static Family> {
    let all = list();
    if let Some(f) = all.iter().find(|f| f.name == name || f.ascii == name) {
        return Some(f);
    }
    let key = norm(name);
    all.iter().find(|f| norm(&f.name) == key || norm(&f.ascii) == key)
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '　' && *c != '-' && *c != '_')
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// 書体の系統。**明朝の書類を黙ってゴシックにしない**ための区別です。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generic {
    /// 明朝・セリフ(縦横に太さの差があり、端に飾りがある)
    Serif,
    /// ゴシック・サンセリフ(太さが一定で、飾りが無い)
    SansSerif,
}

/// 書体の名前から系統を読む。どちらとも読めなければ `None`。
pub fn read_generic(name: &str) -> Option<Generic> {
    let lower = name.to_lowercase();
    // 名前に系統が書いてある物(明朝/ゴシック/serif/sans)を先に見ます
    if name.contains("明朝") || lower.contains("mincho") || lower.contains("serif") {
        // "sans serif" は "serif" を含むので、先にサンセリフを外します
        if !lower.contains("sans") {
            return Some(Generic::Serif);
        }
    }
    // A regular-script (kaisho) face is drawn in a Mincho face in its
    // place. Mac Excel draws HG正楷書体-PRO, which this machine lacks, in MS
    // Mincho: the name on MHLW's resume form (2026-09-29)
    if name.contains("楷書") {
        return Some(Generic::Serif);
    }
    if name.contains("ゴシック")
        || lower.contains("gothic")
        || lower.contains("sans")
        || name.contains("メイリオ")
        || lower.contains("meiryo")
        || name.contains("黑")
        || name.contains("黒")
        || name.contains("고딕")
    {
        return Some(Generic::SansSerif);
    }
    // 名前に書いていない物は、よく使われる書体を名指しで覚えます。
    // Windows の docx が名乗るのはたいていこの辺りです
    const SERIF_NAMES: &[&str] = &[
        "times new roman", "times", "georgia", "garamond", "book antiqua",
        "palatino", "cambria", "constantia", "songti", "宋体", "新細明體",
        "batang", "바탕",
    ];
    const SANS_NAMES: &[&str] = &[
        "arial", "helvetica", "calibri", "aptos", "segoe ui", "verdana",
        "tahoma", "candara", "corbel", "roboto", "gulim", "굴림",
    ];
    if SERIF_NAMES.iter().any(|n| lower.contains(n)) {
        return Some(Generic::Serif);
    }
    if SANS_NAMES.iter().any(|n| lower.contains(n)) {
        return Some(Generic::SansSerif);
    }
    None
}

/// **字送りが同じ書体の組**(2026-08-31)。
///
/// 系統(明朝/ゴシック)が合っていても、**1字の幅が違うと表が崩れます**。
/// ＭＳ 明朝は半角95字すべてが 0.500em の固定幅ですが、これまで当てて
/// いた IPAex明朝は proportional で、数字が 0.618em ありました。24% 太い
/// ので、桁の多い表では数が隣の欄へはみ出していました。
///
/// 左が原本の名前、右がこの機械で幅を測って選んだ相手です。前の3組は
/// 国税庁の PDF に埋め込まれていた本物と1字ずつ比べました。後の5組は
/// 元から「字送りを合わせる」目的で作られた書体です。
///
/// **測った組と、発注者が決めた組が混じっています。** 下の表の右端に
/// どちらかを書いてあります。測っていない組は、幅が合っている保証が
/// ありません — 本物が手に入ったら測って直します。
///
/// | 原本 | 相手 | 確かめ方 |
/// |---|---|---|
/// | ＭＳ 明朝 | IPA明朝 | 半角95字が完全一致 |
/// | ＭＳ ゴシック | IPAゴシック | 半角95字が完全一致 |
/// | Century | C059 | 半角95字の平均ずれ 0.01% |
/// | Arial・Times・Calibri・Cambria・Courier New | Liberation 系ほか | その目的で作られた書体 |
/// | ＭＳ 明朝・ゴシック・Ｐ明朝・Ｐゴシック | 梅明朝・梅ゴシック・梅P明朝・梅Pゴシック | 半角が1字ずつ一致 |
/// | 游明朝・游ゴシック | Noto Serif/Sans CJK JP | **発注者の決め**(2026-08-31)。まだ測っていません |
/// | ヒラギノ(頭で見る) | Noto Serif/Sans CJK JP | 同上。[`BY_PREFIX`] |
///
/// **ＭＳ Ｐ明朝・ＭＳ Ｐゴシックはここに入れていません。** あの2つは
/// 漢字が固定幅・半角が proportional という組み合わせで、書体1本では
/// 合わせられないためです(数字は 0.500em、カンマは 0.305/0.203em)。
/// 半角と全角で別の書体を持てるようにしてから入れます。
const SAME_WIDTH: &[(&str, &[&str])] = &[
    ("ＭＳ明朝", &["梅明朝", "Ume Mincho", "IPA明朝", "IPAMincho"]),
    ("msmincho", &["梅明朝", "Ume Mincho", "IPA明朝", "IPAMincho"]),
    ("ＭＳゴシック", &["梅ゴシック", "Ume Gothic", "IPAゴシック", "IPAGothic"]),
    ("msgothic", &["梅ゴシック", "Ume Gothic", "IPAゴシック", "IPAGothic"]),
    ("ＭＳＰ明朝", &["梅P明朝", "Ume P Mincho"]),
    ("mspmincho", &["梅P明朝", "Ume P Mincho"]),
    ("ＭＳＰゴシック", &["梅Pゴシック", "Ume P Gothic"]),
    ("mspgothic", &["梅Pゴシック", "Ume P Gothic"]),
    ("ＭＳＵＩゴシック", &["梅UIゴシック", "Ume UI Gothic", "梅Pゴシック", "Ume P Gothic"]),
    ("msuigothic", &["梅UIゴシック", "Ume UI Gothic", "梅Pゴシック", "Ume P Gothic"]),
    // **游は Noto**(2026-08-31 発注者)。下の注記のとおり、これは測った
    // 組ではありません — 游の本物が手元に無く、幅は確かめられていません
    ("游明朝", &["Noto Serif CJK JP", "源ノ明朝"]),
    ("游明朝体", &["Noto Serif CJK JP", "源ノ明朝"]),
    ("yumincho", &["Noto Serif CJK JP", "源ノ明朝"]),
    ("游ゴシック", &["Noto Sans CJK JP", "源ノ角ゴシック"]),
    ("游ゴシック体", &["Noto Sans CJK JP", "源ノ角ゴシック"]),
    ("yugothic", &["Noto Sans CJK JP", "源ノ角ゴシック"]),
    ("century", &["C059", "Century Schoolbook L"]),
    ("arial", &["Liberation Sans", "Arimo"]),
    ("timesnewroman", &["Liberation Serif", "Tinos"]),
    ("calibri", &["Carlito"]),
    ("cambria", &["Caladea"]),
    ("couriernew", &["Liberation Mono", "Cousine"]),
];

/// **漢字と半角で別の書体を当てる組**(2026-08-31 発注者)。
///
/// ＭＳ Ｐ明朝とＭＳ Ｐゴシックは、漢字が全角のセルに収まり、**半角の数字が
/// 0.500em に固定**されています。置き替え先1本では合いません — IPA明朝は
/// 半角が全部 0.500em の等幅なのでカンマまで数字と同じ幅になり、IPAex明朝
/// は proportional ですが数字が 0.618em あります。**漢字は日本語の書体、
/// 半角は欧文の書体**と分けます。
///
/// | | 数字 | カンマ | M |
/// |---|---|---|---|
/// | ＭＳ Ｐ明朝(本物) | 0.500em | 0.305em | 0.801em |
/// | Liberation Serif | 0.500em | 0.250em | 0.889em |
/// | ＭＳ Ｐゴシック(本物) | 0.500em | 0.203em | 0.742em |
/// | Roboto Condensed | 0.494em | 0.197em | 0.755em |
///
/// **梅フォントが入っていれば、ここは使われません**(2026-08-31 発注者
/// 「MS明朝、ゴシック系には梅フォントがある」)。梅P明朝と梅Pゴシックは
/// ＭＳ Ｐ明朝・ＭＳ Ｐゴシックと1字ずつ一致するので、書体1本で足ります。
/// 下の [`half_width_stand_in`] は、梅が無い機械のための二番手です。
///
/// **測った書体だけを並べます。** 一度「日本語の書体はどれも分ける」と
/// いう規則にしましたが、間違いでした。メイリオ UI の数字は 0.6211em で、
/// ＭＳ Ｐ明朝の 0.500em とはまるで違います(内閣府の面談記録の PDF に
/// 埋め込まれていた本物を測りました)。あちらは IPAex明朝の 0.618em が
/// 0.5% しか違わないので、**分けないほうが近い**のです。
///
/// 測っていない名前(游明朝・游ゴシック・ヒラギノ・HG 系)はここに
/// 入れません。今までどおり1本で組みます。**測ってから足します。**
const HALF_WIDTH_STAND_INS: &[(&str, &[&str])] = &[
    ("ＭＳＰ明朝", &["Liberation Serif", "Tinos", "Times New Roman"]),
    ("mspmincho", &["Liberation Serif", "Tinos", "Times New Roman"]),
    ("ＭＳＰゴシック", &["Roboto Condensed", "Liberation Sans", "Arimo", "Arial"]),
    ("mspgothic", &["Roboto Condensed", "Liberation Sans", "Arimo", "Arial"]),
];

/// **半角に当てる書体。** 組に無ければ `None`(1本で組みます)。
///
/// 詳しくは [`HALF_WIDTH_STAND_INS`] を見てください。その機械に本物があるときも
/// 分けません — 本物が両方の設計を持っているためです。
pub fn half_width_stand_in(name: &str) -> Option<&'static Family> {
    if resolve(name).is_some() {
        return None;
    }
    // **幅の合う相手が1本で見つかったなら、分けません**(2026-08-31)。
    // 梅P明朝は ＭＳ Ｐ明朝と1字ずつ一致するので、欧文を別に当てる必要が
    // ありません
    if embedded_family(name).is_some() {
        return None;
    }
    let key = norm(name);
    let (_, partner) = HALF_WIDTH_STAND_INS.iter().find(|(n, _)| norm(n) == key)?;
    partner.iter().find_map(|c| resolve(c))
}

/// **ＭＳ 明朝とＭＳ ゴシックの行送り(em)。**
///
/// **この2つだけの特例です**(2026-09-01 発注者「ＭＳゴシック、ＭＳ明朝の
/// 特例ということにしませんか」)。日本の役所の様式はこの2つで作られて
/// いて、どちらもこの機械には無く、置き替え先とは縦の寸法が違います
/// (梅明朝は 1.0000em、ＭＳ 明朝は 1.292em)。
///
/// | 原本 | 行送り | どこで測ったか |
/// |---|---|---|
/// | ＭＳ 明朝 | 1.292em | 内閣府 chosahyo.pdf。12pt→15.54pt、10.02pt→12.96pt |
/// | ＭＳ ゴシック | 1.292em | ＭＳ 明朝と同じ値を当てます(下の断り) |
/// | Century | 1.360em | 国税庁の酒税の xlsx を Excel が刷った PDF |
///
/// ＭＳ 明朝は `w:spacing w:line` の指定が無く、文字グリッドも効いていない
/// 文書で測っています。指定がある文書は書体の行送りを上書きするので、
/// ここの値には使えません。
///
/// **ＭＳ ゴシックは別に測っていません。** ＭＳ 明朝と同じ値を当てる、と
/// 決めた物です(2026-09-01 発注者)。手元に原本が無く、この2つが同じ
/// 寸法かどうかは確かめられていません。
///
/// Meiryo UI は一度 1.966em、次に 1.679em で入れましたが外しました
/// (2026-09-01 発注者「Meiryo は、もうやめておきましょう」)。表に無い
/// 書体は、この機械にある置き替え先そのものから出します。
///
/// **これ以上は増やしません。** 系統が同じという理由で足すと、
/// ＭＳ Ｐ明朝のように別の値を持つ書体で外れます。
///
/// Yu Mincho and Yu Gothic were added on 2026-09-19 all the same, because
/// Word's pitch for them was measured, not guessed from a family. The entries
/// below say where.
const LINE_EM: &[(&str, f32)] = &[
    ("ＭＳ明朝", 1.292),
    ("msmincho", 1.292),
    ("ＭＳゴシック", 1.292),
    ("msgothic", 1.292),
    // 「Ｐ」つきと UI は同じファイル(msmincho.ttc / msgothic.ttc)で縦の寸法も同じ
    // (2026-09-09、xlsx 側の作業者の報告)
    ("ＭＳＰ明朝", 1.292),
    ("mspmincho", 1.292),
    ("ＭＳＰゴシック", 1.292),
    ("mspgothic", 1.292),
    ("ＭＳUIゴシック", 1.292),
    ("msuigothic", 1.292),
    ("century", 1.360),
    // **ＭＳ の代替に立つ書体は、行送りも原本の値**(2026-09-09)。run の書体は
    // 描く前に代替の名前(梅明朝など)に解決されるので、ここに無いと梅明朝の
    // 1.000em で組み、Word より 3pt 低い行になる(厚労省の様式の表の中。
    // Opus Mac が切り分けた)。梅・IPA は ＭＳ の代わりに入れる書体なので、
    // ＭＳ 明朝を測った 1.292em を当てる
    ("梅明朝", 1.292),
    ("UmeMincho", 1.292),
    ("梅ゴシック", 1.292),
    ("UmeGothic", 1.292),
    ("梅P明朝", 1.292),
    ("UmePMincho", 1.292),
    ("梅Pゴシック", 1.292),
    ("UmePGothic", 1.292),
    ("IPA明朝", 1.292),
    ("IPAMincho", 1.292),
    ("IPAゴシック", 1.292),
    ("IPAGothic", 1.292),
    // Yu Mincho and Yu Gothic (2026-09-19). Word draws a 10.5pt line of Yu
    // Gothic 15.98pt high (JETRO's form, no grid: 16.8pt at the PDF's 11.04pt),
    // and it writes `w:docGrid w:linePitch="315"` = 15.75pt into the documents
    // whose default east Asian font is Yu Mincho at 10.5pt. The face's hhea
    // says 1.602 em, which is 1.2pt too tall per line and pushed four of the
    // corpus files onto an extra page. The OS/2 typographic set is 1.5000 em
    ("游明朝", 1.5),
    ("yumincho", 1.5),
    ("游明朝Light", 1.5),
    ("游明朝Demibold", 1.5),
    ("游ゴシック", 1.5),
    ("yugothic", 1.5),
    ("游ゴシックLight", 1.5),
    ("游ゴシックMedium", 1.5),
    // Hiragino Sans W3 (2026-09-29). Word for Mac draws a single line of it
    // 1.30 em high: 15.60pt at 12pt, 13.44pt and 13.68pt in turn at 10.5pt,
    // 25.92pt and 26.16pt at 20pt, in documents with no grid and no
    // w:spacing w:line. ECMA-376 17.3.1.33 leaves the height of a single line
    // to the application. The face's hhea says 1.5 em and its OS/2 Windows
    // pair 1.234 em, so neither is what Word uses. Word finds the face only
    // by its English name; the other weights were not measured
    ("Hiragino Sans W3", 1.3),
    ("ヒラギノ角ゴシック W3", 1.3),
];

/// **The height of a single line of a vertical section (em)**, for the faces whose
/// vertical line was measured. MEASURED on Word for Microsoft 365's PDFs of three certificate
/// templates (www.motenashio.com hyoushoujou, kanshajou and shoujou, 2026-12-15): the columns
/// of Yu Mincho are 41.1pt apart at 24pt and 48.0pt at 28pt, 35.9pt at 20 and 22pt, with the
/// space after counted off: 1.714 em, against the 1.5 em of a horizontal line. It is not
/// the face's line height by a standard formula: Yu Mincho has hhea 1.602, OS/2 typographic
/// 1.5 and Windows 1.287 em (read from the subset in Word's PDF); only the Windows ascent
/// plus the hhea descender plus the line gap (3517/2048 = 1.717) comes near, and nothing says
/// Word does that. ECMA-376 leaves the height of a single line to the application
/// (17.3.1.33). `None`: not measured, so the horizontal height is used.
pub fn vertical_line_em(name: Option<&str>) -> Option<f32> {
    let key = norm(line_face(name?));
    ["游明朝", "yumincho", "游明朝Light", "游明朝Demibold"]
        .iter()
        .any(|n| norm(n) == key)
        .then_some(1.714)
}

/// **How much narrower bold Yu Mincho runs in a vertical section (em).** MEASURED on Word for
/// Microsoft 365's PDFs (Windows 11, 2026-12-16): a bold run of Yu Mincho, which Word draws
/// from the regular face with a synthetic bold, advances 0.982 em a character in a column
/// (28 pt with 4 pt spacing: 31.5 pt apart; 54 pt with 10 and 14 pt spacing: 63.0 and 67.0 pt;
/// 34 pt with none: 33.3 pt; 60 pt: two characters 137.8 pt), while a regular run advances
/// 1.000 em. ECMA-376 17.3.2.35 gives the spacing added after a character and says nothing of
/// the advance of a bold one. Horizontal text was not measured.
pub fn vertical_bold_shrink_em() -> f32 {
    0.018
}

/// [`vertical_line_em`] for a run: `run` is the face the run names, which the paper has
/// already replaced by the stand-in of the paragraph's face (`para`) when it could not draw
/// it, so a run that carries the stand-in of `para` counts as `para`'s own face
pub fn vertical_line_em_of_run(run: Option<&str>, para: Option<&str>) -> Option<f32> {
    if let Some(em) = vertical_line_em(run) {
        return Some(em);
    }
    let (r, p) = (plain_name(run?), para?);
    let stand_in = for_document(Some(p)).ok()?.0;
    (norm(r) == norm(&stand_in.name) || norm(r) == norm(&stand_in.ascii)).then(|| vertical_line_em(Some(p))).flatten()
}

/// **1行の高さ(em)。** 書体の名前から引きます。
///
/// [`LINE_EM`] に測った値があればそれを返します。無ければ、この機械に
/// 載っている書体そのものから出します。出し方は LibreOffice と同じで
/// (`vcl/source/font/fontmetric.cxx` の `ImplCalcLineSpacing`)、
/// OS/2 の usWinAscent と usWinDescent に hhea の lineGap を足します。
/// OS/2 の fsSelection の7ビット目が立っていれば sTypo 系に切り替えます。
///
/// 書体が引けなければ `None` を返します。呼ぶ側が既定を決めます。
/// **寸法の控え**(2026-09-09 発注者「使ってみたらやはり重い」)。行や run のたびに
/// 書体のファイル(ヒラギノは 7〜18MB)を読み直して解いていたのが、組版の時間の
/// ほとんどだった(JST の計画書 28 頁で 2.6 秒、標本の 9 割が read。Opus Mac が
/// sample で測った)。名前と言語を鍵に、求めた em を控える
fn memo_em(tag: &str, name: Option<&str>, f: impl FnOnce() -> Option<f32>) -> Option<f32> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<(String, String), Option<f32>>>> = OnceLock::new();
    let key = (format!("{tag}:{}", default_language()), name.unwrap_or("").to_string());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(c) = cache.lock() {
        if let Some(v) = c.get(&key) {
            return *v;
        }
    }
    let v = f();
    if let Ok(mut c) = cache.lock() {
        c.insert(key, v);
    }
    v
}

pub fn line_em(name: Option<&str>) -> Option<f32> {
    match ODF_LINES.with(|m| m.get()) {
        None => memo_em("okuri", name, || read_line_em(name)),
        Some(OdfLines { grid: false, .. }) => memo_em("okuri-odf", name, || face_line_em(line_face(name?))),
        Some(_) => memo_em("okuri-odf-grid", name, || {
            let name = line_face(name?);
            let em = face_line_em(name)?;
            Some(if has_kanji(name) { em * ODF_ASIAN_LINE } else { em })
        }),
    }
}

/// Whether the face that stands for `name` in a document has kanji
pub fn has_kanji(name: &str) -> bool {
    for_document(Some(name)).ok().and_then(|(f, _)| letters_of(&f.name)).is_some_and(|l| l.has('漢'))
}

/// [`line_em`] of a paragraph with nothing in it: LibreOffice leaves the addition of
/// [`ODF_ASIAN_LINE`] out there (MEASURED on 26.8.3.1: 1.448 em in Noto Sans CJK JP, where a line
/// with a letter is 1.838 em)
pub fn empty_line_em(name: Option<&str>) -> Option<f32> {
    let was = ODF_LINES.with(|m| m.get());
    let _rules = LineRules(was);
    ODF_LINES.with(|m| m.set(was.map(|r| OdfLines { grid: false, ..r })));
    line_em(name)
}

/// How much higher LibreOffice makes a line in an East Asian face when the odt says
/// `MsWordCompGridMetrics` (every odt it makes from a docx does). MEASURED on the PDFs of
/// LibreOffice 26.8.3.1 (2026-12-26): Ume Mincho, Ume Gothic and BIZ UDPMincho 1.000 -> 1.27 em,
/// Noto Sans CJK JP 1.448 -> 1.838 em, Noto Serif CJK JP 1.437 -> 1.825 em. All of it goes above
/// the letters. The face decides, not the letters: English in Ume Mincho grows too, a face
/// without kanji does not
const ODF_ASIAN_LINE: f32 = 1.27;

/// **The height of a line of an odt in a face, in points**, as LibreOffice rounds it: `None` for
/// other documents and unknown faces. LibreOffice counts in twentieths of a point. MEASURED on
/// 26.8.3.1 (2026-12-26) with 20 lines each of 7 faces in 17 sizes from 5 to 16pt: ascent and
/// descent, each up to a tenth of a twentieth, together to the nearest twentieth; the line gap in
/// the same way by itself; and 0.27 of their sum, cut to a whole one, for a line in a face with
/// kanji ([`ODF_ASIAN_LINE`]). All 102 heights and all 34 in the kanji faces come out so
pub fn odf_line_pt(name: Option<&str>, pt: f32, empty: bool) -> Option<f32> {
    let rules = ODF_LINES.with(|m| m.get())?;
    let em = empty_line_em(name)?;
    let tenths = |em: f32| (f64::from(em) * f64::from(pt) * 200.0 - 0.005).ceil();
    let whole = |tenths: f64| (tenths / 10.0 + 0.5).floor() as f32;
    let (down, gap) = (line_descent_em(name).unwrap_or(0.0), line_gap_em(name).unwrap_or(0.0));
    let plain = whole(tenths(em - down - gap) + tenths(down)) + if gap > 0.0 { whole(tenths(gap)) } else { 0.0 };
    let grown = rules.grid && !empty && line_em(name).is_some_and(|e| e > em);
    let more = if grown { (plain * (ODF_ASIAN_LINE - 1.0) + 0.001).floor() } else { 0.0 };
    Some((plain + more) / 20.0)
}

/// The settings of an odt that change the height of its lines
#[derive(Clone, Copy)]
struct OdfLines {
    /// `MsWordCompGridMetrics`
    grid: bool,
    /// `IgnoreTabsAndBlanksForLineCalculation`
    skip_blanks: bool,
    /// The grid is in squared mode ([`crate::Document::odf_grid_squared`])
    squared: bool,
    /// `BalanceSpacesAndIdeographicSpaces` ([`odf_even_spaces`])
    even_spaces: bool,
    /// `JustifyLinesWithShrinking` ([`odf_shrinks`])
    shrinks: bool,
    /// [`odf_tab_over_mm`]
    tab_over_mm: f32,
}

thread_local! {
    /// The rules of the odt that is laid out; `None` for every other document
    static ODF_LINES: std::cell::Cell<Option<OdfLines>> = const { std::cell::Cell::new(None) };
}

/// Until it is dropped, the line heights of this thread are the ones of `doc`'s kind of file
pub struct LineRules(Option<OdfLines>);

/// **The heights of lines go by the kind of the document.** Word's measured heights
/// ([`LINE_EM`]) are for docx; LibreOffice takes a face's own height, and more of it for East
/// Asian faces when the file asks for it ([`ODF_ASIAN_LINE`])
pub fn line_rules(doc: &crate::Document) -> LineRules {
    let on = |name: &str| doc.odf_compat.as_ref().is_some_and(|c| c.iter().any(|(n, _, v)| n == name && v == "true"));
    // (The room left of the text: LibreOffice compares the stop with the right edge of the text as
    // it stands on the screen, where the page begins 5mm from the left)
    let tab_over = || match (on("TabOverMargin"), on("TabOverSpacing")) {
        (true, _) => 558.0,
        (_, true) => doc.page.unwrap_or_default().left_mm + 5.0,
        _ => 0.0,
    };
    let rules = || OdfLines { grid: on("MsWordCompGridMetrics"), skip_blanks: on("IgnoreTabsAndBlanksForLineCalculation"), squared: doc.odf_grid_squared, even_spaces: on(ODF_EVEN_SPACES), shrinks: on("JustifyLinesWithShrinking"), tab_over_mm: tab_over() };
    LineRules(ODF_LINES.with(|m| m.replace(doc.odf_source.then(rules))))
}

/// The rules without the addition of [`ODF_ASIAN_LINE`] while the result lives: a line that stands
/// on the line grid of the page is measured so (MEASURED on LibreOffice 26.8.3.1)
pub fn plain_line_rules() -> LineRules {
    LineRules(ODF_LINES.with(|m| m.replace(m.get().map(|r| OdfLines { grid: false, ..r }))))
}

/// How far past the right edge of the text a right, centre or decimal tab stop of an odt may stand
/// (mm), with the text in front of it: `TabOverMargin`, or `TabOverSpacing`, which LibreOffice
/// writes for a docx of Word 2013 or later (sw/source/core/text/txttab.cxx,
/// `SwTabPortion::PostFormat`). 0 for every other document: such a stop stands at the edge
pub fn odf_tab_over_mm() -> f32 {
    ODF_LINES.with(|m| m.get()).map_or(0.0, |r| r.tab_over_mm)
}

/// Whether an odt is being laid out on this thread
pub fn odf_lines() -> bool {
    ODF_LINES.with(|m| m.get()).is_some()
}

/// The setting of an odt that makes its spaces half as wide as a full-width one, which
/// LibreOffice writes for a docx with `w:balanceSingleByteDoubleByteWidth`
pub const ODF_EVEN_SPACES: &str = "BalanceSpacesAndIdeographicSpaces";

/// **The spaces of a paragraph of an odt that are half an em wide**, whatever the face says: one
/// flag per character of each run, or `None` when the document has not the setting
/// ([`ODF_EVEN_SPACES`]). `pieces` are those of [`odf_pieces`], and `joined[k]` says that run `k`
/// looks like the one before it.
///
/// MEASURED on LibreOffice 26.8.3.1 (2026-12-26), in nine faces and three sizes: a space of East
/// Asian text is, and one of Western text is unless a character of the same piece that is neither
/// a space nor a no-break space stands on both its sides. So the one space of "a b" keeps the
/// width of the face, and both of "a  b", the one at the start of a line, after a tab, before a
/// change of the format or beside Japanese do not. The width of letters in percent does not
/// change it, letter spacing and the grid are added
pub fn odf_even_spaces(pieces: &[Vec<(String, bool)>], joined: &[bool]) -> Option<Vec<Vec<bool>>> {
    if !ODF_LINES.with(|m| m.get()).is_some_and(|r| r.even_spaces) {
        return None;
    }
    // (character, East Asian, the first of its run)
    let all: Vec<(char, bool, bool)> = pieces
        .iter()
        .enumerate()
        .flat_map(|(k, run)| {
            let own = !joined.get(k).copied().unwrap_or(false);
            run.iter().flat_map(|(t, a)| t.chars().map(move |c| (c, *a))).enumerate().map(move |(i, (c, a))| (c, a, i == 0 && own))
        })
        .collect();
    // (A page number stands in the line as a piece of its own)
    let solid = |k: usize| matches!(all.get(k), Some((c, false, _)) if !matches!(*c, ' ' | '\u{a0}' | '\t' | '\n' | crate::PAGE_MARK | crate::PAGES_MARK));
    let wide = |k: usize| {
        let (c, asian, first) = all[k];
        c == ' ' && (asian || first || k == 0 || !solid(k - 1) || !solid(k + 1) || all[k + 1].2)
    };
    let mut at = 0;
    Some(
        pieces
            .iter()
            .map(|run| {
                let n: usize = run.iter().map(|(t, _)| t.chars().count()).sum();
                at += n;
                (at - n..at).map(wide).collect()
            })
            .collect(),
    )
}

/// Whether the odt that is laid out says that the spaces of a justified line may shrink
/// (`JustifyLinesWithShrinking`)
pub fn odf_shrinks() -> bool {
    ODF_LINES.with(|m| m.get()).is_some_and(|r| r.shrinks)
}

/// Whether the grid of the odt that is laid out is in squared mode
pub fn odf_grid_squared() -> bool {
    ODF_LINES.with(|m| m.get()).is_some_and(|r| r.squared)
}

/// Whether the text gives its line no height: there is none, or the file says that spaces and
/// tabs do not count and there is nothing else (MEASURED on LibreOffice 26.8.3.1: a paragraph of
/// one U+3000, one space or one tab is as high as an empty one)
pub fn no_line_height(text: &str) -> bool {
    text.is_empty() || (ODF_LINES.with(|m| m.get()).is_some_and(|r| r.skip_blanks) && text.chars().all(|c| matches!(c, ' ' | '\t' | '\u{3000}')))
}

/// Whether the character is a blank that does not count for the height of its line
/// ([`no_line_height`] has the rule for a whole text)
pub fn blank_without_height(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{3000}') && ODF_LINES.with(|m| m.get()).is_some_and(|r| r.skip_blanks)
}

impl Drop for LineRules {
    fn drop(&mut self) {
        ODF_LINES.with(|m| m.set(self.0));
    }
}

fn read_line_em(name: Option<&str>) -> Option<f32> {
    // A run whose half-width advance is replaced carries the `#half_width=` mark
    // on its font name (`half_width_name`). The mark has to come off before the
    // name is looked up, or the measured table is missed and the metrics of a
    // substitute face are read instead: ＭＳ Ｐ明朝 read 1.5 em instead of
    // 1.292 em, and 34 files of the corpus gained a page (2026-09-19)
    let name = line_face(name?);
    let key = norm(name);
    if let Some((_, em)) = LINE_EM.iter().find(|(n, _)| norm(n) == key) {
        return Some(*em);
    }
    face_line_em(name)
}

/// The height of a line from the face this machine draws `name` in
fn face_line_em(name: &str) -> Option<f32> {
    let (fam, _) = for_document(Some(name)).ok()?;
    let d = load(fam).ok()?;
    let face = ttf_parser::Face::parse(&d, 0).ok()?;
    let upem = face.units_per_em() as f32;
    // Word's single line is hhea ascender + |descender| + line gap (or the
    // OS/2 typographic set when USE_TYPO_METRICS is on, which is what
    // ttf-parser's `ascender`/`descender`/`line_gap` return). Measured in
    // Word's PDFs: Bookman Old Style 1.174 (the OS/2 Windows pair gives
    // 1.125), Source Sans Pro 1.257, and ＭＳ 明朝 1.292 as in the table
    // above. Until 2026-09-19 the Windows pair was summed with ttf-parser's
    // already negated `windows_descender`, so every font not in the table
    // fell under 1 and was clamped to exactly 1.0
    let (above, below) = (face.ascender() as f32, -face.descender() as f32);
    let blank = face.line_gap() as f32;
    let em = (above + below + blank) / upem;
    // **行の箱は字より低くなりません。** 置き替え先の書体の寸法が
    // 1em を下回ることがあり(Meiryo UI の受けで 0.684em になっていました)、
    // 行が字より低いと、同じ行の別のセルが決めた高さの中で字が上に浮き、
    // 下の罫線との間が空きます(2026-09-01 発注者「取るべき行動項目は
    // アンダーラインとの間に空白がある」)
    (em > 0.1).then(|| em.max(1.0))
}

/// **描く書体の、ベースラインより下の深さ(em)。**
///
/// この機械にある書体(置き替え先)の OS/2 から取ります。字の足が
/// どこまで伸びるかは、原本の書体ではなく**実際に描く書体**が決めます。
pub fn line_descent_em(name: Option<&str>) -> Option<f32> {
    memo_em("sagari", name, || read_descent_em(name))
}

/// The line gap of the face that is drawn (em)
fn line_gap_em(name: Option<&str>) -> Option<f32> {
    memo_em("gap", name, || {
        let (fam, _) = for_document(Some(line_face(name?))).ok()?;
        let d = load(fam).ok()?;
        let face = ttf_parser::Face::parse(&d, 0).ok()?;
        Some(f32::from(face.line_gap()) / f32::from(face.units_per_em()))
    })
}

fn read_descent_em(name: Option<&str>) -> Option<f32> {
    // The same `#half_width=` mark as in `read_line_em`
    let (fam, _) = for_document(Some(line_face(name?))).ok()?;
    let d = load(fam).ok()?;
    let face = ttf_parser::Face::parse(&d, 0).ok()?;
    let upem = face.units_per_em() as f32;
    // The same metrics as `read_line_em` (hhea, or the typographic set).
    // Every descender is negative downwards, so it is negated here
    let below = -(face.descender() as f32);
    (below > 0.0).then_some(below / upem)
}

/// Where Word puts the baseline in a single line, in em below the line's
/// top, for the faces it was measured for.
///
/// Hiragino Sans W3 (2026-09-29): Word for Mac puts the first baseline
/// 12.48pt below the top margin at 12pt, 10.80pt at 10.5pt and 20.64pt at
/// 20pt (its PDFs step by 0.24pt), which is 1.03 em. The face's ascent is
/// 0.88 em and its line in Word 1.30 em ([`LINE_EM`]), so Word puts half
/// of the 0.30 em it adds to the face's height above the text and half
/// below. The rule below, which puts all of it above, gives 1.18 em.
/// At 0.9 lines (`w:line="216"`) Word puts the baseline at 11.28pt (12pt)
/// and 18.48pt (20pt), 0.9 times these, as [`crate::layout`] scales it
const LINE_ASCENT_EM: &[(&str, f32)] = &[
    ("Hiragino Sans W3", 1.03),
    ("ヒラギノ角ゴシック W3", 1.03),
];

/// **The kerning between two letters of a face** (em, negative closes them
/// up): the pair adjustments of the `kern` feature in GPOS, else the old
/// `kern` table. Within one lookup the first subtable that holds the pair
/// counts, and the lookups of the feature add up, as a shaper applies them
pub fn kern_em(face: &ttf_parser::Face<'_>, a: char, b: char) -> f32 {
    use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
    let (Some(ga), Some(gb)) = (face.glyph_index(a), face.glyph_index(b)) else { return 0.0 };
    let upem = face.units_per_em() as f32;
    if upem <= 0.0 {
        return 0.0;
    }
    if let Some(gpos) = face.tables().gpos {
        let kern = ttf_parser::Tag::from_bytes(b"kern");
        let mut lookups: Vec<u16> = Vec::new();
        for i in 0..gpos.features.len() {
            if let Some(f) = gpos.features.get(i).filter(|f| f.tag == kern) {
                for li in f.lookup_indices {
                    if !lookups.contains(&li) {
                        lookups.push(li);
                    }
                }
            }
        }
        if !lookups.is_empty() {
            let mut total = 0i32;
            for li in lookups {
                let Some(lookup) = gpos.lookups.get(li) else { continue };
                for si in 0..lookup.subtables.len() {
                    let Some(PositioningSubtable::Pair(pair)) = lookup.subtables.get::<PositioningSubtable>(si)
                    else {
                        continue;
                    };
                    let v = match pair {
                        PairAdjustment::Format1 { coverage, sets } => coverage
                            .get(ga)
                            .and_then(|i| sets.get(i))
                            .and_then(|set| set.get(gb))
                            .map(|(first, _)| first.x_advance),
                        PairAdjustment::Format2 { coverage, classes, matrix } => {
                            if coverage.contains(ga) {
                                matrix.get((classes.0.get(ga), classes.1.get(gb))).map(|(first, _)| first.x_advance)
                            } else {
                                None
                            }
                        }
                    };
                    if let Some(x) = v {
                        total += i32::from(x);
                        break;
                    }
                }
            }
            return total as f32 / upem;
        }
    }
    if let Some(kern) = face.tables().kern {
        for st in kern.subtables {
            if st.horizontal && !st.variable {
                if let Some(v) = st.glyphs_kerning(ga, gb) {
                    return v as f32 / upem;
                }
            }
        }
    }
    0.0
}

/// **行の箱の中で、ベースラインが上端から何 em 下か。**
///
/// LibreOffice と同じ決め方です(`sw/source/core/txtnode/fntcache.cxx`)。
///
/// ```text
/// GetFontHeight = ascent + descent + leading
/// GetFontAscent = ascent + leading      ← 余った空きは全部上に置く
/// ```
///
/// つまり字の下に残る空きは**描く書体の descent そのもの**で、行の箱が
/// 高いぶんは上に付きます。前は「箱の高さの 0.8」という割合の決め打ちで、
/// 表のセルで字と下の罫線の間が元の 2.5pt に対して 1.2pt でした
/// (2026-09-01 発注者)。
///
/// 引けなければ `None`。呼ぶ側が今までどおりの割合を当てます。
pub fn line_ascent_em(name: Option<&str>) -> Option<f32> {
    let key = norm(line_face(name?));
    let word = ODF_LINES.with(|m| m.get()).is_none();
    if let Some((_, em)) = LINE_ASCENT_EM.iter().find(|(n, _)| word && norm(n) == key) {
        return Some(*em);
    }
    let all_text = line_em(name)?;
    let below = line_descent_em(name)?;
    (all_text > below).then_some(all_text - below)
}

/// **行の箱の中で、ベースラインから下に何 em あるか。**
///
/// 描く書体の足の深さです。行の箱の高さ([`line_em`])から上がり
/// ([`line_ascent_em`])を引いた残りで、**`1 - line_ascent_em` ではありません** —
/// 行の箱は 1em とは限らないためです(ＭＳ 明朝は 1.292em で、
/// `1 - ascent` だと 0 になり、絵が前の行の字に重なっていました。
/// 2026-09-02)。
///
/// 引けなければ `None`。呼ぶ側が既定を当てます。
pub fn line_foot_em(name: Option<&str>) -> Option<f32> {
    match (line_em(name), line_ascent_em(name)) {
        (Some(all_text), Some(above)) if all_text > above => Some(all_text - above),
        // **名前が無ければ、この機械の既定の書体の足**です。行送りは
        // 名前が要りますが(原本の書体の値を引くため)、足の深さは
        // 実際に描く書体そのものが決めます
        _ => line_descent_em(name),
    }
}

/// **その書体の、数字1文字の幅(画素)。** 96dpi です。
///
/// `0` から `9` を測って、いちばん広いものを返します。LibreOffice と同じ
/// やり方です(`sc/source/filter/oox/unitconverter.cxx` の
/// 「get maximum width of all digits」)。
///
/// xlsx の列幅は「標準の書体の数字が何文字ぶん入るか」で書いてあるので、
/// 紙の長さに直すのにこの値が要ります。ＭＳ 明朝 10.5pt なら 7、
/// Arial 12pt なら 9 です。
///
/// **測るのは置き替え先の書体です。** 原本の書体がこの機械に無ければ、
/// 幅の合う相手([`SAME_WIDTH`])に置き替わっているので、そちらの数字を
/// 測ることになります。名前が引けないときは `None`。
pub fn digit_px(name: &str, pt: f32) -> Option<f32> {
    // 数字の幅(em)を控え、丸めは大きさを掛けた後に行う
    memo_em("digit", Some(name), || read_digit_em(name)).map(|digit_w| (digit_w * pt * 96.0 / 72.0).round())
}

/// **The width of a digit of a named face, in em** (the widest of 0 to 9),
/// for turning spreadsheet column widths into lengths (ECMA-376 18.3.1.13).
///
/// The width comes from the face the file names, whether this machine has
/// it or not. Excel prints the same column widths with its own copy of the
/// face or a substitute of the same widths, while this machine may draw the
/// text in another face: Hiragino's digits are 30% wider than MS P Gothic's,
/// and measuring them spread whole tables by 30% (2026-09-09). The table
/// holds the faces Office ships, measured from the fonts in Excel's own
/// `DFonts` folder; a face not in it is measured from what this machine can
/// load.
pub fn digit_em_named(name: &str) -> Option<f32> {
    let key = digit_key(name);
    if let Some((_, em)) = DIGIT_EM.iter().find(|(k, _)| *k == key) {
        return Some(*em);
    }
    memo_em("digit", Some(name), || read_digit_em(name))
}

/// **The width of `#` (em) in an Office face**, for the `#` a number that
/// does not fit fills its cell with: Excel fills with its own face's `#`, and
/// the face that stands for it here is narrower. Measured in Excel
/// 16.0.20430's PDFs (2026-10-13): Yu Gothic 11pt sets `#` 6.48pt apart
/// (0.587em), where Noto Sans CJK JP, which stands for it, gives 0.555em and
/// one `#` more
pub fn hash_em_named(name: &str) -> Option<f32> {
    hash_em_face(name, false)
}

/// [`hash_em_named`] for the regular or the bold face of the font: a bold
/// face is wider, so fewer `#` fit the same cell
pub fn hash_em_face(name: &str, bold: bool) -> Option<f32> {
    match digit_key(name).as_str() {
        "游ゴシック" | "游ゴシックmedium" | "yugothic" => Some(if bold { YU_GOTHIC_BOLD_HASH_EM } else { 0.587 }),
        _ => None,
    }
}

/// The width of `#` (em) in Yu Gothic Bold: 0.622 em at 11pt and 0.625 em at
/// 14pt in Excel 16.0.20527's PDF (2026-11-04, `tools/gen_hash_probe.py`),
/// where the regular face reads 0.5885 and 0.583 for the 0.587 measured
/// before. With it the bold 14pt `¥640,200` of the sample estimate is 6 `#`
/// in a column of 10 digits, as Excel sets it
const YU_GOTHIC_BOLD_HASH_EM: f32 = 0.623;

/// The digit widths (em) of the faces Office ships, keyed by
/// [`digit_key`]. MS Gothic and MS Mincho and their kin have half-width
/// digits (0.5 em)
const DIGIT_EM: &[(&str, f32)] = &[
    ("msゴシック", 0.5),
    ("mspゴシック", 0.5),
    ("msuiゴシック", 0.5),
    ("ms明朝", 0.5),
    ("msp明朝", 0.5),
    ("msgothic", 0.5),
    ("mspgothic", 0.5),
    ("msuigothic", 0.5),
    ("msmincho", 0.5),
    ("mspmincho", 0.5),
    ("timesnewroman", 0.5),
    ("游ゴシック", 0.5562),
    ("游ゴシックlight", 0.5562),
    ("游ゴシックmedium", 0.5562),
    ("yugothic", 0.5562),
    ("yugothicui", 0.5762),
    ("游明朝", 0.542),
    ("yumincho", 0.542),
    ("メイリオ", 0.6211),
    ("meiryo", 0.6211),
    ("meiryoui", 0.6211),
    ("calibri", 0.5068),
    ("arial", 0.5562),
    ("aptos", 0.5342),
    ("aptosnarrow", 0.5342),
    ("century", 0.5562),
    ("centurygothic", 0.5601),
    ("tahoma", 0.5459),
    ("verdana", 0.7109),
    ("hggothice", 0.5),
    ("hgpgothice", 0.543),
    ("hgsgothice", 0.543),
    ("hgminchoe", 0.5),
    ("hgpminchoe", 0.5195),
    ("hgsminchoe", 0.5195),
    ("hg創英角ｺﾞｼｯｸub", 0.5),
    ("hgp創英角ｺﾞｼｯｸub", 0.6289),
    ("hgs創英角ｺﾞｼｯｸub", 0.6289),
    ("hg丸ｺﾞｼｯｸm-pro", 0.7422),
];

/// A face name in the form of [`DIGIT_EM`]'s keys: full-width Latin letters
/// and digits made half-width, capitals made small, spaces dropped
/// (`ＭＳ Ｐゴシック` becomes `mspゴシック`)
fn digit_key(the_name: &str) -> String {
    the_name.chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{3000}')
        .map(|c| match c {
            'Ａ'..='Ｚ' => char::from_u32(c as u32 - 'Ａ' as u32 + 'a' as u32).unwrap_or(c),
            'ａ'..='ｚ' => char::from_u32(c as u32 - 'ａ' as u32 + 'a' as u32).unwrap_or(c),
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}

fn read_digit_em(name: &str) -> Option<f32> {
    let (fam, _) = for_document(Some(name)).ok()?;
    let d = load(fam).ok()?;
    let face = ttf_parser::Face::parse(&d, 0).ok()?;
    let em = face.units_per_em() as f32;
    if em <= 0.0 {
        return None;
    }
    let digit_w = "0123456789"
        .chars()
        .filter_map(|c| face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)))
        .map(|a| a as f32 / em)
        .fold(0.0f32, f32::max);
    (digit_w > 0.0).then_some(digit_w)
}

/// **頭で見る組。** 名前の変種が多い書体はこちらです。
///
/// ヒラギノは「ヒラギノ明朝 ProN」「ヒラギノ角ゴシック W3」「Hiragino Sans」
/// のように名乗りが分かれます。1つずつ並べるより頭で見るほうが漏れません。
///
/// **これは測った組ではありません**(2026-08-31 発注者「ヒラギノは noto に
/// 近いようです」)。ヒラギノの本物が手元に無く、幅は確かめていません。
/// 明朝かゴシックかは名前から読みます([`read_generic`])。
const BY_PREFIX: &[&str] = &["ヒラギノ", "hiragino"];

/// [`SAME_WIDTH`] と [`BY_PREFIX`] から、幅の合う相手を引きます。
/// この機械に無ければ `None`
fn embedded_family(name: &str) -> Option<&'static Family> {
    let key = norm(name);
    if let Some((_, partner)) = SAME_WIDTH.iter().find(|(n, _)| norm(n) == key) {
        return partner.iter().find_map(|c| resolve(c));
    }
    if BY_PREFIX.iter().any(|n| key.starts_with(&norm(n))) {
        let partner: &[&str] = match read_generic(name) {
            Some(Generic::SansSerif) => &["Noto Sans CJK JP", "源ノ角ゴシック"],
            _ => &["Noto Serif CJK JP", "源ノ明朝"],
        };
        return partner.iter().find_map(|c| resolve(c));
    }
    None
}

/// 書体の名前から、その書体の言語を読みます(読めなければ `None`)。
///
/// 「ＭＳ 明朝」「游ゴシック」「Hiragino Sans」は日本語、「바탕」「Malgun Gothic」は
/// 韓国語、「宋体」「SimSun」は簡体字、「新細明體」「PMingLiU」は繁体字の書体です。
/// 代替を探すときに、画面の言語でなく**その書体の言語**の一覧を引くために使います
fn script_of_name(name: &str) -> Option<Script> {
    let lower = name.to_lowercase();
    let has = |ws: &[&str]| ws.iter().any(|w| lower.contains(w));
    if has(&[
        "明朝", "ゴシック", "メイリオ", "游", "ヒラギノ", "ｍｓ ", "ms mincho", "ms gothic",
        "ms pmincho", "ms pgothic", "ms ui gothic", "mincho", "meiryo", "hiragino", "yu gothic",
        "yu mincho", "yumincho", "yugothic", "ipa", "biz ud", "cjk jp", "源ノ", "小塚", "kozuka",
        "hgp", "hgs", "hg丸", "ud デジタル", "ud digi",
    ]) {
        return Some(Script::Japanese);
    }
    if has(&["바탕", "고딕", "굴림", "돋움", "batang", "gulim", "malgun", "nanum", "dotum", "gungsuh", "cjk kr", "apple sd gothic", "applemyungjo"]) {
        return Some(Script::Korean);
    }
    if has(&["宋体", "黑体", "楷体", "仿宋", "微软雅黑", "simsun", "simhei", "yahei", "fangsong", "kaiti", "cjk sc", "stsong", "stheiti", "pingfang sc"]) {
        return Some(Script::SimplifiedChinese);
    }
    if has(&["細明體", "正黑", "標楷", "mingliu", "jhenghei", "cjk tc", "pingfang tc"]) {
        return Some(Script::TraditionalChinese);
    }
    None
}

/// 無い書体の筋の通った代替。**明朝の書類を黙ってゴシックにしない。**
///
/// Windows の書体(ＭＳ 明朝、Times New Roman など)は Linux に無いのが
/// 普通なので、系統(明朝/ゴシック)を保って置き換えます。
///
/// **字送りまで同じ相手がいれば、そちらを先に使います**(2026-08-31。
/// [`SAME_WIDTH`])。系統だけ合わせると表の桁がずれます。
///
/// どの一覧から選ぶかは**画面の言語**で変わります(2026-08-26)。日本語の
/// 一覧しか持っていなかったので、ドイツ語の画面で Times New Roman の
/// 文書を開くと日本語の明朝になっていました。
/// **字送りの合う書体が無い機械での、半角の幅の代替**(2026-09-09 発注者
/// 「Mac 用の IPA フォントの代替を作って」)。
///
/// ＭＳ 明朝・ＭＳ ゴシックは半角 95 字がすべて 0.500em の固定幅です
/// ([`SAME_WIDTH`] の註)。IPA明朝や梅明朝が入っていない機械(この Mac)では
/// ヒラギノで代用しますが、ヒラギノの半角は proportional(空白 0.33em)なので、
/// 「採 用 証 明 書」のように空白で間を空けた題や、半角の数字の並ぶ表で
/// 幅が Word と合いません。書体のファイルは作れない(ヒラギノは改変できない)ので、
/// **描く字はヒラギノのまま、字送りだけ原本の幅にします**。
///
/// 返りは半角(U+0020〜U+007E)の送り(em)。字送りの合う書体が入っていれば
/// `None`(その書体で測ればよい)。Ｐ明朝・Ｐゴシックは proportional なので対象外
pub fn half_width_em(original: &str) -> Option<f32> {
    let key = norm(original);
    let fixed = ["ＭＳ明朝", "msmincho", "ＭＳゴシック", "msgothic"];
    if !fixed.iter().any(|k| norm(k) == key) {
        return None;
    }
    if embedded_family(original).is_some() {
        return None;
    }
    Some(0.5)
}

/// [`half_width_em`] の代替を掛けた書体の**名前の印**。run の書体の名前の末尾に
/// 付け、[`crate::Metrics`] がこれを見て半角の送りを差し替えます。描く側
/// (PDF・画面)は [`split_half_width`] で外して本来の名前を使います
pub const HALF_WIDTH_SUFFIX: &str = "#hankaku=";

/// 解決した書体の名前に、半角の送り(em)の印を付ける
pub fn half_width_name(resolved: &str, em: f32) -> String {
    format!("{resolved}{HALF_WIDTH_SUFFIX}{em}")
}

/// 名前から印を外す。(本来の名前, 半角の送り)
pub fn split_half_width(name: &str) -> (&str, Option<f32>) {
    match name.find(HALF_WIDTH_SUFFIX) {
        Some(i) => (&name[..i], name[i + HALF_WIDTH_SUFFIX.len()..].parse::<f32>().ok()),
        None => (name, None),
    }
}

mod kana_palt;
pub use kana_palt::*;

/// **The mark of the face a bold or italic run is drawn with.**
///
/// A run names a family, not a weight. The value after the mark says which
/// face of that family the run was resolved to, so the print embeds and
/// measures that face. The screen takes the family back with
/// [`plain_name`] and asks for the weight itself.
pub const WEIGHT_MARK: &str = "#weight=";

/// 解決した書体の名前に、太字・斜体の印を付ける。`regular` の顔には付けません
pub fn weight_name(resolved: &str, bold: bool, italic: bool) -> String {
    let which = match (bold, italic) {
        (true, true) => "bolditalic",
        (true, false) => "bold",
        (false, true) => "italic",
        (false, false) => return resolved.to_string(),
    };
    format!("{resolved}{WEIGHT_MARK}{which}")
}

/// **The mark of a face that only lends letters to another one**: the face after the mark is the
/// one the text names, which has no such letters and gives the line its height. LibreOffice sets
/// the lines of an odt so (Japanese in Calibri is drawn in Noto Sans CJK JP on lines as high as
/// those of Carlito, MEASURED on 26.8.3.1, 2026-12-26). It is the last mark of a name
pub const LINE_MARK: &str = "#line=";

/// The face whose lines the text of a face name has ([`LINE_MARK`]), without marks
pub fn line_face(name: &str) -> &str {
    plain_name(name.find(LINE_MARK).map_or(name, |i| &name[i + LINE_MARK.len()..]))
}

/// 印を全部外した、書体そのものの名前
pub fn plain_name(name: &str) -> &str {
    match name.find('#') {
        Some(i) => &name[..i],
        None => name,
    }
}

/// **その太さ・傾きの顔**。無ければ `None`(呼ぶ側は素の顔のままにします)
///
/// The face has to belong to the family the run named (name id 1), not
/// only to the same typographic family (name id 16). "Calibri Light" and
/// "Calibri" share name id 16, so a bold run in Calibri Light used to pick
/// up Calibri Bold. Word's tech booklet writes its Heading 1 with
/// `w:rFonts w:asciiTheme="majorHAnsi"` and `w:b`, the theme's major face
/// is Calibri Light, and Word's PDF draws "WHO WE ARE" in Calibri-Light
/// (2026-09-21).
pub fn face_for_weight(name: &str, bold: bool, italic: bool) -> Option<&'static Family> {
    if !bold && !italic {
        return None;
    }
    let head = resolve(plain_name(name))?;
    choose_face(faces(plain_name(name)), head, bold, italic)
}

/// **Pick the face among one family's faces** (the body of
/// [`face_for_weight`], apart so that it can be tested without the
/// machine's fonts).
///
/// A bold italic run takes the bold italic face. When the family has none,
/// the italic face comes first and the bold face after it (decided
/// 2026-09-23). Bold is made by thickening the outline of the italic face;
/// a bold face is slanted when there is no italic one (`paper::pdfw::slant`).
/// The drawn italic letters keep more of what the run asks for. Univers has neither a
/// bold italic nor an italic face, and the bracketed words of a heading in
/// the business plan e22e6b47 (`w:b` from `Heading2` and `w:i` on the run)
/// take Univers Bold, the face the rest of the heading is drawn in; they
/// used to fall back to the regular face and be thickened
pub fn choose_face<'a>(
    choices: impl IntoIterator<Item = &'a Family>,
    head: &Family,
    bold: bool,
    italic: bool,
) -> Option<&'a Family> {
    let choices: Vec<&'a Family> = choices
        .into_iter()
        .filter(|f| f.name == head.name || f.ascii == head.ascii)
        .collect();
    let present = |b: bool, i: bool| {
        choices
            .iter()
            .copied()
            .find(|f| f.bold == b && f.italic == i && !(f.regular && (b || i)))
    };
    present(bold, italic).or_else(|| {
        if bold && italic {
            present(false, true).or_else(|| present(true, false))
        } else {
            None
        }
    })
}

/// **The family and the weight the screen has to ask for**, for a run font
/// the print already resolved.
///
/// The print picks the face file itself; the screen names a family and a
/// weight and lets the window system pick. Faces of one family share the
/// typographic family name ([`Family::group`]), so that is the name to ask
/// for, and [`Family::weight`] is what tells the faces apart.
pub fn screen_face(name: &str, bold: bool, italic: bool) -> Option<(&'static str, u16)> {
    let old_one = resolve(plain_name(name))?;
    let face_of = face_for_weight(&old_one.name, bold, italic).unwrap_or(old_one);
    Some((face_of.group.as_str(), face_of.weight))
}

pub fn substitute(name: &str) -> Option<&'static Family> {
    if let Some(f) = embedded_family(name) {
        return Some(f);
    }
    let k = read_generic(name)?;
    // 並びは「入れた書体(IPA/Noto)→ OS の持ち物」。後半は実機の書体 —
    // Mac は Hiragino、Windows は游/メイリオ/ＭＳ が標準で、ここに無いと
    // Noto も IPA も入れていない実機で明朝がゴシックの fallback に落ちる
    // (2026-08-13、CI の3 OS 化で気づいた製品側の穴)。
    // 書体は日本語名と英語名の両方で名乗ることがあるので、両方書く
    // (resolve は空白・大小文字の揺れは吸うが、言語までは翻訳しない)
    // **名前に言語が出ている書体は、その言語の一覧から選びます**(2026-09-08)。
    // 画面の言語だけで決めると、英語の設定の Mac で「ＭＳ 明朝」の代替が
    // Times New Roman(仮名も漢字も無い)になりました。Linux の CI では
    // Times New Roman が入っていないので、たまたま明朝系に落ちて
    // 気付きませんでした
    let s = script_of_name(name).unwrap_or_else(|| script_of(&default_language()));
    let candidates: &[&str] = match (s, k) {
        (Script::Japanese, Generic::Serif) => &[
            "IPAex明朝", "Noto Serif CJK JP", "BIZ UDP明朝", "BIZ UD明朝", "IPA P明朝", "IPA明朝",
            "ヒラギノ明朝 ProN", "Hiragino Mincho ProN",
            "ヒラギノ明朝 ProN W3", "Hiragino Mincho ProN W3",
            "游明朝", "游明朝体", "Yu Mincho", "ＭＳ 明朝", "MS Mincho",
        ],
        (Script::Japanese, Generic::SansSerif) => &[
            "IPAexゴシック", "Noto Sans CJK JP", "BIZ UDPゴシック", "IPA Pゴシック",
            "ヒラギノ角ゴシック", "Hiragino Sans", "Hiragino Kaku Gothic ProN",
            "ヒラギノ角ゴシック W3", "ヒラギノ角ゴ ProN W3", "Hiragino Kaku Gothic ProN W3",
            "游ゴシック", "Yu Gothic", "メイリオ", "Meiryo", "ＭＳ ゴシック", "MS Gothic",
        ],
        (Script::Korean, Generic::Serif) => {
            &["Noto Serif CJK KR", "NanumMyeongjo", "나눔명조", "바탕", "Batang"]
        }
        (Script::Korean, Generic::SansSerif) => &[
            "Noto Sans CJK KR", "NanumGothic", "나눔고딕",
            "Apple SD Gothic Neo", "맑은 고딕", "Malgun Gothic",
        ],
        (Script::SimplifiedChinese, Generic::Serif) => {
            &["Noto Serif CJK SC", "Source Han Serif SC", "宋体", "SimSun", "STSong"]
        }
        (Script::SimplifiedChinese, Generic::SansSerif) => &[
            "Noto Sans CJK SC", "Source Han Sans SC", "WenQuanYi Micro Hei",
            "PingFang SC", "微软雅黑", "Microsoft YaHei",
        ],
        (Script::TraditionalChinese, Generic::Serif) => {
            &["Noto Serif CJK TC", "Source Han Serif TC", "新細明體", "PMingLiU"]
        }
        (Script::TraditionalChinese, Generic::SansSerif) => &[
            "Noto Sans CJK TC", "Source Han Sans TC",
            "PingFang TC", "微軟正黑體", "Microsoft JhengHei",
        ],
        (_, Generic::Serif) => &[
            "Liberation Serif", "DejaVu Serif", "Noto Serif", "Nimbus Roman",
            "Times New Roman", "Georgia", "Cambria",
        ],
        (_, Generic::SansSerif) => &[
            "Liberation Sans", "DejaVu Sans", "Noto Sans", "Nimbus Sans",
            "Helvetica Neue", "Helvetica", "Arial", "Calibri", "Segoe UI",
        ],
    };
    candidates.iter().find_map(|c| resolve(c))
}

/// The kind of face LibreOffice stands in for a Western face that is not installed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StandIn {
    Serif,
    Sans,
    Mono,
    /// The face of the desktop's own screens
    Ui,
}

/// Faces LibreOffice (through fontconfig) keeps replacing by the same metric-compatible face
/// whatever family type the document declares and whatever its language is. Measured with
/// LibreOffice 25.2.3.2 on odt files that name each of them (2026-11-05): the key is the name
/// in the form of [`norm`], the values are tried in order.
const ODF_METRIC_ALIASES: &[(&str, &[&str])] = &[
    ("timesnewroman", &["Liberation Serif"]),
    ("arial", &["Liberation Sans"]),
    ("helvetica", &["Nimbus Sans", "Liberation Sans"]),
    ("cambria", &["Caladea"]),
    ("calibri", &["Carlito"]),
    ("couriernew", &["Liberation Mono"]),
    ("palatinolinotype", &["P052"]),
    ("centuryschoolbook", &["C059"]),
    // (Measured with 26.8.3.1 on 2026-12-26, declared `roman` and `system`)
    ("century", &["C059"]),
    ("times", &["Nimbus Roman", "Liberation Serif"]),
    ("courier", &["Nimbus Mono PS", "Liberation Mono"]),
];

/// Faces fontconfig gives the default family `system-ui`, which is Cantarell on a GNOME desktop:
/// LibreOffice 26.8.3.1 draws Western text in it when the document gives the face the family type
/// `system` or none. Declared `roman` or `swiss` it is a face like any other (2026-12-26)
const ODF_UI_ALIASES: &[&str] =
    &["Meiryo UI", "Yu Gothic UI", "MS UI Gothic", "Segoe UI", "Microsoft YaHei UI", "Microsoft JhengHei UI"];

/// Faces fontconfig (40-nonlatin.conf) gives the default family `serif` when nothing else asks
/// for a kind. LibreOffice 25.2.3.2 draws one of them in the serif face of the language
/// (Noto Serif CJK JP) when the document gives it the family type `system`, none or
/// `decorative`: the Western face and the East Asian face of a Word file both named
/// `ＭＳ 明朝` were all in Noto Serif CJK, where `ＭＳ Ｐ明朝` gets the sans-serif one
/// (measured 2026-11-11 with the face declared `system`; declared `swiss` or `roman` the
/// declaration decides, as for any face)
const ODF_SERIF_ALIASES: &[&str] =
    &["ＭＳ 明朝", "Kochi Mincho", "Sazanami Mincho", "SimSun", "NanumMyeongjo", "UnBatang", "Baekmuk Batang"];

/// Faces fontconfig (45-latin.conf) calls serif and monospace. They count when the document gives
/// a face neither `roman` nor `swiss` (MEASURED on LibreOffice 26.8.3.1, 2026-12-26: Georgia and
/// Garamond declared `system` are drawn in the serif face, Consolas in the monospace one)
const FC_SERIF: &[&str] = &[
    "Bitstream Vera Serif", "Cambria", "Constantia", "DejaVu Serif", "Elephant", "Garamond", "Georgia",
    "Liberation Serif", "Luxi Serif", "MS Serif", "Nimbus Roman No9 L", "Nimbus Roman",
    "Palatino Linotype", "Thorndale AMT", "Thorndale", "Times New Roman", "Times", "Caladea", "P052",
];
const FC_MONO: &[&str] = &[
    "Andale Mono", "Bitstream Vera Sans Mono", "Consolas", "Courier New", "Courier Std", "Courier",
    "Cumberland AMT", "Cumberland", "DejaVu Sans Mono", "Fixedsys", "Inconsolata", "Liberation Mono",
    "Luxi Mono", "Nimbus Mono L", "Nimbus Mono", "Nimbus Mono PS", "Terminal",
];

fn named_in(list: &[&str], key: &str) -> bool {
    list.iter().any(|n| norm(n) == key)
}

/// The faces to try for a stand-in of this kind, for text in this script, in the order a
/// machine of this OS knows them. On Linux fontconfig's default for the Latin scripts is DejaVu,
/// which LibreOffice takes; Windows and macOS keep the lists of [`default_cands`] and
/// [`serif_cands`].
fn stand_in_cands(s: Script, k: StandIn) -> Vec<&'static str> {
    let cjk = !matches!(s, Script::Cyrillic | Script::Vietnamese | Script::Latin);
    match k {
        StandIn::Serif => {
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            if !cjk {
                return vec!["DejaVu Serif", "Liberation Serif", "Noto Serif", "Nimbus Roman"];
            }
            serif_cands(s).to_vec()
        }
        StandIn::Sans => {
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            if !cjk {
                return vec!["DejaVu Sans", "Liberation Sans", "Noto Sans", "Nimbus Sans"];
            }
            default_cands(s).to_vec()
        }
        // (The CJK faces of the system are its sans-serif ones)
        StandIn::Ui if cjk => stand_in_cands(s, StandIn::Sans),
        StandIn::Ui => {
            let mut v = Vec::new();
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            v.push("Cantarell");
            v.extend(stand_in_cands(s, StandIn::Sans));
            v
        }
        StandIn::Mono => {
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            let own: &[&str] = match s {
                Script::Japanese => &["Noto Sans Mono CJK JP", "IPAexゴシック", "IPAGothic"],
                Script::Korean => &["Noto Sans Mono CJK KR", "NanumGothicCoding"],
                Script::SimplifiedChinese => &["Noto Sans Mono CJK SC"],
                Script::TraditionalChinese => &["Noto Sans Mono CJK TC"],
                _ => &["DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono", "Nimbus Mono PS"],
            };
            #[cfg(target_os = "macos")]
            let own: &[&str] = match s {
                Script::Japanese => &["Osaka-Mono", "Osaka－等幅"],
                Script::Korean => &["AppleGothic"],
                Script::SimplifiedChinese | Script::TraditionalChinese => &["PingFang SC"],
                _ => &["Menlo", "Courier", "Courier New"],
            };
            #[cfg(target_os = "windows")]
            let own: &[&str] = match s {
                Script::Japanese => &["ＭＳ ゴシック", "MS Gothic", "BIZ UDGothic"],
                Script::Korean => &["GulimChe", "Gulim"],
                Script::SimplifiedChinese => &["NSimSun", "SimSun"],
                Script::TraditionalChinese => &["MingLiU"],
                _ => &["Consolas", "Courier New"],
            };
            let _ = cjk;
            own.to_vec()
        }
    }
}

/// **The face LibreOffice draws an odt's Western text in when the face it names is not
/// installed** (2026-11-05). `generic` and `pitch` are what the document declares for that face
/// (`style:font-family-generic`, `style:font-pitch`), and `lang` is the language of the text
/// (`None` is American English).
///
/// Measured with LibreOffice 25.2.3.2 on odt files that name a face that does not exist:
///
/// * A face that fontconfig keeps replacing by a metric-compatible one (Times New Roman,
///   Arial, Helvetica, Cambria, Calibri, Courier New, ...) gets it whatever the document says.
/// * A pitch of `fixed` gives a monospace face, whatever the family type is.
/// * Otherwise `roman` gives a serif face, and any other type (or none) a sans-serif one.
/// * The face is the default of the language: DejaVu for the Latin scripts on this machine,
///   and a Noto CJK face for `ja`, `ko` and `zh`, which has the Latin letters at other widths.
/// * The name of the face is not looked at at all: MS Mincho, Georgia and Garamond are
///   no more serif than Zzyzx.
///
/// `None` when the face is installed, or when no face of the list is: the caller then goes the
/// usual way ([`for_document`]).
pub fn odf_stand_in(name: &str, generic: &str, pitch: &str, lang: Option<&str>) -> Option<&'static Family> {
    if resolve(name).is_some() {
        return None;
    }
    let key = norm(name);
    if let Some((_, partner)) = ODF_METRIC_ALIASES.iter().find(|(n, _)| *n == key) {
        return partner.iter().find_map(|c| resolve(c));
    }
    let s = script_of(lang.unwrap_or("en-US"));
    let stated = matches!(generic, "roman" | "swiss" | "modern");
    let named_serif = !stated && (named_in(ODF_SERIF_ALIASES, &key) || named_in(FC_SERIF, &key));
    let kind = if pitch == "fixed" || (!stated && named_in(FC_MONO, &key)) {
        StandIn::Mono
    } else if !stated && ODF_UI_ALIASES.iter().any(|a| norm(a) == key) {
        StandIn::Ui
    } else if generic == "roman" || named_serif {
        StandIn::Serif
    } else {
        StandIn::Sans
    };
    stand_in_cands(s, kind).into_iter().find_map(resolve)
}

/// **The face that lends an odt's East Asian text the letters its own face has not**: Japanese
/// text in Calibri, say. `name`, `generic` and `lang` are those of the text ([`odf_stand_in`]).
///
/// MEASURED on LibreOffice 26.8.3.1 (2026-12-26) with 21 faces declared `roman`, `swiss` and
/// `system`, in Japanese and in English: `roman` takes the serif face and `swiss` the sans-serif
/// one. Any other declaration leaves it to what fontconfig knows of the name: a serif face, a
/// monospace face, and a sans-serif one for the rest. Courier is always monospace. The language
/// makes no difference between `ja` and `en`.
pub fn odf_letters_from(name: &str, generic: &str, lang: Option<&str>) -> Option<&'static Family> {
    let key = norm(name);
    let kind = match generic {
        _ if key == "courier" => StandIn::Mono,
        "roman" => StandIn::Serif,
        "swiss" => StandIn::Sans,
        _ if named_in(FC_SERIF, &key) => StandIn::Serif,
        _ if named_in(FC_MONO, &key) => StandIn::Mono,
        _ => StandIn::Sans,
    };
    let s = match script_of(lang.unwrap_or("ja-JP")) {
        Script::Cyrillic | Script::Vietnamese | Script::Latin => Script::Japanese,
        s => s,
    };
    stand_in_cands(s, kind).into_iter().find_map(resolve)
}

/// 標準の書体の候補を、**この OS で見慣れた順に**並べたもの。
///
/// 先に来た名前から探して、この機械にある最初の1つを使います。名前が
/// 1つも当たらなければ、その言語の字が組める書体から選びます。
///
/// 名前を日本語と英語の両方で書いてあるのは、書体が OS の言語によって
/// 違う名前を名乗るからです([`resolve`] は空白や大小文字の揺れは吸い
/// ますが、名前の翻訳まではしません)。
///
/// ここに並ぶのは**ゴシック(サンセリフ)だけ**です。明朝(セリフ)は
/// [`serif_cands`] にあります。
fn default_cands(s: Script) -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    match s {
        Script::Japanese => &["游ゴシック", "Yu Gothic", "メイリオ", "Meiryo", "ＭＳ Ｐゴシック", "MS PGothic"],
        Script::Korean => &["맑은 고딕", "Malgun Gothic", "굴림", "Gulim"],
        Script::SimplifiedChinese => &["微软雅黑", "Microsoft YaHei", "宋体", "SimSun"],
        Script::TraditionalChinese => &["微軟正黑體", "Microsoft JhengHei", "新細明體", "PMingLiU"],
        Script::Cyrillic | Script::Vietnamese | Script::Latin => {
            &["Calibri", "Segoe UI", "Arial", "Times New Roman"]
        }
    }
    #[cfg(target_os = "macos")]
    match s {
        Script::Japanese => &[
            "ヒラギノ角ゴシック", "Hiragino Sans", "Hiragino Kaku Gothic ProN",
            // 重さつきの名前(上の serif_cands と同じ理由)
            "ヒラギノ角ゴシック W3", "ヒラギノ角ゴ ProN W3", "Hiragino Kaku Gothic ProN W3",
        ],
        Script::Korean => &["Apple SD Gothic Neo", "애플 SD 산돌고딕 Neo", "AppleGothic"],
        Script::SimplifiedChinese => &["PingFang SC", "苹方-简", "Heiti SC", "STHeiti"],
        Script::TraditionalChinese => &["PingFang TC", "蘋方-繁", "Heiti TC"],
        Script::Cyrillic | Script::Vietnamese | Script::Latin => {
            &["Helvetica Neue", "Helvetica", "Arial", "Lucida Grande"]
        }
    }
    // Linux と、その他(Android は Noto が標準で居ます)
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    match s {
        Script::Japanese => &["Noto Sans CJK JP", "IPAexゴシック", "BIZ UDPゴシック", "IPA Pゴシック"],
        Script::Korean => &["Noto Sans CJK KR", "NanumGothic", "나눔고딕", "UnDotum"],
        Script::SimplifiedChinese => &["Noto Sans CJK SC", "Source Han Sans SC", "WenQuanYi Micro Hei"],
        Script::TraditionalChinese => &["Noto Sans CJK TC", "Source Han Sans TC", "WenQuanYi Micro Hei"],
        Script::Cyrillic | Script::Vietnamese | Script::Latin => {
            &["Liberation Sans", "DejaVu Sans", "Noto Sans", "Nimbus Sans"]
        }
    }
}

/// **明朝(セリフ)の候補**を、言語ごとに並べたもの。
///
/// [`default_cands`] と同じ役ですが、そちらはゴシックしか並んでいません。
/// 2026-08-30 まで明朝の候補が無く、本文の書体は必ず全体の走査に落ちて
/// いました。走査は「ラテン文字が組める明朝の先頭」を拾うので、英語の
/// 文書の本文に **BIZ UDP明朝**(日本語の書体)が入っていました。中国語
/// と韓国語も、その言語の書体ではない物が入っていました。
fn serif_cands(s: Script) -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    match s {
        Script::Japanese => &["游明朝", "Yu Mincho", "ＭＳ Ｐ明朝", "MS PMincho"],
        Script::Korean => &["바탕", "Batang", "궁서", "Gungsuh"],
        Script::SimplifiedChinese => &["宋体", "SimSun", "新宋体", "NSimSun"],
        Script::TraditionalChinese => &["新細明體", "PMingLiU", "細明體", "MingLiU"],
        Script::Cyrillic | Script::Vietnamese | Script::Latin => {
            &["Times New Roman", "Georgia", "Cambria"]
        }
    }
    #[cfg(target_os = "macos")]
    match s {
        // **重さつきの名前も並べます。** Mac のヒラギノは家族の名前に
        // W3 / W6 が付いていて(「ヒラギノ明朝 ProN W3」)、重さ無しの名前では
        // 引けません。引けないと明朝の候補が1つも当たらず、docx のテーマの
        // 東アジアの書体が Times New Roman になっていました(2026-09-08、
        // Mac で Word と並べて見つけた)
        Script::Japanese => &[
            "ヒラギノ明朝 ProN", "Hiragino Mincho ProN",
            "ヒラギノ明朝 ProN W3", "Hiragino Mincho ProN W3", "YuMincho",
        ],
        Script::Korean => &["AppleMyungjo", "Apple SD Gothic Neo"],
        Script::SimplifiedChinese => &["Songti SC", "宋体-简", "STSong"],
        Script::TraditionalChinese => &["Songti TC", "宋体-繁", "LiSong Pro"],
        Script::Cyrillic | Script::Vietnamese | Script::Latin => {
            &["Times New Roman", "Georgia", "Palatino"]
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    match s {
        Script::Japanese => &["Noto Serif CJK JP", "IPAex明朝", "BIZ UDP明朝", "IPA P明朝"],
        Script::Korean => &["Noto Serif CJK KR", "Baekmuk Batang", "은 바탕"],
        Script::SimplifiedChinese => &["Noto Serif CJK SC", "Source Han Serif SC", "AR PL SungtiL GB"],
        Script::TraditionalChinese => {
            &["Noto Serif CJK TC", "Source Han Serif TC", "AR PL Mingti2L Big5"]
        }
        Script::Cyrillic | Script::Vietnamese | Script::Latin => {
            &["Liberation Serif", "DejaVu Serif", "Noto Serif", "Nimbus Roman"]
        }
    }
}

/// **その言語の標準の書体。** 文書もテンプレートも書体を言っていないとき、
/// これを使います。
///
/// 日本語の書体を決め打ちにしていた時期がありますが、それは誤りでした
/// (2026-08-26 発注者「標準フォントは、os と言語によって変えないと
/// いけない」)。韓国語の画面で日本語の書体を出すと、ハングルが豆腐に
/// なります。
/// **役ごとの既定の書体**(見出しはゴシック、本文は明朝)。
///
/// 文書は役で書体を変えます(2026-08-26 発注者「タイトルはゴシック、
/// 本文は明朝、コードは等幅」)。[`default_family`] は役を持たない
/// 「その言語の既定」なので、役が要るときはこちらを使います。
///
/// 機械に無ければ `None`。呼ぶ側が名前を決めます。
pub fn default_generic(lang: &str, g: Generic) -> Option<&'static Family> {
    let s = script_of(lang);
    // 役に合う候補の一覧から探します。明朝を頼まれてゴシックの一覧を
    // 引いても当たらないので、必ず全体の走査に落ちていました(2026-08-30)
    let cands: &[&str] = match g {
        Generic::Serif => serif_cands(s),
        _ => default_cands(s),
    };
    for c in cands {
        if let Some(f) = resolve(c) {
            if read_generic(&f.name) == Some(g) {
                return Some(f);
            }
        }
    }
    // 候補に無ければ、その言語の字が組める物から系統で選びます。
    //
    // **その言語の書体を先に見ます。** ラテン文字は日本語の書体でも
    // 組めてしまうので、ただ走査すると英語の文書の本文が BIZ UDP明朝に
    // なりました。日本語・中国語・韓国語の書体でない物を先に見ます
    let other_family = |f: &&Family| match s {
        Script::Cyrillic | Script::Vietnamese | Script::Latin => {
            f.japanese || f.han || f.hangul
        }
        _ => false,
    };
    let au = |f: &&Family| f.covers(s) && read_generic(&f.name) == Some(g);
    list()
        .iter()
        .find(|f| au(f) && f.regular && !other_family(f))
        .or_else(|| list().iter().find(|f| au(f) && !other_family(f)))
        .or_else(|| list().iter().find(|f| au(f) && f.regular))
        .or_else(|| list().iter().find(au))
}

pub fn default_family(lang: &str) -> Option<&'static Family> {
    let s = script_of(lang);
    for c in default_cands(s) {
        if let Some(f) = resolve(c) {
            return Some(f);
        }
    }
    // 名前で当たらないときは、**その言語の字が組める書体**から。
    // 素の字面を先に見るのは、太字だけ入っている機械で全部太字に
    // ならないためです
    list()
        .iter()
        .find(|f| f.regular && f.covers(s))
        .or_else(|| list().iter().find(|f| f.covers(s)))
        // その言語の字が1つも無ければ、せめて字が出る物を返します。
        // 豆腐にはなりますが、何も出ないよりは直す手がかりになります
        .or_else(|| list().iter().find(|f| f.regular))
}

/// The name of a face on this machine that draws the check boxes (U+2610 and U+2611), or `None`.
///
/// Japanese faces often lack them (Noto Sans CJK has no U+2610), and neither the screen nor the
/// print falls back from face to face, so a task list item showed no box at all (2026-11-24).
/// Faces that are known to have them come first; any other regular face that has both is the
/// last choice. The answer is found once.
pub fn symbol_face() -> Option<&'static str> {
    static CACHE: OnceLock<Option<&'static str>> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let has_boxes = |f: &Family| MetricFace::open(f).is_some_and(|m| m.has_glyph('\u{2610}') && m.has_glyph('\u{2611}'));
        for name in ["Segoe UI Symbol", "Apple Symbols", "DejaVu Sans", "Noto Sans Symbols 2", "Noto Sans Symbols2", "MS Gothic", "ＭＳ ゴシック"] {
            if let Some(f) = resolve(name).filter(|f| has_boxes(f)) {
                return Some(f.name.as_str());
            }
        }
        list().iter().find(|f| f.regular && has_boxes(f)).map(|f| f.name.as_str())
    })
}

/// 文書が書体を指定していないとき、あるいは指定されたものが無いときに使う。
/// 言語は [`set_default_language`] で入れた物を見ます。
pub fn fallback() -> Option<&'static Family> {
    default_family(&default_language())
}

/// The sorted Unicode code points that the face really has a glyph for (the cmap, not the
/// OS/2 range bits, which list blocks a font does not fill). It is cached per face and
/// computed on first use, because a CJK font has about 20 000 codes.
pub fn codepoints(f: &Family) -> &'static [u32] {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<(std::path::PathBuf, u32), &'static [u32]>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (f.path.clone(), f.index);
    if let Some(v) = cache.lock().ok().and_then(|c| c.get(&key).copied()) {
        return v;
    }
    let mut codes: Vec<u32> = Vec::new();
    if let Ok(data) = load(f) {
        if let Ok(face) = ttf_parser::Face::parse(&data, 0) {
            if let Some(cmap) = face.tables().cmap {
                for st in cmap.subtables.into_iter().filter(|s| s.is_unicode()) {
                    st.codepoints(|c| codes.push(c));
                }
            }
        }
    }
    codes.sort_unstable();
    codes.dedup();
    let leaked: &'static [u32] = Box::leak(codes.into_boxed_slice());
    if let Ok(mut c) = cache.lock() {
        c.insert(key, leaked);
    }
    leaked
}

/// A face opened to size lines by its vertical metrics and to tell which of
/// several fonts draws a character (what a toolkit that falls back from font
/// to font needs). The ascent and descent are the `hhea` values, in em, as
/// FreeType reports them.
pub struct MetricFace {
    data: Vec<u8>,
    pub ascent_em: f32,
    /// Positive, below the baseline
    pub descent_em: f32,
}

impl MetricFace {
    pub fn open(f: &Family) -> Option<MetricFace> {
        let data = load(f).ok()?;
        let (ascent_em, descent_em) = {
            let face = ttf_parser::Face::parse(&data, 0).ok()?;
            let upem = face.units_per_em() as f32;
            let hhea = face.raw_face().table(ttf_parser::Tag::from_bytes(b"hhea"))?;
            let a = i16::from_be_bytes(hhea.get(4..6)?.try_into().ok()?) as f32;
            let d = i16::from_be_bytes(hhea.get(6..8)?.try_into().ok()?) as f32;
            (a / upem, -d / upem)
        };
        Some(MetricFace { data, ascent_em, descent_em })
    }

    /// Whether the face has a glyph for the character
    pub fn has_glyph(&self, c: char) -> bool {
        ttf_parser::Face::parse(&self.data, 0).ok().and_then(|f| f.glyph_index(c)).is_some()
    }
}

/// 標準の書体を選ぶときに見る言語。入れていなければ `book::lang` が決めます。
static UI_LANG: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// **既定の言語は処理系に1つしかありません。**
///
/// 試験を並べて回すと、言語を入れ替える試験の値が、書体を見る試験にも
/// 届いてしまいます。入れ替える側も見る側も、この錠を取ってから動きます
/// (2026-08-27 に、回すたびに違う試験が落ちるので気づきました)。
/// **`#[cfg(test)]` にはできません。** それは crate の中だけの印で、
/// 取りたいのは別の crate(`ooxml`)の試験だからです。用紙が言語で変わる
/// ようになった 2026-08-30 から、`ooxml` の試験も取ります
/// (`lang::i18n::LANG_LOCK` と同じ形)
pub static LANG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 錠を取ります。前の試験が落ちて錠が壊れていても、そのまま使います
pub fn lang_lock() -> std::sync::MutexGuard<'static, ()> {
    LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// **画面の言語をエンジンに渡す。**
///
/// エンジンは設定ファイルを読みません(画面にも設定にも依存しないのが
/// このクレートの決まりです)。なので、言語を知っている側から入れます。
/// 呼ばなければ `book::lang::decide` が決めます(環境変数 → 設定 → OS →
/// en)。言語を変えたときも、もう一度呼んでください。
pub fn set_default_language(tag: &str) {
    *UI_LANG.write().expect("言語の錠") = Some(tag.to_string());
    // The column widths of a book whose default font has no name follow
    // the language too: Excel sets such a font in its own default
    book::set_unnamed_digit_em(book::excel_default_digit_em(tag));
}

/// いまエンジンが見ている言語。
pub fn default_language() -> String {
    if let Some(l) = UI_LANG.read().expect("言語の錠").clone() {
        return l;
    }
    // **決め方は book に1本あります**(環境変数 → 設定 → OS → en)。
    // 2026-08-30 まではここが `ja` の決め打ちで、設定も OS も見ていません
    // でした。Python から使うと、ドイツ語の設定にしてある機械でも
    // 日本語の既定で組まれます。
    // **決めた値は控えます**(2026-09-09)。設定のファイルを読むので、寸法の控えの
    // 鍵を作るたびに呼ぶと、ファイルを開く所が組版の 4 割になっていた
    // (Opus Mac の sample: `__open` が 1512)。設定を変えたら起動し直す物なので、
    // 1 回決めれば足りる
    static DECIDED: OnceLock<String> = OnceLock::new();
    DECIDED.get_or_init(|| book::lang::decide(None)).clone()
}

/// 文書の指定を実体に結び付ける。
///
/// 指定された書体が無ければ、**似た書体に置き換えて刷ります**。エラーには
/// しません(2026-08-29 発注者。止まると実用になりません)。返り値の2つめが
/// `false` なら置き換えた印です。画面のように利用者へ伝えられる所では、
/// 置き換えたことを出してください。
pub fn for_document(wanted: Option<&str>) -> Result<(&'static Family, bool), String> {
    if let Some(w) = wanted.filter(|s| !s.is_empty()) {
        if let Some(f) = resolve(w) {
            return Ok((f, true));
        }
        // 系統を保った代替(明朝→明朝)を先に。無ければ一般の代替
        if let Some(f) = substitute(w) {
            return Ok((f, false));
        }
        let f = fallback().ok_or_else(|| missing(Some(w)))?;
        return Ok((f, false));
    }
    fallback().map(|f| (f, true)).ok_or_else(|| missing(None))
}

/// **その文書に出てくる字を、全部組める書体を選ぶ。**
///
/// [`for_document`] は言語と名前だけで選びます。それだと、英語の設定の
/// 機械でドイツ語の文書に日本語を1行入れたとき、選ばれた書体が仮名を
/// 持っておらず、**その字だけ紙から消えます**(PDF は字形が無い字を
/// 空白として刷ります)。2026-08-30 に、既定の言語を en にしたときに
/// 出てきました。
///
/// 名前の指定は今までどおり効きます。指定された書体が文中の字を組める
/// なら、そのまま使います。組めない字があるときだけ、組める書体に
/// 換えます。返り値の2つめは [`for_document`] と同じで、指定どおりなら
/// `true` です。
pub fn for_text(
    wanted: Option<&str>,
    text: impl Iterator<Item = char>,
) -> Result<(&'static Family, bool), String> {
    for_need(wanted, scripts_in(text))
}

const SCRIPTS: [Script; 7] = [
    Script::Japanese,
    Script::Korean,
    Script::SimplifiedChinese,
    Script::TraditionalChinese,
    Script::Cyrillic,
    Script::Vietnamese,
    Script::Latin,
];

/// The scripts the pieces of text need a face for, one bit each (see [`for_mask`])
pub fn script_mask<'a>(texts: impl Iterator<Item = &'a str>) -> u8 {
    let mut v: Vec<Script> = Vec::new();
    for t in texts {
        if !t.is_ascii() {
            add_scripts(&mut v, t);
        }
    }
    v.iter().fold(0u8, |m, s| m | 1 << SCRIPTS.iter().position(|x| x == s).unwrap_or(0))
}

/// [`for_text`] from the OR of the [`script_mask`] of the text of the document
pub fn for_mask(wanted: Option<&str>, mask: u8) -> Result<(&'static Family, bool), String> {
    let need: Vec<Script> = SCRIPTS.iter().enumerate().filter(|(i, _)| mask >> i & 1 == 1).map(|(_, s)| *s).collect();
    for_need(wanted, need)
}

fn for_need(wanted: Option<&str>, need: Vec<Script>) -> Result<(&'static Family, bool), String> {
    let (f, exact) = for_document(wanted)?;
    if need.iter().all(|s| f.covers(*s)) {
        return Ok((f, exact));
    }
    // 系統(明朝・ゴシック・等幅)は保ったまま、字が足りる物を探します
    // A replacement such as Caladea (for Cambria) tells nothing by its name;
    // the name the document asked for does. With no kind at all, the first
    // face that sets Japanese was Unifont, a bitmap face, and every cell of
    // an ods that names Cambria came out as black blocks (2026-10-17)
    let g = read_generic(&f.name).or_else(|| wanted.and_then(read_generic));
    let ok = |c: &&Family| need.iter().all(|s| c.covers(*s));
    // Word draws Japanese that the named face cannot show in ＭＳ 明朝: its
    // PDF of a document whose theme fonts are Times New Roman and Helvetica
    // Neue embeds MS-Mincho for every Japanese run, headings included
    // (2026-09-20, sample/事業のご報告.docx). We used to take the first
    // serif face in the list that covers Japanese, HGP明朝E, which is bold
    if need.contains(&Script::Japanese) {
        if let Some(c) = resolve("ＭＳ 明朝").filter(|c| ok(c)) {
            return Ok((c, false));
        }
    }
    let pick = list()
        .iter()
        .find(|c| c.regular && read_generic(&c.name) == g && ok(c))
        .or_else(|| list().iter().find(|c| c.regular && ok(c)))
        .or_else(|| list().iter().find(ok));
    Ok(match pick {
        // 換えたので、指定どおりではありません
        Some(c) => (c, false),
        // 全部組める書体が1つも無ければ、元の選択のままにします。
        // 一部が消えますが、勝手に別の言語の書体へ寄せるよりはましです
        None => (f, exact),
    })
}

/// 文中に出てくる字から、要る文字の種類を数え上げます。
///
/// ラテン文字は、記号の付かない ASCII ならどの書体でも組めるので数えません。
/// 記号つき(ä é)から先を [`Script::Latin`] として数えます。
fn scripts_in(text: impl Iterator<Item = char>) -> Vec<Script> {
    let mut v: Vec<Script> = Vec::new();
    let mut last: Option<Script> = None;
    for c in text {
        script_step(&mut v, &mut last, c);
    }
    v
}

/// [`scripts_in`] over a string, adding to `v`
fn add_scripts(v: &mut Vec<Script>, text: &str) {
    let mut last: Option<Script> = None;
    for c in text.chars() {
        script_step(v, &mut last, c);
    }
}

fn script_step(v: &mut Vec<Script>, last: &mut Option<Script>, c: char) {
    let s = match c as u32 {
        0x00..=0x7f => return,
        0x80..=0x24f => Script::Latin,
        0x400..=0x52f => Script::Cyrillic,
        // ベトナム語だけに出る、記号が二重に付く字
        0x1e00..=0x1eff => Script::Vietnamese,
        // 仮名。**漢字より先に見ます** — 仮名があれば日本語です
        0x3040..=0x30ff => Script::Japanese,
        0xac00..=0xd7af | 0x1100..=0x11ff => Script::Korean,
        // 漢字。日本語か中国語かは字では分かれないので、漢字が
        // 組めることだけを求めます
        0x3400..=0x9fff | 0xf900..=0xfaff => Script::SimplifiedChinese,
        _ => return,
    };
    if *last == Some(s) {
        return;
    }
    *last = Some(s);
    if !v.contains(&s) {
        v.push(s);
    }
}

fn missing(wanted: Option<&str>) -> String {
    // **入れてもらう物の名前は言語で変わります。** 韓国語の人に
    // 「fonts-ipaexfont を入れてください」と言っても直りません
    let to_insert = match script_of(&default_language()) {
        Script::Japanese => "fonts-noto-cjk か fonts-ipaexfont",
        Script::Korean => "fonts-noto-cjk か fonts-nanum",
        Script::SimplifiedChinese | Script::TraditionalChinese => "fonts-noto-cjk",
        Script::Cyrillic | Script::Vietnamese | Script::Latin => {
            "fonts-liberation か fonts-dejavu"
        }
    };
    match wanted {
        Some(w) => format!(
            "書体「{w}」がこの機械にありません。代わりに使える書体も見つかりません\
             ({to_insert} を入れてください)"
        ),
        None => format!("使える書体が見つかりません({to_insert} を入れてください)"),
    }
}

/// 実体を読む。
pub fn load(f: &Family) -> Result<Vec<u8>, String> {
    // What we return is a copy, keeping the arrangement where the caller owns it. A face of
    // 10 to 30 MB costs a few milliseconds to copy: a caller that only reads takes
    // [`load_arc`]
    load_arc(f).map(|a| (*a).clone())
}

/// The bytes of a face, shared: the same `Arc` for the same face every time
pub fn load_arc(f: &Family) -> Result<std::sync::Arc<Vec<u8>>, String> {
    // **Cache by path** (2026-09-09), so the same font is not read again for every
    // document and every run
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<(std::path::PathBuf, u32), Arc<Vec<u8>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (f.path.clone(), f.index);
    if let Ok(c) = cache.lock() {
        if let Some(v) = c.get(&key) {
            return Ok(v.clone());
        }
    }
    let data = std::fs::read(&f.path).map_err(|e| format!("{}: {e}", f.path.display()))?;
    // A collection (.ttc) is cut down to the one face the family names.
    // Every reader of these bytes parsed face 0 (2026-09-19): for msgothic.ttc
    // that is MS Gothic, so ＭＳ Ｐゴシック was measured and drawn with the
    // monospaced widths (a full-width space is 0.664em in the P face, 1em in
    // MS Gothic), and the Nagoya loan form wrapped where Word did not
    let data = Arc::new(face_bytes(&data, f.index).unwrap_or(data));
    if let Ok(mut c) = cache.lock() {
        c.insert(key, data.clone());
    }
    Ok(data)
}

/// One face of a TrueType collection as a standalone font. `None` when the
/// data is not a collection or the index is out of range. Table bytes are
/// copied as they are; only the directory offsets are rewritten (the head
/// table's checksum adjustment is left alone, which parsers and PDF readers
/// accept)
pub fn face_bytes(data: &[u8], index: u32) -> Option<Vec<u8>> {
    let be32 = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
    };
    if data.get(0..4)? != b"ttcf" {
        return None;
    }
    let num = be32(8)? as usize;
    if index as usize >= num {
        return None;
    }
    let off = be32(12 + 4 * index as usize)? as usize;
    let num_tables = u16::from_be_bytes(data.get(off + 4..off + 6)?.try_into().ok()?) as usize;
    let mut out = Vec::new();
    out.extend_from_slice(data.get(off..off + 12)?);
    let base = 12 + 16 * num_tables;
    let mut dir = Vec::with_capacity(16 * num_tables);
    let mut body: Vec<u8> = Vec::new();
    for i in 0..num_tables {
        let e = off + 12 + 16 * i;
        let tag = data.get(e..e + 8)?; // tag + checksum
        let toff = be32(e + 8)? as usize;
        let tlen = be32(e + 12)? as usize;
        let table = data.get(toff..toff + tlen)?;
        dir.extend_from_slice(tag);
        dir.extend_from_slice(&((base + body.len()) as u32).to_be_bytes());
        dir.extend_from_slice(&(tlen as u32).to_be_bytes());
        body.extend_from_slice(table);
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
    }
    out.extend_from_slice(&dir);
    out.extend_from_slice(&body);
    Some(out)
}


/// **コードブロックに使う等幅の書体**を、この機械から探す。
///
/// 日本語の入るコードもあるので、和文を持つ物から順に見ます。
/// どれも入っていなければ `None` — *代わりの書体で等幅のふりはしません*。
/// 等幅でない字で組むと桁が揃わず、かえって読みにくくなります。
pub fn monospace() -> Option<&'static Family> {
    const CANDS: &[&str] = &[
        "Noto Sans Mono CJK JP",   // Linux の既定の組み合わせ
        "BIZ UDGothic",            // Windows(等幅の和文)
        "MS Gothic",
        "Osaka-Mono",              // Mac
        "IPAGothic",
        "Noto Sans Mono",          // 和文が無い物は最後
        "DejaVu Sans Mono",
        "Liberation Mono",
        "Courier New",
    ];
    CANDS.iter().find_map(|n| resolve(n))
}

/// Has the family a run names (or the replacement [`for_document`] picks) a glyph for `ch`?
/// `true` when the family cannot be read: the caller then leaves the letter where it is.
/// The answers are cached.
pub fn family_has(font: &str, ch: char) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<(String, char), bool>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (plain_name(font).to_string(), ch);
    if let Some(v) = cache.lock().ok().and_then(|c| c.get(&key).copied()) {
        return v;
    }
    let v = for_document(Some(&key.0)).ok().is_none_or(|(f, _)| covers(f, std::iter::once(ch)));
    if let Ok(mut c) = cache.lock() {
        c.insert(key, v);
    }
    v
}

/// Has the face a glyph for every one of `text`? `true` when the face cannot be read
pub fn covers(f: &Family, mut text: impl Iterator<Item = char>) -> bool {
    let Ok(data) = load_arc(f) else { return true };
    // `load_arc` cuts a collection down to the one face, so the index is always 0 here.
    // With `f.index` every face but the first of a .ttc could not be read and was said to
    // have every letter: on macOS the Japanese of a shape was drawn in Helvetica Neue
    let Ok(face) = ttf_parser::Face::parse(&data, 0) else { return true };
    text.all(|c| c.is_control() || face.glyph_index(c).is_some())
}

/// The letters a face has, one bit for each code point
pub struct Letters(Vec<u64>);

impl Letters {
    pub fn has(&self, c: char) -> bool {
        self.0.get(c as usize / 64).is_some_and(|w| w >> (c as usize % 64) & 1 == 1)
    }
}

/// The letters of the face a laid-out run names (its regular face; the bold and italic faces of
/// a family have the same ones). `None` when this machine has no such face. Kept per name.
pub fn letters_of(name: &str) -> Option<std::sync::Arc<Letters>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashMap<String, Option<Arc<Letters>>>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    if let Some(v) = seen.lock().ok()?.get(name) {
        return v.clone();
    }
    let made = (|| {
        let data = load_arc(resolve(plain_name(name))?).ok()?;
        let face = ttf_parser::Face::parse(&data, 0).ok()?;
        let mut bits = vec![0u64; 0x11_0000 / 64];
        for t in face.tables().cmap?.subtables.into_iter().filter(|t| t.is_unicode()) {
            t.codepoints(|c| {
                if t.glyph_index(c).is_some_and(|g| g.0 != 0) {
                    if let Some(w) = bits.get_mut(c as usize / 64) {
                        *w |= 1 << (c % 64);
                    }
                }
            });
        }
        Some(Arc::new(Letters(bits)))
    })();
    seen.lock().ok()?.insert(name.to_string(), made.clone());
    made
}

/// **The advance of one letter (em) in the face a run is drawn in**: the family the run names
/// (or the replacement [`for_document`] picks), in the bold and italic face of that family
/// ([`face_for_weight`]); a letter the face lacks (a Japanese letter in a Latin face) is
/// measured in the face [`for_text`] picks for it, as the drawing does. A face whose half-width
/// advance is replaced ([`half_width_em`]) gives that advance for U+0020..U+007E. `None` when no
/// face can be read, and the caller counts an estimate. The values are cached.
pub fn letter_advance_em(font: Option<&str>, bold: bool, italic: bool, ch: char) -> Option<f32> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Key = (String, bool, bool, char);
    static CACHE: OnceLock<Mutex<HashMap<Key, Option<f32>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key: Key = (font.unwrap_or("").to_string(), bold, italic, ch);
    if let Some(v) = cache.lock().ok().and_then(|c| c.get(&key).copied()) {
        return v;
    }
    // A name with [`PALT_MARK`] takes the `palt` widths of kana
    let marked = font.is_some_and(has_palt_mark);
    let unmarked = font.map(without_palt_mark);
    let adv = |f: &Family, b: bool, i: bool| -> Option<f32> {
        let f = face_for_weight(&f.name, b, i).unwrap_or(f);
        let data = load_arc(f).ok()?;
        let face = ttf_parser::Face::parse(&data, 0).ok()?;
        let g = face.glyph_index(ch)?;
        let palt = if marked && is_kana(ch) { KanaPalt::of(&face) } else { None };
        let change = palt.map_or(0, |p| p.adjustment(ch).1);
        Some((i32::from(face.glyph_hor_advance(g)?) + change) as f32 / face.units_per_em() as f32)
    };
    let name = unmarked.as_deref().filter(|s| !s.is_empty());
    let v = (|| {
        if let Some(em) = name.and_then(half_width_em) {
            if (' '..='~').contains(&ch) {
                return Some(em);
            }
        }
        let (f, _) = for_document(name).ok()?;
        adv(f, bold, italic).or_else(|| {
            let (g, _) = for_text(name, std::iter::once(ch)).ok()?;
            adv(g, bold, italic)
        })
    })();
    if let Ok(mut c) = cache.lock() {
        c.insert(key, v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A face that is not the first of its collection is asked for its own letters
    #[test]
    fn covers_reads_the_later_faces_of_a_collection() {
        let Some((f, ttf)) = list().iter().filter(|f| f.latin && !f.han)
            .find_map(|f| Some((f, load(f).ok().filter(|d| d.starts_with(&[0, 1, 0, 0]))?))) else { return };
        // A collection of two entries that both point at the one face, whose table offsets
        // move by the length of the header
        let head = 20u32;
        let mut ttc = b"ttcf\0\x01\0\0".to_vec();
        for v in [2, head, head] {
            ttc.extend(v.to_be_bytes());
        }
        ttc.extend(&ttf);
        for k in 0..u16::from_be_bytes([ttf[4], ttf[5]]) as usize {
            let at = 12 + k * 16 + 8;
            let off = u32::from_be_bytes(ttf[at..at + 4].try_into().unwrap()) + head;
            ttc[head as usize + at..head as usize + at + 4].copy_from_slice(&off.to_be_bytes());
        }
        let path = std::env::temp_dir().join(format!("covers_later_face_{}.ttc", std::process::id()));
        std::fs::write(&path, &ttc).unwrap();
        for index in [0, 1] {
            let g = Family { path: path.clone(), index, ..f.clone() };
            assert!(covers(&g, "Aé".chars()), "{} {index}", f.name);
            assert!(!covers(&g, "混".chars()), "{} {index}", f.name);
        }
        let _ = std::fs::remove_file(&path);
    }

    /// The cmap gives the exact codes of a face: 〒 is in a Japanese face and a private use code is not
    #[test]
    fn codepoints_lists_what_the_cmap_has() {
        let Some(f) = list().iter().find(|f| f.regular && f.japanese) else { return };
        let codes = codepoints(f);
        assert!(codes.windows(2).all(|w| w[0] < w[1]), "sorted and unique");
        assert!(codes.binary_search(&0x3012).is_ok(), "{} has 〒", f.name);
        assert!(codes.binary_search(&0xE000).is_err());
        assert!(std::ptr::eq(codes, codepoints(f)), "cached");
    }

    /// The stand-in for a Western face an odt names and the machine lacks follows the declared
    /// family type, the pitch and the language, not the name (LibreOffice 25.2.3.2)
    #[test]
    fn letters_are_lent_by_the_face_of_the_declared_kind() {
        let from = |n: &str, g: &str| odf_letters_from(n, g, Some("ja-JP")).map(|f| f.name.clone());
        let (serif, sans) = (from("Zzyzx Absent", "roman"), from("Zzyzx Absent", "swiss"));
        assert_eq!(from("Calibri", "roman"), serif);
        assert_eq!(from("Cambria", "swiss"), sans);
        assert_eq!((from("Cambria", "system"), from("Calibri", "system")), (serif, sans));
        // The mark names the face that gives the line its height
        assert_eq!(line_face("Noto Sans CJK JP#line=Carlito"), "Carlito");
        assert_eq!(line_face("Carlito"), "Carlito");
        assert_eq!(plain_name("Noto Sans CJK JP#line=Carlito"), "Noto Sans CJK JP");
    }

    #[test]
    fn the_stand_in_of_an_absent_odt_face_follows_its_declaration_and_language() {
        let latin = |g: &str, p: &str| odf_stand_in("Zzyzx Absent", g, p, None);
        if let (Some(serif), Some(sans)) = (latin("roman", ""), latin("swiss", "")) {
            assert_ne!(serif.name, sans.name);
            assert_eq!(read_generic(&serif.name), Some(Generic::Serif));
            assert_eq!(read_generic(&sans.name), Some(Generic::SansSerif));
        }
        // Every type but roman is sans-serif, a missing one too
        for g in ["swiss", "modern", "decorative", "script", "system", ""] {
            assert_eq!(latin(g, "").map(|f| f.name.clone()), latin("swiss", "").map(|f| f.name.clone()));
        }
        // The pitch wins over the type
        if let Some(m) = latin("roman", "fixed") {
            // A monospace face of the machine: DejaVu Sans Mono, Courier, Consolas on Windows, Menlo on a Mac
            let n = m.name.to_lowercase();
            assert!(["mono", "courier", "consolas", "menlo"].iter().any(|k| n.contains(k)), "{}", m.name);
            assert_eq!(latin("swiss", "fixed").map(|f| f.name.clone()), Some(m.name.clone()));
        }
        // The name is not looked at: a name that says Mincho is as sans-serif as any other
        assert_eq!(
            odf_stand_in("Some Mincho", "swiss", "", None).map(|f| f.name.clone()),
            latin("swiss", "").map(|f| f.name.clone())
        );
        // A Japanese language takes a face that sets Japanese
        for g in ["roman", "swiss"] {
            if let Some(f) = odf_stand_in("Zzyzx Absent", g, "", Some("ja-JP")) {
                assert!(f.covers(Script::Japanese), "{}", f.name);
            }
        }
        if let (Some(a), Some(b)) = (
            odf_stand_in("Zzyzx Absent", "roman", "", Some("ja-JP")),
            odf_stand_in("Zzyzx Absent", "swiss", "", Some("ja-JP")),
        ) {
            assert_ne!(a.name, b.name);
        }
    }

    /// A face fontconfig names `serif` by default is drawn in the serif face when the document
    /// declares it `system`, and by the declaration when it declares `swiss` (2026-11-11)
    #[test]
    fn a_face_fontconfig_calls_serif_follows_that_only_without_a_declared_kind() {
        let ja = Some("ja-JP");
        let (sys, swiss, plain) = (
            odf_stand_in("ＭＳ 明朝", "system", "", ja),
            odf_stand_in("ＭＳ 明朝", "swiss", "", ja),
            odf_stand_in("ＭＳ Ｐ明朝", "system", "", ja),
        );
        if let (Some(a), Some(b), Some(c)) = (sys, swiss, plain) {
            assert_ne!(a.name, b.name);
            assert_eq!(b.name, c.name);
        }
    }

    /// Faces fontconfig keeps replacing by a metric-compatible face keep it, and a face that is
    /// installed is not replaced at all
    #[test]
    fn a_metric_compatible_alias_or_an_installed_face_is_left_to_the_usual_way() {
        for (name, to) in [("Calibri", "Carlito"), ("Cambria", "Caladea"), ("Times New Roman", "Liberation Serif")] {
            if resolve(name).is_none() {
                match (odf_stand_in(name, "swiss", "", Some("ja-JP")), resolve(to)) {
                    (Some(f), Some(t)) => assert_eq!(f.name, t.name),
                    (None, None) => {}
                    (a, b) => panic!("{name}: {:?} {:?}", a.map(|f| &f.name), b.map(|f| &f.name)),
                }
            }
        }
        if let Some(f) = list().first() {
            assert!(odf_stand_in(&f.name, "roman", "fixed", None).is_none());
        }
    }

    /// Excel's `#` in Yu Gothic, by name in any of its spellings
    #[test]
    fn the_hash_width_of_yu_gothic_is_known() {
        assert_eq!(hash_em_named("游ゴシック"), Some(0.587));
        assert_eq!(hash_em_named("Yu Gothic"), Some(0.587));
        assert_eq!(hash_em_named("Arial"), None);
        assert!(hash_em_face("游ゴシック", true).unwrap() > hash_em_face("游ゴシック", false).unwrap());
    }

    /// A stand-in for a folder that waits on a privacy prompt: the call
    /// blocks until the test lets it go. The helper returns after the
    /// limit instead of waiting with it
    #[test]
    fn a_blocking_read_gives_up_after_the_limit() {
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let start = std::time::Instant::now();
        let got = run_with_timeout(std::time::Duration::from_millis(200), move || {
            let _ = wait.recv();
            1
        });
        assert_eq!(got, None);
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        let _ = release.send(());
        // A call that answers in time keeps its result
        assert_eq!(run_with_timeout(std::time::Duration::from_secs(2), || 7), Some(7));
    }

    /// Only Group Containers paths go through the guarded scan
    #[test]
    fn group_containers_are_guarded() {
        assert!(may_block(Path::new(
            "/Users/a/Library/Group Containers/UBF8T346G9.Office/FontCache/4/CloudFonts"
        )));
        assert!(!may_block(Path::new("/Users/a/Library/Fonts")));
        assert!(!may_block(Path::new("/System/Library/Fonts")));
    }

    /// A regular-script face takes a Mincho face's place
    #[test]
    fn a_kaisho_face_is_read_as_serif() {
        assert!(matches!(read_generic("HG正楷書体-PRO"), Some(Generic::Serif)));
        assert!(matches!(read_generic("HGP正楷書体"), Some(Generic::Serif)));
    }

    /// Word's single line of Hiragino Sans W3 is 1.30 em, with the baseline
    /// 1.03 em below its top, under either name and the PostScript one
    #[test]
    fn hiragino_sans_w3_is_the_measured_height() {
        for n in ["Hiragino Sans W3", "ヒラギノ角ゴシック W3", "HiraginoSans-W3"] {
            assert_eq!(line_em(Some(n)), Some(1.3), "{n}");
            assert_eq!(line_ascent_em(Some(n)), Some(1.03), "{n}");
            let foot = line_foot_em(Some(n)).unwrap();
            assert!((foot - 0.27).abs() < 1e-4, "{n}: {foot}");
        }
    }

    #[test]
    fn general_punctuation_is_a_high_ansi_block() {
        // ECMA-376 17.3.2.26: General Punctuation (2000-206F) takes the
        // East Asian face only under `w:hint="eastAsia"`
        assert!(!east_asian_slot('\u{2013}', false));
        assert!(east_asian_slot('\u{2013}', true));
        // Blocks that are East Asian whatever the hint says
        assert!(east_asian_slot('あ', false));
        assert!(east_asian_slot('漢', false));
        assert!(east_asian_slot('、', false));
        assert!(east_asian_slot('Ａ', false));
        // ASCII and the accented Latin letters are not
        assert!(!east_asian_slot('A', true));
        assert!(!east_asian_slot('é', false));
        // A run takes the East Asian face as soon as one character asks
        assert!(!east_asian_text(" – December 20", false));
        assert!(east_asian_text("March 三月", false));
    }

    #[test]
    fn can_count_the_fonts_on_this_machine() {
        let all = list();
        assert!(!all.is_empty(), "1つも見つからない");
        assert!(all.iter().any(|f| f.japanese), "日本語が組めるものが無い");
    }

    #[test]
    fn the_name_is_the_typeface_not_the_file() {
        // 「ipaexg」ではなく「IPAexゴシック」、「NotoSansCJK-Regular」ではなく
        // 「Noto Sans CJK JP」と名乗らせる。
        //
        // **特定の書体を要求しない。** 以前は IPAexゴシックを expect していたが、
        // それはこの機械に入っていただけで、試験したい性質(名前を name テーブル
        // から取っているか)とは関係がない。CI(fonts-noto-cjk しか無い)で落ちた
        // ので、**入っている書体のどれかで**同じ性質を見る形に改めた(2026-08-10)。
        // 隣の 同名なら素の字面を採る が最初からこの作法だった
        let all = list();
        let witness = all
            .iter()
            .find(|f| f.japanese && f.path.file_stem().is_some_and(|s| s.to_string_lossy() != f.name));
        let f = witness.expect(
            "日本語の書体が1つも無いか、どれもファイル名をそのまま書体名にしている\
             (fonts-noto-cjk か fonts-ipaexfont を入れてください)",
        );
        assert!(f.japanese);
        // 名前に拡張子や連番が混じっていないこと(ファイル名を切っただけの疑い)
        assert!(!f.name.contains(".ttf") && !f.name.contains(".otf") && !f.name.contains(".ttc"),
            "書体名にファイルの拡張子が混じっている: {}", f.name);
    }

    /// **代替は字送りまで合わせる。**
    ///
    /// 系統(明朝/ゴシック)だけ合わせていたので、ＭＳ 明朝の表に IPAex明朝
    /// が当たっていました。ＭＳ 明朝は半角95字すべてが 0.500em の固定幅、
    /// IPAex明朝は proportional で数字が 0.618em です。24% 太いので、桁の
    /// 多い表では数が隣の欄へはみ出していました(総務省の給与所得の第1表、
    /// 2026-08-31)。
    ///
    /// 0.500em は、国税庁の PDF に埋め込まれていた本物の ＭＳ 明朝を
    /// 測った値です。
    #[test]
    fn a_replacement_keeps_the_advance_width() {
        let _lock = lang_lock();
        set_default_language("ja");
        let mut looked = 0;
        for (old_one, partner) in SAME_WIDTH {
            let Some(expected) = partner.iter().find_map(|c| resolve(c)) else {
                continue; // この機械に相手がいない
            };
            let came = substitute(old_one).expect("代替が返らない");
            assert_eq!(came.name, expected.name, "{old_one} に {} が当たった", came.name);
            looked += 1;
        }
        assert!(looked > 0, "字送りの合う書体が1つも入っていない");
        // 梅フォントは ＭＳ の4つと1字ずつ一致します。数字とカンマで見ます
        // (本物は 07 と 01 の PDF に埋め込まれていたものを測りました)
        for (the_name, digit_width, comma_width) in [
            ("梅明朝", 0.500, 0.500),
            ("梅ゴシック", 0.500, 0.500),
            ("梅P明朝", 0.500, 0.305),
            ("梅Pゴシック", 0.500, 0.203),
        ] {
            let Some(f) = resolve(the_name) else { continue };
            let d = load(f).expect("読めない");
            let face = ttf_parser::Face::parse(&d, 0).expect("解けない");
            let em = face.units_per_em() as f32;
            let width = |c: char| {
                face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)).map(|a| a as f32 / em)
            };
            let s0 = width('0').expect("0 が無い");
            let sk = width(',').expect("カンマが無い");
            assert!((s0 - digit_width).abs() < 0.002, "{the_name} の数字が {s0}em(本物は {digit_width}em)");
            assert!((sk - comma_width).abs() < 0.002, "{the_name} のカンマが {sk}em(本物は {comma_width}em)");
        }
        // ＭＳ 明朝の相手がいるなら、数字がちょうど半角であること
        if let Some(f) = resolve("IPA明朝") {
            let d = load(f).expect("読めない");
            let face = ttf_parser::Face::parse(&d, 0).expect("解けない");
            let em = face.units_per_em() as f32;
            let width = face
                .glyph_index('0')
                .and_then(|g| face.glyph_hor_advance(g))
                .expect("0 が無い") as f32
                / em;
            assert!((width - 0.5).abs() < 0.001, "数字が {width}em(本物は 0.500em)");
        }
    }

    /// **漢字と半角で設計の違う書体は、半角を分ける。**
    ///
    /// 日本語の書体の多くは欧文が proportional です。置き替え先1本では
    /// 合いません — IPA明朝は半角が全部 0.500em の等幅、IPAex明朝は
    /// proportional ですが数字が 0.618em(本物は 0.500em)です。
    ///
    /// **測った書体だけを分ける。**
    ///
    /// 一度「日本語の書体はどれも分ける」という規則にしましたが、間違い
    /// でした(2026-08-31)。メイリオ UI の数字は 0.6211em で、ＭＳ Ｐ明朝の
    /// 0.500em とはまるで違います。IPAex明朝の 0.618em が 0.5% しか違わない
    /// ので、**分けないほうが近い**のです。
    #[test]
    fn only_the_faces_that_were_measured_are_split() {
        let _lock = lang_lock();
        set_default_language("ja");
        // 半角の数字が 0.500em に固定されている2つ。測ってあります。
        // **1本で幅の合う相手(梅P明朝など)がいれば分けません**
        for the_name in ["ＭＳ Ｐ明朝", "ＭＳ Ｐゴシック", "MS PMincho", "MS PGothic"] {
            // The real face (a Windows machine) is not split: it has both designs
            if resolve(the_name).is_some() {
                assert!(half_width_stand_in(the_name).is_none(), "{the_name} is installed but was split");
                continue;
            }
            match half_width_stand_in(the_name) {
                Some(f) => assert!(!f.japanese, "{the_name} の半角に日本語の書体を当てた: {}", f.name),
                None => assert!(embedded_family(the_name).is_some(), "{the_name} が分かれも埋まりもしない"),
            }
        }
        // 半角95字が全部 0.500em の等幅。IPA明朝が1字ずつ合うので分けません
        for the_name in ["ＭＳ 明朝", "ＭＳ ゴシック", "MS Mincho", "MS Gothic"] {
            assert!(half_width_stand_in(the_name).is_none(), "{the_name} を分けた");
        }
        // まだ測っていない書体。**当て推量で分けません**。
        // 游とヒラギノは Noto を当てますが(発注者の決め)、分けはしません
        for the_name in ["メイリオ", "Meiryo UI", "游明朝", "游ゴシック", "ヒラギノ明朝 ProN"] {
            assert!(half_width_stand_in(the_name).is_none(), "測っていない {the_name} を分けた");
        }
        // **ヒラギノは名前の頭で見ます。** 名乗りの変種が多いためです
        for (the_name, same_widths) in [
            ("ヒラギノ明朝 ProN", false),
            ("ヒラギノ明朝 Pro W3", false),
            ("Hiragino Mincho ProN", false),
            ("ヒラギノ角ゴシック W3", true),
            ("Hiragino Sans", true),
            ("Hiragino Kaku Gothic ProN", true),
        ] {
            let Some(f) = substitute(the_name) else { continue };
            assert!(f.japanese, "{the_name} に日本語でない書体を当てた: {}", f.name);
            let g = read_generic(the_name);
            assert_eq!(
                g == Some(Generic::SansSerif),
                same_widths,
                "{the_name} の系統を読み違えた: {g:?}"
            );
        }
        // 欧文の書体は元から1本です
        for the_name in ["Arial", "Times New Roman", "Century"] {
            assert!(half_width_stand_in(the_name).is_none(), "{the_name} を分けた");
        }
        // この機械にある書体は、本物が両方の設計を持っているので分けません
        if let Some(f) = list().iter().find(|f| f.japanese && f.regular) {
            assert!(half_width_stand_in(&f.name).is_none(), "{} を分けた", f.name);
        }
    }

    #[test]
    fn for_the_same_name_the_regular_face_wins() {
        // 「BIZ UDPゴシック」を頼んで Bold が返ってはいけない
        for name in ["BIZ UDPゴシック", "IPAexゴシック", "Noto Sans CJK JP"] {
            if let Some(f) = resolve(name) {
                assert!(f.regular, "{name} で太字・斜体を返した: {}", f.path.display());
            }
        }
    }

    /// A replacement that tells nothing by its name (Caladea for Cambria)
    /// takes its kind from the name the document asked for. With no kind the
    /// first face that sets Japanese was Unifont, a bitmap face
    /// (2026-10-17)
    #[test]
    fn japanese_in_cambria_does_not_fall_to_a_bitmap_face() {
        let Ok((f, _)) = for_text(Some("Cambria"), "見積書".chars()) else { return };
        assert!(!f.name.to_lowercase().contains("unifont"), "{}", f.name);
    }

    #[test]
    fn a_name_resolves_to_a_real_font() {
        let first = list().iter().find(|f| f.japanese).unwrap();
        let got = resolve(&first.name).expect("引けない");
        assert_eq!(got.path, first.path);
    }

    #[test]
    fn absorbs_spelling_variation() {
        let first = list().iter().find(|f| f.japanese).unwrap();
        let messy = first.name.to_uppercase().replace(' ', "");
        assert!(resolve(&messy).is_some(), "「{}」を引けない", messy);
    }

    #[test]
    fn a_missing_font_is_substituted_but_reported() {
        let _lang = lang_lock();
        // 落ち先はいまの言語の既定なので、言語を明示します(2026-08-30)
        set_default_language("ja");
        let (f, exact) = for_document(Some("存在しない書体XYZ")).unwrap();
        assert!(!exact, "指定と違う書体なのに、合っていることにした");
        assert!(f.japanese, "英字フォントに落ちている(豆腐になる)");
        *UI_LANG.write().unwrap() = None;
    }

    /// **英語の設定でも、日本語の字は消えない。**
    ///
    /// 2026-08-30 に既定の言語を en にしたとき、英語の既定の書体
    /// (Liberation Sans)には仮名が無いので、PDF から「見本」の2字だけが
    /// 消えました。文中の字を見て選び直します。
    #[test]
    fn japanese_in_an_english_document_still_gets_a_font_that_has_it() {
        let _lang = lang_lock();
        set_default_language("en");
        let (plain, _) = for_text(None, "Hello".chars()).unwrap();
        assert!(!plain.japanese, "英語だけの文書に日本語の書体を選んだ");
        let (mixed, _) = for_text(None, "Hello 見本".chars()).unwrap();
        assert!(mixed.japanese, "仮名と漢字が組めない書体のままだった");
        *UI_LANG.write().unwrap() = None;
    }

    /// **本文の書体は、その言語の書体から選ぶ。**
    ///
    /// 2026-08-30 まで明朝の候補の一覧が無く、本文は必ず全体の走査に
    /// 落ちていました。走査は「ラテン文字が組める明朝の先頭」を拾うので、
    /// 英語の文書の本文に BIZ UDP明朝(日本語の書体)が入っていました。
    /// 手引きの「英語は本文セリフ」と食い違っていた所です。
    #[test]
    fn the_body_font_comes_from_the_language_not_from_japanese() {
        let _lang = lang_lock();
        for lang in ["en", "de", "pt-br", "vi", "ru"] {
            let f = default_generic(lang, Generic::Serif)
                .unwrap_or_else(|| panic!("{lang}: 明朝が見つからない"));
            assert!(
                !f.japanese,
                "{lang} の本文に日本語の書体が入った: {}",
                f.name
            );
            assert_eq!(read_generic(&f.name), Some(Generic::Serif), "{lang}");
        }
        // 見出し(ゴシック)も同じこと
        for lang in ["en", "de", "vi"] {
            let f = default_generic(lang, Generic::SansSerif).expect("ゴシック");
            assert!(!f.japanese, "{lang} の見出しに日本語の書体が入った: {}", f.name);
        }
    }

    /// 指定した書体でその字が組めるなら、換えません
    #[test]
    fn a_font_that_can_set_the_text_is_left_alone() {
        let _lang = lang_lock();
        set_default_language("ja");
        let (f, exact) = for_text(None, "日本語のみ".chars()).unwrap();
        assert!(exact, "換える要が無いのに換えた");
        assert!(f.japanese);
        *UI_LANG.write().unwrap() = None;
    }

    #[test]
    fn with_no_request_it_picks_a_font_that_can_set_japanese() {
        let _lang = lang_lock();
        // **言語を明示します。** 2026-08-30 に既定が en になり、ここを
        // 環境まかせにすると、英語の設定の機械で落ちるようになりました
        set_default_language("ja");
        let (f, exact) = for_document(None).unwrap();
        assert!(exact);
        assert!(f.japanese);
        *UI_LANG.write().unwrap() = None;
    }

    #[test]
    fn a_serif_document_does_not_turn_sans() {
        let _lang = lang_lock();
        // ＭＳ 明朝は Linux に無い。でも代替は明朝系であるべき。
        // 原本が入っている機械(Office の同梱)では原本がそのまま返る
        let (f, exact) = for_document(Some("ＭＳ 明朝")).unwrap();
        if exact {
            return;
        }
        assert!(
            f.name.contains("明朝") || f.name.contains("Serif"),
            "明朝の代替がゴシックになった: {}",
            f.name
        );
        let (g, _) = for_document(Some("ＭＳ ゴシック")).unwrap();
        assert!(
            g.name.contains("ゴシック") || g.name.contains("Sans"),
            "ゴシックの代替が変: {}",
            g.name
        );
    }

    #[test]
    fn the_resolved_font_can_typeset() {
        let _lang = lang_lock();
        // 「日」の幅を見るので、日本語で選びます(2026-08-30 に既定が
        // en になり、環境まかせだと英字の書体が返ってきます)
        set_default_language("ja");
        let (f, _) = for_document(None).unwrap();
        let data = load(f).unwrap();
        let m = crate::Metrics::new(&data).expect("解釈できない");
        let w = m.advance_mm('日', 10.5);
        assert!(w > 3.0 && w < 4.5, "全角の幅がおかしい: {w}mm ({})", f.name);
        *UI_LANG.write().unwrap() = None;
    }
}

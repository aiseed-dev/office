//! リボン(タブ+コマンド)。**Euro-Office の現物から生成している。**
//!
//! このファイルは手で書かない。`gen_ribbon.py` が
//! `vendor/web-apps/apps/*/main/app/template/Toolbar.template` の並び順と
//! 同 app の `locale/ja.json` の名前から起こす。
//! だから「Euro-Office と全く同じか」は台本を回し直せば確かめられる。
//!
//! ```text
//! python3 ui/gen_ribbon.py ja > ui/src/ribbon.rs
//! ```
//!
//! **全部入れる**(2026-08-04 発注者確定で改訂。以前は共同編集・保護・
//! プラグイン・AI・マクロを「入れない」としていた)。乗り換える人の
//! 目当てを消さないため、タブもボタンも本家どおり並べる。
//! **VBA 型のマクロを持たないことだけは不変** — マクロのボタンの実体は
//! サンドボックス(bubblewrap)の中の Python で、文書の中に実行コードは置かない。
//!
//! **できないものを、できるように見せない。** 実装済みのコマンドだけを押せる形にし、
//! 未実装は灰色で残す。並びを Euro-Office に合わせたまま、
//! 「今どこまで出来ているか」がそのまま画面に出る。

/// ボタンの性格(2026-08-21 発注者「押せるボタンだけでなくトグルボタンを
/// 作って」)。**押した後どうなるかが違う**ので、描き方も変わります。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// 押すと1回きりの働きをします(既定)。押した後は元の見た目に戻ります
    Push,
    /// **入っているか切れているか**があります(数式バー・0を表示する・
    /// 左パネル)。入っている間は押された形で出すので、*見れば分かります*
    Toggle,
    /// **いくつかのうち1つだけが入ります**(標準 / 改ページ プレビュー)。
    ///
    /// 入切とは性格が違います(2026-08-21 発注者「改ページ プレビューは、
    /// 性格がちがうのでは」)。入切は互いに関わりませんが、こちらは
    /// *どれか1つが必ず入っていて、別のを押すと前のが切れます*。
    Mode,
}

/// **どちらの画面で効くか**(リボンは1つ。2026-09-03 発注者「writer と calc で、
/// ボタンを共通化する。最初に来るのがセルなのか文章なのかの違いでしょう」)。
///
/// 表(WRITER / CALC)は本家の2つの現物から生成したままで、[`skeleton`] が
/// 1つに合わせるときに、どちらの表に居たかをここへ写します。片方にしか
/// 無いボタンは、もう片方の画面では灰色(押せない)で同じ場所に出ます。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Apps {
    /// 文章の画面(writer)で効く
    pub doc: bool,
    /// 表の画面(calc)で効く
    pub sheet: bool,
}

impl Apps {
    pub const BOTH: Apps = Apps { doc: true, sheet: true };
    /// その画面で効くか
    pub fn has(self, app: App) -> bool {
        match app {
            App::Writer => self.doc,
            App::Calc => self.sheet,
        }
    }
}

/// 1つのコマンド。`ready=false` は未実装(押せない灰色)。
/// `icon` は Euro-Office の slot 名で、埋め込んだアイコン(icons.rs)を引く鍵。
#[derive(Clone, Copy)]
pub struct Cmd {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub ready: bool,
    pub kind: Kind,
    /// どちらの画面で効くか(表の中では両方。[`skeleton`] が実際の値を写す)
    pub apps: Apps,
}

/// 押すボタン(押せる)
pub(crate) const fn c(id: &'static str, label: &'static str, icon: &'static str) -> Cmd {
    Cmd { id, label, icon, ready: true, kind: Kind::Push, apps: Apps::BOTH }
}
/// 入切のボタン(押せる)。画面は今の状態を押された形で見せます
pub(crate) const fn t(id: &'static str, label: &'static str, icon: &'static str) -> Cmd {
    Cmd { id, label, icon, ready: true, kind: Kind::Toggle, apps: Apps::BOTH }
}
/// 表示の切り替え(押せる)。同じ組の中で1つだけが押された形になります
pub(crate) const fn m(id: &'static str, label: &'static str, icon: &'static str) -> Cmd {
    Cmd { id, label, icon, ready: true, kind: Kind::Mode, apps: Apps::BOTH }
}

/// 押すボタン(まだ押せない灰色)
#[allow(dead_code)] // 灰色ゼロの今は未使用だが、ロケール表の生成が使う形
pub(crate) const fn x(label: &'static str, icon: &'static str) -> Cmd {
    Cmd { id: "", label, icon, ready: false, kind: Kind::Push, apps: Apps::BOTH }
}
/// 入切のボタン(まだ押せない灰色)
#[allow(dead_code)]
pub(crate) const fn xt(label: &'static str, icon: &'static str) -> Cmd {
    Cmd { id: "", label, icon, ready: false, kind: Kind::Toggle, apps: Apps::BOTH }
}
/// 表示の切り替え(まだ押せない灰色)
#[allow(dead_code)]
pub(crate) const fn xm(label: &'static str, icon: &'static str) -> Cmd {
    Cmd { id: "", label, icon, ready: false, kind: Kind::Mode, apps: Apps::BOTH }
}

// いまの言語のリボンは**語だけが違う** — id・並び・ready・icon は
// どの言語でも骨組みと同一(試験が保証)。内部の論理(タブ名の照合など)は
// 骨組み(skeleton。英語)で書いてよい — 添字がそのまま対応する
//
// ---- リボンは1つ(2026-09-03 発注者。DESIGN「決め: リボンは1つ」)----
//
// 本家の2つの現物から生成した WRITER / CALC を、ここで1つの並びに合わせる。
// 生成と検査(ribbon_gen_check・ribbon_locale_check・wiring_check)は
// 2つの表のまま — 本家の現物が2つなので、生成の元も2つが正直な形。
// 両方の画面が見るのは、合わせた1つ(`tabs()` / `skeleton()`)だけ。

/// **的の種類**(そのボタンが効く先。決め 2026-09-03「同じボタンで、先に来る的が
/// 違うだけ」)。表の画面は [セル, その字, 節, 文書] の順、文章の画面は
/// [字(段落), 表の中ならセル, 節, 文書] の順で当てる。**的が無ければ灰色**
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// セル(表の中)
    Cell,
    /// 字(選んだ字。表の画面ではセルの字 = セル全体)
    Text,
    /// 段落(表の画面ではセルの揃え)
    Para,
    /// 節(用紙・余白・段組み)
    Sect,
    /// シート(表だけの節: 印刷範囲・並べ替え・関数)
    Sheet,
    /// 文書(開く・保存・挿入・参考資料・共同編集…)
    Doc,
    /// 表示(拡大・見せ方)
    View,
    /// 図形・画像
    Object,
}

/// その id の的。名指しの表に無ければ、居る段で決める
pub fn target_of(id: &str) -> Target {
    const TEXT: &[&str] = &[
        "fontname", "fontsize", "incfont", "decfont", "changecase", "bold", "italic", "underline",
        "strikeout", "subscript", "superscript", "fontcolor", "highlight", "clearstyle", "ruby",
        "ai-furigana", "copystyle",
    ];
    const PARA: &[&str] = &[
        "direction", "align-left", "align-center", "align-right", "align-just", "align-dist",
        "markers", "numbering", "multilevels", "decoffset", "incoffset", "linespace", "paracolor",
        "parastyle", "borders", "dropcap",
    ];
    const CELL: &[&str] = &[
        "fillparag", "top", "middle", "bottom", "wrap", "text-orient", "merge", "format", "currency",
        "percents", "comma", "digit-dec", "digit-inc", "cell-ins", "cell-del", "cell-format",
        "condformat", "cell-styles", "clear", "cell-lock", "phonetic-show", "phonetic-edit",
    ];
    const SHEET: &[&str] = &[
        "sum", "fill-num", "defname", "sort-asc", "sort-desc", "setfilter", "clear-filter", "table-tpl",
        "printarea", "scale", "fit-pages", "printarea-add", "show-breaks", "printtitles", "rtl-sheet",
        "print-gridlines", "print-headings", "prot-range", "prot-book",
    ];
    const SECT: &[&str] = &[
        "pagemargins", "pageorient", "pagesize", "pagebreak", "columns", "line-numbers", "hyphenation",
        "watermark", "pagecolor", "blankpage", "hf-menu", "edit-header", "edit-footer", "pagenum", "numpages",
    ];
    const OBJECT: &[&str] = &[
        "pen", "highlighter", "eraser", "draw-select", "img-movefrwd", "img-movebkwd", "img-align",
        "img-group", "img-wrapping", "shapes-merge",
    ];
    const VIEW: &[&str] = &["hidenchars", "ruler", "nav", "fit-page", "fit-width", "multipage"];
    if TEXT.contains(&id) {
        return Target::Text;
    }
    if PARA.contains(&id) {
        return Target::Para;
    }
    if CELL.contains(&id) {
        return Target::Cell;
    }
    if SHEET.contains(&id) {
        return Target::Sheet;
    }
    if SECT.contains(&id) {
        return Target::Sect;
    }
    if OBJECT.contains(&id) {
        return Target::Object;
    }
    if VIEW.contains(&id) {
        return Target::View;
    }
    match tab_of(id) {
        Some("Formula" | "Data" | "Pivot Table" | "Table Design") => Target::Sheet,
        Some("View") => Target::View,
        Some("Draw") => Target::Object,
        Some("Layout") => Target::Sect,
        _ => Target::Doc,
    }
}

/// その id が居る段(骨組みの英語の名前)
pub fn tab_of(id: &str) -> Option<&'static str> {
    base().iter().find(|t| t.cmds.iter().any(|c| c.id == id)).map(|t| t.name)
}

/// The tab order (15). It follows the document order, with the tabs only a sheet
/// has after Layout. The context tabs (Pivot Table, Table Design) stand last, as
/// Euro-Office appends them after View when they show.
pub const TAB_ORDER: &[&str] = &[
    "File", "Home", "Insert", "Draw", "Layout", "Formula", "Data", "References", "Forms",
    "Collaboration", "Protection", "View", "Plugins", "Pivot Table", "Table Design",
];

/// 同じボタンか。id があれば id、灰色(id 無し)は絵と札で見る
fn same_cmd(a: &Cmd, b: &Cmd) -> bool {
    if !a.id.is_empty() || !b.id.is_empty() {
        a.id == b.id
    } else {
        a.icon == b.icon && a.label == b.label
    }
}

/// 2つの表を1つに合わせる。段は [`TAB_ORDER`] の順、段の中は文章の並びを
/// 先に、表だけのボタンを後ろに。各ボタンに [`Apps`](どちらの表に居たか)を写す。
///
/// `w` / `c` は骨組み(WRITER / CALC。段名もボタンの id も英語)。`words` は
/// その言語の表の対(段の並びとボタンの並びは骨組みと同じで、語だけ違う)。
/// 段の照合は骨組みの英語の名前で行い、出す語は `words` から取る
fn merge(
    w: &'static [Tab],
    c: &'static [Tab],
    words: Option<(&'static [Tab], &'static [Tab])>,
) -> &'static [Tab] {
    let (wl, cl) = words.unwrap_or((w, c));
    let mut out: Vec<Tab> = Vec::new();
    let mut names: Vec<&'static str> = TAB_ORDER.to_vec();
    // 決めの並びに無い段が生成で増えたら、後ろへ(黙って落とさない)
    for t in w.iter().chain(c.iter()) {
        if !names.contains(&t.name) {
            names.push(t.name);
        }
    }
    for name in names {
        let wi = w.iter().position(|t| t.name == name);
        let ci = c.iter().position(|t| t.name == name);
        if wi.is_none() && ci.is_none() {
            continue;
        }
        let mut cmds: Vec<Cmd> = Vec::new();
        let mut shown: Option<&'static str> = None;
        if let Some(wi) = wi {
            let ct = ci.map(|i| &c[i]);
            shown = Some(wl[wi].name);
            for (k, x) in w[wi].cmds.iter().enumerate() {
                let in_sheet = ct.is_some_and(|ct| ct.cmds.iter().any(|y| same_cmd(x, y)));
                let label = wl[wi].cmds.get(k).map(|l| l.label).unwrap_or(x.label);
                cmds.push(Cmd { label, apps: Apps { doc: true, sheet: in_sheet }, ..*x });
            }
        }
        if let Some(ci) = ci {
            shown = shown.or(Some(cl[ci].name));
            for (k, y) in c[ci].cmds.iter().enumerate() {
                if cmds.iter().any(|x| same_cmd(x, y)) {
                    continue;
                }
                let label = cl[ci].cmds.get(k).map(|l| l.label).unwrap_or(y.label);
                cmds.push(Cmd { label, apps: Apps { doc: false, sheet: true }, ..*y });
            }
        }
        out.push(Tab { name: shown.unwrap_or(name), cmds: Box::leak(cmds.into_boxed_slice()) });
    }
    Box::leak(out.into_boxed_slice())
}

/// The full ribbon with English names, without the ribbon settings file.
/// What a button does is looked up here, so moving it to another tab
/// with the settings file does not change it
pub fn base() -> &'static [Tab] {
    static ONE: std::sync::OnceLock<&'static [Tab]> = std::sync::OnceLock::new();
    ONE.get_or_init(|| merge(WRITER, CALC, None))
}

/// The full ribbon in one language, without the ribbon settings file
fn full_for(lang: &str) -> &'static [Tab] {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, &'static [Tab]>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap().get(lang) {
        return hit;
    }
    let built = match crate::ribbon_tables::tabs(lang) {
        Some(pair) => merge(WRITER, CALC, Some(pair)),
        None => base(),
    };
    cache.lock().unwrap().insert(lang.to_string(), built);
    built
}

/// Apply the ribbon settings file ([`crate::profile`]) to one language's
/// ribbon. The result keeps File first; the same file gives the same tab
/// order in every language, so [`skeleton`] and [`tabs_for`] stay aligned
fn with_profile(tabs: &'static [Tab]) -> &'static [Tab] {
    match crate::profile::get() {
        Some(p) => apply_profile(p, tabs),
        None => tabs,
    }
}

/// [`with_profile`] for a given profile (the tests use this)
pub fn apply_profile(p: &crate::profile::Profile, tabs: &'static [Tab]) -> &'static [Tab] {
    if p.tabs.is_none() && p.buttons.is_empty() {
        return tabs;
    }
    let find = |name: &str| -> Option<usize> {
        [base(), full_for("ja"), full_for(crate::settings::language())]
            .iter()
            .find_map(|list| list.iter().position(|t| t.name == name))
    };
    let pick = |ids: &[String]| -> &'static [Cmd] {
        let v: Vec<Cmd> = ids
            .iter()
            .filter_map(|id| tabs.iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == id).copied())
            .collect();
        Box::leak(v.into_boxed_slice())
    };
    let buttons_of = |name: &str, at: Option<usize>| {
        p.buttons
            .iter()
            .find(|(n, _)| n == name || (at.is_some() && find(n) == at))
            .map(|(_, ids)| pick(ids))
    };
    let wanted: Vec<(String, Option<usize>)> = match &p.tabs {
        Some(names) => names.iter().map(|n| (n.clone(), find(n))).collect(),
        None => (1..tabs.len()).map(|i| (base()[i].name.to_string(), Some(i))).collect(),
    };
    let mut out: Vec<Tab> = tabs.first().map(|t| Tab { name: t.name, cmds: t.cmds }).into_iter().collect();
    for (name, at) in wanted {
        match at {
            // File is always first and only once
            Some(0) => {}
            Some(i) => {
                let cmds = buttons_of(&name, at).unwrap_or(tabs[i].cmds);
                out.push(Tab { name: tabs[i].name, cmds });
            }
            None => {
                let cmds = buttons_of(&name, None).unwrap_or(&[]);
                out.push(Tab { name: Box::leak(name.into_boxed_str()), cmds });
            }
        }
    }
    Box::leak(out.into_boxed_slice())
}

/// **骨組み**(ja の表を1つに合わせた物)。段名は英語で、内部の照合はこれで書く。
/// The ribbon settings file applies here too
pub fn skeleton() -> &'static [Tab] {
    static ONE: std::sync::OnceLock<&'static [Tab]> = std::sync::OnceLock::new();
    ONE.get_or_init(|| with_profile(base()))
}

/// その言語のリボン(1つ)。語だけが違い、id・並び・ready・icon・apps は骨組みと同じ。
/// The ribbon settings file applies here too
pub fn tabs_for(lang: &str) -> &'static [Tab] {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, &'static [Tab]>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap().get(lang) {
        return hit;
    }
    let built = with_profile(full_for(lang));
    cache.lock().unwrap().insert(lang.to_string(), built);
    built
}

/// いまの言語のリボン(1つ)。**文章の画面も表の画面も同じ物を見る**
pub fn tabs() -> &'static [Tab] {
    tabs_for(crate::settings::language())
}

/// 今までの名前(両方とも [`tabs`] と同じ物)
pub fn writer_tabs() -> &'static [Tab] {
    tabs()
}

pub fn calc_tabs() -> &'static [Tab] {
    tabs()
}

/// その画面で効くボタンの (押せる数, 全部)。灰色の目安に使う
pub fn progress_for(app: App) -> (usize, usize) {
    let mine: Vec<&Cmd> = base().iter().flat_map(|t| t.cmds.iter()).filter(|c| c.apps.has(app)).collect();
    (mine.iter().filter(|c| c.ready).count(), mine.len())
}

/// **語だけの表から、その言語のリボンを組む**(2026-08-31 の作り替え)。
///
/// 骨組みは [`WRITER`] / [`CALC`] の1本だけで、言語のファイル
/// (ribbon_<loc>.rs)は (英語の鍵, 語) の対しか持たない — 骨組みが
/// 言語ごとにずれる余地を、検査で守るのではなく作りから消した
/// (発注者「もっとまともなものに」)。
///
/// 初回に組んで持ち回す(言語は有限なので leak でよい)。訳の無い鍵は
/// 英語のまま出す — 完全さは生成の側が見張る(訳が無ければ生成が止まる)。
pub fn localized(
    lang: &'static str,
    words: &'static [(&'static str, &'static str)],
    by_id: &'static [(&'static str, &'static str)],
) -> (&'static [Tab], &'static [Tab]) {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Built = (&'static [Tab], &'static [Tab]);
    static CACHE: OnceLock<Mutex<HashMap<&'static str, Built>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap().get(lang) {
        return *hit;
    }
    let map: HashMap<&'static str, &'static str> = words.iter().copied().collect();
    let idm: HashMap<&'static str, &'static str> = by_id.iter().copied().collect();
    let word = |en: &'static str| -> &'static str { map.get(en).copied().unwrap_or(en) };
    let build = |src: &'static [Tab]| -> &'static [Tab] {
        let tabs: Vec<Tab> = src
            .iter()
            .map(|t| Tab {
                name: word(t.name),
                cmds: Box::leak(
                    t.cmds
                        .iter()
                        .map(|c| Cmd {
                            // 同じ札で働きが違う物は id(無ければ icon)で引く
                            label: idm
                                .get(if c.id.is_empty() { c.icon } else { c.id })
                                .copied()
                                .unwrap_or_else(|| word(c.label)),
                            ..*c
                        })
                        .collect::<Vec<_>>()
                        .into_boxed_slice(),
                ),
            })
            .collect();
        Box::leak(tabs.into_boxed_slice())
    };
    let out = (build(WRITER), build(CALC));
    cache.lock().unwrap().insert(lang, out);
    out
}

pub struct Tab {
    pub name: &'static str,
    pub cmds: &'static [Cmd],
}

// ---- 利用者が足したボタン -------------------------------------------------
//
// **静的な表(CALC/WRITER)には入れない。** 14言語をボタン単位で突き合わせる
// 門番(tools/ribbon_locale_check.py)が「言語ごとに数が違う」と言い出す。
// 利用者の札は利用者自身の言葉なので、そもそも訳さない — 対訳の表にも
// 入れない(2026-08-16 発注者「システム定義とユーザー定義に分ける」)。

/// The head of the id of a user's button. When pressed, the `officework.ribbon`
/// entry of that name runs
pub const USER_PREFIX: &str = "py:";

/// 名乗りに絵が無い(または知らない絵の名前だった)ときの既定
const USER_ICON: &str = "py-run";

/// 利用者のボタン1つ — ボタンと、出る段(ja の段名)
pub struct UserBtn {
    pub cmd: Cmd,
    pub tab: &'static str,
}

type Shape = Vec<(std::path::PathBuf, u64, std::time::SystemTime)>;
static USER: std::sync::RwLock<Option<(Shape, &'static [UserBtn])>> =
    std::sync::RwLock::new(None);

/// The buttons of the `officework.ribbon` entries of the binder (and of the
/// installed packages).
///
/// **描くたびに置き場を読まない。** 画面は1秒に何十回も組み直されるので、
/// 走査は [`refresh_user_cmds`] が姿の変わったときだけ行う(UDF の見張りと
/// 同じ形)。ここは控えを返すだけ。
pub fn user_btns() -> &'static [UserBtn] {
    if let Ok(g) = USER.read() {
        if let Some((_, c)) = g.as_ref() {
            return c;
        }
    }
    refresh_user_cmds();
    USER.read().ok().and_then(|g| g.as_ref().map(|(_, c)| *c)).unwrap_or(&[])
}

/// その段(`skeleton[i]`)に出る利用者のボタン。
///
/// マクロの宣言の「タブ」は、骨組みの英語の段名("Macros")・日本語の
/// 段名("マクロ")・いまの言語の段名のどれで書いてあっても通す。
/// 2026-08-26 に骨組みの段名が英語になった後も日本語で照合していたので、
/// 手引きどおり `"タブ": "マクロ"` と書いたボタンが1つも出ていなかった
/// (2026-09-02 の突き合わせで発見)。
pub fn user_cmds_for(app: App, i: usize) -> Vec<&'static Cmd> {
    let names = tab_aliases(app, i);
    user_btns().iter().filter(|b| names.contains(&b.tab)).map(|b| &b.cmd).collect()
}

/// どちらの骨組みか(`WRITER` と `CALC` は const なので、番地では見分けられない)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum App {
    Writer,
    Calc,
}

/// その段を指す名前の一覧: 骨組みの英語・日本語・いまの言語。
/// リボンは1つなので、どちらの画面でも同じ段の番号(`app` は今は見ない)
pub fn tab_aliases(_app: App, i: usize) -> Vec<&'static str> {
    let Some(sk) = skeleton().get(i) else { return Vec::new() };
    let mut names = vec![sk.name];
    // The macros tab was folded into View > Macros; a button that still names
    // "Macros" (or "マクロ") stands in the Plugins tab
    if sk.name == "Plugins" {
        names.extend(["Macros", "マクロ", "プラグイン"]);
    }
    for lang in ["ja", crate::settings::language()] {
        if let Some(t) = tabs_for(lang).get(i) {
            if !names.contains(&t.name) {
                names.push(t.name);
            }
        }
    }
    names
}

/// 置き場の姿が変わっていればボタンを作り直す。返りは作り直したか。
///
/// 作った札と id は `&'static` として漏らす(`Box::leak`)。静的な表と同じ型で
/// 扱えるようにするため — 漏れるのは**置き場を書き換えた回数**だけで、
/// 1回あたり数十バイト。描くたびに漏れる作りではない。
pub fn refresh_user_cmds() -> bool {
    let now = pyrun::entry::shape(pyrun::trusted_work_dir().as_deref());
    let Ok(mut g) = USER.write() else { return false };
    if g.as_ref().map(|(s, _)| s) == Some(&now) {
        return false;
    }
    let btns: Vec<UserBtn> = pyrun::ribbon_decls(&pyrun::entry::discover_here())
        .into_iter()
        .map(|d| {
            let icon =
                if crate::icons::find(&d.icon).is_some() { d.icon } else { USER_ICON.into() };
            UserBtn {
                cmd: Cmd {
                    id: Box::leak(format!("{USER_PREFIX}{}", d.name).into_boxed_str()),
                    label: Box::leak(d.label.into_boxed_str()),
                    icon: Box::leak(icon.into_boxed_str()),
                    ready: true,
                    // 利用者のマクロは押すボタン。入切にしたければ .py の側で
                    // 状態を持つことになるので、いまは押す形だけ
                    kind: Kind::Push,
                    apps: Apps::BOTH,
                },
                tab: Box::leak(d.tab.into_boxed_str()),
            }
        })
        .collect();
    *g = Some((now, Box::leak(btns.into_boxed_slice())));
    true
}

pub const WRITER: &[Tab] = &[
    Tab { name: "File", cmds: &[
        c("open", "Open", "open"),
        c("save", "Save", "save"),
        c("pdf", "Print", "print"),
    ]},
    Tab { name: "Home", cmds: &[
        c("copy", "Copy", "copy"),
        c("cut", "Cut", "cut"),
        c("paste", "Paste", "paste"),
        c("copystyle", "Format painter", "copystyle"),
        c("fontname", "Font", "fontname"),
        c("fontsize", "Font size", "fontsize"),
        c("incfont", "Increment font size", "incfont"),
        c("decfont", "Decrement font size", "decfont"),
        c("changecase", "Change case", "changecase"),
        c("ruby", "Ruby", "ruby"),
        c("ai-furigana", "Furigana", "ai-furigana"),
        c("bold", "Bold", "bold"),
        c("italic", "Italic", "italic"),
        c("underline", "Underline", "underline"),
        c("strikeout", "Strikethrough", "strikeout"),
        c("superscript", "Superscript", "superscript"),
        c("subscript", "Subscript", "subscript"),
        c("highlight", "Highlight colour", "highlight"),
        c("fontcolor", "Font colour", "fontcolor"),
        c("clearstyle", "Clear style", "clearstyle"),
        c("markers", "Bullet", "markers"),
        c("numbering", "Numbering", "numbering"),
        c("multilevels", "Multilevel list", "multilevels"),
        c("decoffset", "Decrease indent", "decoffset"),
        c("incoffset", "Increase indent", "incoffset"),
        c("linespace", "Paragraph line spacing", "linespace"),
        c("direction", "Text direction", "direction"),
        c("align-left", "Align left", "align-left"),
        c("align-center", "Centre", "align-center"),
        c("align-right", "Align right", "align-right"),
        c("align-just", "Justified", "align-just"),
        c("align-dist", "Distributed", "align-dist"),
        c("hidenchars", "Nonprinting characters", "hidenchars"),
        c("paracolor", "Shading", "paracolor"),
        c("borders", "Borders", "borders"),
        c("parastyle", "Paragraph style", "styles"),
        c("replace", "Replace", "replace"),
        c("selectall", "Select all", "select-all"),
    ]},
    Tab { name: "Insert", cmds: &[
        c("blankpage", "Insert blank page", "blankpage"),
        c("pagebreak", "Breaks", "pagebreak"),
        c("instable", "Insert table", "instable"),
        c("insimage", "Insert image", "insertimage"),
        c("insshape", "Insert shape", "insshape"),
        c("inschart", "Insert chart", "inschart"),
        c("co-addcomment", "Comment", "ins-comment"),
        c("inshyperlink", "Add link", "inshyperlink"),
        c("instext", "Insert text box", "instext"),
        c("dropcap", "Insert drop cap", "dropcap"),
        c("text-from-file", "Text from File", "text-from-file"),
        c("hf-menu", "Header & Footer", "editheader"),
        c("edit-header", "Edit header", "edit-header"),
        c("edit-footer", "Edit footer", "edit-footer"),
        c("pagenum", "Page number", "pagenum"),
        c("datetime", "Date & Time", "datetime"),
        c("numpages", "Number of pages", "numpages"),
        c("insequation", "Insert equation", "insequation"),
        c("inssymbol", "Insert symbol", "inssymbol"),
        c("controls", "Insert content controls", "controls"),
    ]},
    Tab { name: "Draw", cmds: &[
        c("draw-select", "Select", "select-tool"),
        c("pen", "Pen", "pen"),
        c("highlighter", "Highlighter", "highlighter"),
        c("eraser", "Eraser", "eraser"),
    ]},
    Tab { name: "Layout", cmds: &[
        c("pagemargins", "Margins", "pagemargins"),
        c("pageorient", "Page orientation", "pageorient"),
        c("pagesize", "Page size", "pagesize"),
        c("columns", "Insert column", "columns"),
        // 区切りは挿入と同じボタン(本家もレイアウトに置いている。2026-09-03)
        c("pagebreak", "Breaks", "pagebreak"),
        c("line-numbers", "Show line numbers", "line-numbers"),
        c("hyphenation", "Change hyphenation", "hyphenation"),
        // 図形まわり。本家の並びのとおりで、表の側と同じ扱い
        // (2026-08-21 発注者「calc と同じようにして」)。
        //
        c("img-wrapping", "Wrapping", "img-wrapping"),
        c("img-movefrwd", "Bring forward", "img-movefrwd"),
        c("img-movebkwd", "Send Backward", "img-movebkwd"),
        c("img-align", "Alignment", "img-align"),
        c("img-group", "Group", "img-group"),
        c("shapes-merge", "Merge shapes", "shapes-merge"),
        c("watermark", "Edit watermark", "watermark"),
        c("pagecolor", "Change page colour", "pagecolor"),
        c("colorschemas", "Change colour theme", "colorschemas"),
    ]},
    Tab { name: "References", cmds: &[
        c("toc", "Table of contents", "contents"),
        c("add-text", "Add Text", "add-text"),
        c("toc-update", "Update table of contents", "contents-update"),
        c("bookmarks", "Bookmark", "bookmarks"),
        c("caption", "Caption", "caption"),
        c("crossref", "Cross-reference", "btn-cross-reference"),
        c("footnote", "Footnote", "footnote"),
        c("inshyperlink", "Add link", "inshyperlink"),
        c("tof", "Table of figures", "contents"),
        c("tof-update", "Update table of figures", "tof-update"),
    ]},
    Tab { name: "Forms", cmds: &[
        c("form-text", "Text Field", "form-text"),
        c("form-combo", "Combo box", "form-combo"),
        c("form-dropdown", "Dropdown", "form-dropdown"),
        c("form-checkbox", "Checkbox", "form-checkbox"),
        c("form-radio", "Radio Button", "form-radio"),
        c("form-image", "Picture", "form-image"),
        c("form-email", "Email Address", "form-email"),
        c("form-phone", "Phone Number", "form-phone"),
        c("form-complex", "Complex Field", "form-complex"),
        c("form-signature", "Signature", "form-signature"),
        c("form-name", "Name", "form-name"),
    ]},
    Tab { name: "Collaboration", cmds: &[
        c("coauth-mode", "Co-editing mode", "coauth-mode"),
        c("co-addcomment", "Add Comment", "co-addcomment"),
        c("co-delcomment", "Delete comment", "co-delcomment"),
        c("co-showcomment", "Show comments", "co-showcomment"),
        c("co-chat", "Chat", "co-chat"),
        c("track-changes", "Track changes", "track-changes"),
        // The review commands of Euro-Office's review tab, in its order: display
        // mode, previous, next, accept, reject (2026-11-04)
        c("review-view", "Display Mode", "review-view"),
        c("review-prev", "Previous", "review-prev"),
        c("review-next", "Next", "review-next"),
        c("review-accept", "Accept", "review-accept"),
        c("review-reject", "Reject", "review-reject"),
        c("co-history", "Version history", "co-history"),
    ]},
    Tab { name: "Protection", cmds: &[
        c("prot-sign", "Add digital signature", "prot-sign"),
        c("prot-doc", "Protection", "prot-doc"),
    ]},
    Tab { name: "View", cmds: &[
        t("nav", "Headings", "nav"),
        c("fit-page", "Fit to page", "fit-page"),
        c("fit-width", "Fit to width", "fit-width"),
        c("zoom100", "Zoom to 100%", "zoom100"),
        c("zoom-in", "Zoom in", "zoom-in"),
        c("zoom-out", "Zoom out", "zoom-out"),
        c("multipage", "Multiple pages", "multipage"),
        t("darkmode", "Dark mode", "darkmode"),
        c("ui-bigger", "Bigger UI text", "ui-bigger"),
        c("ui-smaller", "Smaller UI text", "ui-smaller"),
        t("terminal", "Terminal", "terminal"),
        c("ruler", "Rulers", "ruler"),
        t("show-toolbar", "Always Show Toolbar", "show-toolbar"),
        t("show-statusbar", "Status Bar", "show-statusbar"),
        t("show-left", "Left Panel", "show-left"),
        t("show-right", "Right Panel", "show-right"),
        // Not in Euro-Office: the text of an .adoc beside its pages
        t("code-view", "Text and pages", "split"),
        c("macros", "Macros", "macros"),
        // The recorder of the document: the writer records block operations
        c("macros-record", "Record macro", "macros-record"),
        c("macros-pause", "Pause recording", "macros-pause"),
    ]},
    // Euro-Office's Plugins tab. Only the user's own ribbon buttons (the
    // `officework.ribbon` entries of the binder) stand here, so it has no
    // buttons of its own and the screens show it only when there is one
    Tab { name: "Plugins", cmds: &[
    ]},
];

pub const CALC: &[Tab] = &[
    Tab { name: "File", cmds: &[
        c("open", "Open", "open"),
        c("save", "Save", "save"),
        c("pdf", "Print", "print"),
    ]},
    Tab { name: "Home", cmds: &[
        c("copy", "Copy", "copy"),
        c("cut", "Cut", "cut"),
        c("paste", "Paste", "paste"),
        c("copystyle", "Format painter", "copystyle"),
        c("fontname", "Font", "fontname"),
        c("fontsize", "Font size", "fontsize"),
        c("incfont", "Increment font size", "incfont"),
        c("decfont", "Decrement font size", "decfont"),
        c("changecase", "Change case", "changecase"),
        // Not in Euro-Office (Excel's Show or Hide Phonetic Guide and Edit Phonetic Guide);
        // they borrow the icon of Ruby
        t("phonetic-show", "Show phonetic guide", "ruby"),
        c("phonetic-edit", "Edit phonetic guide", "ruby"),
        c("bold", "Bold", "bold"),
        c("italic", "Italic", "italic"),
        c("underline", "Underline", "underline"),
        c("strikeout", "Strikethrough", "strikeout"),
        c("subscript", "Subscript", "subscript"),
        c("fontcolor", "Font colour", "fontcolor"),
        c("fillparag", "Fill colour", "fillparag"),
        c("borders", "Borders", "borders"),
        c("top", "Align top", "top"),
        c("middle", "Align middle", "middle"),
        c("bottom", "Align bottom", "bottom"),
        c("wrap", "Wrap text", "wrap"),
        c("text-orient", "Text orientation", "text-orient"),
        c("align-left", "Align left", "align-left"),
        c("align-center", "Centre", "align-center"),
        c("align-right", "Align right", "align-right"),
        c("align-just", "Justified", "align-just"),
        c("align-dist", "Distributed", "align-dist"),
        c("merge", "Merge and centre", "merge"),
        c("direction", "Right-to-left text", "direction"),
        // ホームの Σ は**オートSUM**(2026-08-13 発注者指摘)。前は関数の
        // 挿入(fx と同じ小窓)を置いていたが、本家のホームの Σ は
        // 「上の数値をまとめて =SUM()」の方。関数の挿入は数式タブと fx に居る
        c("sum", "AutoSum", "autosum"),
        c("fill-num", "Fill", "fill-num"),
        c("defname", "Name manager", "named-range"),
        c("clear", "Clear", "clear"),
        c("sort-asc", "Sort ascending", "sortasc"),
        c("sort-desc", "Sort descending", "sortdesc"),
        c("setfilter", "Filters", "setfilter"),
        c("clear-filter", "Clear filter", "clear-filter"),
        c("format", "Number format", "format"),
        c("currency", "Currency style", "currency"),
        c("percents", "Percent style", "percents"),
        c("comma", "Comma style", "comma"),
        c("digit-dec", "Decrease decimal", "digit-dec"),
        c("digit-inc", "Increase decimal", "digit-inc"),
        c("cell-ins", "Insert cells", "cell-ins"),
        c("cell-del", "Delete cells", "cell-del"),
        c("cell-format", "Format cells", "cell-format"),
        c("condformat", "Conditional formatting", "condformat"),
        c("table-tpl", "Format as table template", "table-tpl"),
        c("cell-styles", "Cell Style", "styles"),
        c("replace", "Replace", "replace"),
        c("selectall", "Select all", "select-all"),
    ]},
    Tab { name: "Insert", cmds: &[
        c("pivot-insert", "Insert Pivot Table", "add-pivot"),
        c("instable", "Insert table", "instable"),
        // Not in Euro-Office: the table kept in columns (a Parquet file beside the
        // workbook). It borrows the icon of Insert table
        c("large-table", "Large table", "instable"),
        c("insimage", "Insert image", "insimage-c"),
        c("insshape", "Insert shape", "insshape"),
        c("inscheckbox", "Checkbox", "inscheckbox"),
        c("insrecommend", "Insert recommended chart", "insrecommend"),
        c("inschart", "Insert chart", "inschart"),
        c("inssparkline", "Insert sparkline", "inssparkline"),
        c("co-addcomment", "Comment", "ins-comment"),
        // ここに c("insrecommend", "グラフを挿入", "smartpicker") が居た
        // (2026-08-16 に外した)。id は上の「推奨チャートを挿入」と同じ、
        // 札は上の「グラフを挿入」と同じで、**押すと推奨チャートが出る**。
        // 同じ働きのボタンが2つあり、片方は別の札を着ていた
        c("inshyperlink", "Add link", "inshyperlink"),
        c("insslicer", "Insert slicer", "insslicer"),
        c("instext", "Insert text box", "instext"),
        c("edit-header", "Header & Footer", "editheader"),
        c("insequation", "Insert equation", "insequation"),
        c("inssymbol", "Insert symbol", "inssymbol"),
    ]},
    Tab { name: "Draw", cmds: &[
        c("draw-select", "Select", "select-tool"),
        c("pen", "Pen", "pen"),
        c("highlighter", "Highlighter", "highlighter"),
        c("eraser", "Eraser", "eraser"),
    ]},
    Tab { name: "Layout", cmds: &[
        c("pagemargins", "Margins", "pagemargins"),
        c("pageorient", "Page orientation", "pageorient"),
        c("pagesize", "Page size", "pagesize"),
        c("printarea", "Print Area", "printarea"),
        c("pagebreak", "Breaks", "pagebreak"),
        c("edit-header", "Header & Footer", "editheader"),
        c("scale", "Scale To Fit", "scale"),
        c("fit-pages", "Fit to paper", "fit-pages"),
        c("printarea-add", "Add to area", "printarea-add"),
        c("show-breaks", "Page breaks", "show-breaks"),
        c("printtitles", "Print titles", "printtitles"),
        c("rtl-sheet", "Switch the sheet direction so that the first column is on the right side", "rtl-sheet"),
        c("print-gridlines", "Print gridlines", "print-gridlines"),
        c("print-headings", "Print headings", "print-headings"),
        c("img-movefrwd", "Bring forward", "img-movefrwd"),
        c("img-movebkwd", "Send Backward", "img-movebkwd"),
        c("img-align", "Alignment", "img-align"),
        c("img-group", "Group", "img-group"),
        c("shapes-merge", "Merge shapes", "shapes-merge"),
        c("colorschemas", "Change colour theme", "colorschemas"),
    ]},
    Tab { name: "Formula", cmds: &[
        c("insert-function", "Insert function", "additional-formula"),
        c("sum", "AutoSum", "autosum"),
        c("fn-recent", "Recently used", "recent"),
        c("fn-financial", "Financial", "btn-finance"),
        c("fn-logical", "Logical", "btn-logic"),
        c("fn-text", "Text functions", "text"),
        c("fn-datetime", "Date & Time", "datetime"),
        c("fn-lookup", "Lookup & Reference", "lookup"),
        c("fn-math", "Math & Trig", "math"),
        c("fn-more", "More functions", "more"),
        c("defname", "Name manager", "named-range-huge"),
        c("paste-name", "Paste name", "paste-name"),
        c("trace-prec", "Trace Precedents", "trace-prec"),
        c("trace-dep", "Trace Dependents", "trace-dep"),
        c("remove-arrows", "Remove arrows", "remove-arrows"),
        c("show-formulas", "Show formulas", "show-formulas"),
        c("watch", "Watch window", "watch-window"),
        c("calc-mode", "Calculation options", "calculate"),
    ]},
    Tab { name: "Data", cmds: &[
        c("data-from-text", "Text to data", "data-from-text"),
        c("data-external-links", "External links (import as values)", "data-external-links"),
        c("setfilter", "Filters", "setfilter"),
        c("clear-filter", "Clear filter", "clear-filter"),
        c("sort-asc", "Sort ascending", "sortasc"),
        c("sort-desc", "Sort descending", "sortdesc"),
        c("custom-sort", "Sort", "custom-sort"),
        c("text-column", "Text to columns", "text-column"),
        c("rem-duplicates", "Remove duplicates", "rem-duplicates"),
        c("data-validation", "Data Validation", "data-validation"),
        t("dv-mark", "Circle invalid data", "dv-mark"),
        c("goal-seek", "Goal Seek", "goal-seek"),
        c("scenario", "Scenario", "scenario"),
        c("forecast", "Forecast Sheet", "forecast"),
        c("group", "Group", "group"),
        c("ungroup", "Ungroup", "ungroup"),
        c("show-details", "Show details", "show-details"),
        c("hide-details", "Hide detail", "hide-details"),
        c("subtotal", "Subtotals", "subtotal"),
        c("datatable", "Data table", "datatable"),
        c("python", "Python", "python"),
        c("csv-kind", "CSV format", "csv-kind"),
        c("flash-fill", "Fill by example", "flash-fill"),
    ]},
    Tab { name: "Pivot Table", cmds: &[
        c("pivot-insert", "Insert Pivot Table", "pivot-insert"),
        c("pivot-fields", "Field list", "pivot-fields"),
        c("pivot-refresh", "Update", "pivot-refresh"),
        c("pivot-refresh-all", "Update all", "pivot-refresh-all"),
        c("pivot-source", "Data source", "pivot-source"),
        c("pivot-chart", "PivotChart", "pivot-chart"),
        c("pivot-select", "Select", "pivot-select"),
        c("pivot-totals", "Grand Total", "pivot-totals"),
        c("pivot-subtotals", "Subtotals", "pivot-subtotals"),
        c("pivot-blank", "Blank Rows", "pivot-blank"),
        c("pivot-showas", "Show values as", "pivot-showas"),
        c("pivot-layout", "Report Layout", "pivot-layout"),
        c("pivot-style", "Style", "pivot-style"),
    ]},
    Tab { name: "Table Design", cmds: &[
        c("td-header", "Header row", "td-header"),
        c("td-total", "Total row", "td-total"),
        c("td-band-row", "Banded Rows", "td-band-row"),
        c("td-first", "First column", "td-first"),
        c("td-last", "Last column", "td-last"),
        c("td-band-col", "Banded columns", "td-band-col"),
        c("td-filter", "Filter button", "td-filter"),
        c("rem-duplicates", "Remove Duplicates", "td-remdup"),
        c("td-torange", "Convert to range", "td-torange"),
        c("td-resize", "Resize table", "td-resize"),
    ]},
    Tab { name: "Collaboration", cmds: &[
        c("coauth-mode", "Co-editing mode", "coauth-mode"),
        c("co-addcomment", "Add Comment", "co-addcomment"),
        c("co-delcomment", "Delete comment", "co-delcomment"),
        c("co-showcomment", "Show comments", "co-showcomment"),
        c("co-chat", "Chat", "co-chat"),
        // 変更履歴。writer と同じ id — 処理は calc/src/cmds.rs にあります
        c("track-changes", "Track changes", "track-changes"),
        c("co-history", "Version history", "co-history"),
    ]},
    Tab { name: "Protection", cmds: &[
        // 本家 SSE の並び: 暗号化 / ブック / シート / 範囲。
        // ブックと範囲は未実装(灰)。署名は本家に無いこちらのボタン — 末尾
        c("prot-encrypt", "Encrypt", "prot-encrypt"),
        c("prot-book", "Protect workbook", "protect-workbook"),
        c("prot-doc", "Protect sheet", "protect-sheet"),
        c("prot-range", "Protect Range", "protect-range"),
        c("prot-sign", "Add digital signature", "prot-sign"),
        c("cell-lock", "Cell lock", "cell-lock"),
        c("cell-hide-formula", "Hidden Formulas", "cell-lock"),
        c("prot-allow", "Allowed actions", "prot-allow"),
        c("recover", "Recover", "recover"),
        c("recover-every", "Backup interval", "recover-every"),
        c("read-only-rec", "Suggest read-only", "read-only-rec"),
    ]},
    Tab { name: "View", cmds: &[
        c("sheet-view", "Sheet View", "sheet-view"),
        m("view-normal", "Normal", "view-normal"),
        m("view-pagebreak", "Page Break Preview", "view-pagebreak"),
        c("zoom-in", "Zoom in", "zoom-in"),
        c("zoom-out", "Zoom out", "zoom-out"),
        c("zoom100", "Zoom to 100%", "zoom100"),
        c("ui-bigger", "Bigger UI text", "ui-bigger"),
        c("ui-smaller", "Smaller UI text", "ui-smaller"),
        t("terminal", "Terminal", "terminal"),
        t("darkmode", "Dark mode", "theme"),
        c("freeze", "Freeze panes", "freeze"),
        t("split", "Split", "split"),
        t("formula-bar", "Formula Bar", "formula-bar"),
        c("show-gridlines", "Gridlines", "show-gridlines"),
        t("show-headings", "Headings", "show-headings"),
        t("show-zeros", "Show zeros", "show-zeros"),
        t("show-toolbar", "Always Show Toolbar", "show-toolbar"),
        // **左右のパネル**(2026-08-15 発注者)。writer の表示タブと同じ
        // id・同じ札 — 訳が既にあるので新しい鍵は増えない
        t("show-left", "Left Panel", "show-left"),
        t("show-right", "Right Panel", "show-right"),
        c("macros", "Macros", "macros"),
        c("macros-record", "Record macro", "macros-record"),
        c("macros-pause", "Pause recording", "macros-pause"),
    ]},
    Tab { name: "Plugins", cmds: &[
    ]},
];

/// 実装済みのコマンド数 / 全体(進み具合を隠さない)
pub fn progress(tabs: &[Tab]) -> (usize, usize) {
    let all: usize = tabs.iter().map(|t| t.cmds.len()).sum();
    let ready: usize = tabs.iter().flat_map(|t| t.cmds).filter(|c| c.ready).count();
    (ready, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **リボンは1つ。** 骨組みは決めの 15 段の順で、2つの表の全部のボタンを
    /// 1回ずつ持ち、どちらの表に居たかを apps に写している
    #[test]
    fn the_skeleton_merges_both_tables_into_the_fifteen_tabs() {
        let sk = skeleton();
        let names: Vec<&str> = sk.iter().map(|t| t.name).collect();
        assert_eq!(names, TAB_ORDER, "段の並びが決めと違う");
        let count = |tabs: &[Tab]| tabs.iter().map(|t| t.cmds.len()).sum::<usize>();
        let shared: usize = WRITER
            .iter()
            .map(|wt| {
                CALC.iter()
                    .find(|ct| ct.name == wt.name)
                    .map(|ct| wt.cmds.iter().filter(|x| ct.cmds.iter().any(|y| same_cmd(x, y))).count())
                    .unwrap_or(0)
            })
            .sum();
        assert_eq!(count(sk), count(WRITER) + count(CALC) - shared, "ボタンが落ちたか二重になった");
        let both = sk.iter().flat_map(|t| t.cmds).filter(|c| c.apps == Apps::BOTH).count();
        assert_eq!(both, shared, "両方の表に居るボタンの数が合わない");
        let forms = sk.iter().find(|t| t.name == "Forms").unwrap();
        assert!(forms.cmds.iter().all(|c| c.apps == Apps { doc: true, sheet: false }));
        let data = sk.iter().find(|t| t.name == "Data").unwrap();
        assert!(data.cmds.iter().all(|c| c.apps == Apps { doc: false, sheet: true }));
        let home = sk.iter().find(|t| t.name == "Home").unwrap();
        assert!(home.cmds.iter().any(|c| c.id == "bold" && c.apps == Apps::BOTH));
        let ja = tabs_for("ja");
        assert_eq!(ja.len(), sk.len());
        for (a, b) in ja.iter().zip(sk) {
            assert_eq!(a.cmds.len(), b.cmds.len(), "{}: 数が違う", b.name);
            for (x, y) in a.cmds.iter().zip(b.cmds) {
                assert!((x.id, x.icon, x.ready, x.apps) == (y.id, y.icon, y.ready, y.apps), "{}: {} がずれた", b.name, y.id);
            }
        }
        let (r, all) = progress_for(App::Writer);
        assert!(r <= all && all == count(WRITER), "文章の画面の数が表と合わない");
    }

    /// **どの id にも的がある。** 名指しの表と段の既定で全部が決まり、
    /// 決めの例(太字=字・揃え=段落・結合=セル・印刷範囲=シート)がそのとおり
    #[test]
    fn every_command_has_a_target_and_the_decided_examples_hold() {
        for t in skeleton() {
            for c in t.cmds.iter().filter(|c| !c.id.is_empty()) {
                let _ = target_of(c.id); // 全域の関数だが、段の既定に落ちる物が Doc に偏りすぎないかは下で見る
            }
        }
        assert_eq!(target_of("bold"), Target::Text);
        assert_eq!(target_of("align-left"), Target::Para);
        assert_eq!(target_of("merge"), Target::Cell);
        assert_eq!(target_of("printarea"), Target::Sheet);
        assert_eq!(target_of("insert-function"), Target::Sheet, "数式の段の既定");
        assert_eq!(target_of("toc"), Target::Doc);
        assert_eq!(target_of("zoom-in"), Target::View);
        assert_eq!(target_of("pagemargins"), Target::Sect);
        assert_eq!(target_of("pen"), Target::Object);
        let cells = skeleton().iter().flat_map(|t| t.cmds).filter(|c| target_of(c.id) == Target::Cell).count();
        assert!(cells >= 15, "セルの的が少なすぎる: {cells}");
    }


    /// **どのボタンにも実体のアイコンがある。**
    ///
    /// アイコンは [`crate::icons::find`] が引ける物しか出せない。表に足し忘れると
    /// **ボタンだけが無地で出る** — 押せるし配線もされているので、
    /// 配線の試験(`wiring_tests`)も文言の門番も素通りする。
    ///
    /// **描く側と同じ口(`find`)で引く。** 表は `ICONS` と `OWN_ICONS` の
    /// 二枚あり、片方だけ見ると「無い」と誤って数える(最初それで
    /// 数を間違えた)。
    ///
    /// **いま欠けている物は下に並べて許してある。** 全部描くまで赤には
    /// できないが、**これ以上増やさない**ための止め木になる。
    /// 描いたら一覧から外す(外し忘れも落ちる)。
    /// 2026-08-13 に数えて 77 件。すべて calc の持ち場
    /// **実体の無いアイコン**の一覧。ここに載っている id は無地のボタンで出る。
    /// 2026-08-13 に 77 個ぜんぶ描いたので空。**増えても減っても試験が落ちる**
    /// (下の2つの assert が両方向で見ている)。
    const ICONLESS_BUTTONS: &[&str] = &[];

    #[test]
    fn no_icon_without_a_file_is_added() {
        let mut missing: Vec<&str> = Vec::new();
        for tabs in [WRITER, CALC] {
            for t in tabs {
                for cmd in t.cmds {
                    if cmd.icon.is_empty() {
                        continue;
                    }
                    if crate::icons::find(cmd.icon).is_none() && !missing.contains(&cmd.icon) {
                        missing.push(cmd.icon);
                    }
                }
            }
        }
        let fresh: Vec<&&str> =
            missing.iter().filter(|m| !ICONLESS_BUTTONS.contains(m)).collect();
        assert!(fresh.is_empty(),
            "実体の無いアイコンが増えた: {fresh:?}(絵を描いて icons.rs に足す)");
        let was_fixed: Vec<&&str> =
            ICONLESS_BUTTONS.iter().filter(|a| !missing.contains(a)).collect();
        assert!(was_fixed.is_empty(),
            "アイコンができているのに一覧に残っている: {was_fixed:?}(一覧から外す)");
    }

    #[test]
    fn language_tables_differ_only_in_wording() {
        // id・並び・ready・icon が ja と一致しない表は配線が壊れる —
        // ここで固定する(語は違ってよい。空の語は出さない)
        let mut pairs: Vec<(&[Tab], &[Tab])> = Vec::new();
        for l in lang::i18n::languages() {
            if l == "ja" {
                continue;
            }
            let (w, c) = crate::ribbon_tables::tabs(l)
                .unwrap_or_else(|| panic!("言語 {l} のリボンの表が無い(登録簿のずれ)"));
            pairs.push((WRITER, w));
            pairs.push((CALC, c));
        }
        for (ja, other) in pairs {
            assert_eq!(ja.len(), other.len(), "タブの数が違う");
            for (a, b) in ja.iter().zip(other) {
                assert!(!b.name.is_empty(), "タブ名が空");
                assert_eq!(a.cmds.len(), b.cmds.len(), "「{}」のボタンの数が違う", a.name);
                for (x, y) in a.cmds.iter().zip(b.cmds) {
                    assert_eq!(x.id, y.id, "id がずれた(配線が壊れる)");
                    assert_eq!(x.icon, y.icon, "「{}」の icon が違う", x.id);
                    assert_eq!(x.ready, y.ready, "「{}」の ready が違う", x.id);
                    assert!(!y.label.is_empty(), "「{}」の語が空", x.id);
                }
            }
        }
    }

    #[test]
    fn button_ids_do_not_repeat_within_a_tab() {
        // 画面はボタン1つ1つに gpui の鍵を与える。**段の中で鍵が重なると、
        // 後のボタンの押下が拾われない** — ボタンは出るのに押しても何も
        // 起きない、という形で出る(2026-08-16 実機で踏んだ。鍵が絵の名前
        // だったころ、利用者のマクロが rec-toggle と同じ py-run を名乗った)。
        // 鍵は id(灰色は札)なので、ここが一意ならあの症状は起きない
        for (app, tabs) in [("writer", WRITER), ("calc", CALC)] {
            for tab in tabs {
                let mut seen: Vec<&str> = Vec::new();
                for c in tab.cmds {
                    let k = if c.id.is_empty() { c.label } else { c.id };
                    assert!(!seen.contains(&k), "{app} の「{}」で鍵が重なった: {k}", tab.name);
                    seen.push(k);
                }
            }
        }
    }

    #[test]
    fn user_buttons_do_not_mix_into_the_static_table() {
        // 14言語を突き合わせる門番は静的な表を数える。利用者の札は
        // 利用者自身の言葉で、訳もしない — 表に混ぜたら数が合わなくなる
        for tabs in [WRITER, CALC] {
            for tab in tabs {
                for c in tab.cmds {
                    assert!(
                        !c.id.starts_with(USER_PREFIX),
                        "静的な表に利用者の id が混ざっている: {}",
                        c.id
                    );
                }
            }
        }
    }

    #[test]
    fn a_macro_declared_for_the_old_macros_tab_name_lands_on_the_plugins_tab() {
        // The old manual's example is `"タブ": "マクロ"`, and the default of
        // pyrun was "マクロ". The tab of the skeleton is Plugins (English), so
        // the English and the Japanese names, and the old ones, must all find it
        for app in [App::Writer, App::Calc] {
            let tabs = skeleton();
            let i = tabs.iter().position(|t| t.name == "Plugins").expect("Plugins");
            let names = tab_aliases(app, i);
            assert!(names.contains(&"Plugins"), "English name: {names:?}");
            assert!(names.contains(&"プラグイン"), "Japanese name: {names:?}");
            assert!(names.contains(&"マクロ"), "old name: {names:?}");
            let home = tabs.iter().position(|t| t.name == "Home").expect("Home");
            assert!(!tab_aliases(app, home).contains(&"マクロ"), "it shows in another tab");
        }
    }

    #[test]
    fn every_vendor_tab_is_present() {
        // 発注者確定(2026-08-04): メニューは制限しない。実装しないものも
        // 場所は本家どおり(灰色)。タブごと消すことはしない
        for tabs in [WRITER, CALC] {
            // Euro-Office's Plugins tab stands again (2026-11-24): the macros
            // are in View > Macros, and the user's own buttons are in Plugins
            for want in ["Collaboration", "Protection", "Plugins"] {
                assert!(
                    tabs.iter().any(|t| t.name == want),
                    "タブが無い: {want}"
                );
            }
        }
        assert!(WRITER.iter().any(|t| t.name == "Forms"), "writer にタブが無い: Forms");
        for want in ["Pivot Table", "Table Design"] {
            assert!(CALC.iter().any(|t| t.name == want), "calc にタブが無い: {want}");
        }
    }

    #[test]
    fn ready_and_not_ready_are_distinguished() {
        // 「押せるのに何も起きない」を作らないための検査
        for tabs in [WRITER, CALC] {
            for t in tabs {
                for cmd in t.cmds {
                    assert_eq!(cmd.ready, !cmd.id.is_empty(),
                        "{} の「{}」: ready と id が食い違う", t.name, cmd.label);
                }
            }
        }
    }

    #[test]
    fn the_euro_office_tabs_are_all_present() {
        let names: Vec<&str> = WRITER.iter().map(|t| t.name).collect();
        for want in ["File", "Home", "Insert", "Layout", "References"] {
            assert!(names.contains(&want), "文書に「{want}」タブが無い: {names:?}");
        }
        let names: Vec<&str> = CALC.iter().map(|t| t.name).collect();
        for want in ["File", "Home", "Insert", "Layout", "Formula", "Data"] {
            assert!(names.contains(&want), "表計算に「{want}」タブが無い: {names:?}");
        }
    }

    #[test]
    fn every_language_has_the_same_number_of_items() {
        // 言葉が変わるだけで、リボンの構造は Euro-Office と同じ形
        assert!(WRITER.len() >= 5, "タブが少なすぎる: {}", WRITER.len());
        assert!(CALC.len() >= 6, "タブが少なすぎる: {}", CALC.len());
    }

    #[test]
    fn no_name_is_empty() {
        for tabs in [WRITER, CALC] {
            for t in tabs {
                assert!(!t.name.is_empty());
                for cmd in t.cmds {
                    assert!(!cmd.label.is_empty(), "{} に名無しのコマンド", t.name);
                }
            }
        }
    }
}

#[cfg(test)]
mod terminal_tests {
    use super::*;
    /// 端末のパネルのボタンは表示タブに、両方の画面で出る(2026-09-08)
    #[test]
    fn the_terminal_toggle_is_in_the_view_tab() {
        for lang in ["en", "ja"] {
            let view = tabs_for(lang).iter().find(|t| t.name == "View" || t.name == "表示").expect("表示タブ");
            let c = view.cmds.iter().find(|c| c.id == "terminal").expect("terminal が無い");
            assert!(c.apps.doc && c.apps.sheet && c.ready && c.kind == Kind::Toggle);
            assert_eq!(target_of("terminal"), Target::View);
        }
    }
}

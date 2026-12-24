//! 入力の結線 — typeset の編集モデル(Editor)と GPUI の入力系をつなぐ。
//!
//! writer も calc もここを共有する。**編集できることがこのソフトの存在理由**なので、
//! 入力の道は1本にして、両方のアプリで同じ挙動にする。
//!
//! IME(日本語入力)の要点:
//!   GPUI は UTF-16 の位置で来る。Editor はバイト位置で持つ。境界で必ず変換する。
//!   変換中(marked)は本文に見せるが、確定するまで undo の1手にしない。
//!   この規則は Editor 側に実装済みで、ここはその呼び分けをするだけ。

/// 日本語まわりの中身は `kotoba` にある(gpui を知らない層)。
/// ここから再輸出して、アプリ側の呼び出しは変えない。
pub use lang::ja::{dict, furigana};
pub use lang::{check, spell, Language, Target};
/// 共通の命令(同じ id は同じ場所で捌く)
/// Tests that read or change the process-wide trusted-folder list (or the open folder
/// that decides what gets trusted) take this lock, so they do not see each other's folders.
#[cfg(test)]
pub(crate) static TRUST_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub mod appcmd;
/// What is said of a damaged file
pub mod damaged;
/// リボンのタブの行(文章と表で1本)
/// ファイルのページの項目(表で持つ。段8 の1)
pub mod filemenu;
/// The About page of the File menu (version, copyright, license, third-party components)
pub mod about;
/// フォルダの中身の一覧(文章と表で1本)
pub mod filelist;
pub mod foldersearch;
pub mod serverdlg;
pub mod tabrow;
/// Colours and sizes of the window chrome (Euro-Office's themes)
pub mod theme;
/// The family the window's text is drawn in, per language and OS
pub mod uifont;
/// Scroll bars as Euro-Office draws them
pub mod scrollbar;
pub mod thinbar;
/// The rulers of the document editor
pub mod ruler;
/// Small drawn glyphs of the chrome (check, arrows, window buttons, tab icons)
pub mod glyph;
/// The context menu and drop-down menu
pub mod menu;
pub mod papers;
/// The zoom control of the status bar
pub mod zoom;
/// The strips of icons at the left and right edge (Euro-Office's side menus)
pub mod sidestrip;
/// Fields, combo boxes and spinners of the dialogs
pub mod controls;
pub mod slider;
/// The tab bar of the open documents and the title row
pub mod winbar;
pub mod homepage;
/// The colour palette of Euro-Office: theme colours with tints, standard colours, recent colours
pub mod palette;
/// The colour picker (square and hue bar) and the preview of Euro-Office's "More colors" window
pub mod cliphtml;
pub mod colordlg;
pub mod symboldlg;
/// Ribbon widgets: large and small buttons, check box, styles gallery, collapsing card
pub mod ribbonw;
pub use lang::i18n::{language, language_label, languages, tr, tr_dyn, trf};

/// **言語を、文言とエンジンの両方に効かせる。**
///
/// エンジン(typeset)は標準の書体と大きさを言語で選びますが、設定
/// ファイルは読みません — 画面にも設定にも依存しないのがあのクレートの
/// 決まりだからです。なので、知っている側からここで入れます
/// (2026-08-26 発注者「標準フォントは、os と言語によって変えないと
/// いけない」)。
///
/// **`lang::i18n::set_language` を直に呼ばないでください。** 文言だけが
/// 変わって、書体と大きさは前の言語のままになります。
pub fn set_language(tag: &str) -> bool {
    let ok = lang::i18n::set_language(tag);
    typeset::font::set_default_language(language());
    ok
}

/// 起動のときに1度、いまの言語をエンジンへ渡します。
///
/// [`set_language`] を通らずに言語が決まる道(環境変数 OFFICE_LANG と
/// settings.toml)があるので、選び直さなくても効くようにします。
pub fn init_language() {
    typeset::font::set_default_language(language());
}

/// 画面の文言(そのままの文)。ja の文が鍵 — ja では何も変わらない
#[macro_export]
macro_rules! t {
    ($s:literal) => {
        $crate::tr($s)
    };
}

/// 画面の文言(穴埋めつき)。対応する書式は {} / {:.0} / {:?}
#[macro_export]
macro_rules! tf {
    ($s:literal $(, $a:expr)* $(,)?) => {
        $crate::trf($s, &[$(&$a as &dyn ::std::fmt::Display),*])
    };
}

/// 一覧の項 — **鍵と見出しの組** `(&'static str, &'static str)`。鍵は訳さない。
///
/// 一覧の項は「見せる字」と「それが何か」を兼ねていた。見せる字を訳すと
/// 照合が壊れる — だから組にして、**照合は鍵、画面は見出し**と分ける。
/// 日本語のリテラルはここで**1度だけ**書く(鍵と見出しがずれる余地を作らない)。
///
/// ```text
/// self.pick = Some((vec![ui::item!(…), ui::item!(…)], at));
/// ```
///
/// 例に**本物の呼び出しを書かない**のは、鍵の走査がソースを字句で読むから —
/// 書いたとたん、その文が「訳の要る鍵」に数えられる(ここで1敗した)。
/// **`text` と印を付ける**のも同じ理由の続きで、字下げだけの塊は
/// doc-test として組み立てられ、`…` が読めずに落ちる(2026-08-10)。
///
/// 鍵の取り出し(ui/gen_i18n.py と lang/tests/i18n_consistency.rs)は
/// `ui::t!`・`ui::tf!` と並べてこの形も見る。**片方だけ直すと門番が
/// 「使われていない訳」と言い出す** — 走査を足すときは必ず両方。
#[macro_export]
macro_rules! item {
    ($s:literal) => {
        ($s, $crate::tr($s))
    };
}

pub mod picklist;
pub mod macrodlg;
pub mod notice;
pub mod pyedit;

// **絵を描かない物は face に移した**(2026-08-15。発注者「GPUI のアプリを
// kotlin と swift で書く」)。ここで丸ごと再公開しているので、呼ぶ側は
// 今までどおり `ui::ribbon` / `ui::settings` で届く — 移しても
// アプリ側は1行も変えていない。
//
// **新しく「何があるか」の表を足すときは face の側へ。** こちらに書くと
// gpui に縛られ、Kotlin / Swift のアプリから読めなくなる
pub use face::{
    combo, folder, fuzzy, icons, ribbon, ribbon_de, ribbon_en, ribbon_es, ribbon_fr, ribbon_id, ribbon_it,
    ribbon_ko, ribbon_pt, ribbon_pt_br, ribbon_ru, ribbon_tables, ribbon_tr, ribbon_vi, ribbon_zh,
    recent, replace, ribbon_zh_tw, search, session, settings, sftp, tabs, template, tree, winstate,
};
pub use face::keys::{
    compose_keys, default_keys, KeyWarn, KEYS_CALC, KEYS_COMMON, KEYS_WRITER,
};

/// 窓の縁のつかみ(8箇所)。**GNOME の Wayland はサーバー側の飾り(外枠)を
/// 付けない**(SSD 非対応)ので、縁を自前で掴めるようにしないと窓の大きさを
/// 変えられない(発注者 2026-08-06)。枠のある環境(Server 装飾)では空。
/// 使い方: 根の要素の**最後**に `.children(ui::resize_edges(window))` —
/// 後に描く = 先にマウスを受ける、で格子や本文より縁が勝つ
pub fn resize_edges(window: &gpui::Window) -> Vec<gpui::Div> {
    use gpui::{
        div, px, CursorStyle, Decorations, InteractiveElement, MouseButton, ResizeEdge,
        Styled,
    };
    let Decorations::Client { tiling } = window.window_decorations() else {
        return Vec::new();
    };
    const G: f32 = 6.0; // 縁のつかみの太さ
    const C: f32 = 14.0; // 角のつかみの大きさ
    let grab = |edge: ResizeEdge, cur: CursorStyle| {
        div().absolute().cursor(cur).on_mouse_down(
            MouseButton::Left,
            move |_, window, cx| {
                window.start_window_resize(edge);
                cx.stop_propagation();
            },
        )
    };
    let mut v = Vec::new();
    if !tiling.left {
        v.push(grab(ResizeEdge::Left, CursorStyle::ResizeLeftRight)
            .left(px(0.0)).top(px(C)).bottom(px(C)).w(px(G)));
    }
    if !tiling.right {
        v.push(grab(ResizeEdge::Right, CursorStyle::ResizeLeftRight)
            .right(px(0.0)).top(px(C)).bottom(px(C)).w(px(G)));
    }
    if !tiling.top {
        v.push(grab(ResizeEdge::Top, CursorStyle::ResizeUpDown)
            .top(px(0.0)).left(px(C)).right(px(C)).h(px(G)));
    }
    if !tiling.bottom {
        v.push(grab(ResizeEdge::Bottom, CursorStyle::ResizeUpDown)
            .bottom(px(0.0)).left(px(C)).right(px(C)).h(px(G)));
    }
    if !tiling.top && !tiling.left {
        v.push(grab(ResizeEdge::TopLeft, CursorStyle::ResizeUpRightDownLeft)
            .left(px(0.0)).top(px(0.0)).w(px(C)).h(px(C)));
    }
    if !tiling.top && !tiling.right {
        v.push(grab(ResizeEdge::TopRight, CursorStyle::ResizeUpLeftDownRight)
            .right(px(0.0)).top(px(0.0)).w(px(C)).h(px(C)));
    }
    if !tiling.bottom && !tiling.left {
        v.push(grab(ResizeEdge::BottomLeft, CursorStyle::ResizeUpLeftDownRight)
            .left(px(0.0)).bottom(px(0.0)).w(px(C)).h(px(C)));
    }
    if !tiling.bottom && !tiling.right {
        v.push(grab(ResizeEdge::BottomRight, CursorStyle::ResizeUpRightDownLeft)
            .right(px(0.0)).bottom(px(0.0)).w(px(C)).h(px(C)));
    }
    v
}

use std::ops::Range;

use gpui::{actions, AssetSource, KeyBinding, SharedString};

/// リボンのアイコンを gpui に渡す(`svg().path("icons/bold.svg")` で引ける)。
/// フォントと違い、アイコンは**こちらの成果物の一部**なので埋め込んでよい
/// (Euro-Office 由来・AGPL。NOTICE.md に明記)。
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let Some(rest) = path.strip_prefix("icons/") else { return Ok(None) };
        // `icons/cl/<name>.svg` and `icons/cd/<name>.svg`: the same icon with the colour classes
        // of Euro-Office's icon set (blue, red, ...) resolved for the light or the night theme
        if let Some((dark, name)) = rest
            .strip_prefix("cl/")
            .map(|n| (false, n))
            .or_else(|| rest.strip_prefix("cd/").map(|n| (true, n)))
        {
            let found = name.strip_suffix(".svg").and_then(icons::find);
            return Ok(found.map(|b| std::borrow::Cow::Owned(colour_icon(b, dark))));
        }
        Ok(rest.strip_suffix(".svg").and_then(icons::find).map(std::borrow::Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(icons::ICONS.iter().map(|(k, _)| SharedString::from(format!("icons/{k}.svg"))).collect())
    }
}

/// True when the icon uses a colour other than the main grey (a blue or red accent), so that it
/// has to be drawn as a picture instead of a one-colour mask.
pub fn icon_has_colour(name: &str) -> bool {
    icons::find(name).is_some_and(|b| {
        let s = std::str::from_utf8(b).unwrap_or("");
        s.contains("icon-stroke-blue")
            || s.contains("icon-fill-blue")
            || s.contains("icon-stroke-red")
            || s.contains("icon-fill-red")
            || s.contains("icon-stroke-success")
            || s.contains("icon-fill-success")
            || s.contains("icon-stroke-gray-secondary")
            || s.contains("icon-fill-gray-secondary")
            || s.contains("icon-blue-primary")
            // Icons copied with the light theme's accent colours fixed in them
            || FIXED_ACCENTS.iter().any(|(light, _)| s.contains(light))
    })
}

/// The accent colours that icons copied from Euro-Office carry as fixed values (theme-white),
/// and the colour each has in theme-night.
const FIXED_ACCENTS: [(&str, &str); 4] = [
    ("#446eca", "#92b7f0"),
    ("#ef4444", "#fca5a5"),
    ("#2e8b57", "#78b588"),
    ("#dce7fa", "#b7cff5"),
];

/// The icon's SVG with Euro-Office's colour classes turned into a style sheet (the values of
/// `--icon-*` in colors-table-white / -night).
fn colour_icon(svg: &[u8], dark: bool) -> Vec<u8> {
    let (gp, bp, gs, bs, red, ok) = if dark {
        ("#eaeaea", "#92b7f0", "#f3f3f3", "#b7cff5", "#fca5a5", "#78b588")
    } else {
        ("#383838", "#446eca", "#969696", "#dce7fa", "#ef4444", "#2e8b57")
    };
    let mut css = format!("svg{{color:{gp}}}");
    for (n, c) in [
        ("gray-primary", gp),
        ("blue-primary", bp),
        ("gray-secondary", gs),
        ("blue-secondary", bs),
        ("red", red),
        ("success", ok),
        ("blue", bp),
    ] {
        css += &format!(
            ".icon-stroke-{n}{{fill:none;stroke:{c}}}.icon-fill-{n}{{fill:{c};stroke:none}}.icon-{n}{{fill:{c};stroke:{c}}}"
        );
    }
    let mut s = String::from_utf8_lossy(svg).into_owned();
    if dark {
        for (light, night) in FIXED_ACCENTS {
            s = s.replace(light, night);
        }
    }
    match s.find('>') {
        Some(i) => format!("{}><style>{}</style>{}", &s[..i], css, &s[i + 1..]).into_bytes(),
        None => svg.to_vec(),
    }
}

/// An icon of the ribbon's set at `size` px: a one-colour mask in the icon colour of `c`, or,
/// when the icon has accents, a picture with the accent colours of Euro-Office's icon set.
pub fn icon(name: &str, size: f32, c: &theme::Chrome) -> gpui::AnyElement {
    use gpui::{prelude::*, px};
    if icon_has_colour(name) {
        let dir = if c.dark { "cd" } else { "cl" };
        gpui::img(SharedString::from(format!("icons/{dir}/{name}.svg"))).size(px(size)).flex_none().into_any_element()
    } else {
        // The sprite icons are filled with --icon-gray-primary (#383838), a little darker than
        // --icon-normal (#444) that the carets and the plain text glyphs use
        let ink = if c.dark { gpui::rgb(0xeaeaea) } else { gpui::rgb(0x383838) };
        gpui::svg().path(SharedString::from(format!("icons/{name}.svg"))).size(px(size)).flex_none().text_color(ink).into_any_element()
    }
}
use typeset::Editor;

/// The most pixels `svg_to_png` draws on a side
const MAX_PNG_SIDE: u32 = 4096;

/// Options for drawing an SVG that came from outside. An SVG may name a file in
/// `<image href="...">`, and usvg's default would read it from disk (any path, even
/// `/dev/zero` or a FIFO), and the picture would then leave the machine when the user saves.
/// So files are never read; an image embedded as a `data:` URL still works. `refused` is
/// increased each time the SVG names a file that was not read.
fn options_counting_refusals(refused: std::sync::Arc<std::sync::atomic::AtomicUsize>) -> resvg::usvg::Options<'static> {
    let mut opt = resvg::usvg::Options::default();
    opt.image_href_resolver.resolve_string = Box::new(move |_, _| {
        refused.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        None
    });
    opt
}

/// SVG を高精細の PNG に直す(matplotlib の `savefig("図.svg")` を貼るため)。
/// 返り値: (PNG のバイト列, 論理の幅px, 高さpx)。幅高さは SVG の寸法
/// (96dpi 相当)で、PNG 自体は scale 倍で描く — 拡大しても粗くならない。
/// 紙に貼るものなので下地は白(透過を PDF の RGB 化で黒く潰さない)。
pub fn svg_to_png(data: &[u8], scale: f32) -> Result<(Vec<u8>, u32, u32), String> {
    svg_to_png_counting(data, scale).map(|(png, _)| png)
}

/// [`svg_to_png`] that also says how many files the SVG named (`<image href="file.png">`) and
/// that were not read, so that the caller can tell the user. An image embedded as a `data:` URL
/// is not counted.
pub fn svg_to_png_counting(data: &[u8], scale: f32) -> Result<((Vec<u8>, u32, u32), usize), String> {
    use resvg::{tiny_skia, usvg};
    let refused = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let tree = usvg::Tree::from_data(data, &options_counting_refusals(refused.clone()))
        .map_err(|e| format!("SVG が読めません: {e}"))?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    // A side never goes over MAX_PNG_SIDE: a big picture is drawn at a lower scale
    let scale = scale.min(MAX_PNG_SIDE as f32 / w.max(h));
    let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    if pw == 0 || ph == 0 {
        return Err("SVG の大きさが扱えません".into());
    }
    let mut pixmap =
        tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| "画素が確保できません".to_string())?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png().map_err(|e| e.to_string())?;
    Ok(((png, w.round() as u32, h.round() as u32), refused.load(std::sync::atomic::Ordering::SeqCst)))
}

/// The result of opening something outside the app. The caller uses it to
/// choose the status bar message, so that nothing ever looks as if it silently
/// did nothing.
pub enum Opened {
    /// 渡した(窓なりブラウザなりが来る)
    Yes,
    /// さっき同じ相手を開けたばかり — 渡していない(窓は来ている途中か、もうある)
    JustNow,
    /// 渡せなかった(関連付けの道具が無い等)
    Failed,
}

/// 同じ相手への連打を1回にまとめる判定(純粋な部分 — 試験はここを見る)。
/// 直近に同じ target を開けていたら false
fn open_gate(
    last: &mut Option<(String, std::time::Instant)>,
    target: &str,
    now: std::time::Instant,
    within: std::time::Duration,
) -> bool {
    if let Some((t, at)) = last.as_ref() {
        if t == target && now.duration_since(*at) < within {
            return false;
        }
    }
    *last = Some((target.to_string(), now));
    true
}

/// Open a `.py` file in a tool that edits it. The owner decided on 2026-08-15
/// that editing programs is not the spreadsheet's job. Data and programs are
/// kept apart, so an editing screen inside calc would not make sense. The
/// order is:
///
/// 1. `editor` in settings.toml (the tool the user chose, zed or anything else)
/// 2. the aiseed-office writer next to it (it opens the file as plain text)
/// 3. the machine default (xdg-open; whatever is associated with .py is the
///    answer)
///
/// The return value is the name of the tool that was opened, so that it can be
/// shown in the status bar.
pub fn open_for_edit(path: &str) -> Result<String, String> {
    // (1) 利用者の決めが最優先
    if let Some(ed) = settings::get("editor").filter(|s| !s.trim().is_empty()) {
        return match std::process::Command::new(&ed).arg(path).spawn() {
            Ok(mut c) => {
                std::thread::spawn(move || {
                    let _ = c.wait();
                });
                Ok(ed)
            }
            Err(e) => Err(format!("{ed}: {e}")),
        };
    }
    // (2) 隣の writer(配り物は同じ場所に居る)
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let w = dir.join(if cfg!(windows) { "writer.exe" } else { "writer" });
            if w.exists() {
                return match std::process::Command::new(&w).arg(path).spawn() {
                    Ok(mut c) => {
                        std::thread::spawn(move || {
                            let _ = c.wait();
                        });
                        Ok("writer".into())
                    }
                    Err(e) => Err(format!("writer: {e}")),
                };
            }
        }
    }
    // (3) 機械の既定
    match open_outside(path) {
        Opened::Yes | Opened::JustNow => Ok("機械の既定の道具".into()),
        Opened::Failed => Err("開ける道具がありません".into()),
    }
}

/// True when a link taken from a document or workbook may be handed to the
/// OS: only the schemes `http:`, `https:` and `mailto:` (ASCII case
/// insensitive, leading and trailing blanks ignored). A received file can
/// carry `file:`, a program path or another scheme, so everything else
/// is refused.
pub fn link_goes_outside(url: &str) -> bool {
    let t = url.trim();
    ["http:", "https:", "mailto:"].iter().any(|scheme| {
        t.get(..scheme.len()).is_some_and(|h| h.eq_ignore_ascii_case(scheme))
    })
}

/// ファイル・フォルダ・URL を、**機械が結び付けている道具**で開く。
/// calc と writer が共に使う。
///
/// 素の `Command::spawn` を4箇所に散らしていたら、実機でファイルマネージャの
/// 窓が8枚積もった(2026-08-12)。機構: GNOME Files は呼ばれるたびに
/// **新しい窓**を開く+開くまで一拍ある+押した手応えが無い → 連打。
/// 窓を数える手は無いので、**同じ相手は5秒に1回**だけ渡す。
/// 子は看取る(spawn しっ放しだと zombie が積もる)
///
/// # 3つの OS で動きます(2026-08-24 発注者「当然、すべての OS でやる」)
///
/// 前は `xdg-open` の決め打ちで、**mac と Windows では何も起きませんでした**。
/// 「一覧から押したら、その種類の道具が起きる」は全部ここに掛かっているので、
/// 3つとも通します。
pub fn open_outside(target: &str) -> Opened {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static LAST: Mutex<Option<(String, Instant)>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap();
        if !open_gate(&mut last, target, Instant::now(), Duration::from_secs(5)) {
            return Opened::JustNow;
        }
    }
    match spawn_opener(target) {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Opened::Yes
        }
        Err(_) => Opened::Failed,
    }
}

/// True when a file clicked in the folder list may be handed to the OS.
/// Only kinds that cannot run anything are handed over: PDF, pictures
/// (png, jpg, jpeg, gif, webp, bmp, tif, tiff; not svg), text (txt, md, log)
/// and CSV/TSV (csv, tsv), by extension, ASCII case insensitive. A received
/// folder can hold a script, a launcher, a package or a program, and the
/// OS would run or install it. Anything else, including no extension, is
/// refused.
pub fn outside_kind_allowed(path: &std::path::Path) -> bool {
    const KINDS: &[&str] = &[
        "pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "txt", "md", "log",
        "csv", "tsv",
    ];
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// Hand a file clicked in the folder list to the OS and return the status
/// bar text. A kind that `outside_kind_allowed` refuses is not handed over:
/// the text says it is not opened (naming the extension) and the folder that
/// holds the file is opened instead.
pub fn open_listed_file(path: &std::path::Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    if !outside_kind_allowed(path) {
        if let Some(dir) = path.parent() {
            let _ = open_outside(&dir.display().to_string());
        }
        return match path.extension().and_then(|e| e.to_str()) {
            Some(e) => crate::tf!("not_opened_kind", format!(".{e}")).to_string(),
            None => crate::t!("not_opened_no_ext").to_string(),
        };
    }
    match open_outside(&path.display().to_string()) {
        Opened::Yes => tf!("opening_application_system_chose", name).to_string(),
        Opened::JustNow => t!("just_opened").to_string(),
        Opened::Failed => tf!("no_application_associated_file", path.display().to_string()).to_string(),
    }
}

/// OS ごとの「関連付けで開く」道具を起こす。
///
/// * Linux — `xdg-open`(デスクトップの決まり)
/// * macOS — `open`
/// * Windows — `explorer.exe`
///
/// **Windows で `cmd /c start` を使いません。** `cmd` は受け取った字を
/// もう一度自分の規則で解き直すので、`&` を含む名前のファイルで意図しない
/// 命令になり得ます。`explorer.exe` は普通の実行ファイルなので、
/// Rust が渡した引数がそのまま届きます(関連付けで開く動きは同じです)。
fn spawn_opener(target: &str) -> std::io::Result<std::process::Child> {
    std::process::Command::new(opener_name()).arg(target).spawn()
}

/// この機械で「関連付けで開く」道具の名前(試験はここを見る)。
pub fn opener_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer.exe"
    } else {
        "xdg-open"
    }
}

/// いまの日時「YYYY-MM-DD HH:MM」(地方時)。**外部の date を呼ばない** —
/// 呼ぶと Windows で動かないし、スレッドを塞ぐ(引き継ぎの残件でもある)。
/// **calc と writer が共に使う** — 暦の算法を2箇所に持たない。
/// 暦は civil-from-days の素直な算法(1970-01-01 起点)
/// **言語を次のものへ回す**(統合の段8。2026-08-20)。
///
/// 返すのは画面に出す報せ。**環境変数が立っているときは、そちらが優先**
/// なのでそう言います — 黙って効いたふりをしません。
///
/// 前は writer と calc に**同じ 25 行**が写してありました。設定は1箇所、
/// という決め(2026-08-19 発注者)の一番はっきりした分です。
pub fn cycle_language() -> String {
    let cur = settings::get("language").unwrap_or_else(|| "ja".into());
    let all = languages();
    let i = all.iter().position(|l| **l == cur).unwrap_or(0);
    let next = all[(i + 1) % all.len()];
    settings::set("language", next);
    // **その場で効かせます**(2026-08-19 発注者「言語はいつでも変更できる
    // ようにして」)
    if set_language(next) {
        crate::t!("language_changed").to_string()
    } else {
        crate::t!("language_saved_office_lang").to_string()
    }
}

/// **数学オートコレクトを入切する**(2026-08-20 発注者「双方でできるように
/// したいです」)。器は `settings.toml` の `math_autocorrect` の1つで、
/// **文章でも表でも同じ綴りを見ます** — 片方で切ったらもう片方でも切れます。
///
/// 返すのは (新しい状態, 画面に出す報せ)。
/// `persist` は**呼ぶ側が `!cfg!(test)` を渡します**。
/// `cfg!(test)` はクレートごとに決まるので、ここで見ても
/// アプリの試験中は偽になり、**本物の `settings.toml` を書き換えます**
/// (2026-08-20 に実際にやった。calc の `theme` は前からこの守りがあった)。
pub fn toggle_math_autocorrect(cur: bool, persist: bool) -> (bool, String) {
    let next = !cur;
    if persist {
        settings::set("math_autocorrect", if next { "1" } else { "0" });
    }
    let msg = if next {
        crate::t!("math_autocorrect_symbol_appears")
    } else {
        crate::t!("math_autocorrect_off_what")
    };
    (next, msg.to_string())
}

/// The read-only rows of the Advanced settings page: the environment variables
/// and the identity. Pressing them changes nothing.
///
/// Returns (heading, current value). The layout and the colours belong to the
/// screen, so they are not decided here.
///
/// `identity` is the name used for locks, chat and signing. It belongs to `ops`,
/// so the caller passes it (`ui` does not depend on `ops`).
pub fn env_rows(identity: &str) -> Vec<(String, String)> {
    vec![
        (
            crate::t!("font_office_font").to_string(),
            std::env::var("OFFICE_FONT").unwrap_or_else(|_| crate::t!("follows_document").into()),
        ),
        (
            crate::t!("python_path").to_string(),
            std::env::var("JO_PYTHON")
                .unwrap_or_else(|_| crate::t!("auto_venv_python3").into()),
        ),
        (crate::t!("name_lock_chat_signature").to_string(), identity.to_string()),
    ]
}

/// **画面の明暗を入切する**(2026-08-20 発注者「双方でできるようにしたいです」)。
///
/// **紙とセルは白のまま** — 暗くするのは中身の周り(リボン・タブ・見出し)だけ。
/// 画面と紙の一致を守るためです。
///
/// `persist` は `toggle_math_autocorrect` と同じ理由で呼ぶ側が渡します。
pub fn toggle_dark(cur: bool, persist: bool) -> (bool, String) {
    let next = !cur;
    if persist {
        settings::set("theme", if next { "dark" } else { "light" });
    }
    let msg = if next {
        crate::t!("screen_dark_now_paper")
    } else {
        crate::t!("screen_back_light")
    };
    (next, msg.to_string())
}

/// 起動のときの明暗(`settings.toml` の `theme`)。既定は明るい。
pub fn dark_at_start() -> bool {
    settings::get("theme").is_some_and(|v| v == "dark")
}

/// **反復計算の設定**(`settings.toml` の `calc_iter`)。
///
/// 返すのは (最大の回数, 変化量)。切っていれば `None`。
/// 表計算はブックの `calcPr` に持って xlsx と往復しますが、**文書の表には
/// その置き場がない**ので、文章の側はアプリの設定に置きます
/// (循環参照は表の中で閉じているので、文書ごとに変える意味も薄いと見た)。
pub fn calc_iter_setting() -> Option<(u32, f64)> {
    let v = settings::get("calc_iter")?;
    let v = v.trim();
    if v.is_empty() || v == "0" {
        return None;
    }
    // 「回数,変化量」。片方だけでも読む(既定は 100 と 0.001 — 表計算と同じ)
    let mut it = v.split(',');
    let n = it.next().and_then(|x| x.trim().parse::<u32>().ok()).unwrap_or(100);
    let d = it.next().and_then(|x| x.trim().parse::<f64>().ok()).unwrap_or(0.001);
    Some((n, d))
}

/// Where pictures that an `.adoc` or `.md` names are loaded from (`settings.toml` `image_from`:
/// `folder`, `computer` or `network`). Missing or unknown: `computer`. Tests of this crate get
/// the default without reading the settings of the developer.
pub fn image_from() -> typeset::adoc::ImageFrom {
    if cfg!(test) {
        return Default::default();
    }
    settings::get("image_from").and_then(|v| typeset::adoc::ImageFrom::parse(&v)).unwrap_or_default()
}

/// 反復計算を入切する。`persist` は呼ぶ側が `!cfg!(test)` を渡します。
pub fn toggle_calc_iter(cur: Option<(u32, f64)>, persist: bool) -> (Option<(u32, f64)>, String) {
    let next = if cur.is_some() { None } else { Some((100u32, 0.001f64)) };
    if persist {
        settings::set("calc_iter", &match next {
            Some((n, d)) => format!("{n},{d}"),
            None => "0".to_string(),
        });
    }
    let msg = match next {
        Some((n, d)) => crate::tf!("iterative_calculation_up_passes", n, d).to_string(),
        None => crate::t!("iterative_calculation_off_circular_references").to_string(),
    };
    (next, msg)
}

/// **画面の文字の大きさの倍率**(`settings.toml` の `ui_scale`)。
///
/// 既定は 1.0。0.8〜1.5 の外は丸めます。設定していなければ 1.0 です。
///
/// *どこに効くか* — 表(calc)の画面と、aiseed-office が自分で描く物
/// (ファイルのタブの行)です。**文章(writer)の本文には効きません。**
/// 本文の大きさは文書のスタイルが決めることで、画面の設定で動かすと
/// 印刷した紙と画面が食い違うためです(2026-08-20 発注者)。
pub fn ui_scale() -> f32 {
    settings::get("ui_scale")
        .and_then(|v| v.parse::<f32>().ok())
        .map(|v| v.clamp(0.8, 1.5))
        .unwrap_or(1.0)
}

/// **コメントに残す名乗り**(`settings.toml` の `user_name`)。
///
/// 設定していなければ**空 = 名乗りません**。設定の画面が「(名乗らない)」と
/// 出している以上、そう振る舞うのが約束です。
///
/// *機械のユーザー名(`$USER`)は使いません。* 文章の側は前まで `$USER` を
/// 黙って入れていて、**配った docx に OS の利用者名が乗って**いました
/// (2026-08-20 に気づいた)。名乗るかどうかは人が決めることです。
pub fn comment_author() -> String {
    settings::get("user_name").map(|s| s.trim().to_string()).unwrap_or_default()
}

/// The name written as the author of a tracked change or a comment: the name set in the app, or,
/// when there is none, what Euro-Office calls an unnamed user ("Anonymous"; `textAnonymous` of
/// its locale files) in the language of the screen, with no brackets. The word of the menu entry
/// "(no name)" is a label and never goes into a file
pub fn author_name() -> String {
    Some(comment_author()).filter(|a| !a.is_empty()).unwrap_or_else(|| crate::t!("author_anonymous").to_string())
}

/// A stored comment date (`2026-12-05T09:05:00Z`, a local wall clock) as the
/// short date and time of the UI language, as Euro-Office shows it
/// (`2026/12/05 9:05` in Japanese, `12/5/26, 9:05 AM` in English). An empty
/// string when the value cannot be read.
pub fn comment_date(stored: &str) -> String {
    match typeset::Comment::parse_date(stored) {
        Some(w) => format_comment_date(crate::t!("cmt_date_fmt"), crate::t!("cmt_ampm"), w),
        None => String::new(),
    }
}

/// Fills a pattern of `y M d H h m a` letters (`yyyy/MM/dd H:mm`). `a` is
/// the AM/PM label: `ampm` is `AM|PM`, or `before noon|afternoon|evening`.
fn format_comment_date(pat: &str, ampm: &str, (y, mo, d, h, mi): (i32, u32, u32, u32, u32)) -> String {
    let labels: Vec<&str> = ampm.split('|').collect();
    let label = if h < 12 {
        labels.first()
    } else if h >= 18 && labels.len() > 2 {
        labels.get(2)
    } else {
        labels.get(1)
    };
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let chars: Vec<char> = pat.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        let num = |v: u32| if n >= 2 { format!("{v:02}") } else { v.to_string() };
        match c {
            'y' if n >= 4 => out.push_str(&format!("{y:04}")),
            'y' => out.push_str(&format!("{:02}", y.rem_euclid(100))),
            'M' => out.push_str(&num(mo)),
            'd' => out.push_str(&num(d)),
            'H' => out.push_str(&num(h)),
            'h' => out.push_str(&num(h12)),
            'm' => out.push_str(&format!("{mi:02}")),
            'a' => out.push_str(label.copied().unwrap_or("")),
            _ => out.extend(std::iter::repeat(c).take(n)),
        }
        i += n;
    }
    out
}

#[cfg(test)]
mod comment_date_tests {
    use super::format_comment_date as f;

    #[test]
    fn the_date_of_a_comment_follows_the_short_format_of_the_language() {
        let (a, b) = ((2026, 12, 5, 9, 5), (2026, 12, 25, 21, 45));
        assert_eq!(f("yyyy/MM/dd H:mm", "AM|PM", a), "2026/12/05 9:05");
        assert_eq!(f("yyyy/MM/dd H:mm", "AM|PM", b), "2026/12/25 21:45");
        assert_eq!(f("M/d/yy, h:mm a", "AM|PM", a), "12/5/26, 9:05 AM");
        assert_eq!(f("M/d/yy, h:mm a", "AM|PM", b), "12/25/26, 9:45 PM");
        assert_eq!(f("yy. M. d. a h:mm", "오전|오후", a), "26. 12. 5. 오전 9:05");
        assert_eq!(f("yyyy/M/d ah:mm", "上午|下午|晚上", b), "2026/12/25 晚上9:45");
        assert_eq!(f("HH:mm d/M/yy", "AM|PM", a), "09:05 5/12/26");
        assert_eq!(super::comment_date("not a date"), "");
    }
}

pub fn now_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // 地方時のずれ(TZ の秒)。取れなければ UTC のまま出す
    let off = std::env::var("TZ_OFFSET_SECS").ok().and_then(|v| v.parse::<i64>().ok());
    let secs = secs + off.unwrap_or_else(local_offset_secs);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, (rem % 3600) / 60)
}

/// The time now in UTC as ISO 8601 to the second with the zone letter, the form of `dT` in
/// a threaded comment (the zone is Z there, not the local time).
pub fn now_utc_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// A time of a comment as shown: "YYYY-MM-DD HH:MM". A time with the letter Z (UTC) is shown
/// in the local time of the PC, as Euro-Office does; one without a zone is shown as it is.
pub fn comment_time_shown(when: &str) -> String {
    let plain = |w: &str| w.replace('T', " ").chars().take(16).collect::<String>();
    let Some(body) = when.strip_suffix('Z') else { return plain(when) };
    let num = |r: std::ops::Range<usize>| body.get(r).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d), Some(h), Some(mi)) = (num(0..4), num(5..7), num(8..10), num(11..13), num(14..16))
    else {
        return plain(body);
    };
    // Days from the civil date (the inverse of `civil_from_days`)
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * mm + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let off = std::env::var("TZ_OFFSET_SECS").ok().and_then(|v| v.parse::<i64>().ok()).unwrap_or_else(local_offset_secs);
    let secs = days * 86_400 + h * 3600 + mi * 60 + off;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, (rem % 3600) / 60)
}

/// 地方時のずれ(秒)。/etc/localtime を読む気は無いので、
/// date が居れば1回だけ聞き、居なければ 0(UTC)— 表示だけの用途
fn local_offset_secs() -> i64 {
    std::process::Command::new("date")
        .arg("+%z")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let sign = if s.starts_with('-') { -1 } else { 1 };
            let h: i64 = s.get(1..3)?.parse().ok()?;
            let mi: i64 = s.get(3..5)?.parse().ok()?;
            Some(sign * (h * 3600 + mi * 60))
        })
        .unwrap_or(0)
}

/// 1970-01-01 からの日数 → (年, 月, 日)。Howard Hinnant の civil_from_days
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

actions!(
    jo_edit,
    [
        Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll,
        SelectUp, SelectDown,
        // Shift+Home / End / PageUp / PageDown
        SelectHome, SelectEnd, SelectPageUp, SelectPageDown,
        Home, End, Enter, ShiftEnter, Undo, Redo, Save, Open, Up, Down, Tab, ShiftTab,
        Copy, Cut, Paste, PasteValues, Quit, ContextMenu, Cancel,
        WordLeft, WordRight, SelectWordLeft, SelectWordRight, PageUp, PageDown,
        // 表の「データの端へ」(Ctrl+↑↓)。左右は WordLeft/WordRight が兼ねる。
        // **受け口を持つのは calc だけ** — 束縛があっても writer では動かない
        // (docs/design/appearance.ja.md「キーの嘘 — 束縛と受け口は別」)
        EdgeUp, EdgeDown, SelectEdgeUp, SelectEdgeDown,
        Find, FindReplace, DocHome, DocEnd, SelectDocHome, SelectDocEnd, EditCell, Recalc, RecalcSheet, NewLine,
        UiBigger, UiSmaller, InsLink,
        // 文字飾りの割り当て(本家 Ctrl+B/I/U/5)。**calc と writer の
        // 両方に受け口がある** — 片方だけだと「キーの嘘」になる
        Bold, Italic, Underline, Strikeout,
        /// 昔ながらの配列数式を入れる(Ctrl+Shift+Enter)。**calc だけ**が
        /// 受け口を持つ — writer には表の配列という考えが無い
        ArrayEnter,
        /// 毎日使う鍵。**受け口は両方のアプリに置く**(片方だけだと嘘になる)
        InsertFn, PercentFmt, Print, FullScreen, SaveAs, FlashFill,
        ZoomReset, Help, InsDate, InsTime,
        /// Update the fields (F9). **Only writer has a receiver**
        UpdateFields,
        /// シートの行き来と参照の $ 回し。**calc だけ**が受け口を持つ —
        /// writer にシートも A1 参照も無い
        PrevSheet, NextSheet, CycleRef,
        /// スライサーの板が開いている間だけ意味がある2つ。**calc だけ**
        SlicerMulti, SlicerClear,
        /// 定番の増強(2026-08-14 発注者「割り当てが足りない」)。
        /// **calc だけ**が受け口を持つ
        CellFormat, SelectCol, SelectRow, AutoSum, FillDown, FillRight,
        Jump, ToggleFilter, MakeTable, AddComment,
        /// 同じ増強の **writer だけ**の側(揃え・改ページ・文字の大小)
        AlignLeft, AlignCenter, AlignRight, AlignJustify, PageBreak,
        FontBigger, FontSmaller,
        // Euro-Office's shortcuts of the document editor (Shortcuts.js)
        DeleteWordLeft, DeleteWordRight, LineBreak, ColumnBreak, Heading1, Heading2, Heading3,
        ListBullet, IndentMore, IndentLess, Superscript, Subscript, ClearLook, ShowMarks,
        /// Euro-Office's shortcuts of the special characters. **Only writer has a receiver**
        InsEmDash, InsEnDash, InsNbHyphen, InsNbSpace, InsCopyright, InsRegistered,
        InsTrademark, InsEllipsis,
        /// Switches an .adoc between editing on the page and the text beside its
        /// pages. **Only writer has a receiver**
        ToggleCodeView,
    ]
);

/// 標準の割り当て。アプリの起動時に一度呼ぶ。
/// **Alt のキーヒントの札**(2026-08-13、台帳「Alt キーヒント」)。
///
/// `n` 個の物に、打ち分けられる札を1つずつ配る。**札は画面に重ねて出す** —
/// 本家は言葉から頭文字を取るが、こちらのリボンは日本語なので頭文字が
/// 取れない。だから**順番に配って、配った札をその場に見せる**。
/// 覚える物ではなく、読む物にする。
///
/// 並びは打ちやすい順(ホームポジション → 上段 → 下段 → 数字)。
/// 36 を超えたら**全部2文字**にする — 1文字と2文字を混ぜると、
/// `A` を打った時に「A で決まり」か「AS の途中」か決められない
pub fn key_hints(n: usize) -> Vec<String> {
    const POOL: &[u8] = b"ASDFGHJKLQWERTYUIOPZXCVBNM1234567890";
    let one = |i: usize| (POOL[i] as char).to_string();
    if n <= POOL.len() {
        return (0..n).map(one).collect();
    }
    // 2文字。頭の字ごとに POOL 個ぶら下がる
    (0..n)
        .map(|i| format!("{}{}", one(i / POOL.len()), one(i % POOL.len())))
        .collect()
}


/// **Add the Command form of every Control shortcut** (macOS).
///
/// The key table is written with `ctrl-`, the way Windows and Linux name it,
/// and gpui reads `ctrl-` as the Control key on a Mac as well. Word and Excel
/// on a Mac put the same shortcut on Command, so Command+C has to copy. The
/// Control binding is kept, and the Command one is added beside it; a Command
/// key the table already names for something else is left alone.
pub fn add_command_keys(rows: &mut Vec<(String, String)>) {
    let cmd_of = |k: &str| -> Option<String> {
        k.contains("ctrl-").then(|| {
            k.split_whitespace()
                .map(|part| match part.strip_prefix("ctrl-") {
                    Some(rest) => format!("cmd-{rest}"),
                    None => part.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
    };
    let taken: std::collections::BTreeSet<String> = rows.iter().map(|(k, _)| k.clone()).collect();
    let mut soeru: Vec<(String, String)> = Vec::new();
    for (k, n) in rows.iter() {
        if let Some(c) = cmd_of(k) {
            if !taken.contains(&c) && !soeru.iter().any(|(x, _)| *x == c) {
                soeru.push((c, n.clone()));
            }
        }
    }
    rows.extend(soeru);
}

/// 操作名 → 束縛を1本作る。知らない名前は None(呼ぶ側が言う)
fn make_binding(key: &str, name: &str, context: &'static str) -> Option<KeyBinding> {
    macro_rules! table {
        ($($n:ident),+ $(,)?) => {
            $(if name.eq_ignore_ascii_case(stringify!($n)) {
                // **端末のパネル(key_context "term")の中では効かせない**
                // (2026-09-08)。Enter や Ctrl+U がここで先に取られて、
                // 端末に届かず本文に入っていた
                let pred = format!("{context} && !term");
                return Some(KeyBinding::new(key, $n, Some(&pred)));
            })+
        };
    }
    table!(
        Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll,
        SelectUp, SelectDown, SelectHome, SelectEnd, SelectPageUp, SelectPageDown, Home, End, Enter, ShiftEnter, Undo, Redo, Save, Open, Up,
        Down, Tab, ShiftTab, Copy, Cut, Paste, PasteValues, Quit, ContextMenu,
        Cancel, WordLeft, WordRight, SelectWordLeft, SelectWordRight, PageUp,
        PageDown, EdgeUp, EdgeDown, SelectEdgeUp, SelectEdgeDown, Find, FindReplace,
        DocHome, DocEnd, SelectDocHome, SelectDocEnd, EditCell, Recalc, RecalcSheet, NewLine, UiBigger,
        UiSmaller, InsLink, Bold, Italic, Underline, Strikeout, ArrayEnter,
        InsertFn, PercentFmt, Print, FullScreen, SaveAs, FlashFill, ZoomReset,
        Help, InsDate, InsTime, UpdateFields, PrevSheet, NextSheet, CycleRef, SlicerMulti,
        SlicerClear, CellFormat, SelectCol, SelectRow, AutoSum, FillDown,
        FillRight, Jump, ToggleFilter, MakeTable, AddComment, AlignLeft,
        AlignCenter, AlignRight, AlignJustify, PageBreak, FontBigger,
        FontSmaller, InsEmDash, InsEnDash, InsNbHyphen, InsNbSpace, InsCopyright,
        InsRegistered, InsTrademark, InsEllipsis, ToggleCodeView,
        DeleteWordLeft, DeleteWordRight, LineBreak, ColumnBreak, Heading1, Heading2, Heading3, ListBullet, IndentMore, IndentLess, Superscript, Subscript, ClearLook, ShowMarks,
    );
    None
}

static KEY_WARNINGS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// Warnings found while building the key bindings at startup: an unknown
/// command name, a key that cannot be read, or two bindings that want the same
/// key. The app shows them in the status bar. This is the way out, so that they
/// are not dropped silently.
pub fn key_warnings() -> &'static [String] {
    KEY_WARNINGS.get().map(Vec::as_slice).unwrap_or(&[])
}



/// 標準の割り当て+settings.toml の `key.操作名 = "鍵"` の上書き。
/// アプリの起動時に一度呼ぶ。読めなかった行の言い分は [`key_warnings`]
pub fn bindings_for(app: &str, context: &'static str) -> Vec<KeyBinding> {
    let overrides = settings::get_prefixed("key.");
    let (rows, warns) = compose_keys(
        &default_keys(app),
        &overrides,
        // 名前が操作として実在するか(束縛を1本試作して確かめる —
        // 操作の一覧を二重に持たないため)
        &|n| make_binding("ctrl-a", n, context).is_some(),
        // **鍵の書き方が読めるか。ここが gpui のアプリである証**(2026-08-15)。
        // face::compose_keys は判定を持たず、アプリから受け取る — Kotlin /
        // Swift のアプリはそれぞれの読み手を渡す
        &|part| gpui::Keystroke::parse(part).is_ok(),
    );
    // **On a Mac the same shortcut sits on Command.** The table is written
    // with `ctrl-`, which is what Windows and Linux use, and gpui reads
    // `ctrl-` as the Control key on every platform, so Command+C did
    // nothing in the app (2026-09-23)
    let mut rows = rows;
    if cfg!(target_os = "macos") {
        add_command_keys(&mut rows);
    }
    let out = rows
        .iter()
        .filter_map(|(k, n)| make_binding(k, n, context))
        .collect();
    // 言い分はここで初めて言葉になる(compose_keys は言語を知らない)
    let said = warns
        .iter()
        .map(|w| match w {
            KeyWarn::UnknownAction(n) => {
                crate::tf!("key_settings_names_unknown", n).to_string()
            }
            KeyWarn::BadKey(n, k) => {
                crate::tf!("shortcut_key_settings_cannot", n, k).to_string()
            }
            KeyWarn::Contested(k, a, b) => crate::tf!(
                "shortcut_claimed_both_wins", k, a, b, b
            )
            .to_string(),
        })
        .collect();
    let _ = KEY_WARNINGS.set(said);
    out
}

/// GPUI の EntityInputHandler が求める操作を、Editor の言葉に翻訳する。
///
/// アプリ側は「編集対象の Editor をくれ」とだけ実装すればよく、
/// UTF-16 との変換や marked の扱いはここで閉じる。
pub trait HasEditor {
    fn editor(&mut self) -> &mut Editor;
    fn editor_ref(&self) -> &Editor;
    /// 本文が変わったときに呼ばれる(組版のやり直し・再計算など)
    fn on_edited(&mut self) {}
    /// **変える直前**に呼ばれる。取り消しの控えを取る場所。
    /// `typing` が真なら打鍵の一手(続けて打った分はまとめてよい)。
    /// 既定は何もしない — 控えを持たないアプリはそのまま
    fn before_edit(&mut self, _typing: bool) {}
    /// 数学オートコレクト(`\alpha` → α)を掛けるか。
    /// **既定は切** — 打鍵の途中で勝手に置き換わる物を、黙って入れない
    fn math_autocorrect(&self) -> bool {
        false
    }
    /// Called when autocorrect has changed something, so that it can be shown
    /// in the status bar. `was` is the original spelling.
    fn on_autocorrect(&mut self, _was: &str) {}
}

/// EntityInputHandler の中身。アプリの impl から丸ごと委譲する。
pub mod handler {
    use super::*;

    pub fn text_for_range<T: HasEditor>(
        this: &mut T,
        range_utf16: Range<usize>,
        actual: &mut Option<Range<usize>>,
    ) -> Option<String> {
        let e = this.editor_ref();
        let r = e.byte_range(range_utf16);
        actual.replace(e.utf16_range(r.clone()));
        e.text().get(r).map(|s| s.to_string())
    }

    pub fn selected_range_utf16<T: HasEditor>(this: &T) -> Range<usize> {
        let e = this.editor_ref();
        e.utf16_range(e.selection())
    }

    pub fn marked_range_utf16<T: HasEditor>(this: &T) -> Option<Range<usize>> {
        let e = this.editor_ref();
        e.marked_range().map(|r| e.utf16_range(r))
    }

    pub fn unmark<T: HasEditor>(this: &mut T) {
        this.editor().clear_marked();
        this.on_edited();
    }

    /// 確定した文字が来た(通常の入力・IMEの確定・貼り付け)
    pub fn replace<T: HasEditor>(this: &mut T, range_utf16: Option<Range<usize>>, text: &str) {
        // The step of undo of a conversion was taken when its first letters came
        if this.editor_ref().marked_range().is_none() {
            this.before_edit(true);
        }
        // **区切りを打った時**に数学オートコレクトを掛ける(`\alpha ` → `α `)。
        // 打っている途中に替えると、`\pi` を打とうとして `\p` で止まった人が
        // 困る。**入れる前に**掛けるので、記号と区切りで1手になり、
        // Backspace 1回で綴りに戻る
        let auto = this.math_autocorrect() && is_delim(text);
        let mut was = None;
        {
            let e = this.editor();
            if let Some(r) = range_utf16 {
                let b = e.byte_range(r);
                e.move_to(b.start, false);
                e.move_to(b.end, true);
            }
            // 変換中なら確定、そうでなければ普通の挿入。
            // どちらも undo の1手になる(Editor 側の規則)
            if e.marked_range().is_some() {
                e.commit_marked(text);
            } else if !auto || !e.autocorrect_math(text) {
                e.insert(text);
            } else {
                was = e.just_autocorrected().map(|s| s.to_string());
            }
        }
        if let Some(was) = was {
            this.on_autocorrect(&was);
        }
        this.on_edited();
    }

    /// オートコレクトの引き金になる打鍵か(綴りの終わりを告げる文字)。
    /// 英字と `\` は綴りの続きなので引き金にしない
    fn is_delim(text: &str) -> bool {
        let mut it = text.chars();
        match (it.next(), it.next()) {
            (Some(c), None) => !c.is_ascii_alphabetic() && c != '\\',
            _ => false, // 2文字以上(貼り付け・IME の確定)は引き金にしない
        }
    }

    /// 変換中の文字が来た(未確定)
    pub fn replace_and_mark<T: HasEditor>(
        this: &mut T,
        range_utf16: Option<Range<usize>>,
        text: &str,
        sel_utf16: Option<Range<usize>>,
    ) {
        // The unfinished letters go into the document as well, so the step of undo is taken
        // before the first of them; taken at the end of the conversion it would hold them
        if this.editor_ref().marked_range().is_none() && !text.is_empty() {
            this.before_edit(true);
        }
        {
            let e = this.editor();
            if let Some(r) = range_utf16 {
                let b = e.byte_range(r);
                e.move_to(b.start, false);
                e.move_to(b.end, true);
            }
            // 未確定の中での選択(変換対象の文節)はバイト位置に直す
            let sel = sel_utf16.map(|r| {
                let bytes = |u: usize| {
                    text.char_indices()
                        .scan(0usize, |acc, (b, c)| {
                            let cur = *acc;
                            *acc += c.len_utf16();
                            Some((cur, b))
                        })
                        .find(|(u16pos, _)| *u16pos >= u)
                        .map(|(_, b)| b)
                        .unwrap_or(text.len())
                };
                bytes(r.start)..bytes(r.end)
            });
            e.set_marked(text, sel);
        }
        this.on_edited();
    }

    pub fn text_len_utf16<T: HasEditor>(this: &T) -> usize {
        this.editor_ref().utf16_len()
    }
}

#[cfg(test)]
mod svg_tests {
    #[test]
    fn svg_converts_to_a_high_dpi_png() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#165E83"/></svg>"##;
        let (png, w, h) = super::svg_to_png(svg, 3.0).expect("直せない");
        assert_eq!((w, h), (40, 20), "論理の寸法が違う");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']), "PNG になっていない");
        // 3倍の画素で描かれている(頭の IHDR の幅)
        let pw = u32::from_be_bytes(png[16..20].try_into().unwrap());
        assert_eq!(pw, 120, "高精細になっていない: {pw}px");
    }

    fn b64(data: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in data.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() { s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char) } else { s.push('=') }
            }
        }
        s
    }

    fn red_png() -> Vec<u8> {
        let mut p = resvg::tiny_skia::Pixmap::new(10, 10).unwrap();
        p.fill(resvg::tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        p.encode_png().unwrap()
    }

    fn svg_with_image(href: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="20"><image x="0" y="0" width="40" height="20" xlink:href="{href}"/></svg>"#)
    }

    #[test]
    fn an_svg_does_not_read_a_file_it_names() {
        let dir = std::env::temp_dir().join(format!("svg-nofile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("red.png");
        std::fs::write(&path, red_png()).unwrap();
        let (png, _, _) = super::svg_to_png(svg_with_image(&path.to_string_lossy()).as_bytes(), 1.0).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let img = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
        let c = img.pixel(10, 10).unwrap();
        assert_eq!([c.red(), c.green(), c.blue(), c.alpha()], [255, 255, 255, 255], "the file was read");
    }

    #[test]
    fn the_files_an_svg_named_and_were_not_read_are_counted() {
        let (_, none) = super::svg_to_png_counting(svg_with_image("/etc/hostname").as_bytes(), 1.0).unwrap();
        assert_eq!(none, 1);
        let two = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="20"><image width="4" height="4" xlink:href="a.png"/><image width="4" height="4" xlink:href="b/c.png"/></svg>"#;
        assert_eq!(super::svg_to_png_counting(two.as_bytes(), 1.0).unwrap().1, 2);
        // An embedded image and an SVG without images count nothing
        let href = format!("data:image/png;base64,{}", b64(&red_png()));
        assert_eq!(super::svg_to_png_counting(svg_with_image(&href).as_bytes(), 1.0).unwrap().1, 0);
        let plain = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>"##;
        assert_eq!(super::svg_to_png_counting(plain, 1.0).unwrap().1, 0);
    }

    #[test]
    fn an_svg_still_shows_an_image_it_embeds() {
        let href = format!("data:image/png;base64,{}", b64(&red_png()));
        let (png, _, _) = super::svg_to_png(svg_with_image(&href).as_bytes(), 1.0).unwrap();
        let img = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
        let c = img.pixel(10, 10).unwrap();
        assert_eq!([c.red(), c.green(), c.blue(), c.alpha()], [255, 0, 0, 255]);
    }

    #[test]
    fn a_huge_svg_is_drawn_smaller_not_refused() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="100"><rect width="100000" height="100"/></svg>"#;
        let (png, w, h) = super::svg_to_png(svg, 3.0).unwrap();
        assert_eq!((w, h), (100000, 100));
        let img = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
        assert!(img.width() <= 4096 && img.height() <= 4096);
    }

    #[test]
    fn a_broken_svg_is_refused() {
        assert!(super::svg_to_png(b"not svg", 3.0).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Command+C copies on a Mac.** The key table names `ctrl-c`, which
    /// gpui reads as the Control key everywhere, so the app answered no
    /// Command shortcut at all (2026-09-23). The Control binding stays.
    #[test]
    fn a_control_shortcut_gets_a_command_one_beside_it() {
        let mut rows: Vec<(String, String)> = [
            ("ctrl-c", "Copy"),
            ("ctrl-shift-s", "SaveAs"),
            ("cmd-q", "Quit"),
            ("ctrl-q", "Cancel"),
            ("f5", "Recalc"),
        ]
        .iter()
        .map(|(k, n)| (k.to_string(), n.to_string()))
        .collect();
        add_command_keys(&mut rows);
        let has = |k: &str, n: &str| rows.iter().any(|(a, b)| a == k && b == n);
        assert!(has("ctrl-c", "Copy"), "Control の割り当てが消えた");
        assert!(has("cmd-c", "Copy"), "Command+C が無い");
        assert!(has("cmd-shift-s", "SaveAs"), "修飾が2つでも足りていない");
        // 表が先に名乗った Command の鍵は、そのまま
        assert!(has("cmd-q", "Quit"), "表の cmd-q が書き換わった");
        assert!(!has("cmd-q", "Cancel"), "取られている鍵に重ねた");
        assert_eq!(rows.iter().filter(|(k, _)| k == "f5").count(), 1, "修飾の無い鍵まで増えた");
    }

    #[test]
    fn only_http_https_and_mailto_links_go_outside() {
        for ok in [
            "http://example.com",
            "https://example.com/a?b=c",
            "HTTPS://Example.com",
            "  mailto:a@example.com ",
            "MailTo:a@example.com",
        ] {
            assert!(link_goes_outside(ok), "{ok}");
        }
        for no in [
            "",
            "example.com",
            "www.example.com",
            "docs/a.pdf",
            "../a.sh",
            "/usr/bin/xterm",
            "file:///etc/passwd",
            "FILE:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "smb://host/share",
            "\\\\host\\share\\a.exe",
            "C:\\Windows\\System32\\calc.exe",
            "ftp://example.com",
            "httpx://example.com",
            "http//example.com",
            "#Sheet2!B5",
            "ｈｔｔｐ://example.com",
        ] {
            assert!(!link_goes_outside(no), "{no}");
        }
    }

    #[test]
    fn only_known_kinds_are_handed_to_the_os() {
        use std::path::Path;
        for ok in [
            "a.pdf", "a.PDF", "x/b.png", "b.JPG", "b.jpeg", "c.gif", "c.webp", "c.bmp", "c.tif",
            "c.TIFF", "n.txt", "n.md", "n.LOG", "t.csv", "t.TSV", "/home/u/a.b.pdf",
        ] {
            assert!(outside_kind_allowed(Path::new(ok)), "{ok}");
        }
        for no in [
            "", "a", "x/README", "a.sh", "a.desktop", "a.deb", "a.AppImage", "a.exe", "a.py",
            "a.html", "a.svg", "a.SVG", "a.pdf.sh", "a.bat", "a.jar", "a.command", ".pdf",
            "a.pdf ", "a.txt.desktop", "pdf",
        ] {
            assert!(!outside_kind_allowed(Path::new(no)), "{no}");
        }
    }

    /// **3つの OS すべてで関連付けの道具を持つ**(2026-08-24 発注者
    /// 「当然、すべての OS でやる」)。前は xdg-open の決め打ちで、
    /// mac と Windows では何も起きませんでした。
    #[test]
    fn the_file_association_tool_depends_on_the_os() {
        let name = opener_name();
        if cfg!(target_os = "macos") {
            assert_eq!(name, "open");
        } else if cfg!(target_os = "windows") {
            // **cmd /c start は使いません。** cmd は受け取った字をもう一度
            // 自分の規則で解き直すので、`&` を含む名前で意図しない命令に
            // なり得ます。explorer.exe は普通の実行ファイルです
            assert_eq!(name, "explorer.exe");
            assert!(!name.contains("cmd"), "cmd を経由してはいけません");
        } else {
            assert_eq!(name, "xdg-open");
        }
    }

    /// この機械にその道具が在ること(無ければ実機で開けない)。
    #[test]
    fn the_file_association_tool_exists_on_the_machine() {
        let name = opener_name();
        let exists = std::process::Command::new(name)
            .arg("--version")
            .output()
            .is_ok();
        assert!(exists, "{name} がこの機械にありません");
    }

    struct App {
        ed: Editor,
        edits: usize,
    }
    impl HasEditor for App {
        fn editor(&mut self) -> &mut Editor { &mut self.ed }
        fn editor_ref(&self) -> &Editor { &self.ed }
        fn on_edited(&mut self) { self.edits += 1 }
    }

    fn app(s: &str) -> App {
        App { ed: Editor::new(s), edits: 0 }
    }

    #[test]
    fn repeated_hits_on_the_same_target_collapse_into_one() {
        use std::time::{Duration, Instant};
        let within = Duration::from_secs(5);
        let t0 = Instant::now();
        let mut last = None;
        // 1回目は通り、直後の連打(同じ相手)は止まる
        assert!(open_gate(&mut last, "/tmp/a", t0, within));
        assert!(!open_gate(&mut last, "/tmp/a", t0 + Duration::from_millis(300), within));
        assert!(!open_gate(&mut last, "/tmp/a", t0 + Duration::from_secs(4), within));
        // 別の相手はすぐ通る(URL とフォルダを続けて開くのは正当)
        assert!(open_gate(&mut last, "https://example.com", t0 + Duration::from_secs(1), within));
        // 時間が経てば同じ相手ももう一度通る(窓を閉じてしまった後の開き直し)
        assert!(open_gate(&mut last, "https://example.com", t0 + Duration::from_secs(7), within));
    }

    #[test]
    fn ordinary_typing_reaches_the_text() {
        let mut a = app("");
        handler::replace(&mut a, None, "サンプル商事");
        assert_eq!(a.ed.text(), "サンプル商事");
        assert_eq!(a.edits, 1, "組版のやり直しが呼ばれる");
    }

    #[test]
    fn ime_full_cycle_works() {
        let mut a = app("特定");
        // 「ぼうか」を打つ(未確定)
        handler::replace_and_mark(&mut a, None, "ぼうか", None);
        assert_eq!(a.ed.text(), "特定ぼうか");
        assert!(handler::marked_range_utf16(&a).is_some());
        // 変換して「防火」(まだ未確定)
        handler::replace_and_mark(&mut a, None, "防火", None);
        assert_eq!(a.ed.text(), "特定防火");
        // 確定
        handler::replace(&mut a, None, "防火");
        assert_eq!(a.ed.text(), "特定防火");
        assert!(handler::marked_range_utf16(&a).is_none());
        // undo は1手で変換前に戻る
        assert!(a.ed.undo());
        assert_eq!(a.ed.text(), "特定");
    }

    #[test]
    fn replacement_by_utf16_range_works() {
        let mut a = app("あいうえお");
        // UTF-16 で 1..3 =「いう」
        handler::replace(&mut a, Some(1..3), "XY");
        assert_eq!(a.ed.text(), "あXYえお");
    }

    #[test]
    fn the_selection_is_returned_in_utf16() {
        let mut a = app("あa亜");
        a.ed.select_all();
        // あ=1, a=1, 亜=1 → 3単位
        assert_eq!(handler::selected_range_utf16(&a), 0..3);
        assert_eq!(handler::text_len_utf16(&a), 3);
    }

    #[test]
    fn cancelling_conversion_leaves_nothing_behind() {
        let mut a = app("設備");
        handler::replace_and_mark(&mut a, None, "りよう", None);
        handler::unmark(&mut a);
        assert_eq!(a.ed.text(), "設備");
    }

    #[test]
    fn clause_selection_converts_to_byte_positions() {
        let mut a = app("");
        // 「サンプル商事」のうち UTF-16 で 0..2 =「サン」が変換対象
        handler::replace_and_mark(&mut a, None, "サンプル商事", Some(0..2));
        assert_eq!(a.ed.selection(), 0.."サン".len(), "UTF-16→バイトの変換が違う");
    }
}

/// Call once at app start for every window-owning binary.
/// Euro-Office, GNOME and macOS (since 10.14) draw grey anti-aliasing, while GPUI's Linux
/// default uses sub-pixel (coloured) anti-aliasing when the GPU supports dual-source blending.
/// Grey is used on every platform so text looks the same as Euro-Office.
pub fn init_text_rendering(cx: &mut gpui::App) {
    cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
}

#[cfg(test)]
mod comment_time_tests {
    #[test]
    fn a_utc_time_is_shown_in_the_local_time_of_the_pc() {
        // Set once for this test: JST. A time without a zone is shown as it is.
        std::env::set_var("TZ_OFFSET_SECS", "32400");
        assert_eq!(super::comment_time_shown("2026-12-22T11:58:52.87Z"), "2026-12-22 20:58");
        assert_eq!(super::comment_time_shown("2026-12-22T20:30:00Z"), "2026-12-23 05:30");
        assert_eq!(super::comment_time_shown("2026-12-22T11:58:00"), "2026-12-22 11:58");
        std::env::remove_var("TZ_OFFSET_SECS");
    }
    #[test]
    fn the_time_of_a_new_comment_is_utc_with_the_zone_letter() {
        let w = super::now_utc_iso();
        assert!(w.ends_with('Z') && w.len() == 20 && w.as_bytes()[10] == b'T', "{w}");
    }
}

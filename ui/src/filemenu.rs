//! **ファイルのページの項目 — 表で持つ**(統合の段8 の1。2026-08-20)。
//!
//! 前は項目も押し先も画面の中に**その場の閉包**で書いてありました。
//! 「新規作成」「開く」「保存」…と20個ほど並び、うち 17 個は writer と calc で
//! 同じ id・同じ意味なのに、二度書かれていました。
//!
//! *この段では見た目を変えません。* 項目を表にし、押し先を1つの `match` に
//! 集めるだけです。**次の段で aiseed-office がこの表を読んでページを描きます** —
//! そのとき押し先が閉包のままだと、外から呼べません。
//!
//! ここが持つのは*何が並ぶか*だけで、*どう描くか*は画面の側にあります
//! (ファイルのページは全面で、色も組み方も画面ごとに違うため)。

/// ファイルのページの項目1つ。
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// 押されたときに画面へ渡す名前。**writer と calc で同じ物は同じ id**
    pub id: &'static str,
    /// 画面に出す見出し(訳し済み)
    pub label: String,
    /// 押せるか。**押せない物は灰色で出す** — できないことを、
    /// できるように見せない
    pub ready: bool,
    /// この項目の前に空きを入れる(組の区切り)
    pub gap: bool,
    /// いまこの面を出しているか(右に出ている面の項目を塗る)
    pub on: bool,
    /// 下へ寄せる(詳細設定・ヘルプ・機能のリクエスト)
    pub tail: bool,
}

impl Item {
    /// ふつうの項目。
    pub fn new(id: &'static str, label: impl Into<String>) -> Item {
        Item { id, label: label.into(), ready: true, gap: false, on: false, tail: false }
    }
    /// 押せない項目(灰色)。
    pub fn grey(mut self) -> Item {
        self.ready = false;
        self
    }
    /// 前に空きを入れる。
    pub fn gap(mut self) -> Item {
        self.gap = true;
        self
    }
    /// いまこの面を出している。
    pub fn on(mut self, v: bool) -> Item {
        self.on = v;
        self
    }
    /// 下へ寄せる。
    pub fn tail(mut self) -> Item {
        self.tail = true;
        self
    }
}


/// **ファイルのページの共通の腕が触る面**(統合の段8 の3)。
///
/// `appcmd::Screen` と同じ考え方です。**欄はここから増やさない** —
/// 増やすほど「画面の中身」が漏れて、aiseed-office へ移せなくなります。
pub trait FileScreen: crate::appcmd::Screen {
    /// 「‹ 戻る」— ファイルのページに来る前の段へ
    fn tab_to_prev(&mut self);
    /// 右に出す面を替える(0=詳細情報 1=最近開いた 2=詳細設定 9=バージョン情報)
    fn set_file_view(&mut self, v: u8);
    /// いま開いているファイルの道
    fn opened(&self) -> Option<std::path::PathBuf>;
    /// File > Search a folder: asks the app that embeds the editor to open its large dialog
    fn ask_folder_search(&mut self);
    /// File > Download from Server and Upload to Server: asks the app that embeds the editor
    /// to open its dialog (the dialog and the `sftp` calls belong to the app)
    fn ask_server(&mut self, ask: crate::serverdlg::Ask);
    /// Whether the document has changes that are not saved
    fn unsaved(&self) -> bool;

    // ---- 文書を扱うアプリの共通の動詞 ----
    //
    // **aiseed-office がページを描くときに呼ぶ口**でもあります(段8 の3)。
    // 中身はアプリの物(文書とブックでは保存の仕方が違う)ですが、
    // *何ができるか*は同じなので、名前を1つにします。
    /// 新しく作る。作れたら真(書きかけがあるときは断って偽)
    fn new_file(&mut self) -> bool;
    /// 開く窓を出す
    fn open_dialog_now(&mut self, cx: &mut gpui::Context<Self>)
    where
        Self: Sized;
    /// **フォルダを開く窓を出す**(2026-08-25 発注者「どうしてフォルダーを
    /// 開くがないのだ」)。綴りはフォルダなので、仕事を替えるとはフォルダを
    /// 替えることです。前は*起動のときにしか*選べませんでした
    fn folder_dialog_now(&mut self, cx: &mut gpui::Context<Self>)
    where
        Self: Sized;
    /// 上書き保存
    fn save_now(&mut self, cx: &mut gpui::Context<Self>)
    where
        Self: Sized;
    /// 名前を付けて保存
    fn save_as_now(&mut self, cx: &mut gpui::Context<Self>)
    where
        Self: Sized;
    /// 終わる(書きかけがあれば確認へ)
    fn quit_now(&mut self, cx: &mut gpui::Context<Self>)
    where
        Self: Sized;
    /// 名前の付いた段へ移る。名前は骨組み(ribbon::skeleton。リボンは1つ)の英語("Protection" など)
    fn goto_tab_named(&mut self, name: &str);

    /// ファイルのページに**保護の一覧**を持っているか。持っていれば自分で
    /// その面へ切り替えて真を返します。持っていなければ偽で、リボンの
    /// 保護タブへ飛びます
    fn protect_page(&mut self) -> bool {
        false
    }
}

/// **共通の腕を捌く。** 捌いたら真、アプリの番なら偽。
///
/// 呼ぶ側は自分の `match` の**前**にこれを置きます。同じ id の腕を自分の側に
/// 残すと、こちらが先に取るので**残した腕は死にます**(`appcmd::run` と同じ作法)。
///
/// 2026-08-20 に数えたら、両方にある 14 の腕のうち **12 が中身まで同じ**でした。
/// 段8 の1 は写しを2つの `match` に整理し直しただけで、写しは減っていません。
/// **写しは揃わない** — この回だけで `帯`・一覧・版の控え・最近使った物が
/// 同じ形で食い違っていました。
pub fn run(s: &mut impl FileScreen, id: &str) -> bool {
    match id {
        "f-back" => {
            s.tab_to_prev();
            true
        }
        "f-info" => {
            s.set_file_view(0);
            true
        }
        "f-recent" => {
            s.set_file_view(1);
            true
        }
        "f-opts" => {
            s.set_file_view(2);
            true
        }
        // About: the version, the copyright, the license and the components (ui::about)
        "f-about" => {
            crate::about::reset();
            s.set_file_view(9);
            true
        }
        // The large dialog "Search a folder" belongs to the app, so the page is left and the
        // app is asked
        "f-find" => {
            s.tab_to_prev();
            s.ask_folder_search();
            true
        }
        // **前に保存できずに終わった控えの一覧**(2026-08-21 の B-3)。
        // 中身はアプリが描きます — ここは面を切り替えるだけです
        "f-recover" => {
            s.set_file_view(4);
            true
        }
        // ファイルの置き場をデスクトップの道具で開く。**まだ名前が無ければ
        // そう言う** — 黙って何も起きないのが一番分からない
        "f-place" => {
            let msg = match s.opened().as_ref().and_then(|p| p.parent()) {
                Some(dir) => {
                    let d = dir.display().to_string();
                    match crate::open_outside(&d) {
                        crate::Opened::Yes => crate::tf!("opening", d).to_string(),
                        crate::Opened::JustNow => {
                            crate::t!("just_opened_give_window")
                                .to_string()
                        }
                        crate::Opened::Failed => {
                            crate::tf!("no_application_associated_file", d).to_string()
                        }
                    }
                }
                None => crate::t!("not_file_yet").to_string(),
            };
            s.say(msg);
            true
        }
        // 押せない項目(ヘルプ・機能のリクエスト)は何もしない。
        // テンプレートから作成は、各画面が自分の一覧を出す
        "f-help" | "f-req" => true,
        _ => false,
    }
}

/// 共通の腕のうち、**窓の文脈が要る物**(2026-08-20)。
///
/// `run` と分けているのは `Context<Self>` が要るからです。呼ぶ側は
/// `run` の次にこれを置きます。
pub fn run_cx<S: FileScreen + Sized + 'static>(
    s: &mut S,
    id: &str,
    cx: &mut gpui::Context<S>,
) -> bool {
    match id {
        "f-new" => {
            if s.new_file() {
                s.tab_to_prev();
            }
            true
        }
        "f-open" => {
            s.tab_to_prev();
            s.open_dialog_now(cx);
            true
        }
        "f-folder" => {
            s.tab_to_prev();
            s.folder_dialog_now(cx);
            true
        }
        // Download one file from a server and open it
        "f-download" => {
            let start = s
                .opened()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .or_else(|| crate::settings::get("folder").map(std::path::PathBuf::from))
                .filter(|d| d.is_dir());
            s.tab_to_prev();
            s.ask_server(crate::serverdlg::Ask::Download(start));
            true
        }
        // Save the document, then send it to the server it came from (or to a folder that is
        // asked for). A document without a name has no file to send yet.
        "f-upload" => {
            match s.opened() {
                None => s.say(crate::t!("server_upload_save_first").to_string()),
                Some(p) => {
                    s.save_now(cx);
                    // A save that did not happen (a lock, a refused name) said why
                    if !s.unsaved() {
                        s.tab_to_prev();
                        s.ask_server(crate::serverdlg::Ask::Upload(p));
                    }
                }
            }
            true
        }
        "f-save" => {
            s.save_now(cx);
            true
        }
        "f-saveas" => {
            s.save_as_now(cx);
            true
        }
        "f-quit" => {
            s.quit_now(cx);
            true
        }
        "f-protect" => {
            // 表の側はファイルのページに保護の一覧を持っています。文章の側は
            // まだ無いので、リボンの保護タブへ飛ばします
            // 段名は骨組み(ribbon::skeleton)の英語で引く。
            // 2026-08-26 に骨組みが英語になった後も「保護」で探していたので、
            // 文章の側は押しても何も起きなかった(2026-09-02 の突き合わせで発見)
            if !s.protect_page() {
                s.goto_tab_named("Protection");
            }
            true
        }
        _ => false,
    }
}


// ---- 左の列 ------------------------------------------------------------

/// 左の列の色。**画面のテーマから受け取ります**(ここでは決めない)。
pub struct SideLook {
    /// 列の地
    pub bg: gpui::Rgba,
    /// 右端の線
    pub border: gpui::Rgba,
    /// 押せる項目の字
    pub fg: gpui::Rgba,
    /// 押せない項目の字
    pub gray: gpui::Rgba,
    /// 乗ったとき・いま出している面の地
    pub hover: gpui::Rgba,
    /// 画面の拡大率(表は `us` を掛ける。文章は 1.0)
    pub scale: f32,
}

thread_local! {
    /// The scroll state of the left column; the window has one File menu at a time
    static SIDE_BAR: std::rc::Rc<crate::thinbar::ThinBar> = crate::thinbar::ThinBar::new();
}

/// 場所の控え(点検の道具が座標を当てずに押せるように)。
pub type Boxes =
    std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, (f32, f32, f32, f32)>>>;

/// **左の列を描く**(統合の段8 の本体。2026-08-20)。
///
/// 項目の並びは `file_menu()` が、押したときの中身は `file_menu_click()` が
/// 持ちます。ここが持つのは*並べ方と見た目*だけです。
///
/// 呼ぶ側が3つあります — 文章の画面、表の画面、そして aiseed-office です。
/// 前は同じ 40 行が2箇所に写してあり、片方だけ直る型でした。
///
/// `boxes` を渡すと、項目1つずつの位置を控えます。渡さなければ控えません。
pub fn sidebar<V: gpui::Render>(
    look: &SideLook,
    items: &[Item],
    boxes: Option<Boxes>,
    cx: &mut gpui::Context<V>,
    on: impl Fn(&mut V, &'static str, &mut gpui::Context<V>) + Clone + 'static,
) -> gpui::Div {
    use gpui::prelude::*;
    use gpui::{div, px, SharedString};
    let s = look.scale;
    let (fg, gray, hover) = (look.fg, look.gray, look.hover);
    // Euro-Office's File menu: a 260 px column on the pane colour with a line at its right,
    // 15 px above and 24 px below the items
    // The items keep their height; when the window is too short the main list scrolls and the
    // pinned items stay in view
    let bar = SIDE_BAR.with(|b| b.clone());
    let mut sb = div()
        .id("file-side-list")
        .w_full()
        .min_h_full()
        .flex()
        .flex_col()
        .pt(px(15.0));
    let bottom_head = items.iter().position(|x| x.tail);
    // The items from the first `tail` one on stay pinned at the bottom (Euro-Office's
    // `devider-last`); the others scroll when the window is too short
    let mut tail_box = div().flex_none().flex().flex_col().pb(px(24.0));
    for (k, it) in items.iter().enumerate() {
        let in_tail = bottom_head.is_some_and(|b| k >= b);
        let line = Some(k) == bottom_head || it.gap;
        if line {
            // A divider line with 10 px above and 14 px below (`li.devider`)
            let l = div().mt(px(10.0)).mb(px(10.0)).h(px(1.0)).flex_none().bg(look.border);
            if in_tail { tail_box = tail_box.child(l) } else { sb = sb.child(l) }
        }
        let id = it.id;
        // An item is 28 px tall with 12 px at the left and 16 px at the right, 4 px apart
        let mut d = div().id(id).h(px(s * 28.0)).flex_none().pl(px(12.0)).pr(px(16.0)).mb(px(4.0))
            .flex().items_center().text_size(px(s * 12.0));
        // **控えは最初の子に。** 最後に置くと流れの中で見出しの下に入り、
        // *1項目ぶん下の箱*を控えます(2026-08-17 に実際に踏んだ)
        if let Some(bx) = boxes.clone() {
            d = d.relative().child(
                gpui::canvas(
                    move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                        bx.borrow_mut().insert(
                            id,
                            (
                                f32::from(b.origin.x),
                                f32::from(b.origin.y),
                                f32::from(b.size.width),
                                f32::from(b.size.height),
                            ),
                        );
                    },
                    |_, _: (), _, _| {},
                )
                .absolute()
                .size_full(),
            );
        }
        // The icon of the item (Euro-Office draws one beside the main items; the others keep
        // the column empty so that the labels line up)
        let icon = match id {
            "f-back" => Some("fm-back"),
            "f-new" => Some("fm-new"),
            "f-open" => Some("fm-open"),
            "f-save" => Some("fm-save"),
            "f-print" => Some("fm-print"),
            "f-protect" => Some("fm-protect"),
            "f-info" => Some("fm-info"),
            "f-quit" => Some("fm-quit"),
            "f-opts" => Some("fm-opts"),
            "f-req" => Some("fm-req"),
            "f-help" => Some("fm-help"),
            _ => None,
        };
        let label = if id == "f-back" { it.label.trim_start_matches('\u{2039}').trim_start().to_string() } else { it.label.clone() };
        let slot = div().flex_none().w(px(s * 28.0)).flex().items_center().child(match icon {
            Some(name) => gpui::svg().path(SharedString::from(format!("icons/{name}.svg"))).size(px(s * 20.0))
                .text_color(if it.ready { fg } else { gray }).into_any_element(),
            None => div().into_any_element(),
        });
        let d = if it.ready {
            // Hover and pressed are two shades (Euro-Office's `--highlight-button-*`); the
            // pressed one comes from the theme the screens set with `theme::set_dark`, so
            // `SideLook` keeps its fields and the callers stay as they are
            let pressed = crate::theme::chrome(crate::theme::is_dark(), crate::theme::App::Doc).pressed;
            d.text_color(fg).cursor_pointer().hover(move |st| st.bg(hover)).active(move |st| st.bg(pressed))
        } else {
            d.text_color(gray)
        }
        .child(slot)
        .child(SharedString::from(label));
        let on = on.clone();
        let d = d.on_click(cx.listener(move |v, _, _, cx| {
            on(v, id, cx);
            cx.notify()
        }));
        let d = if it.on { d.bg(hover) } else { d };
        if in_tail { tail_box = tail_box.child(d) } else { sb = sb.child(d) }
    }
    div()
        .w(px(260.0))
        .flex_none()
        .bg(look.bg)
        .border_r_1()
        .border_color(look.border)
        .flex()
        .flex_col()
        // The main list scrolls with Euro-Office's thin rail (`alwaysVisibleY` of the Scroller of
        // `.panel-menu`): drawn while the list does not fit
        .child(
            div().flex_1().min_h(px(0.0)).relative()
                .child(
                    div().id("file-side-scroll").size_full().overflow_y_scroll()
                        .track_scroll(&bar.handle).child(sb),
                )
                .child(bar.element("file-side-bar", &crate::theme::chrome(crate::theme::is_dark(), crate::theme::App::Doc), s)),
        )
        .child(tail_box)
}

// ---- 右の面 ------------------------------------------------------------

/// 右の面の色。**画面のテーマから受け取ります**(ここでは決めない)。
pub struct PaneLook {
    pub fg: gpui::Rgba,
    pub dim: gpui::Rgba,
    pub hover: gpui::Rgba,
    /// 画面の拡大率(表は `us` を掛ける。文章は 1.0)
    pub scale: f32,
}

/// 面の見出し。
pub fn pane_title(look: &PaneLook, t: &str) -> gpui::Div {
    use gpui::prelude::*;
    gpui::div()
        .text_size(gpui::px(look.scale * 16.0))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(look.fg)
        .child(gpui::SharedString::from(t.to_string()))
}

/// 「最近開いた」が空のときの一言。
pub fn recent_empty(look: &PaneLook) -> gpui::Div {
    use gpui::prelude::*;
    gpui::div()
        .text_color(look.dim)
        .child(crate::t!("none_yet_opening_saving"))
}

/// A pane that has nothing to list says so in one line (the templates list uses it).
pub fn empty_note(look: &PaneLook, text: &str) -> gpui::Div {
    use gpui::prelude::*;
    gpui::div().text_color(look.dim).child(gpui::SharedString::from(text.to_string()))
}

/// 「最近開いた」の1行(名前と、その置き場)。
///
/// **押す結び付けは付いていません** — 呼ぶ側が `.on_click(cx.listener(…))`
/// を足します(`ui::filelist::row` と同じ作法)。
pub fn recent_row(look: &PaneLook, i: usize, p: &std::path::Path) -> gpui::Stateful<gpui::Div> {
    use gpui::prelude::*;
    let s = look.scale;
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let dir = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
    let hover = look.hover;
    gpui::div()
        .id(gpui::SharedString::from(format!("recent-{i}")))
        .px_2()
        .py_1()
        .rounded_sm()
        .cursor_pointer()
        .hover(move |st| st.bg(hover))
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            gpui::div()
                .text_size(gpui::px(s * 13.0))
                .text_color(look.fg)
                .child(gpui::SharedString::from(name)),
        )
        .child(
            gpui::div()
                .text_size(gpui::px(s * 11.0))
                .text_color(look.dim)
                .child(gpui::SharedString::from(dir)),
        )
}


// ---- 詳細設定の面(統合の段8。2026-09-04)------------------------------

/// **詳細設定の1行の中の1つ。**
///
/// 押せる物(押すと値が変わる)と、見るだけの字の2つです。
/// 左から順に並びます — 文字の大きさの行は「−」「100%」「+」の3つです
#[derive(Clone, Debug, PartialEq)]
pub enum OptCell {
    /// 押すと変わる値。押しは `id` で画面へ返します。
    /// **`String` です** — 一覧の行は番号を含むため(`python:3`)
    Button { id: String, text: String },
    /// 見るだけの字
    Text(String),
    /// A check box with its label (Euro-Office's form of the advanced settings)
    Check { id: String, on: bool },
    /// The heading of a section of the form; the row's label is the heading
    Head,
    /// The box of a value that is being typed (the text with its caret)
    Typing(String),
    /// A box that cannot be changed for this document (drawn dimmed, as a disabled box)
    Disabled(String),
}

/// The prefix of the id of a button that takes the trust of a folder away. The rest
/// of the id is the folder, as `pyrun::trust::list` gives it.
pub const UNTRUST_PREFIX: &str = "untrust:";

/// The part of the Advanced settings that lists the trusted folders (the macros of a
/// trusted folder are used; see `pyrun::trust`). One row for each folder with the
/// button "Remove trust"; one line saying so when no folder is trusted. Both apps put
/// it at the end of their rows and send the id of a pressed button to
/// [`untrust_click`].
pub fn trust_rows() -> Vec<OptRow> {
    let mut rows = vec![OptRow::head(crate::t!("fm_sec_trusted_folders"))];
    let list = pyrun::trust::list();
    if list.is_empty() {
        rows.push(OptRow::view("", crate::t!("no_trusted_folders")));
    }
    for p in list {
        let shown = p.display().to_string();
        rows.push(OptRow::one(
            shown.clone(),
            format!("{UNTRUST_PREFIX}{shown}"),
            crate::t!("remove_trust").to_string(),
        ));
    }
    rows
}

/// A pressed button of the trust rows: takes the trust of the folder away and writes
/// the list. `None` when `id` is not such a button. Else the folder and the result;
/// the app shows the status and reads its macros again.
pub fn untrust_click(id: &str) -> Option<(std::path::PathBuf, Result<(), String>)> {
    let dir = std::path::PathBuf::from(id.strip_prefix(UNTRUST_PREFIX)?);
    let r = pyrun::trust::untrust(&dir);
    Some((dir, r))
}

/// The id of the button of the reading dictionary row of the Advanced settings.
pub const YOMI_ID: &str = "set-yomi";

/// The row of the Advanced settings for the reading dictionary (furigana): it says
/// whether the dictionary is installed, and the button chooses a file to install.
/// The app opens the file dialog when [`YOMI_ID`] is pressed and gives the chosen
/// file to [`yomi_install`].
pub fn yomi_row() -> OptRow {
    let text = if lang::ja::yomi::is_installed() { crate::t!("yomi_installed") } else { crate::t!("yomi_not_installed") };
    OptRow::one(crate::t!("yomi_dictionary"), YOMI_ID, text.to_string())
}

/// Install the file the user chose as the reading dictionary and say what happened
/// (the text for the status bar). It is used at once, without a restart.
pub fn yomi_install(path: &std::path::Path) -> String {
    match lang::ja::yomi::install_from(path) {
        Ok(dest) => crate::tf!("yomi_install_done", dest.display().to_string()).to_string(),
        Err(e) => crate::tf!("yomi_install_failed", e).to_string(),
    }
}

/// **詳細設定の1行**(見出しと、その右に並ぶ物)。
#[derive(Clone, Debug, PartialEq)]
pub struct OptRow {
    pub label: String,
    pub cells: Vec<OptCell>,
    /// 前に空きを入れる(組の区切り)
    pub gap: bool,
}

impl OptRow {
    /// 押せる物が1つだけの行(いちばん多い形)。
    pub fn one(
        label: impl Into<String>,
        id: impl Into<String>,
        text: impl Into<String>,
    ) -> OptRow {
        OptRow {
            label: label.into(),
            cells: vec![OptCell::Button { id: id.into(), text: text.into() }],
            gap: false,
        }
    }
    /// 見るだけの行。
    pub fn view(label: impl Into<String>, text: impl Into<String>) -> OptRow {
        OptRow { label: label.into(), cells: vec![OptCell::Text(text.into())], gap: false }
    }
    /// 前に空きを入れる。
    pub fn gap(mut self) -> OptRow {
        self.gap = true;
        self
    }
    /// The heading of a section of the form (space before it)
    pub fn head(label: impl Into<String>) -> OptRow {
        OptRow { label: label.into(), cells: vec![OptCell::Head], gap: true }
    }
    /// A box that is shown but cannot be changed
    pub fn disabled(label: impl Into<String>, text: impl Into<String>) -> OptRow {
        OptRow { label: label.into(), cells: vec![OptCell::Disabled(text.into())], gap: false }
    }
    /// A check box; `label` is written beside the box
    pub fn check(label: impl Into<String>, id: impl Into<String>, on: bool) -> OptRow {
        OptRow { label: label.into(), cells: vec![OptCell::Check { id: id.into(), on }], gap: false }
    }
}

/// 詳細設定の面の色と大きさ。
pub struct OptLook {
    /// 見出しの字
    pub dim: gpui::Rgba,
    /// 押せる物の下地
    pub chip: gpui::Rgba,
    pub scale: f32,
}

/// The advanced settings page in the form of Euro-Office's: a 16 px title, sections with 14 px
/// bold headings, check boxes, a label column of 165 px with the boxes beside it, and an Apply
/// button under a line at the bottom. The screen decides what is listed (a list of [`OptRow`]);
/// this draws it, for writer and calc alike.
///
/// **Every value on the form is held until Apply is pressed** (Euro-Office's rule). The page
/// keeps what was pressed in `PENDING`: a check box that was turned over, the number of presses
/// of a box that cycles through values (the form knows the cycles of the boxes below and shows
/// the value the presses reach) and the steps of the text size. Apply gives each press to `on`
/// again, in the order of the form; a page left without Apply is discarded with
/// [`discard_held`]; Apply is dimmed while nothing differs from what is in force. The rows
/// that open a list or an editor (the name, the Python, the AI destination) are actions, not
/// values, and act at once.
pub fn options<V: gpui::Render>(
    look: &OptLook,
    title: &str,
    note: &str,
    rows: &[OptRow],
    // Where the buttons are, so that an inspection tool can press them without guessing
    boxes: Option<Boxes>,
    cx: &mut gpui::Context<V>,
    on: impl Fn(&mut V, String, &mut gpui::Context<V>) + Clone + 'static,
) -> gpui::Div {
    use gpui::prelude::*;
    use gpui::{div, px, SharedString};
    let s = look.scale;
    let c = crate::theme::chrome(crate::theme::is_dark(), crate::theme::App::Doc);
    let held_n = |id: &str| PENDING.with(|p| p.borrow().iter().find(|(x, _)| x == id).map_or(0, |(_, n)| *n));
    let held = |id: &str| held_n(id) != 0;
    let mut pane = div().flex().flex_col().child(
        div().text_size(px(s * 16.0)).child(SharedString::from(title.to_string())),
    ).child(div().mt(px(s * 4.0)).text_size(px(s * 11.0)).text_color(look.dim).child(SharedString::from(note.to_string())));
    // Ids that open a list or cycle a value are boxes with an arrow; the others are plain buttons
    let is_combo = |id: &str| matches!(id, "set-lang" | "set-theme" | "set-unit" | "set-username" | "set-iter" | "set-refstyle" | "set-python" | "set-kinsoku");
    // The text size that the held steps reach: the row that has the two buttons
    let size_delta = held_n("set-ui");
    // The label column fits the longest label of the page (Euro-Office lays the rows out as a
    // table), at least 158 px, so that a long label never wraps into the next row
    let label_w = rows.iter()
        .filter(|r| !matches!(r.cells.first(), Some(OptCell::Head) | Some(OptCell::Check { .. })))
        .map(|r| crate::ribbonw::text_width(&r.label, 12.0) + 12.0)
        .fold(158.0_f32, f32::max)
        .min(320.0);
    for r in rows {
        let own_label = !matches!(r.cells.first(), Some(OptCell::Head) | Some(OptCell::Check { .. }));
        if matches!(r.cells.first(), Some(OptCell::Head)) {
            pane = pane.child(
                div().mt(px(s * 24.0)).mb(px(s * 6.0)).text_size(px(s * 14.0)).font_weight(gpui::FontWeight::BOLD)
                    .child(SharedString::from(r.label.clone())),
            );
            continue;
        }
        if r.gap {
            pane = pane.child(div().h(px(s * 10.0)));
        }
        // The text size of the row, when it has one ("100%" between the two buttons)
        let base_pct = r.cells.iter().find_map(|x| match x {
            OptCell::Text(t) if r.cells.iter().any(|y| id_of(y) == "set-ui-plus") => t.strip_suffix('%').and_then(|n| n.parse::<i32>().ok()),
            _ => None,
        });
        // A row with a box or a button is 36 px apart from the next (24 px + 12 px), a row
        // with a check box 30 px
        let has_box = r.cells.iter().any(|x| matches!(x, OptCell::Button { .. } | OptCell::Typing(_)));
        let mut line = div().flex().flex_row().items_center().min_h(px(s * if has_box { 36.0 } else { 30.0 })).gap(px(s * 6.0)).text_size(px(s * 12.0)).text_color(c.text);
        if own_label {
            line = line.child(div().w(px(s * label_w)).flex_none().pr(px(s * 8.0)).whitespace_nowrap().child(SharedString::from(r.label.clone())));
        }
        for cell in &r.cells {
            line = match cell {
                OptCell::Head => line,
                OptCell::Check { id, on: checked } => {
                    let id = id.clone();
                    let shown = *checked != held(&id);
                    line.child(
                        div().id(SharedString::from(id.clone())).flex().flex_row().items_center().gap(px(s * 8.0)).cursor_pointer()
                            .child(crate::controls::check_box(shown, true, &c, s))
                            .child(SharedString::from(r.label.clone()))
                            .on_click(cx.listener(move |_: &mut V, _, _, cx| {
                                hold(&id, 1, 2);
                                cx.notify()
                            })),
                    )
                }
                OptCell::Disabled(t) => line.child(
                    div().w(px(s * 160.0)).h(px(s * 24.0)).px(px(s * 8.0)).flex().items_center().rounded(px(s * 3.0))
                        .border_1().border_color(c.control_border).opacity(c.disabled_opacity)
                        .child(SharedString::from(t.clone())),
                ),
                OptCell::Typing(t) => line.child(
                    div().w(px(s * 160.0)).child(crate::controls::field(t.clone(), true, true, &c, s).h(px(s * 24.0)).text_size(px(s * 12.0))),
                ),
                OptCell::Text(t) => {
                    // The text size with the steps that are held
                    let shown = match (base_pct, t.strip_suffix('%')) {
                        (Some(b), Some(_)) if size_delta != 0 => format!("{}%", (b + 10 * size_delta).clamp(80, 150)),
                        _ => t.clone(),
                    };
                    line.child(div().child(SharedString::from(shown)))
                }
                OptCell::Button { id, text } => {
                    let id = id.clone();
                    let on = on.clone();
                    // Buttons are recorded with their places (for the inspection tool). The key
                    // is `&'static str`, so a list row (`python:3`) is only recorded for the
                    // first three
                    let mark = boxes.clone().map(|rec| {
                        let key: Option<&'static str> = match id.as_str() {
                            "set-lang" => Some("set-lang"),
                            "set-theme" => Some("set-theme"),
                            "set-ui-minus" => Some("set-ui-minus"),
                            "set-ui-plus" => Some("set-ui-plus"),
                            "set-username" => Some("set-username"),
                            "set-iter" => Some("set-iter"),
                            "set-refstyle" => Some("set-refstyle"),
                            "set-autocorrect" => Some("set-autocorrect"),
                            "set-python" => Some("set-python"),
                            "python:0" => Some("python:0"),
                            "python:1" => Some("python:1"),
                            "python:2" => Some("python:2"),
                            _ => None,
                        };
                        gpui::canvas(
                            move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                                if let Some(k) = key {
                                    rec.borrow_mut().insert(
                                        k,
                                        (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)),
                                    );
                                }
                            },
                            |_, _: (), _, _| {},
                        )
                        .absolute()
                        .size_full()
                    });
                    // A box that cycles through values shows the value its held presses reach
                    let cycle = cycle_labels(&id, text);
                    let text = match &cycle {
                        Some((labels, cur)) => labels[(*cur + held_n(&id) as usize) % labels.len()].clone(),
                        None => text.clone(),
                    };
                    let act: std::rc::Rc<dyn Fn(&mut V, &mut gpui::Context<V>)> = std::rc::Rc::new(move |this: &mut V, cx: &mut gpui::Context<V>| {
                        match (&cycle, id.as_str()) {
                            (Some((labels, _)), _) => hold(&id, 1, labels.len() as i32),
                            (None, "set-ui-minus") | (None, "set-ui-plus") if base_pct.is_some() => {
                                hold_size(base_pct.unwrap_or(100), if id == "set-ui-plus" { 1 } else { -1 })
                            }
                            _ => on(this, id.clone(), cx),
                        }
                    });
                    let (act_box, act_click) = (act.clone(), act);
                    let press = cx.listener(move |this: &mut V, _, _, cx| {
                        act_click(this, cx);
                        cx.notify()
                    });
                    let text = &text;
                    if is_combo(&id_of(cell)) {
                        // Every box of the settings is 160 px wide, as Euro-Office's are
                        let w = 160.0;
                        line.child(
                            div().id(SharedString::from(id_of(cell))).relative().w(px(s * w)).children(mark)
                                .child(crate::controls::combo(SharedString::from(format!("{}-box", id_of(cell))), text.clone(), false, true, &c, s, cx, move |v: &mut V, cx| act_box(v, cx))
                                    .h(px(s * 24.0)).text_size(px(s * 12.0)))
                                .cursor_pointer(),
                        )
                    } else {
                        line.child(
                            div().id(SharedString::from(id_of(cell))).relative().children(mark)
                                .h(px(s * 24.0)).px(px(s * 12.0)).flex().items_center().rounded(px(s * 3.0))
                                .border_1().border_color(c.control_border).bg(c.toolbar).cursor_pointer()
                                .hover(move |x| x.bg(c.hover))
                                .child(SharedString::from(text.clone()))
                                .on_click(press),
                        )
                    }
                }
            };
        }
        pane = pane.child(line);
    }
    let any_held = PENDING.with(|p| !p.borrow().is_empty());
    let on_apply = on.clone();
    let apply = div()
        .id("opts-apply")
        .h(px(s * 22.0))
        .w(px(s * 86.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(s * 3.0))
        .text_size(px(s * 11.0))
        .text_color(gpui::white())
        .bg(c.primary)
        .child(SharedString::from(crate::t!("fm_apply").to_string()));
    let apply = if any_held {
        apply.cursor_pointer().hover(move |x| x.bg(c.primary_hover)).on_click(cx.listener(move |this: &mut V, _, _, cx| {
            // What was pressed is given to the screen again, in the order of the form
            let held: Vec<(String, i32)> = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
            for (id, n) in held {
                match id.as_str() {
                    "set-ui" => {
                        for _ in 0..n.abs() {
                            on_apply(this, if n > 0 { "set-ui-plus" } else { "set-ui-minus" }.to_string(), cx);
                        }
                    }
                    _ => {
                        for _ in 0..n {
                            on_apply(this, id.clone(), cx);
                        }
                    }
                }
            }
            cx.notify()
        }))
    } else {
        apply.opacity(c.disabled_opacity)
    };
    // The page: the form scrolls, the Apply button stays under a line at the bottom. The page
    // has 32 px of padding round it, which the line of the footer runs through.
    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(div().id("opts-scroll").flex_1().min_h(px(0.0)).overflow_y_scroll().child(pane))
        .child(
            div().flex_none().mx(px(-32.0)).mb(px(-32.0)).mt(px(s * 8.0)).h(px(s * 56.0)).px(px(s * 32.0)).flex().items_center()
                .border_t_1().border_color(c.divider).child(apply),
        )
}

thread_local! {
    /// What was pressed on the advanced settings and not yet applied: (id, number of presses
    /// modulo the number of values; the steps of the text size for `set-ui`)
    static PENDING: std::cell::RefCell<Vec<(String, i32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Drops what was pressed and not applied. The screen calls it when the page is left, so that
/// the next visit starts from what is in force.
pub fn discard_held() {
    PENDING.with(|p| p.borrow_mut().clear());
}

/// A press on a check box (`modulo` 2) or a box that cycles through `modulo` values: a press
/// that brings the value back to what is in force is no longer held
fn hold(id: &str, step: i32, modulo: i32) {
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        let at = p.iter().position(|(x, _)| x == id);
        let n = (at.map_or(0, |i| p[i].1) + step).rem_euclid(modulo.max(1));
        match (at, n) {
            (Some(i), 0) => {
                p.remove(i);
            }
            (Some(i), n) => p[i].1 = n,
            (None, 0) => {}
            (None, n) => p.push((id.to_string(), n)),
        }
    });
}

/// A press on the + or - of the text size (80% to 150% in steps of 10)
fn hold_size(base: i32, dir: i32) {
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        let at = p.iter().position(|(x, _)| x == "set-ui");
        let n = at.map_or(0, |i| p[i].1) + dir;
        if !(80..=150).contains(&(base + 10 * n)) {
            return;
        }
        match (at, n) {
            (Some(i), 0) => {
                p.remove(i);
            }
            (Some(i), n) => p[i].1 = n,
            (None, n) => p.push(("set-ui".to_string(), n)),
        }
    });
}

/// The values a box of the form cycles through, and the place of the one it shows now (found
/// from its text); `None` for a box that is not a cycle of known values
fn cycle_labels(id: &str, shown: &str) -> Option<(Vec<String>, usize)> {
    let labels: Vec<String> = match id {
        "set-theme" => vec![crate::t!("light").to_string(), crate::t!("dark").to_string()],
        "set-kinsoku" => vec![crate::t!("kinsoku_standard").to_string(), crate::t!("kinsoku_high").to_string()],
        "set-unit" => vec![crate::t!("unit_cm").to_string(), crate::t!("unit_point").to_string(), crate::t!("unit_inch").to_string()],
        "set-lang" => crate::languages().iter().map(|l| crate::language_label(l).to_string()).collect(),
        // Off, or on with the passes the setting starts with
        "set-iter" => {
            let off = crate::t!("off_switch").to_string();
            if shown == off {
                vec![off, crate::tf!("up_passes", 100).to_string()]
            } else {
                vec![shown.to_string(), off]
            }
        }
        _ => return None,
    };
    let cur = labels.iter().position(|l| l == shown)?;
    Some((labels, cur))
}

fn id_of(cell: &OptCell) -> String {
    match cell {
        OptCell::Button { id, .. } | OptCell::Check { id, .. } => id.clone(),
        _ => String::new(),
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;

    #[test]
    fn the_default_built_item_is_an_ordinary_clickable_one() {
        let i = Item::new("f-new", "新規作成");
        assert!(i.ready && !i.gap && !i.on && !i.tail);
    }

    #[test]
    fn greyed_spacer_and_bottom_can_be_combined() {
        let i = Item::new("f-help", "ヘルプ").grey().gap().tail();
        assert!(!i.ready && i.gap && i.tail);
    }

    #[test]
    fn an_option_row_holds_a_label_and_what_sits_beside_it() {
        let r = OptRow::one("言語", "set-lang", "日本語").gap();
        assert!(r.gap);
        assert_eq!(r.cells, vec![OptCell::Button { id: "set-lang".into(), text: "日本語".into() }]);
        let v = OptRow::view("書体の置き場", "/usr/share/fonts");
        assert_eq!(v.cells, vec![OptCell::Text("/usr/share/fonts".into())]);
        assert!(!v.gap);
    }

    #[test]
    fn a_held_press_that_comes_back_to_the_value_in_force_is_no_longer_held() {
        discard_held();
        hold("set-autocorrect", 1, 2);
        assert_eq!(PENDING.with(|p| p.borrow().len()), 1);
        hold("set-autocorrect", 1, 2);
        assert!(PENDING.with(|p| p.borrow().is_empty()), "pressed twice: nothing differs");
        // a box with three values: three presses are a full turn
        for _ in 0..3 {
            hold("set-unit", 1, 3);
        }
        assert!(PENDING.with(|p| p.borrow().is_empty()));
        hold("set-unit", 1, 3);
        discard_held();
        assert!(PENDING.with(|p| p.borrow().is_empty()), "a page left without Apply keeps nothing");
    }

    #[test]
    fn the_text_size_steps_stay_between_80_and_150_percent() {
        discard_held();
        hold_size(100, 1);
        hold_size(100, -1);
        assert!(PENDING.with(|p| p.borrow().is_empty()));
        for _ in 0..9 {
            hold_size(100, 1);
        }
        assert_eq!(PENDING.with(|p| p.borrow()[0].1), 5, "150% is the top");
        discard_held();
    }

    #[test]
    fn a_cycle_is_found_from_the_text_the_box_shows() {
        let (labels, at) = cycle_labels("set-theme", &crate::t!("dark")).expect("a cycle");
        assert_eq!((labels.len(), at), (2, 1));
        assert!(cycle_labels("set-python", "x").is_none(), "a list of places is not a cycle");
    }
}

/// Colours of the confirmation of a folder-wide replace. The File page of each app passes
/// its own, the way it does for its buttons.
pub struct ConfirmLook {
    pub fg: gpui::Rgba,
    pub dim: gpui::Rgba,
    /// The colour of the buttons
    pub accent: gpui::Rgba,
    pub hover: gpui::Rgba,
    pub edge: gpui::Rgba,
    pub bg: gpui::Rgba,
    pub scale: f32,
}

/// **The confirmation before a folder-wide replace.** It shows the number of files and of places,
/// the files with the places in each, and the files that cannot be replaced with the reason.
/// Nothing is written until `go` is called (the "Replace" button).
pub fn replace_confirm<V: gpui::Render>(
    look: &ConfirmLook,
    plan: &crate::replace::Plan,
    cx: &mut gpui::Context<V>,
    go: impl Fn(&mut V, &mut gpui::Context<V>) + Clone + 'static,
    cancel: impl Fn(&mut V, &mut gpui::Context<V>) + Clone + 'static,
) -> gpui::Div {
    use gpui::prelude::*;
    use gpui::{div, px, SharedString};
    let s = look.scale;
    let file_line = |p: &std::path::Path| {
        format!(
            "{}   {}",
            p.file_name().unwrap_or_default().to_string_lossy(),
            p.parent().map(|d| d.display().to_string()).unwrap_or_default()
        )
    };
    let mut list = div()
        .id("rp-list")
        .flex_1()
        .min_h(px(s * 120.0))
        .overflow_y_scroll()
        .p_2()
        .rounded_sm()
        .bg(look.bg)
        .border_1()
        .border_color(look.edge)
        .flex()
        .flex_col()
        .gap_0p5()
        .text_size(px(s * 12.0));
    for i in plan.items.iter().filter(|i| i.skip.is_none() && i.count > 0) {
        list = list.child(
            div()
                .flex()
                .flex_row()
                .gap_3()
                .child(div().w(px(s * 90.0)).flex_none().text_color(look.accent).child(SharedString::from(
                    crate::tf!("replace_file_line", "", i.count).trim_start().to_string(),
                )))
                .child(div().whitespace_nowrap().overflow_hidden().child(SharedString::from(file_line(&i.path)))),
        );
    }
    if plan.skipped() > 0 {
        list = list.child(
            div().mt_2().font_weight(gpui::FontWeight::BOLD).child(SharedString::from(
                crate::t!("replace_skipped_head").to_string(),
            )),
        );
        for i in plan.items.iter().filter(|i| i.skip.is_some()) {
            let why = i.skip.map(|k| k.label()).unwrap_or("");
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .child(div().whitespace_nowrap().overflow_hidden().child(SharedString::from(file_line(&i.path))))
                    .child(div().flex_none().text_color(look.dim).child(SharedString::from(why.to_string()))),
            );
        }
    }
    let button = |id: &'static str, label: &str| {
        div()
            .id(id)
            .px_3()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .border_1()
            .border_color(look.accent)
            .text_color(look.accent)
            .text_size(px(s * 12.0))
            .hover({
                let h = look.hover;
                move |x| x.bg(h)
            })
            .child(SharedString::from(label.to_string()))
    };
    let (go, cancel) = (go.clone(), cancel.clone());
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_size(px(s * 14.0)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(
            crate::t!("replace_confirm_title").to_string(),
        )))
        .child(div().child(SharedString::from(
            crate::tf!("replace_count_line", plan.files(), plan.places()).to_string(),
        )))
        .child(div().child(SharedString::from(
            crate::tf!("replace_what_line", plan.term, plan.repl).to_string(),
        )))
        .child(div().text_color(look.dim).child(SharedString::from(crate::t!("replace_no_undo").to_string())))
        .child(list)
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(button("rp-go", crate::t!("replace_go")).on_click(cx.listener(move |t, _, _, cx| {
                    go(t, cx);
                    cx.notify()
                })))
                .child(button("rp-cancel", crate::t!("cancel")).on_click(cx.listener(move |t, _, _, cx| {
                    cancel(t, cx);
                    cx.notify()
                }))),
        )
}

#[cfg(test)]
mod trust_rows_tests {
    use super::*;

    /// With no trusted folder one line says so; each trusted folder has a row with the
    /// button "Remove trust" whose id names the folder; pressing it removes that folder only.
    #[test]
    fn the_trust_rows_follow_the_list_and_the_button_removes_one_folder() {
        let _g = crate::TRUST_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(
            pyrun::config_dir().starts_with(std::env::temp_dir()),
            "the trust list would be written outside the temp folder"
        );
        for p in pyrun::trust::list() {
            pyrun::trust::untrust(&p).unwrap();
        }
        let rows = trust_rows();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[1].cells, vec![OptCell::Text(crate::t!("no_trusted_folders").to_string())]);

        let base = std::env::temp_dir().join(format!("ui-trust-rows-{}", std::process::id()));
        let (a, b) = (base.join("a"), base.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let (a, b) = (std::fs::canonicalize(&a).unwrap(), std::fs::canonicalize(&b).unwrap());
        pyrun::trust::trust(&a).unwrap();
        pyrun::trust::trust(&b).unwrap();
        let rows = trust_rows();
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert_eq!(rows[1].label, a.display().to_string());
        assert_eq!(
            rows[1].cells,
            vec![OptCell::Button {
                id: format!("{UNTRUST_PREFIX}{}", a.display()),
                text: crate::t!("remove_trust").to_string(),
            }]
        );

        assert!(untrust_click("set-lang").is_none());
        let (dir, r) = untrust_click(&format!("{UNTRUST_PREFIX}{}", a.display())).unwrap();
        assert_eq!(dir, a);
        assert!(r.is_ok());
        assert!(!pyrun::trust::is_trusted(&a));
        assert!(pyrun::trust::is_trusted(&b), "the other folder lost its trust");
        assert_eq!(trust_rows().len(), 2);
        pyrun::trust::untrust(&b).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }
}

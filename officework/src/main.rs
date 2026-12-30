//! **aiseed-office — 1つのアプリ**(DESIGN「画面を1つにする」4段目、
//! 2026-08-19 発注者「バイナリは officework にする」)。
//!
//! フォルダを開いて、文章も表も同じウィンドウで編集します。
//! *どちらの編集画面を出すかは、ファイルの名前で決まります*
//! (`.sheet.adoc` は表、`.adoc` は文章)。
//!
//! *編集画面は2つのまま*です。文章は `writer::Writer`、表は `calc::Calc` が
//! そのまま受け持ちます。ここがするのは、どちらを見せるかを選ぶことだけです。
//! 48,566 行を1つの型にまとめても得る物がありません(DESIGN)。

// The released app opens no black console window on Windows (a debug build keeps its console)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Entity, Focusable, Window, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;

/// `{"cmd":"open","path":"…"}` の道を取り出す(浅い読み)。
#[cfg(unix)]
fn file_to_open(line: &str) -> Option<String> {
    let o = ops::Jobj::parse(line)?;
    (o.str("cmd")? == "open").then(|| o.str("path"))?
}

/// Whether the line is the `ping` command. The command is read from the line:
/// a search for the text would also match a cell value "ping".
#[cfg(unix)]
fn is_ping(line: &str) -> bool {
    ops::Jobj::parse(line).and_then(|o| o.str("cmd")).as_deref() == Some("ping")
}

/// **宛先の道**(命令に付いた `path`。統合の段10)。
///
/// 道具(MCP・Python の橋)が「開いてから操作する」を1往復でできるように
/// します。付いていなければ、いま見ているタブが相手です。
///
/// # `path` が宛先ではない命令
///
/// `open` は**開く相手**、`save` と `to_pdf` は**書き出す先**です。
/// ここで宛先と読むと、その道が丸ごと壊れます — 実際に壊れていました
/// (2026-08-20)。`{"cmd":"save","path":"新しい名前.docx"}` が
/// 「新しい名前.docx のタブを探す」になり、まだ無いので
/// 「そのファイルは見つかりません」で断られていました。
/// **名前を付けて保存が道具から使えない**状態です。
#[cfg(unix)]
fn dest(line: &str) -> Option<String> {
    let o = ops::Jobj::parse(line)?;
    match o.str("cmd")?.as_str() {
        "open" | "save" | "to_pdf" => None,
        // `doc` names the document a macro was started from, so that it goes on
        // writing there when the user looks at another tab meanwhile
        _ => o.str("doc").or_else(|| o.str("path")),
    }
}

/// **起動したときに何を開くか**(DESIGN「残りの実施方針」A-1)。
///
/// エディタ(VS Code・Zed)と同じで、*ふだんはフォルダを開きます*。
/// ファイルを名指しで渡す起動も残します — 関連付けから来るときの形です。
#[derive(Clone)]
enum Start {
    /// 引数で渡されたファイル
    File(std::path::PathBuf),
    /// フォルダ(中身の一覧を出す。ファイルは開かない)
    Folder(std::path::PathBuf),
    /// **前回の姿**(開いていたファイルの並びと、見ていたタブ)。
    /// 2つ目は開けなくなっていた数 — 黙って減らさないので画面で言います
    Before(face::session::Session, usize),
    /// Nothing to open and no remembered folder: the home page alone
    #[cfg(test)]
    Empty,
    /// No remembered folder at an ordinary launch: the home page, and the folder dialog
    /// once the window is up. Working on a folder is one of the app's main traits, so
    /// the first launch asks for one (owner, 2026-12-13); cancelling leaves the home page
    AskFolder,
}

/// 起動の形を決める。**引数 → 前回の姿 → 選んでもらう**の順。
///
/// 引数つき(関連付けから1つのファイルを開く形)は**そのファイルだけ**を
/// 開きます — 「これを見たい」と言われたときに他の物まで開くと邪魔です。
///
/// **選ぶ画面はここでは開きません。** `rfd` は同期で、返るまで戻って
/// きません。窓を作る前にこれを呼ぶと、答えが返らないときに*窓が1つも
/// 無いまま固まります* — 使う人からはアプリが起動しないのと同じです
/// (2026-08-19 に実際にそうなりました)。窓を出してから別の糸で聞きます。
fn launch_shape(arg: Option<std::path::PathBuf>) -> Start {
    if let Some(p) = arg {
        // **フォルダを渡されたら、フォルダとして開きます**(2026-08-24)。
        // 前はファイルとして開こうとして、読めずに白紙が出ていました。
        // 綴りはフォルダなので、`aiseed-office 仕事のフォルダ` は
        // 「その綴りを開く」の意味です(エディタと同じ作法)
        return if p.is_dir() { Start::Folder(p) } else { Start::File(p) };
    }
    // **前の版から上げた人の「前回のフォルダ」も拾います**(1回だけ)
    let before = face::session::inherit(ui::settings::get("folder"));
    let (before, dropped) = face::session::prune(&before);
    if !before.files.is_empty() {
        return Start::Before(before, dropped);
    }
    match before.folder {
        Some(d) => Start::Folder(d),
        None => Start::AskFolder,
    }
}

/// **その名前は表か。** 中身は見ません(DESIGN「画面を1つにする」)。
/// 起動・受け口・一覧のクリックの**3つとも同じ判定を通す**ための1箇所です。
fn is_table(p: &std::path::Path) -> bool {
    table_by_name(
        p,
        xlsx_view_only_for(
            ui::settings::get("xlsx_view_only").as_deref(),
            ui::settings::get("xlsx_edit").as_deref(),
        ),
    )
}

/// Whether a workbook (xlsx, xlsm, xls) is opened to be looked at: `xlsx_view_only = "1"`
/// in settings.toml. The old key `xlsx_edit = "0"` still means the same, and is read only
/// when `xlsx_view_only` is not written. By default a workbook is edited, as a docx is.
fn xlsx_view_only_for(view_only: Option<&str>, xlsx_edit: Option<&str>) -> bool {
    let on = |v: Option<&str>, want: &str| v.is_some_and(|v| v.trim() == want);
    on(view_only, "1") || (view_only.is_none() && on(xlsx_edit, "0"))
}

/// [`is_table`] with the setting given: `xlsx_view_only` sends an xlsx to the
/// document screen, to be looked at as the pages it prints
fn table_by_name(p: &std::path::Path, xlsx_view_only: bool) -> bool {
    let sheet = p
        .file_name()
        .map(|n| ui::folder::kind_of(&n.to_string_lossy()))
        .is_some_and(|k| k.is_sheet());
    // By default an xlsx opens on the spreadsheet screen for editing
    // (docs/design/template-merge.ja.adoc, "画面"). `xlsx_view_only = "1"` in
    // settings.toml opens it on the document screen, as the pages it prints
    let xlsx = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["xlsx", "xlsm", "xls"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    // A template (.xltx) opens as a new workbook to be edited, never as pages to look at
    sheet && (!xlsx || !xlsx_view_only)
}

/// 開いているファイル1枚ぶん。**タブ1つ = ファイル1つ = 編集画面1つ**
/// (DESIGN「writer と calc を aiseed-office に統合する」段2)。
#[derive(Clone)]
enum Pane {
    /// 文章(`.adoc` `.docx` …)
    Doc(Entity<writer::Writer>),
    /// 表(`.sheet.adoc` `.xlsx`)
    Sheet(Entity<calc::Calc>),
}

impl Pane {
    /// この画面が開いているファイルの道。
    fn path(&self, cx: &App) -> Option<std::path::PathBuf> {
        match self {
            Pane::Doc(v) => v.read(cx).opened_path().map(|p| p.to_path_buf()),
            Pane::Sheet(v) => v.read(cx).opened_path().map(|p| p.to_path_buf()),
        }
    }

    /// The identity of this tab for the sockets of macros (see `ops::next_tab_id`).
    #[cfg(unix)]
    fn tab_id(&self, cx: &App) -> u64 {
        match self {
            Pane::Doc(v) => v.read(cx).tab_id(),
            Pane::Sheet(v) => v.read(cx).tab_id(),
        }
    }

    /// 書きかけがあるか。
    fn draft(&self, cx: &App) -> bool {
        match self {
            Pane::Doc(v) => v.read(cx).has_unsaved(),
            Pane::Sheet(v) => v.read(cx).has_unsaved(),
        }
    }

    /// **いまファイルのページを出しているか**(統合の段8。2026-09-04)。
    fn on_file_page(&self, cx: &App) -> bool {
        match self {
            Pane::Doc(v) => v.read(cx).on_file_page(),
            Pane::Sheet(v) => v.read(cx).on_file_page(),
        }
    }

    /// ファイルのページに並べる項目(左の列)。
    fn file_items(&self, cx: &App) -> Vec<ui::filemenu::Item> {
        match self {
            Pane::Doc(v) => v.read(cx).file_menu(),
            Pane::Sheet(v) => v.read(cx).file_menu(),
        }
    }

    /// **場所の控え**(点検の道具が座標を当てずに押せるように)。
    /// 編集画面の物を借ります — 押した先もその画面なので、控えも1つで足ります
    fn boxes(&self, cx: &App) -> ui::filemenu::Boxes {
        match self {
            Pane::Doc(v) => v.read(cx).btn_boxes(),
            Pane::Sheet(v) => v.read(cx).btn_boxes(),
        }
    }

    /// 画面が暗い側か(タブの行の色を下の編集画面に合わせる)。
    fn is_dark(&self, cx: &App) -> bool {
        match self {
            Pane::Doc(v) => v.read(cx).is_dark(),
            Pane::Sheet(v) => v.read(cx).is_dark(),
        }
    }

    /// タブに出す名前。**二重の拡張子は落とします**(一覧と同じ見せ方)。
    fn name(&self, cx: &App) -> String {
        // An .xls, .doc or template has no path; its source file's name shows until it is saved
        let shown = match self {
            Pane::Doc(v) => v.read(cx).shown_path().map(|p| p.to_path_buf()),
            Pane::Sheet(v) => v.read(cx).shown_path().map(|p| p.to_path_buf()),
        };
        match shown {
            Some(p) => {
                let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                ui::folder::display_name(&n, ui::folder::kind_of(&n))
            }
            None => ui::t!("unnamed").to_string(),
        }
    }

    /// いま選んでいるリボンの段が、**揃えた並びで何番目か**。
    /// 番号は画面ごとに違う(文章に無い段があるため)ので、
    /// 持ち越すときは**揃えた並びの位置**に直してから渡します。
    fn tab_pos(&self, cx: &App) -> Option<usize> {
        let order = ui::tabs::merged();
        match self {
            Pane::Doc(v) => {
                let i = v.read(cx).ribbon_tab();
                order.iter().position(|s| s.doc == Some(i))
            }
            Pane::Sheet(v) => {
                let i = v.read(cx).ribbon_tab();
                order.iter().position(|s| s.sheet == Some(i))
            }
        }
    }

    /// 揃えた並びの位置で段を選ぶ。**この画面に無い段なら動かしません** —
    /// 無理に近くの段へ寄せると、押していないのに別の段が開いて見えます。
    fn align_tabs(&self, positions: usize, cx: &mut App) {
        let order = ui::tabs::merged();
        let Some(slot) = order.get(positions) else { return };
        match self {
            Pane::Doc(v) => {
                if let Some(i) = slot.doc {
                    v.update(cx, |w, _| w.set_ribbon_tab(i));
                }
            }
            Pane::Sheet(v) => {
                if let Some(i) = slot.sheet {
                    v.update(cx, |c, _| c.set_ribbon_tab(i));
                }
            }
        }
    }

    fn focus(&self, cx: &App) -> gpui::FocusHandle {
        match self {
            Pane::Doc(v) => v.focus_handle(cx),
            Pane::Sheet(v) => v.focus_handle(cx),
        }
    }
}

/// アプリの本体。**開いた物を並べて持つだけ**で、編集の中身は持ちません。
///
/// 段2 で「1つだけ見せて、持ち替えは作り直し」をやめました。
/// *作り直さないので書きかけは消えません* — 持ち替えの断りもここで外しています。
struct Office {
    /// 開いている物(タブの並び)
    tabs: Vec<Pane>,
    /// The tab that was shown last (0 when there is no tab)
    at: usize,
    /// The home page is the page shown. It is the item at the left of the tab bar and not a
    /// tab: with no tab open it is always shown.
    home: bool,
    /// The folder the home page lists (the remembered folder)
    folder: Option<std::path::PathBuf>,
    /// What the home page lists: the recent files, the entries of the folder and how many of
    /// them were cut off. Read again whenever the home page is opened.
    recent: Vec<std::path::PathBuf>,
    listing: (Vec<ui::folder::Entry>, usize),
    /// Whether the files panel of the home page is open
    files_open: bool,
    /// The large dialog "Search a folder" (the home page, the File page of the editors): made
    /// when it is first opened and kept, so that the hits stay while it is closed
    search: Option<gpui::Entity<ui::foldersearch::FolderSearchDialog>>,
    search_open: bool,
    /// The dialog for a server (File > Download from Server and Upload to Server, and the
    /// folder panel's entries): made when first opened, and kept
    server_dlg: Option<gpui::Entity<ui::serverdlg::ServerDialog>>,
    server_dlg_open: bool,
    /// What the open dialog was asked for
    server_job: Option<ServerJob>,
    /// The things of the server that a Get waits to download once the names that exist are
    /// agreed to be replaced, and the folder they go into
    server_plan: Option<(Vec<face::sftp::Entry>, std::path::PathBuf)>,
    /// Counts the openings and closings of the server dialog: an answer that comes after the
    /// dialog was closed or opened for something else is not for it
    server_turn: u64,
    /// The menu of a right click in the folder panel: what it is for and where it opens
    server_menu: Option<(std::path::PathBuf, gpui::Point<gpui::Pixels>)>,
    /// What the right side of the home page shows
    home_view: ui::homepage::View,
    /// The copies of documents and workbooks that ended without being saved, for the home page
    recover: Vec<(String, std::path::PathBuf)>,
    /// The editor that draws the settings on the home page (made when they are first shown). It
    /// holds no document and is in no tab
    app_page: Option<Entity<writer::Writer>>,
    /// 次に描くときに焦点を移すか(受け口には `Window` が無いため)
    move_focus: bool,
    /// **編集画面が変わったら描き直すための見張り**(統合の段8。2026-09-04)。
    ///
    /// ファイルのページの右側は編集画面が組みます。その中の押しは編集画面に
    /// しか届かないので、こちらが見張っていないと**押しても画面が変わりません**。
    /// `Subscription` は落とすと止まるので、ここで持ちます
    subs: Vec<gpui::Subscription>,
}

impl Office {
    fn new(start: Start, cx: &mut Context<Self>) -> Office {
        let mut o = Office {
            tabs: Vec::new(),
            at: 0,
            home: true,
            folder: None,
            files_open: false,
            search: None,
            search_open: false,
            server_dlg: None,
            server_dlg_open: false,
            server_job: None,
            server_plan: None,
            server_turn: 0,
            server_menu: None,
            home_view: Default::default(),
            recover: Vec::new(),
            app_page: None,
            recent: Vec::new(),
            listing: (Vec::new(), 0),
            move_focus: false,
            subs: Vec::new(),
        };
        match start {
            // The tabs of the last run are opened again behind the home page, which is the
            // page shown at launch
            Start::Before(before, dropped) => {
                for f in &before.files {
                    let pane = if is_table(f) {
                        Pane::Sheet(table_to_make(Some(f.clone()), cx))
                    } else {
                        Pane::Doc(doc_to_make(Some(f.clone()), cx))
                    };
                    o.tabs.push(pane);
                }
                o.at = before.at.min(o.tabs.len().saturating_sub(1));
                o.folder = before.folder.clone();
                // Do not drop files silently. The number of files that could not
                // be opened is reported in the status bar of the shown tab.
                if dropped > 0 {
                    o.told(&ui::tf!("file_s_open_not", dropped.to_string()), cx);
                    // Write the snapshot again as it is now. Otherwise the vanished files
                    // stay in the record and the same count is reported at every start.
                    o.save_snapshot(cx);
                }
                o.move_focus = true;
            }
            // A file named on the command line is the only thing opened, and is shown
            Start::File(p) => {
                let pane = if is_table(&p) {
                    Pane::Sheet(table_to_make(Some(p), cx))
                } else {
                    Pane::Doc(doc_to_make(Some(p), cx))
                };
                o.tabs.push(pane);
                o.home = false;
                o.folder = face::session::load().folder;
            }
            Start::Folder(d) => o.choose_folder(d),
            #[cfg(test)]
            Start::Empty => {}
            Start::AskFolder => {}
        }
        o.refresh_home();
        o
    }

    /// Remembers the folder the home page lists and uses it as the work folder of Python.
    fn choose_folder(&mut self, dir: std::path::PathBuf) {
        ui::settings::set("folder", &dir.display().to_string());
        // The .venv of the folder is the first candidate of the Python to run
        pyrun::set_work_dir(Some(dir.clone()));
        self.folder = Some(dir);
        self.refresh_home();
    }

    /// Reads again what the home page lists.
    fn refresh_home(&mut self) {
        self.recent = ui::recent::list();
        self.listing = match self.folder.as_deref() {
            Some(d) => ui::filelist::entries_with_rest(d),
            None => (Vec::new(), 0),
        };
    }

    /// The tab that was shown last, when there is one (also while the home page is shown).
    fn current(&self) -> Option<&Pane> {
        self.tabs.get(self.at)
    }

    /// The tab that is shown, or none while the home page is.
    fn shown_tab(&self) -> Option<&Pane> {
        if self.home { None } else { self.current() }
    }

    /// Shows the home page.
    fn go_home(&mut self, cx: &mut Context<Self>) {
        self.home = true;
        self.refresh_home();
        self.save_snapshot(cx);
        cx.notify();
    }

    /// Opens the dialog "Search a folder". It searches the folder of the home page, or else the
    /// folder last opened, or else the folder of the shown document. With none of them it asks
    /// for a folder at once.
    fn open_folder_search(&mut self, cx: &mut Context<Self>) {
        let dir = self
            .folder
            .clone()
            .or_else(|| ui::settings::get("folder").map(std::path::PathBuf::from).filter(|d| d.is_dir()))
            .or_else(|| {
                self.shown_tab().and_then(|t| t.path(cx)).and_then(|p| p.parent().map(|d| d.to_path_buf()))
            });
        let dialog = match self.search.clone() {
            Some(d) => d,
            None => {
                let d = cx.new(|cx| ui::foldersearch::FolderSearchDialog::new(cx));
                self.subs.push(cx.subscribe(&d, |this, _, ev: &ui::foldersearch::SearchEvent, cx| match ev {
                    ui::foldersearch::SearchEvent::Open(path, at) => {
                        this.search_open = false;
                        this.open_in_tab(path.clone(), cx);
                        // An adoc opens at the found place
                        if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("adoc")) {
                            if let Some(Pane::Doc(v)) = this.shown_tab().cloned() {
                                let at = *at;
                                v.update(cx, |w, _| w.goto_text_offset(at));
                            }
                        }
                    }
                    ui::foldersearch::SearchEvent::ChooseFolder(from) => this.ask_search_folder(from.clone(), cx),
                    ui::foldersearch::SearchEvent::Close => {
                        this.search_open = false;
                        this.move_focus = true;
                        cx.notify();
                    }
                }));
                self.search = Some(d.clone());
                d
            }
        };
        let none = dir.is_none() && dialog.read(cx).dir.is_none();
        dialog.update(cx, |d, _| {
            if let Some(dir) = &dir {
                d.set_dir(Some(dir));
            }
            d.want_focus();
        });
        self.search_open = true;
        if none {
            self.ask_search_folder(None, cx);
        }
        cx.notify();
    }

    /// The folder picker of the search dialog. The chosen folder is remembered for the next time.
    fn ask_search_folder(&self, start: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        let start = start.filter(|d| d.is_dir());
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new().set_title(ui::t!("fs_pick_folder"));
            if let Some(s) = start {
                d = d.set_directory(s);
            }
            d.pick_folder()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let (Some(d), Some(dialog)) = (r, this.search.clone()) {
                    dialog.update(cx, |dlg, _| {
                        dlg.set_dir(Some(&d));
                        dlg.want_focus();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The templates of the Templates view: those of the text apps, then those of the
    /// spreadsheet app, from the folder the home page lists and from the settings folder
    fn template_tiles(&self) -> Vec<std::path::PathBuf> {
        let mut all = ui::template::list(ui::template::TEXT, ui::template::PLAIN_TEXT, self.folder.as_deref());
        for p in ui::template::list(ui::template::SHEET, &[], self.folder.as_deref()) {
            if !all.contains(&p) {
                all.push(p);
            }
        }
        all
    }

    /// Changes what the right side of the home page shows. What was pressed on the settings and
    /// not applied is dropped when they are left.
    fn show_home_view(&mut self, view: ui::homepage::View, cx: &mut Context<Self>) {
        use ui::homepage::View;
        if self.home_view == View::Settings || view == View::Settings {
            ui::filemenu::discard_held();
        }
        match view {
            View::About => ui::about::reset(),
            View::Settings if self.app_page.is_none() => {
                let w = doc_to_make(None, cx);
                self.subs.push(cx.observe(&w, |o, w, cx| {
                    let (pressed, changed) = w.update(cx, |w, _| w.take_app_page());
                    for id in &pressed {
                        calc::xlsx_option_click(id);
                    }
                    if changed {
                        o.reload_settings(cx);
                    }
                    cx.notify();
                }));
                self.app_page = Some(w);
            }
            _ => {}
        }
        self.home_view = view;
    }

    /// The settings were changed on the home page: every open tab reads them again.
    fn reload_settings(&mut self, cx: &mut Context<Self>) {
        for t in &self.tabs {
            match t {
                Pane::Doc(v) => v.update(cx, |w, cx| {
                    w.reload_settings();
                    cx.notify()
                }),
                Pane::Sheet(v) => v.update(cx, |c, cx| {
                    c.reload_settings();
                    cx.notify()
                }),
            }
        }
    }

    /// Reads the recovery copies the home page lists. The copies that belong to a tab that is
    /// open now are left out.
    fn read_recover(&mut self, cx: &App) {
        let own: Vec<std::path::PathBuf> = self
            .tabs
            .iter()
            .flat_map(|t| match t {
                Pane::Doc(v) => v.read(cx).own_recover_copies(),
                Pane::Sheet(v) => v.read(cx).own_recover_copies(),
            })
            .collect();
        let mut list = ops::stale_doc_recovers();
        list.extend(ops::stale_recovers("xlsx"));
        list.retain(|(_, p)| !own.contains(p));
        self.recover = list;
    }

    /// What the settings and the About view of the home page show at the right.
    fn home_body(&mut self, chrome: &ui::theme::Chrome, scale: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        use gpui::prelude::*;
        use ui::homepage::View;
        match self.home_view {
            View::Settings => {
                let w = self.app_page.clone()?;
                let dark = ui::theme::is_dark();
                Some(w.update(cx, |w, cx| {
                    w.set_app_page(calc::xlsx_option_rows());
                    w.set_look(dark, scale);
                    w.file_pane(cx)
                }))
            }
            View::About => {
                let look = ui::filemenu::PaneLook { fg: chrome.text, dim: chrome.text2, hover: chrome.hover, scale };
                Some(
                    div()
                        .size_full()
                        .bg(chrome.toolbar)
                        .p_8()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(ui::filemenu::pane_title(&look, ui::t!("about")))
                        .child(ui::about::page(&look, cx))
                        .into_any_element(),
                )
            }
            _ => None,
        }
    }

    /// What a press on the home page asks for.
    fn home_act(&mut self, act: ui::homepage::Act, cx: &mut Context<Self>) {
        use ui::homepage::{Act, View};
        match act {
            Act::NewDoc => {
                let pane = Pane::Doc(doc_to_make(None, cx));
                self.add_tab(pane, cx);
            }
            Act::NewMd => {
                let d = doc_to_make(None, cx);
                d.update(cx, |d, _| d.make_md());
                self.add_tab(Pane::Doc(d), cx);
            }
            Act::ShowHome => self.show_home_view(View::Home, cx),
            Act::ShowTemplates => self.show_home_view(View::Templates, cx),
            Act::ShowRecover => self.show_home_view(View::Recover, cx),
            Act::ShowSettings => self.show_home_view(View::Settings, cx),
            Act::ShowAbout => self.show_home_view(View::About, cx),
            Act::Recover(i) => {
                if let Some((name, copy)) = self.recover.get(i).cloned() {
                    // The copy opens in a tab of its own, without the path of the original
                    let pane = if copy.extension().is_some_and(|e| e == "xlsx") {
                        let t = table_to_make(None, cx);
                        t.update(cx, |t, _| t.open_recover(copy, name));
                        Pane::Sheet(t)
                    } else {
                        let d = doc_to_make(None, cx);
                        d.update(cx, |d, _| d.open_recover(copy, name));
                        Pane::Doc(d)
                    };
                    self.home_view = View::Home;
                    self.add_tab(pane, cx);
                }
            }
            Act::Download => {
                let start = self.folder.clone().filter(|d| d.is_dir());
                self.server_asked(ui::serverdlg::Ask::Download(start), cx);
            }
            Act::Template(i) => {
                if let Some(p) = self.template_tiles().get(i).cloned() {
                    // The template opens as a new untitled document in a tab of its own
                    let sheet = p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        ui::template::SHEET.iter().any(|x| e.eq_ignore_ascii_case(x))
                    });
                    if sheet {
                        let t = table_to_make(None, cx);
                        t.update(cx, |t, _| t.new_from_template(p));
                        self.add_tab(Pane::Sheet(t), cx);
                    } else {
                        let d = doc_to_make(None, cx);
                        d.update(cx, |d, _| d.new_from_template(p));
                        self.add_tab(Pane::Doc(d), cx);
                    }
                }
            }
            Act::NewSheet => {
                let pane = Pane::Sheet(table_to_make(None, cx));
                self.add_tab(pane, cx);
            }
            Act::NewDocx => {
                let d = doc_to_make(None, cx);
                d.update(cx, |d, _| d.make_docx());
                self.add_tab(Pane::Doc(d), cx);
            }
            Act::NewXlsx => {
                let t = table_to_make(None, cx);
                t.update(cx, |t, _| t.make_xlsx());
                self.add_tab(Pane::Sheet(t), cx);
            }
            Act::OpenLocal => self.window_to_open(cx),
            Act::OpenFolder => self.ask_folder(cx),
            Act::Recent(i) => {
                if let Some(p) = self.recent.get(i).cloned() {
                    self.open_in_tab(p, cx);
                }
            }
            Act::Entry(i) => {
                if let Some(e) = self.listing.0.get(i) {
                    let p = e.path.clone();
                    if e.kind == ui::folder::Kind::Folder {
                        self.choose_folder(p);
                        self.save_snapshot(cx);
                    } else {
                        self.open_in_tab(p, cx);
                    }
                }
            }
            Act::ToggleFiles => self.files_open = !self.files_open,
            Act::SearchFolder => self.open_folder_search(cx),
            Act::FolderUp => {
                if let Some(up) = self.folder.as_deref().and_then(|d| d.parent()).map(|d| d.to_path_buf()) {
                    self.choose_folder(up);
                    self.save_snapshot(cx);
                }
            }
        }
        cx.notify();
    }
}

/// 表の編集画面を作る。**埋め込みの印は必ず立てる** —
/// 立て忘れると、その画面だけ一覧のクリックを自分で握ります
fn table_to_make(path: Option<std::path::PathBuf>, cx: &mut Context<Office>) -> Entity<calc::Calc> {
    // **`funcs/*.py` を先に読み直す。** ブックを開く前に揃っていないと、
    // `=集計(A1)` が UDF だと分からず `#NAME?` になります
    // (2026-08-21。前は統合アプリで UDF が1つも効きませんでした)
    calc::refresh_udfs_if_changed();
    let c = cx.new(|cx| calc::Calc::new(path, cx));
    c.update(cx, |c, _| c.set_embedded());
    // 置き場が変われば計算し直す見張り。**表を1つ作るたびに**始めます
    calc::start_udf_watch(c.clone(), cx);
    c
}

/// 文章の編集画面を作る(同上)。
fn doc_to_make(path: Option<std::path::PathBuf>, cx: &mut Context<Office>) -> Entity<writer::Writer> {
    let w = cx.new(|cx| writer::Writer::new(path, cx));
    w.update(cx, |w, _| w.set_embedded());
    w
}

impl Office {
    /// **編集画面が変わったら描き直す**(統合の段8。2026-09-04)。
    ///
    /// ファイルのページの右側は編集画面が組むので、その中で何か押されても
    /// 変わるのは編集画面だけです。こちらも描き直さないと、押した結果が
    /// 見えません。タブの名前と書きかけの印も、これで新しくなります
    fn watch_all(&mut self, cx: &mut Context<Self>) {
        let all_panes: Vec<Pane> = self.tabs.clone();
        for p in &all_panes {
            self.watch(p, cx);
        }
    }

    fn watch(&mut self, pane: &Pane, cx: &mut Context<Self>) {
        let s = match pane {
            Pane::Doc(v) => cx.observe(v, |_, _, cx| cx.notify()),
            Pane::Sheet(v) => cx.observe(v, |_, _, cx| cx.notify()),
        };
        self.subs.push(s);
    }

    /// **ファイルのページを描く**(統合の段8 の本体。2026-09-04)。
    ///
    /// このページは全面で、ほかの部品と隣り合いません。だから割り込みでは
    /// なく**ページごと差し替え**ます。編集画面は埋め込みのとき自分では
    /// 組まず、aiseed-office がここで組みます(DESIGN「ページごと差し替え」)。
    ///
    /// * 左の列(戻る・新規・開く・最近…)は **aiseed-office の持ち物**です。
    ///   並びは編集画面に聞き([`Pane::file_items`])、押しはその画面へ返します
    /// * 右側(いま見ているファイルの詳細と操作)は**編集画面が組みます**。
    ///   編集の中身なので、層の線を越えないためです
    fn file_page(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let dk = self.showing().is_dark(cx);
        let chrome = ui::theme::chrome(
            dk,
            match self.showing() {
                Pane::Doc(_) => ui::theme::App::Doc,
                Pane::Sheet(_) => ui::theme::App::Sheet,
            },
        );
        let look = ui::filemenu::SideLook {
            bg: chrome.pane,
            border: chrome.border,
            fg: chrome.text,
            gray: chrome.text3,
            hover: chrome.hover,
            scale: ui::ui_scale(),
        };
        let items = self.showing().file_items(cx);
        // **押しは、いま見ている画面へそのまま返します。** 捌くのは
        // `ui::filemenu::run` と各画面の `file_menu_click` で、単体で
        // 動くときと同じ道です
        let box_h = self.showing().boxes(cx);
        let sb = ui::filemenu::sidebar(&look, &items, Some(box_h), cx, |this: &mut Office, id, cx| {
            match this.showing().clone() {
                Pane::Doc(v) => v.update(cx, |w, cx| w.file_menu_click(id, cx)),
                Pane::Sheet(v) => v.update(cx, |c, cx| c.file_menu_click(id, cx)),
            }
            cx.notify()
        });
        // 右側。**編集画面の文脈で組みます** — 中の押しはその画面に届き、
        // こちらは [`Office::watch`] の見張りで描き直します
        let pane = match self.showing().clone() {
            Pane::Doc(v) => v.update(cx, |w, cx| w.file_pane(cx)),
            Pane::Sheet(v) => v.update(cx, |c, cx| c.file_pane(cx)),
        };
        // **控えを書き出します**(点検の道具のため)。ページを描くのが
        // aiseed-office になったので、編集画面の `render` は通りません —
        // ここで頼まないと、実機の点検が左の列を押せなくなります
        if let Pane::Doc(v) = self.showing() {
            v.read(cx).dump_ui();
        }
        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_row()
            .child(sb)
            .child(pane)
            .into_any_element()
    }

    /// **「このファイルを開いてほしい」を受け取る**(統合の段1)。
    ///
    /// 埋め込みの編集画面は、一覧を押されると**種類を問わず** `open_request`
    /// に置きます。ここが受け取って、タブとして開きます。
    ///
    /// **もう画面を作り直しません**(段2)。すでに開いているファイルなら
    /// そのタブへ行き、無ければ新しいタブを足すだけです。書きかけは
    /// タブの中に生きたまま残るので、**持ち替えの断りは要らなくなりました**。
    fn open_request(&mut self, cx: &mut Context<Self>) {
        // 「開く」の窓を出してほしい(Ctrl+O。統合の段3)
        let Some(shown) = self.current().cloned() else { return };
        let show_window = match &shown {
            Pane::Doc(v) => v.update(cx, |w, _| std::mem::take(&mut w.open_dialog_request)),
            Pane::Sheet(v) => v.update(cx, |c, _| std::mem::take(&mut c.open_dialog_request)),
        };
        if show_window {
            self.window_to_open(cx);
        }
        // "Search a folder" of the File page
        let search = match &shown {
            Pane::Doc(v) => v.update(cx, |w, _| std::mem::take(&mut w.folder_search_request)),
            Pane::Sheet(v) => v.update(cx, |c, _| std::mem::take(&mut c.folder_search_request)),
        };
        if search {
            self.open_folder_search(cx);
        }
        // The server entries of the File page and of the folder panel
        let ask = match &shown {
            Pane::Doc(v) => v.update(cx, |w, _| w.server_ask.take()),
            Pane::Sheet(v) => v.update(cx, |c, _| c.server_ask.take()),
        };
        if let Some(ask) = ask {
            self.server_asked(ask, cx);
        }
        let request = match &shown {
            Pane::Doc(v) => v.update(cx, |w, _| w.open_request.take()),
            Pane::Sheet(v) => v.update(cx, |c, _| c.open_request.take()),
        };
        let Some(p) = request else { return };
        self.open_in_tab(p, cx);
    }

    /// **開くファイルを選ぶ窓**(統合の段3)。
    ///
    /// 文章も表も同じ窓から選べます — *どちらの画面で開くかは名前が決める*ので、
    /// 選ぶ側で種類を絞る理由がありません。前は編集画面ごとに窓があり、
    /// 文章の画面からは表が選べませんでした。
    ///
    /// `rfd` は同期なので**別の糸**で開きます(主の糸で呼ぶと画面が止まります)。
    fn window_to_open(&self, cx: &mut Context<Self>) {
        // 開き始める場所は**いま見ているタブの隣**(無ければ前回の姿のフォルダ)
        let dir = self
            .shown_tab()
            .and_then(|t| t.path(cx))
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .or_else(|| self.folder.clone())
            .or_else(|| face::session::load().folder);
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new()
                .add_filter(
                    ui::t!("files_can_open"),
                    &["adoc", "docx", "doc", "dotx", "xlsx", "xlsm", "xls", "xltx", "ods", "ots", "odt", "ott"],
                )
                .add_filter(ui::t!("officework_documents_spreadsheets"), &["adoc"])
                .add_filter("Word (.docx)", &["docx"])
                .add_filter("Word 97-2003 (.doc)", &["doc"])
                .add_filter("Excel (.xlsx)", &["xlsx"])
                .add_filter("Excel (.xlsm)", &["xlsm"])
                .add_filter("Excel 97-2003 (.xls)", &["xls"])
                .add_filter("DOTX / OTT", &["dotx", "ott"])
                .add_filter("XLTX / OTS", &["xltx", "ots"]);
            if let Some(d0) = dir.filter(|p| p.is_dir()) {
                d = d.set_directory(d0);
            }
            d.pick_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.open_in_tab(p, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **自動復旧の控えを取る見張り**(2026-08-21)。
    ///
    /// 開いている全部のタブを見て、頃合いのものだけ控えます。原本は
    /// 上書きしません — 落ちたときに失う分を減らすための別の控えです。
    ///
    /// 間隔は各タブが持ちます(`控えの間隔` のボタン)。見に行く間隔は
    /// いちばん短いタブに合わせます — 短く設定したタブを待たせないためです。
    fn backup_watch(view: gpui::Entity<Office>, cx: &mut App) {
        // **前に落ちた跡があれば、開いたときに言います。**
        //
        // 控えは普通のファイル(.adoc)なので「開く」でそのまま開けます。
        // 黙っていると、取ってあることに気づかれません。
        //
        // *表の控え(.xlsx)はここでは言いません* — 表の画面が起きるときに
        // 自分で言い、しかも「保護タブの隣の『復旧』で開けます」と場所まで
        // 案内します。こちらが後から上書きすると、その案内が消えます。
        let rest = ops::stale_doc_recovers().len();
        if rest > 0 {
            view.update(cx, |o: &mut Office, cx| {
                let sentence = ui::tf!(
                    "there_auto_recovery_copies",
                    rest
                )
                .to_string();
                match o.current().cloned() {
                    Some(Pane::Doc(v)) => v.update(cx, |w, _| w.say(sentence)),
                    Some(Pane::Sheet(v)) => v.update(cx, |c, _| c.say(sentence)),
                    None => {}
                }
            });
        }
        cx.spawn(async move |cx| {
            loop {
                let poll = view.update(cx, |o: &mut Office, cx| {
                    o.tabs
                        .iter()
                        .map(|t| match t {
                            Pane::Doc(v) => v.read(cx).recover_poll(),
                            Pane::Sheet(v) => v.read(cx).recover_poll(),
                        })
                        .min()
                        .unwrap_or(30)
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(poll))
                    .await;
                view.update(cx, |o: &mut Office, cx| {
                    // **借りを先に終える。** タブを更新する間は o を借りられない
                    let sentence: Vec<_> = o
                        .tabs
                        .iter()
                        .filter_map(|t| match t {
                            Pane::Doc(v) if v.read(cx).recover_due() => Some(v.clone()),
                            _ => None,
                        })
                        .collect();
                    let table: Vec<_> = o
                        .tabs
                        .iter()
                        .filter_map(|t| match t {
                            Pane::Sheet(v) if v.read(cx).recover_due() => Some(v.clone()),
                            _ => None,
                        })
                        .collect();
                    for v in sentence {
                        v.update(cx, |w, cx| w.take_recover(cx));
                    }
                    for v in table {
                        v.update(cx, |c, cx| c.take_recover(cx));
                    }
                });
            }
        })
        .detach();
    }

    /// **いまの姿を控える。** タブを開く・閉じる・切り替えるたびに呼びます —
    /// 終了のときだけ書くと、落ちたときに前回の姿が残りません。
    fn save_snapshot(&self, cx: &App) {
        let files: Vec<std::path::PathBuf> =
            self.tabs.iter().filter_map(|t| t.path(cx)).collect();
        // The folder is the parent of the shown file (or of the first tab). While the home page
        // is shown, or when no tab is open, it is the folder the home page lists.
        let derived = self
            .shown_tab()
            .and_then(|t| t.path(cx))
            .or_else(|| files.first().cloned())
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let folder = if self.home { self.folder.clone().or(derived) } else { derived.or_else(|| self.folder.clone()) };
        face::session::save(&face::session::of(folder.as_deref(), &files, self.at));
    }

    /// The tab that was shown last. Only for code that runs with at least one tab open; the
    /// callers that may run with none use [`Office::current`].
    fn showing(&self) -> &Pane {
        &self.tabs[self.at.min(self.tabs.len() - 1)]
    }

    /// **タブとして開く。** すでに開いていればそのタブへ移るだけです —
    /// 同じファイルを二重に開くと、どちらを保存したのか分からなくなります。
    /// **焦点は描くときに移します。** ここは受け口からも呼ばれ、そちらには
    /// `Window` がありません。窓を持っている `render` に1回だけ任せます
    fn open_in_tab(&mut self, p: std::path::PathBuf, cx: &mut Context<Self>) {
        if let Some(i) = self.tabs.iter().position(|t| t.path(cx).as_deref() == Some(p.as_path())) {
            let from = if self.home { None } else { self.current().and_then(|t| t.tab_pos(cx)) };
            self.at = i;
            self.home = false;
            if let Some(positions) = from {
                self.showing().align_tabs(positions, cx);
            }
            self.move_focus = true;
            self.save_snapshot(cx);
            cx.notify();
        } else {
            let pane = if is_table(&p) {
                Pane::Sheet(table_to_make(Some(p), cx))
            } else {
                Pane::Doc(doc_to_make(Some(p), cx))
            };
            self.add_tab(pane, cx);
        }
    }

    /// Adds a tab after the others and shows it. The ribbon tab being looked at is carried
    /// over to it (the shown tab's, or none when the home page is shown).
    fn add_tab(&mut self, pane: Pane, cx: &mut Context<Self>) {
        let carried = if self.home { None } else { self.current().and_then(|t| t.tab_pos(cx)) };
        self.watch(&pane, cx);
        self.tabs.push(pane);
        self.at = self.tabs.len() - 1;
        self.home = false;
        if let Some(positions) = carried {
            self.showing().align_tabs(positions, cx);
        }
        self.move_focus = true;
        self.save_snapshot(cx);
        cx.notify();
    }
}

impl Office {
    /// **受け口を開く**(2026-08-19)。名前は `aiseed-office` の1つです。
    ///
    /// 来た要求は*いま見せている画面*へ渡します。表を見ているなら表の動詞、
    /// 文章を見ているなら文章の動詞が効きます。どちらを見ているかは
    /// `{"cmd":"ping"}` の答えの `showing` で分かります。
    ///
    /// **Windows では作りません**(2026-08-20 発注者。ops::listen の注記)。
    #[cfg(unix)]
    fn inlet(view: gpui::Entity<Office>, cx: &mut App) {
        let queue = ops::queue();
        // Even when the app socket cannot be opened (another app runs), the
        // sockets of macros still need their answers
        let _ = ops::listen("aiseed-office", queue.clone());
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(30))
                    .await;
                let reqs: Vec<ops::Req> =
                    std::mem::take(&mut *queue.lock().expect("受け口の錠"));
                if reqs.is_empty() {
                    continue;
                }
                view.update(cx, |this, cx| {
                    for req in reqs {
                        let resp = this.handle_it(&req.line, req.scope.as_deref(), cx);
                        let _ = req.reply.send(resp);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// 1要求を、いま見せている画面へ渡す。
    #[cfg(unix)]
    fn handle_it(&mut self, line: &str, scope: Option<&ops::Scope>, cx: &mut Context<Self>) -> String {
        // A request from the socket of a macro goes to the tab the macro was
        // started from and nowhere else: the `doc` and `path` of the line never
        // choose or open a tab
        if let Some(scope) = scope {
            if let Err(e) = ops::macro_gate(scope, line) {
                return e;
            }
            let Some(peer) = self.tabs.iter().position(|t| t.tab_id(cx) == scope.tab) else {
                return ops::err("the document of this macro is closed");
            };
            if is_ping(line) {
                let showing = match &self.tabs[peer] {
                    Pane::Doc(_) => "doc",
                    Pane::Sheet(_) => "sheet",
                };
                return format!(
                    "{{\"ok\":true,\"app\":\"aiseed-office\",\"showing\":\"{showing}\",\"version\":\"{}\"}}",
                    env!("CARGO_PKG_VERSION")
                );
            }
            return self.hand_to_tab(peer, line, cx);
        }
        // `ping` だけはここで答える(どちらを見ているかを言うため)
        if is_ping(line) {
            // `home` while the home page is shown
            let showing = match self.shown_tab() {
                Some(Pane::Doc(_)) => "doc",
                Some(Pane::Sheet(_)) => "sheet",
                None => "home",
            };
            return format!(
                "{{\"ok\":true,\"app\":\"aiseed-office\",\"showing\":\"{showing}\",\"version\":\"{}\"}}",
                env!("CARGO_PKG_VERSION")
            );
        }
        // While the home page is shown, `press` with the id of the files button of the right
        // strip toggles the files panel (there is no document to take the press otherwise)
        if self.home {
            if let Some(o) = ops::Jobj::parse(line) {
                if o.str("cmd").as_deref() == Some("press") && o.str("id").as_deref() == Some("rs-files") {
                    self.home_act(ui::homepage::Act::ToggleFiles, cx);
                    return "{\"ok\":true}".into();
                }
                use ui::homepage::Act;
                let act = match o.str("id").as_deref() {
                    Some("home-side-search") => Some(Act::SearchFolder),
                    Some("home-side-home") => Some(Act::ShowHome),
                    Some("home-side-templates") => Some(Act::ShowTemplates),
                    Some("home-side-download") => Some(Act::Download),
                    Some("home-side-recover") => Some(Act::ShowRecover),
                    Some("home-side-settings") => Some(Act::ShowSettings),
                    Some("home-side-about") => Some(Act::ShowAbout),
                    _ => None,
                };
                if let Some(act) = act.filter(|_| o.str("cmd").as_deref() == Some("press")) {
                    self.home_act(act, cx);
                    return "{\"ok\":true}".into();
                }
            }
        }
        // **`open` はタブとして開きます**(段2)。名前で行き先の画面が
        // 決まり、すでに開いていればそのタブへ移ります。**断りません** —
        // 画面を作り直さないので、書きかけは消えません
        if let Some(p) = file_to_open(line) {
            self.open_in_tab(std::path::PathBuf::from(&p), cx);
            return "{\"ok\":true}".into();
        }
        // **宛先の指定があれば、そのタブへ渡します**(段10)。
        // *見ているタブは動かしません* — 道具が裏で触っただけなのに画面が
        // 飛ぶと、人の作業を邪魔します。開いていなければ**開いてから**渡します
        let peer = match dest(line) {
            None if self.tabs.is_empty() => return ops::err("no document is open"),
            None => self.at,
            Some(p) => {
                let p = std::path::PathBuf::from(&p);
                match self.tabs.iter().position(|t| t.path(cx).as_deref() == Some(p.as_path())) {
                    Some(i) => i,
                    None => {
                        if !p.is_file() {
                            return ops::err("そのファイルは見つかりません");
                        }
                        let (from, was_home) = (self.at, self.home);
                        self.open_in_tab(p, cx);
                        let i = self.at;
                        // Only opens it: the shown tab (or the home page) comes back
                        self.at = from;
                        self.home = was_home;
                        self.move_focus = false;
                        i
                    }
                }
            }
        };
        self.hand_to_tab(peer, line, cx)
    }

    /// Runs one line on the tab `peer` (a request of the app socket or of a macro socket).
    #[cfg(unix)]
    fn hand_to_tab(&mut self, peer: usize, line: &str, cx: &mut Context<Self>) -> String {
        match &self.tabs[peer] {
            Pane::Doc(v) => v.update(cx, |w, cx| {
                let r = writer::rpc::handle(w, line);
                if let Some(id) = w.press.take() {
                    w.run_pressed(&id, cx);
                }
                r
            }),
            Pane::Sheet(v) => v.update(cx, |c, cx| {
                let r = ops::handle(c, line);
                if let Some(id) = c.press.take() {
                    c.run_pressed(&id, cx);
                }
                r
            }),
        }
    }

    /// **書きかけのあるタブの名前。** 閉じるときに、どれが残っているかを言います。
    /// 数だけ言われても、どれを保存すればよいのか分かりません。
    /// True when the window may close: no tab has unsaved changes. Otherwise a tab with
    /// changes is shown and the status bar says which documents are not saved.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        let rest: Vec<String> = self.draft_name(cx);
        if rest.is_empty() {
            return true;
        }
        // Show a tab with changes, so that the message is seen
        if self.home {
            if let Some(i) = self.tabs.iter().position(|t| t.draft(cx)) {
                self.at = i;
                self.home = false;
            }
        }
        self.told(&ui::tf!("there_unsaved_changes_save_them", rest.join(" / ")), cx);
        cx.notify();
        false
    }

    fn draft_name(&self, cx: &App) -> Vec<String> {
        self.tabs.iter().filter(|t| t.draft(cx)).map(|t| t.name(cx)).collect()
    }

    /// **タブを閉じる。** 書きかけがあるときは閉じません(黙って捨てない)。
    /// The last tab can be closed: the home page is shown then.
    fn close_tab(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.tabs.len() {
            return;
        }
        if self.tabs[i].draft(cx) {
            let name = self.tabs[i].name(cx);
            // The status bar of a tab cannot be seen behind the home page: show that tab
            if self.home {
                self.at = i;
                self.home = false;
            }
            self.told(&ui::tf!("unsaved_changes_save_first", name), cx);
            return;
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.at = 0;
            self.home = true;
            self.refresh_home();
        } else if self.at >= self.tabs.len() {
            self.at = self.tabs.len() - 1;
        } else if self.at > i {
            self.at -= 1;
        }
        self.move_focus = true;
        self.save_snapshot(cx);
        cx.notify();
    }

    /// Asks for the folder the home page lists. The dialog is synchronous, so it runs on
    /// another thread (on the main thread nothing would be drawn until it returns). Nothing
    /// changes when the person cancels.
    fn ask_folder(&self, cx: &mut Context<Self>) {
        let start = self.folder.clone().filter(|d| d.is_dir());
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new().set_title(ui::t!("officework_choose_folder_open"));
            if let Some(s) = start {
                d = d.set_directory(s);
            }
            d.pick_folder()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = r {
                    this.choose_folder(d);
                    // Show the chosen folder's files at once
                    this.files_open = true;
                    this.save_snapshot(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Show the message in the status bar of the tab that is currently visible.
    fn told(&self, msg: &str, cx: &mut Context<Self>) {
        match self.current() {
            Some(Pane::Doc(v)) => v.update(cx, |w, _| w.say(msg.to_string())),
            Some(Pane::Sheet(v)) => v.update(cx, |c, _| c.say(msg.to_string())),
            None => {}
        }
    }
}

/// What the open dialog for a server is doing.
#[derive(Clone)]
enum ServerJob {
    /// File > Download from Server
    Download,
    /// Folder panel > Get from Server, into this folder
    Get(std::path::PathBuf),
    /// A file or folder that has no origin is to be sent: the folder on the server is asked
    Upload(std::path::PathBuf),
}

/// The sentence for a failure of the `sftp` command.
fn server_reason(at: &face::sftp::Addr, e: &face::sftp::SftpErr) -> String {
    use face::sftp::SftpErr as E;
    let last = |m: &str| m.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
    match e {
        E::NoSftp => ui::t!("server_no_sftp").to_string(),
        E::Auth(_) => ui::tf!("server_auth", face::sftp::ssh_args(at)).to_string(),
        E::HostKey(_) => ui::tf!("server_hostkey", face::sftp::ssh_args(at)).to_string(),
        E::Connect(m) => ui::tf!("server_connect_failed", at.server_id(), last(m)).to_string(),
        E::Timeout => ui::tf!("server_timeout", at.server_id()).to_string(),
        E::Failed(m) => ui::tf!("server_failed", last(m)).to_string(),
        E::Changed => ui::tf!("server_changed", at.name()).to_string(),
        E::Exists => ui::tf!("server_exists", at.name()).to_string(),
    }
}

/// The line that tells what a transfer did: how many, and the first that did not go (name and
/// reason).
fn transfer_line(head: String, at: &face::sftp::Addr, t: &face::sftp::Transfer) -> String {
    if t.failed.is_empty() {
        return head;
    }
    // One thing that did not go, and nothing else did: its reason says it all
    if t.done == 0 && t.failed.len() == 1 {
        return server_reason(&at.with_path(&t.failed[0].0), &t.failed[0].1);
    }
    let why: Vec<String> = t.failed.iter().take(3).map(|(n, e)| format!("{n}: {}", server_reason(&at.with_path(n), e))).collect();
    let more = t.failed.len().saturating_sub(3);
    let more = if more > 0 { format!(" {}", ui::tf!("more_not_shown_2", more)) } else { String::new() };
    format!("{head} {}{more}", why.join(" / "))
}

impl Office {
    /// The prompt for a server, for `mode`.
    fn open_server_dlg(&mut self, mode: ui::serverdlg::Mode, cx: &mut Context<Self>) {
        let dlg = match self.server_dlg.clone() {
            Some(d) => d,
            None => {
                let d = cx.new(|cx| ui::serverdlg::ServerDialog::new(cx));
                self.subs.push(cx.subscribe(&d, |this, _, ev: &ui::serverdlg::ServerEvent, cx| this.server_event(ev, cx)));
                self.server_dlg = Some(d.clone());
                d
            }
        };
        dlg.update(cx, |d, _| d.reopen(mode));
        self.server_plan = None;
        self.server_turn += 1;
        self.server_dlg_open = true;
        cx.notify();
    }

    fn server_close(&mut self, cx: &mut Context<Self>) {
        self.server_dlg_open = false;
        self.server_turn += 1;
        self.server_job = None;
        self.server_plan = None;
        self.move_focus = true;
        cx.notify();
    }

    /// Shows a line in the dialog when it is open, in the status bar of the shown tab when not.
    fn server_say(&mut self, msg: String, busy: bool, cx: &mut Context<Self>) {
        if self.server_dlg_open {
            if let Some(d) = self.server_dlg.clone() {
                d.update(cx, |d, cx| {
                    d.set_status(msg, busy);
                    cx.notify();
                });
            }
        } else {
            self.told(&msg, cx);
        }
        cx.notify();
    }

    /// An editor asked for something of a server.
    fn server_asked(&mut self, ask: ui::serverdlg::Ask, cx: &mut Context<Self>) {
        use ui::serverdlg::{Ask, Mode};
        match ask {
            Ask::Download(start) => {
                self.server_job = Some(ServerJob::Download);
                self.open_server_dlg(Mode::Download(start), cx);
            }
            Ask::Get(into) => {
                self.server_job = Some(ServerJob::Get(into.clone()));
                self.open_server_dlg(Mode::Get(into), cx);
            }
            Ask::Menu(path, at) => {
                self.server_menu = Some((path, at));
                cx.notify();
            }
            Ask::Upload(path) => {
                self.server_menu = None;
                match face::sftp::came_from(&path) {
                    // Back where it came from
                    Some(to) => self.run_upload(path, to, cx),
                    None => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                        self.server_job = Some(ServerJob::Upload(path));
                        self.open_server_dlg(Mode::Upload(name), cx);
                    }
                }
            }
        }
    }

    /// The menu of a right click in the folder panel (one item) over a layer that closes it.
    fn server_menu_view(&mut self, chrome: &ui::theme::Chrome, scale: f32, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (path, at) = self.server_menu.clone()?;
        let items = vec![ui::menu::Item::new("upload", ui::t!("upload_to_server"))];
        let (w, h) = (ui::menu::width(&items, scale), ui::menu::height(&items, scale));
        let win = window.viewport_size();
        let x = f32::from(at.x).min(f32::from(win.width) - w).max(0.0);
        let y = f32::from(at.y).min(f32::from(win.height) - h).max(0.0);
        let menu = ui::menu::menu(
            "srv-menu",
            &items,
            None,
            chrome,
            scale,
            cx,
            move |this: &mut Office, _, _, cx| {
                this.server_menu = None;
                this.server_asked(ui::serverdlg::Ask::Upload(path.clone()), cx);
            },
            |_, _, _| {},
        );
        Some(
            div()
                .id("srv-menu-layer")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.server_menu = None;
                    cx.notify();
                }))
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| {
                    this.server_menu = None;
                    cx.notify();
                }))
                .child(div().absolute().left(px(x)).top(px(y)).child(menu))
                .into_any_element(),
        )
    }

    /// What the dialog asked.
    fn server_event(&mut self, ev: &ui::serverdlg::ServerEvent, cx: &mut Context<Self>) {
        use ui::serverdlg::ServerEvent as E;
        match ev {
            E::Close => self.server_close(cx),
            E::Open(text) => match face::sftp::Addr::parse(text) {
                Err(_) => self.server_say(ui::t!("server_bad_address").to_string(), false, cx),
                Ok(addr) => match self.server_job.clone() {
                    Some(ServerJob::Upload(local)) => {
                        // The folder on the server that the file or folder goes into
                        let to = addr.join(&local.file_name().unwrap_or_default().to_string_lossy());
                        ui::serverdlg::remember(&addr.url());
                        self.run_upload(local, to, cx);
                    }
                    _ => self.list_server(addr, cx),
                },
            },
            E::List(url) => {
                if let Ok(addr) = face::sftp::Addr::parse(url) {
                    self.list_server(addr, cx);
                }
            }
            E::BrowsePlace(text) => self.browse_place(text.clone(), cx),
            E::Download(url, to) => {
                if let Ok(addr) = face::sftp::Addr::parse(url) {
                    self.download_one(addr, to.clone(), cx);
                }
            }
            E::Get(list) => {
                let Some(ServerJob::Get(into)) = self.server_job.clone() else { return };
                let sources: Vec<(face::sftp::Addr, bool)> =
                    list.iter().filter_map(|(u, d)| face::sftp::Addr::parse(u).ok().map(|a| (a, *d))).collect();
                self.plan_get(sources, into, cx);
            }
            E::ConfirmGet => {
                if let Some((plan, into)) = self.server_plan.take() {
                    self.run_get(plan, into, cx);
                }
            }
        }
    }

    /// Lists a folder on the server off the UI thread.
    fn list_server(&mut self, at: face::sftp::Addr, cx: &mut Context<Self>) {
        self.server_say(ui::tf!("server_connecting", at.server_id()).to_string(), true, cx);
        let ask = at.clone();
        let turn = self.server_turn;
        let task = cx.background_executor().spawn(async move { face::sftp::list(&ask) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.server_turn != turn {
                    return;
                }
                match r {
                    Ok((real, items)) => {
                        ui::serverdlg::remember(&real.url());
                        if let Some(d) = this.server_dlg.clone() {
                            d.update(cx, |d, cx| {
                                d.show_listing(real, items);
                                cx.notify();
                            });
                        }
                    }
                    Err(e) => this.server_say(server_reason(&at, &e), false, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Browse… of the save place: the file dialog of the system, off the UI thread.
    fn browse_place(&mut self, text: String, cx: &mut Context<Self>) {
        let start = std::path::PathBuf::from(&text);
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new();
            if let Some(dir) = start.parent().filter(|d| d.is_dir()) {
                d = d.set_directory(dir);
            }
            if let Some(n) = start.file_name() {
                d = d.set_file_name(n.to_string_lossy());
            }
            d.save_file()
        });
        let turn = self.server_turn;
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let (Some(p), Some(d), true) = (r, this.server_dlg.clone(), this.server_turn == turn) {
                    d.update(cx, |d, cx| {
                        d.set_place(&p);
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether `p` is open in a tab.
    fn is_open(&self, p: &std::path::Path, cx: &App) -> bool {
        self.tabs.iter().any(|t| t.path(cx).as_deref() == Some(p))
    }

    /// File > Download from Server: one file to the place the user chose, then opened.
    fn download_one(&mut self, from: face::sftp::Addr, to: std::path::PathBuf, cx: &mut Context<Self>) {
        let name = to.file_name().unwrap_or_default().to_string_lossy().to_string();
        if self.is_open(&to, cx) {
            self.server_say(ui::tf!("server_is_open", name).to_string(), false, cx);
            return;
        }
        self.server_say(ui::tf!("server_downloading", from.name()).to_string(), true, cx);
        let (a, t) = (from.clone(), to.clone());
        let turn = self.server_turn;
        let task = cx.background_executor().spawn(async move { face::sftp::download(&a, &t) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(_) => {
                        // Closed meanwhile: the file is there, and is not opened over other work
                        if this.server_turn == turn {
                            this.server_close(cx);
                            this.open_in_tab(to.clone(), cx);
                        }
                        this.told(&ui::tf!("server_downloaded", name, to.display()).to_string(), cx);
                    }
                    Err(e) if this.server_turn != turn => this.told(&server_reason(&from, &e), cx),
                    Err(e) => this.server_say(server_reason(&from, &e), false, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Folder panel > Get from Server: the tree of what was checked is read, and the names
    /// that exist in the folder are asked about before anything is written.
    fn plan_get(&mut self, sources: Vec<(face::sftp::Addr, bool)>, into: std::path::PathBuf, cx: &mut Context<Self>) {
        let at = sources.first().map(|s| s.0.clone());
        let Some(at) = at else { return };
        self.server_say(ui::tf!("server_connecting", at.server_id()).to_string(), true, cx);
        let turn = self.server_turn;
        let task = cx.background_executor().spawn(async move { face::sftp::plan_download(&sources) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                // Cancelled while the tree was read: nothing is written
                if this.server_turn != turn {
                    return;
                }
                match r {
                    Err(e) => this.server_say(server_reason(&at, &e), false, cx),
                    Ok(plan) => {
                        let open: Vec<String> = plan
                            .iter()
                            .filter(|e| !e.is_dir && this.is_open(&into.join(&e.rel), cx))
                            .map(|e| e.rel.to_string_lossy().to_string())
                            .collect();
                        if let Some(first) = open.first() {
                            this.server_say(ui::tf!("server_is_open", first.clone()).to_string(), false, cx);
                        } else {
                            let names = face::sftp::existing(&plan, &into);
                            if names.is_empty() {
                                this.run_get(plan, into, cx);
                            } else {
                                this.server_plan = Some((plan, into));
                                if let Some(d) = this.server_dlg.clone() {
                                    d.update(cx, |d, cx| {
                                        d.ask_replace(names);
                                        cx.notify();
                                    });
                                }
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Downloads the tree into the folder of the folder panel (off the UI thread).
    fn run_get(&mut self, plan: Vec<face::sftp::Entry>, into: std::path::PathBuf, cx: &mut Context<Self>) {
        let at = plan.first().map(|e| e.remote.clone());
        let Some(at) = at else { return };
        self.server_say(ui::tf!("server_downloading", at.name()).to_string(), true, cx);
        let dest = into.clone();
        let turn = self.server_turn;
        let task = cx.background_executor().spawn(async move { face::sftp::download_plan(&plan, &dest) });
        cx.spawn(async move |this, cx| {
            let t = task.await;
            let _ = this.update(cx, |this, cx| {
                let line = transfer_line(ui::tf!("server_got", t.done).to_string(), &at, &t);
                if this.server_turn != turn {
                    this.told(&line, cx);
                } else if t.failed.is_empty() {
                    this.server_close(cx);
                    this.told(&line, cx);
                } else {
                    this.server_say(line, false, cx);
                }
                this.refresh_panes(cx);
            });
        })
        .detach();
    }

    /// Sends a file or a folder to `to` (its own place on the server) off the UI thread. A file
    /// that came from `to` is compared with how it was; any other never replaces a file.
    fn run_upload(&mut self, local: std::path::PathBuf, to: face::sftp::Addr, cx: &mut Context<Self>) {
        let name = local.file_name().unwrap_or_default().to_string_lossy().to_string();
        let plan = match face::sftp::plan_upload(&local, &to) {
            Ok(p) => p,
            Err(e) => {
                self.server_say(server_reason(&to, &e), false, cx);
                return;
            }
        };
        self.server_say(ui::tf!("server_uploading", name.clone()).to_string(), true, cx);
        let turn = self.server_turn;
        let task = cx.background_executor().spawn(async move { face::sftp::upload_plan(&plan) });
        cx.spawn(async move |this, cx| {
            let t = task.await;
            let _ = this.update(cx, |this, cx| {
                let head = if t.done == 1 && t.failed.is_empty() && !local.is_dir() {
                    ui::tf!("server_uploaded", name).to_string()
                } else {
                    ui::tf!("server_sent", t.done).to_string()
                };
                let line = transfer_line(head, &to, &t);
                if this.server_turn != turn {
                    this.told(&line, cx);
                } else if t.failed.is_empty() {
                    this.server_close(cx);
                    this.told(&line, cx);
                } else {
                    this.server_say(line, false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The folder panels read the folder again at the next drawing.
    fn refresh_panes(&mut self, cx: &mut Context<Self>) {
        for t in self.tabs.clone() {
            match t {
                Pane::Doc(v) => v.update(cx, |_, cx| cx.notify()),
                Pane::Sheet(v) => v.update(cx, |_, cx| cx.notify()),
            }
        }
        cx.notify();
    }
}

impl Render for Office {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // **開く頼みは描く前に見ます。** 見落とすと、押しても何も
        // 起きないように見えます
        self.open_request(cx);
        // タブを替えた回だけ焦点を移します(受け口から替わった分もここで拾う)
        if self.move_focus {
            self.move_focus = false;
            if let Some(t) = self.shown_tab() {
                window.focus(&t.focus(cx), cx);
            }
        }
        // ---- タブの行(段2)----
        //
        // **文書も表も同じ並びに出ます。** 前は writer の中にタブがあり、
        // 文書しか並びませんでした。持ち主が aiseed-office になったので、
        // 種類を問わず1本に並びます。
        //
        // 1枚しか開いていないときは出しません — 何も選べない行は邪魔です
        // (writer が前からそうしている作法に揃えます)。
        // With no tab open the appearance of the setting applies
        let dk = self.current().map_or_else(ui::dark_at_start, |t| t.is_dark(cx));
        ui::theme::set_dark(dk);
        // Euro-Office's tab bar of the desktop editors: a grey row, the selected tab in the
        // header colour, and a line in the accent colour of the shown editor under the row
        let chrome = ui::theme::chrome(
            dk,
            match self.current() {
                Some(Pane::Sheet(_)) if !self.home => ui::theme::App::Sheet,
                _ => ui::theme::App::Doc,
            },
        );
        // The tab bar is always shown (Euro-Office's desktop editors do the same): the home
        // page's item, then the open documents, and the window buttons at the right end. The
        // editors leave their own window buttons out.
        ui::winbar::set_shell_has_controls(true);
        let times = ui::ui_scale();
        let home_shown = self.home;
        let tab_list: Vec<ui::winbar::Tab> = (0..self.tabs.len())
            .map(|i| ui::winbar::Tab {
                title: self.tabs[i].name(cx).into(),
                kind: match self.tabs[i] {
                    Pane::Doc(_) => ui::glyph::TabIcon::Doc,
                    Pane::Sheet(_) => ui::glyph::TabIcon::Sheet,
                },
                draft: self.tabs[i].draft(cx),
            })
            .collect();
        let maximized = window.is_maximized();
        let tabs = Some(ui::winbar::tab_bar(
            &tab_list,
            self.at,
            home_shown,
            face::profile::app_name(),
            &chrome,
            times,
            ui::winbar::draws_controls(window),
            maximized,
            cx,
            |this: &mut Office, cx| this.go_home(cx),
            |this: &mut Office, i, cx| {
                // Carry the ribbon tab being looked at over to the tab picked (not from the
                // home page: the tab behind it keeps its own)
                let tab = if this.home { None } else { this.current().and_then(|t| t.tab_pos(cx)) };
                this.at = i;
                this.home = false;
                if let Some(positions) = tab {
                    this.showing().align_tabs(positions, cx);
                }
                this.move_focus = true;
                this.save_snapshot(cx);
                cx.notify()
            },
            |this: &mut Office, i, cx| this.close_tab(i, cx),
            |_, window, cx| window.dispatch_action(gpui::Action::boxed_clone(&ui::Quit), cx),
        ));
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .children(tabs)
            // **ファイルのページはページごと差し替えます**(段8。2026-09-04)。
            // 編集画面は埋め込みのとき自分では組まないので、ここで組まないと
            // 何も出ません
            .child(if self.home {
                self.read_recover(cx);
                let view = self.home_view;
                let templates = if view == ui::homepage::View::Templates { self.template_tiles() } else { Vec::new() };
                let body = self.home_body(&chrome, times, cx);
                let data = ui::homepage::Data {
                    view,
                    templates: &templates,
                    recover: &self.recover,
                    recent: &self.recent,
                    folder: self.folder.as_deref(),
                    entries: &self.listing.0,
                    rest: self.listing.1,
                    files_open: self.files_open,
                };
                ui::homepage::page(&chrome, times, &data, body, cx, |this: &mut Office, act, cx| this.home_act(act, cx))
                    .into_any_element()
            } else if self.showing().on_file_page(cx) {
                self.file_page(cx)
            } else {
                div().flex_1().min_h(px(0.0)).child(match self.showing() {
                    Pane::Doc(v) => v.clone().into_any_element(),
                    Pane::Sheet(v) => v.clone().into_any_element(),
                }).into_any_element()
            })
            // The window edges for resizing where the window has no frame of its own (GNOME
            // on Wayland). Drawn last so that they get the mouse before the page
            // The large search dialog covers the page, the tabs excepted
            .children(self.search.clone().filter(|_| self.search_open).map(|d| {
                d.update(cx, |d, _| d.set_look(chrome, times));
                d
            }))
            .children(self.server_dlg.clone().filter(|_| self.server_dlg_open).map(|d| {
                d.update(cx, |d, _| d.set_look(chrome, times));
                d
            }))
            .children(self.server_menu_view(&chrome, times, window, cx))
            .children(ui::resize_edges(window))
    }
}

/// **すでに動いている本体があれば、そちらで開いて終わる**(段11)。
///
/// 開けたら真。ファイルの管理画面から2枚目を開いたときに、窓がもう1つ
/// 立つのではなく**タブが1枚増える**のが、統合した後の正しい姿です。
///
/// 引数が無いときは何もしません — 名前を渡されずに呼ばれたのは
/// 「新しく始めたい」ということなので、動いている窓を前に出しても
/// 頼んだことになりません。
///
/// **Windows では受け口を作らない決め**なので、ここも通りません。
/// その OS では今までどおり窓が増えます。
#[cfg(unix)]
fn hand_to_running(arg: Option<&std::path::Path>) -> bool {
    let Some(p) = arg else { return false };
    let Ok(p) = p.canonicalize() else { return false };
    let request =
        format!("{{\"cmd\":\"open\",\"path\":\"{}\"}}", ops::jesc(&p.to_string_lossy()));
    ops::ask("aiseed-office", &request).is_some_and(|reply| reply.contains("\"ok\":true"))
}

#[cfg(not(unix))]
fn hand_to_running(_arg: Option<&std::path::Path>) -> bool {
    false
}

/// **Mac のメニューバー**(2026-09-10)。
///
/// Mac では ⌘Q も「aiseed-office を終了」も、アプリのメニューから来ます。
/// メニューを出していなかったので、alpha.2 は ⌘Q で終わらず、Dock の
/// 「終了」も効きませんでした(発注者「officework 終了ができない」)。
/// Ctrl+Q は効いていましたが、Mac の人はそれを知りません。
///
/// 出すのは、終了と、ファイル・編集の定番だけです。項目の右に出る
/// ショートカットは、割り当て(face::keys)から gpui が拾います。
/// 他の OS では何もしません。メニューバーは Mac にしか無いからです。
fn mac_menus(cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    use gpui::{KeyBinding, Menu, MenuItem};
    // ⌘Q。割り当ての表(face::keys)は Ctrl+Q で、Mac ではそのまま
    // control キーです。ここで ⌘ を足します。文脈は付けません —
    // どこに焦点があっても終われるように
    cx.bind_keys([KeyBinding::new("cmd-q", ui::Quit, None)]);
    // 言葉はリボンと同じ物を使います(リボンの訳の表から、id で引く)。
    // 「ファイル」の段の名前は、その言語のリボンの先頭の段です
    let tabs = face::ribbon::tabs();
    let word = |id: &str, en: &'static str| -> &'static str {
        tabs.iter()
            .flat_map(|t| t.cmds.iter())
            .find(|c| c.id == id)
            .map(|c| c.label)
            .unwrap_or(en)
    };
    let file_tab = tabs.first().map(|t| t.name).unwrap_or("File");
    cx.set_menus([
        Menu {
            name: face::profile::app_name().into(),
            disabled: false,
            items: vec![MenuItem::action(ui::t!("quit"), ui::Quit)],
        },
        Menu {
            name: file_tab.into(),
            disabled: false,
            items: vec![
                MenuItem::action(ui::t!("open"), ui::Open),
                MenuItem::separator(),
                MenuItem::action(ui::t!("save"), ui::Save),
                MenuItem::action(ui::t!("save_2"), ui::SaveAs),
            ],
        },
        Menu {
            name: ui::t!("edit").into(),
            disabled: false,
            items: vec![
                MenuItem::action(word("cut", "Cut"), ui::Cut),
                MenuItem::action(word("copy", "Copy"), ui::Copy),
                MenuItem::action(word("paste", "Paste"), ui::Paste),
                MenuItem::action(word("selectall", "Select all"), ui::SelectAll),
            ],
        },
    ]);
}

mod flet;

fn main() {
    // Numbers show in the separators of the regional setting (the formats name none)
    book::locale_fmt::set_system_locale_from_env();
    // Started by a Flet program as its client (`aiseed-office <url> <pid file>`):
    // the window is the page's, not a folder's (docs/design/flet-client.ja.adoc)
    let argv: Vec<String> = std::env::args().collect();
    if let Some(a) = flet::parse(&argv) {
        flet::run(a);
        return;
    }
    // The ribbon settings file must be read before the ribbon is first built
    face::profile::load();
    let arg = std::env::args().nth(1).map(std::path::PathBuf::from);
    // **2つ目は窓を増やさず、動いている方のタブにします**(段11)
    if hand_to_running(arg.as_deref()) {
        return;
    }
    // **窓を開ける前に決めます。** 「フォルダを選ぶ画面」は同期で開くので、
    // GPUI が動き出す前に済ませます(主の糸を塞ぐ相手がまだいません)
    let start = launch_shape(arg);
    application().with_assets(ui::Icons).run(move |cx: &mut App| {
        ui::init_text_rendering(cx);
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(ops::font_data())])
            .expect("フォント登録");
        // **いまの言語をエンジンへ渡す**(2026-08-26)。標準の書体と
        // 大きさは言語で変わるので、これを忘れると日本語の既定で出ます
        ui::init_language();
        // **割り当ては文脈で分けて、両方を入れます**(統合の段5)。
        //
        // 前は writer の表だけを `jo_edit` の1文脈に入れていました。そのため
        // **表の画面で calc 専用の 31 鍵が1つも効かず**(Alt+Enter のセル内改行、
        // Alt+S / Alt+C のスライサー、Ctrl+1 など)、しかも意味の食い違う鍵が
        // 2つありました — `Ctrl+E`(表=フラッシュフィル / 文章=中央揃え)と
        // `Ctrl+R`(表=右へコピー / 文章=右揃え)。
        //
        // **1文脈に混ぜると、この2つはどちらかが必ず負けます。** 文脈を分ければ
        // 同じ鍵が画面ごとに別の意味を持てます。編集画面は自分の文脈だけを
        // 名乗るので、いま見ているタブの側の割り当てが効きます
        cx.bind_keys(ui::bindings_for("writer", "jo_doc"));
        cx.bind_keys(ui::bindings_for("calc", "jo_sheet"));
        mac_menus(cx);
        let saved = ui::winstate::load("aiseed-office");
        let bounds = match saved {
            Some(st) => Bounds::new(gpui::point(px(st.x), px(st.y)), size(px(st.w), px(st.h))),
            None => {
                // Wide enough for the 794 px page plus the right panel, but
                // never larger than the screen (leave room for panels).
                let (mut w, mut h) = (1280.0_f32, 900.0_f32);
                if let Some(d) = cx.primary_display() {
                    let b = d.bounds().size;
                    w = w.min(f32::from(b.width) - 40.0);
                    h = h.min(f32::from(b.height) - 80.0);
                }
                Bounds::centered(None, size(px(w.max(640.0)), px(h.max(480.0))), cx)
            }
        };
        let wb = if saved.is_some_and(|st| st.maximized) {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        };
        let start2 = start.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(wb),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(face::profile::app_name().into()),
                    ..Default::default()
                }),
                app_id: Some(face::profile::app_id()),
                ..Default::default()
            },
            move |window, cx| {
                // **使う Python は人が選べます**(2026-09-04 発注者「自由に
                // 環境が選択できるのがいい」)。同梱はやめたので、設定に
                // 書いてあればそれを、無ければいつもの探し方になります
                pyrun::set_python(
                    ui::settings::get("python").filter(|s| !s.trim().is_empty()).map(Into::into),
                );
                let view = cx.new(|cx| Office::new(start2.clone(), cx));
                // **見張りは実体ができてから掛けます**(統合の段8。2026-09-04)。
                // `cx.new` の中で掛けると、まだ自分が居ないので届きません
                view.update(cx, |this, cx| this.watch_all(cx));
                // 焦点は中の編集画面へ渡します
                view.update(cx, |this, cx| {
                    if let Some(t) = this.shown_tab() {
                        window.focus(&t.focus(cx), cx)
                    }
                });
                // Ctrl+= / Ctrl+-(画面の文字の大きさ)。文章の画面は窓の全体に
                // 結ぶ作りなので(`writer::run()` と同じ)、ここでも結びます。
                // 相手は**いま見ているタブ**です。表のタブは自分で受けます
                {
                    let v = view.clone();
                    writer::bind_ui_scale_keys_with(cx, move |cx| match v.read(cx).shown_tab() {
                        Some(Pane::Doc(w)) => Some(w.clone()),
                        _ => None,
                    });
                }
                // **受け口を開く。** 名前は aiseed-office の1つ。
                // Windows ではソケットを作らない(決め — DESIGN「受け口は
                // writer にも」の節)
                #[cfg(unix)]
                Office::inlet(view.clone(), cx);
                // **自動復旧の控えを取る見張り**(2026-08-21)。
                //
                // *この仕組みは配っているアプリで死んでいました。* 見張りは
                // `calc::run()` と `writer::run()` の中にあり、単体を起こした
                // ときしか動きません。統合してから aiseed-office が主になった
                // のに、こちらへは移していませんでした — 実機で確かめたら
                // 表も文章も控えが1つも取れていませんでした。
                //
                // **全部のタブを見ます。** 裏のタブの書きかけも守ります。
                Office::backup_watch(view.clone(), cx);
                // **閉じるときは全部のタブに聞きます。**
                //
                // ここは今まで**誰も見ていませんでした** — 終了確認は writer と
                // calc がそれぞれの `main` で結んでいて、aiseed-office の窓には
                // 付いていなかったのです。タブを持てるようになった以上、
                // 黙って閉じると**裏のタブの書きかけまで一度に消えます**。
                //
                // いまは「書きかけがあるなら閉じない」と断るだけです。
                // 保存するか捨てるかを選ばせる確認は段3 で作ります
                //
                // **窓を閉じたらアプリも終わります**(2026-09-10)。Mac では窓を
                // 閉じてもアプリは残るので、前は Dock に居座ったままでした。
                // 窓は1つしか無いので、閉じる=終わる、で構いません
                let v = view.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    let close = v.update(cx, |this, cx| this.may_close(cx));
                    if close {
                        // The X11 client is borrowed while this callback runs, and
                        // quitting needs it: quit from a task that runs afterwards
                        cx.spawn(async move |cx| {
                            let _ = cx.update(|cx| cx.quit());
                        })
                        .detach();
                    }
                    close
                });
                // Quit (the window button, Ctrl+Q, the Mac menu) from every page, the home
                // page included. With nothing focused the action reaches no element, and the
                // embedded editors pass it on: it ends here, at the application
                {
                    let v = view.clone();
                    cx.on_action(move |_: &ui::Quit, cx: &mut App| {
                        if v.update(cx, |this, cx| this.may_close(cx)) {
                            // Quit after the event is handled, as on closing the window (X11)
                            cx.spawn(async move |cx| {
                                let _ = cx.update(|cx| cx.quit());
                            })
                            .detach();
                        }
                    });
                }
                // No remembered folder: ask for one once the window is up (rfd blocks, so
                // `ask_folder` runs it on a background thread)
                if matches!(start2, Start::AskFolder) {
                    view.update(cx, |this, cx| this.ask_folder(cx));
                }
                view.update(cx, |_, cx| {
                    cx.observe_window_bounds(window, |_, window, _| {
                        let wb = window.window_bounds();
                        if matches!(wb, WindowBounds::Fullscreen(_)) {
                            return;
                        }
                        let b = wb.get_bounds();
                        ui::winstate::save(
                            "aiseed-office",
                            ui::winstate::WinState {
                                x: f32::from(b.origin.x),
                                y: f32::from(b.origin.y),
                                w: f32::from(b.size.width),
                                h: f32::from(b.size.height),
                                maximized: matches!(wb, WindowBounds::Maximized(_)),
                            },
                        );
                    })
                    .detach();
                });
                view
            },
        )
        .unwrap();
        cx.activate(true);
    });
}

#[cfg(all(test, unix))]
#[allow(non_snake_case)]
mod tests {
    use super::*;

    /// **`path` が宛先になる命令とならない命令**(2026-08-20 に壊れていた)。
    ///
    /// `save` の `path` は書き出す先です。宛先と読むと「その名前のタブを
    /// 探す」になり、まだ無いので断られます — 名前を付けて保存が道具から
    /// 使えなくなります。
    #[test]
    fn the_save_path_is_not_read_as_a_target() {
        for cmd in ["open", "save", "to_pdf"] {
            let line = format!("{{\"cmd\":\"{cmd}\",\"path\":\"/tmp/新しい名前.docx\"}}");
            assert_eq!(dest(&line), None, "{cmd} の path を宛先と読んでいる");
        }
    }

    /// 操作の命令に付いた `path` は、いままでどおり宛先です(段10)。
    #[test]
    fn an_operation_commands_path_is_its_target() {
        let line = "{\"cmd\":\"get\",\"path\":\"/tmp/台帳.sheet.adoc\",\"a1\":\"A1\"}";
        assert_eq!(dest(line), Some("/tmp/台帳.sheet.adoc".to_string()));
        // 付いていなければ、いま見ているタブが相手
        assert_eq!(dest("{\"cmd\":\"get\",\"a1\":\"A1\"}"), None);
    }

    /// `open` の道は「開く相手」として別の口が拾います。
    /// **フォルダを渡したらフォルダとして開く**(2026-08-24)。
    /// 前は何を渡してもファイル扱いで、フォルダを渡すと読めずに白紙が
    /// 出ていました。綴りはフォルダなので、ここが入口です
    #[test]
    fn a_folder_argument_opens_as_a_folder() {
        let d = std::env::temp_dir().join(format!("jo-start-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("報告書.adoc");
        std::fs::write(&f, "= 題\n").unwrap();

        assert!(matches!(launch_shape(Some(d.clone())), Start::Folder(_)), "フォルダをファイル扱いした");
        assert!(matches!(launch_shape(Some(f)), Start::File(_)), "ファイルをフォルダ扱いした");

        let _ = std::fs::remove_dir_all(&d);
    }

    /// The home page is the page shown when nothing is opened, the last tab can be closed and
    /// brings the home page back, and a new document or spreadsheet opens as a tab.
    #[gpui::test]
    fn the_home_page_is_shown_at_launch_and_after_the_last_tab(cx: &mut gpui::TestAppContext) {
        let office = cx.update(|cx| cx.new(|cx| Office::new(Start::Empty, cx)));
        office.read_with(cx, |o, _| {
            assert!(o.home && o.tabs.is_empty(), "launch without a file shows the home page");
        });
        // The socket still answers while there is no tab, and says so
        let r = office.update(cx, |o, cx| o.handle_it("{\"cmd\":\"ping\"}", None, cx));
        assert!(r.contains("\"showing\":\"home\""), "{r}");
        let r = office.update(cx, |o, cx| o.handle_it("{\"cmd\":\"text\"}", None, cx));
        assert!(r.contains("no document is open"), "{r}");
        // New from the home page: a document tab, then a spreadsheet tab
        office.update(cx, |o, cx| o.home_act(ui::homepage::Act::NewDoc, cx));
        office.read_with(cx, |o, _| {
            assert!(!o.home && o.tabs.len() == 1 && matches!(o.tabs[0], Pane::Doc(_)));
        });
        office.update(cx, |o, cx| o.home_act(ui::homepage::Act::NewSheet, cx));
        office.read_with(cx, |o, _| {
            assert!(!o.home && o.tabs.len() == 2 && o.at == 1 && matches!(o.tabs[1], Pane::Sheet(_)));
        });
        // The home page is an item of its own: it does not count as a tab, and a tab brings
        // the document back
        office.update(cx, |o, cx| o.go_home(cx));
        office.read_with(cx, |o, _| assert!(o.home && o.tabs.len() == 2));
        office.update(cx, |o, cx| o.home_act(ui::homepage::Act::NewDoc, cx));
        office.read_with(cx, |o, _| assert!(!o.home && o.tabs.len() == 3 && o.at == 2));
        // Closing every tab shows the home page again
        for _ in 0..3 {
            office.update(cx, |o, cx| o.close_tab(0, cx));
        }
        office.read_with(cx, |o, _| assert!(o.home && o.tabs.is_empty() && o.at == 0));
    }

    /// Every press the home page can send, run on a fresh app. The two native dialogs
    /// (`OpenLocal`, `OpenFolder`) are not pressed: they need a window of the system.
    /// The match has no `_` arm, so a new `Act` stops this test from compiling until it is
    /// handled here or listed as external.
    #[gpui::test]
    fn every_press_on_the_home_page_does_what_it_says(cx: &mut gpui::TestAppContext) {
        use ui::homepage::{Act, View};
        let d = std::env::temp_dir().join(format!("jo-homeacts-{}", std::process::id()));
        let sub = d.join("部");
        std::fs::create_dir_all(&sub).unwrap();
        let (doc, sheet) = (d.join("報告書.md"), d.join("台帳.sheet.adoc"));
        std::fs::write(&doc, "# 題\n").unwrap();
        std::fs::write(&sheet, "= 台帳\n").unwrap();
        let fresh = |cx: &mut gpui::TestAppContext| {
            let (doc, d) = (doc.clone(), d.clone());
            cx.update(|cx| {
                cx.new(|cx| {
                    let mut o = Office::new(Start::Empty, cx);
                    o.recent = vec![doc];
                    o.folder = Some(d.clone());
                    o.listing = ui::filelist::entries_with_rest(&d);
                    o
                })
            })
        };
        let office = fresh(cx);
        let entries = office.read_with(cx, |o, _| o.listing.0.len());
        assert!(entries >= 3, "the folder listing has {entries} entries");
        let mut acts = vec![Act::NewDoc, Act::NewMd, Act::ShowHome, Act::ShowTemplates, Act::ShowRecover, Act::ShowSettings, Act::ShowAbout, Act::Download, Act::NewSheet, Act::NewDocx, Act::NewXlsx, Act::Recent(0), Act::FolderUp];
        acts.extend((0..entries).map(Act::Entry));
        for act in acts {
            let office = fresh(cx);
            let is_folder = |o: &Office| matches!(act, Act::Entry(i) if o.listing.0[i].kind == ui::folder::Kind::Folder);
            let folder_entry = office.read_with(cx, |o, _| is_folder(o));
            office.update(cx, |o, cx| o.home_act(act, cx));
            office.read_with(cx, |o, _| {
                let opened = match act {
                    Act::NewDoc | Act::NewMd | Act::NewDocx => o.tabs.len() == 1 && matches!(o.tabs[0], Pane::Doc(_)),
                    Act::NewSheet | Act::NewXlsx => o.tabs.len() == 1 && matches!(o.tabs[0], Pane::Sheet(_)),
                    Act::Recent(_) => o.tabs.len() == 1 && !o.home,
                    Act::Entry(_) if folder_entry => {
                        o.tabs.is_empty() && o.home && o.folder.as_deref() == Some(sub.as_path())
                    }
                    Act::Entry(_) => o.tabs.len() == 1 && !o.home,
                    Act::FolderUp => o.tabs.is_empty() && o.home && o.folder.as_deref() == d.parent(),
                    // Native dialogs: not pressed here
                    Act::OpenLocal | Act::OpenFolder => true,
                    Act::ShowHome => o.tabs.is_empty() && o.home && o.home_view == View::Home,
                    Act::ShowTemplates => o.tabs.is_empty() && o.home && o.home_view == View::Templates,
                    Act::ShowRecover => o.tabs.is_empty() && o.home && o.home_view == View::Recover,
                    Act::ShowSettings => o.tabs.is_empty() && o.home && o.home_view == View::Settings && o.app_page.is_some(),
                    Act::ShowAbout => o.tabs.is_empty() && o.home && o.home_view == View::About,
                    Act::Download => o.server_dlg_open && matches!(o.server_job, Some(ServerJob::Download)),
                    // Pressed in its own test (it needs copies)
                    Act::Recover(_) => true,
                    // Pressed in its own test (it needs templates)
                    Act::Template(_) => true,
                    Act::ToggleFiles => o.files_open,
                    Act::SearchFolder => o.search_open,
                };
                assert!(opened, "{act:?} did not do what it says (tabs {}, home {})", o.tabs.len(), o.home);
            });
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// "Recover" of the home page opens a copy in a tab of its own, with no path and unsaved, and
    /// the copy then belongs to that tab.
    #[gpui::test]
    fn a_recovery_copy_opens_from_the_home_page(cx: &mut gpui::TestAppContext) {
        let d = std::env::temp_dir().join(format!("jo-homerec-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (doc, sheet) = (d.join("a.adoc"), d.join("b.xlsx"));
        std::fs::write(&doc, "控えの本文\n").unwrap();
        let any = concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/design/euro-office-japanese/08-kansuji.xlsx");
        std::fs::copy(any, &sheet).unwrap();
        for (copy, table) in [(&doc, false), (&sheet, true)] {
            let office = cx.update(|cx| cx.new(|cx| Office::new(Start::Empty, cx)));
            office.update(cx, |o, cx| {
                o.recover = vec![("/x/元の名前".into(), copy.clone())];
                o.home_act(ui::homepage::Act::Recover(0), cx);
                assert!(!o.home && o.tabs.len() == 1, "no tab was opened");
                assert_eq!(matches!(o.tabs[0], Pane::Sheet(_)), table);
                assert!(o.tabs[0].path(cx).is_none(), "the copy was taken for the original");
                let own = match &o.tabs[0] {
                    Pane::Doc(v) => v.read(cx).own_recover_copies(),
                    Pane::Sheet(v) => v.read(cx).own_recover_copies(),
                };
                assert!(own.contains(copy), "{own:?}");
            });
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The answer of a server that comes after Cancel belongs to a dialog that is gone: it says
    /// nothing in the dialog opened since, and does not open one again.
    #[gpui::test]
    fn a_late_answer_of_a_server_does_not_reach_another_dialog(cx: &mut gpui::TestAppContext) {
        use ui::serverdlg::{Ask, ServerEvent};
        cx.executor().allow_parking();
        // Nobody listens at this address, so the answer is a refusal
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let url = format!("sftp://nobody@127.0.0.1:{port}/x");
        let office = cx.update(|cx| cx.new(|cx| Office::new(Start::Empty, cx)));
        let said = |cx: &mut gpui::TestAppContext| office.update(cx, |o, cx| o.server_dlg.as_ref().unwrap().read(cx).status_line().to_string());
        for cancel in [false, true] {
            office.update(cx, |o, cx| {
                o.server_asked(Ask::Download(None), cx);
                o.server_event(&ServerEvent::List(url.clone()), cx);
                if cancel {
                    o.server_close(cx);
                    o.server_asked(Ask::Get(std::env::temp_dir()), cx);
                }
            });
            let before = said(cx);
            cx.run_until_parked();
            let after = said(cx);
            assert_eq!(before == after, cancel, "cancelled: {cancel}: {before:?} -> {after:?}");
            office.update(cx, |o, cx| {
                o.server_event(&ServerEvent::List(url.clone()), cx);
                o.server_close(cx);
            });
            cx.run_until_parked();
            office.update(cx, |o, _| assert!(!o.server_dlg_open && o.tabs.is_empty()));
        }
    }

    /// The settings of the home page: the rows of the workbooks are there, the rows of one
    /// document are not, and leaving them drops nothing that was open.
    #[gpui::test]
    fn the_settings_of_the_home_page_hold_the_settings_of_the_app(cx: &mut gpui::TestAppContext) {
        let office = cx.update(|cx| cx.new(|cx| Office::new(Start::Empty, cx)));
        office.update(cx, |o, cx| {
            o.home_act(ui::homepage::Act::ShowSettings, cx);
            let w = o.app_page.clone().unwrap();
            let labels = w.update(cx, |w, _| {
                w.set_app_page(calc::xlsx_option_rows());
                w.option_labels()
            });
            for want in ["xlsx_open_made_by", "xlsx_open_dates", "time_zone_when_opening", "language_ribbon_messages"] {
                let t = ui::tr(want);
                assert!(labels.iter().any(|l| l == t), "{want} is missing: {labels:?}");
            }
            for no in ["fm_sec_document", "kinsoku_level"] {
                let t = ui::tr(no);
                assert!(!labels.iter().any(|l| l == t), "{no} is a setting of one document");
            }
            o.home_act(ui::homepage::Act::ShowHome, cx);
            assert!(o.home && o.tabs.is_empty());
        });
    }

    /// The requests of the editors for a server open the dialog for the right job, and a right
    /// click in the folder panel opens the menu (nothing is sent to a server here).
    #[gpui::test]
    fn the_server_requests_of_the_editors_are_taken(cx: &mut gpui::TestAppContext) {
        use ui::serverdlg::Ask;
        let office = cx.update(|cx| cx.new(|cx| Office::new(Start::Empty, cx)));
        let d = std::env::temp_dir().join(format!("jo-srv-ask-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        office.update(cx, |o, cx| o.server_asked(Ask::Download(Some(d.clone())), cx));
        office.read_with(cx, |o, _| assert!(o.server_dlg_open && matches!(o.server_job, Some(ServerJob::Download))));
        office.update(cx, |o, cx| o.server_asked(Ask::Get(d.clone()), cx));
        office.read_with(cx, |o, _| assert!(matches!(&o.server_job, Some(ServerJob::Get(p)) if *p == d)));
        office.update(cx, |o, cx| o.server_close(cx));
        office.read_with(cx, |o, _| assert!(!o.server_dlg_open && o.server_job.is_none()));
        // A right click asks for the menu; a file that came from nowhere then asks for the folder
        let f = d.join("a.adoc");
        std::fs::write(&f, "= a\n").unwrap();
        office.update(cx, |o, cx| o.server_asked(Ask::Menu(f.clone(), gpui::point(gpui::px(10.0), gpui::px(10.0))), cx));
        office.read_with(cx, |o, _| assert!(o.server_menu.is_some()));
        office.update(cx, |o, cx| o.server_asked(Ask::Upload(f.clone()), cx));
        office.read_with(cx, |o, _| assert!(o.server_menu.is_none() && o.server_dlg_open && matches!(&o.server_job, Some(ServerJob::Upload(p)) if *p == f)));
        // Whatever was downloaded is a folder of this computer: its Python is not trusted
        assert!(!pyrun::trust::is_trusted(&d));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The Templates view lists the templates of the folder's `テンプレート` folder (an `.adoc`
    /// and an `.md` among them), and a press on one opens it as a new untitled document of its
    /// own kind: an `.md` template is a Markdown document that saves as `.md`.
    #[gpui::test]
    fn a_template_of_the_home_page_opens_as_a_new_untitled_document(cx: &mut gpui::TestAppContext) {
        use ui::homepage::Act;
        let d = std::env::temp_dir().join(format!("jo-hometpl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("テンプレート")).unwrap();
        std::fs::write(d.join("テンプレート/通知.adoc"), "= 通知\n\n本文です。\n").unwrap();
        std::fs::write(d.join("テンプレート/連絡.md"), "# 連絡\n\n本文です。\n").unwrap();
        std::fs::write(d.join("memo.md"), "# メモ\n").unwrap();
        let office = cx.update(|cx| {
            cx.new(|cx| {
                let mut o = Office::new(Start::Empty, cx);
                o.folder = Some(d.clone());
                o
            })
        });
        let names = office.read_with(cx, |o, _| {
            o.template_tiles().iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect::<Vec<_>>()
        });
        assert!(names.contains(&"通知.adoc".to_string()) && names.contains(&"連絡.md".to_string()), "{names:?}");
        assert!(!names.contains(&"memo.md".to_string()), "{names:?}");
        for (k, name) in names.iter().enumerate() {
            let office = cx.update(|cx| {
                cx.new(|cx| {
                    let mut o = Office::new(Start::Empty, cx);
                    o.folder = Some(d.clone());
                    o
                })
            });
            office.update(cx, |o, cx| o.home_act(Act::Template(k), cx));
            let md = name.ends_with(".md");
            office.read_with(cx, |o, cx| {
                assert!(o.tabs.len() == 1 && !o.home, "{name}");
                let Pane::Doc(w) = &o.tabs[0] else { panic!("{name} is not a document") };
                let w = w.read(cx);
                assert!(w.opened_path().is_none(), "{name} has a path");
                assert_eq!(w.is_new_markdown(), md, "{name}");
            });
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// "Search a folder" of the home page opens the large dialog; the dialog finds a word
    /// inside a file of the folder, and pressing a file name opens the file as a tab.
    #[gpui::test]
    fn the_folder_search_dialog_finds_a_word_in_the_folder_and_opens_the_hit(cx: &mut gpui::TestAppContext) {
        use ui::homepage::Act;
        let d = std::env::temp_dir().join(format!("jo-homefind-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("甲.md"), "# 甲\n\n関係のない本文\n").unwrap();
        std::fs::write(d.join("乙.md"), "# 乙\n\nサーバーの注文書の控えです\n").unwrap();
        let office = cx.update(|cx| {
            cx.new(|cx| {
                let mut o = Office::new(Start::Empty, cx);
                o.folder = Some(d.clone());
                o
            })
        });
        office.update(cx, |o, cx| o.home_act(Act::SearchFolder, cx));
        let dialog = office.read_with(cx, |o, _| {
            assert!(o.search_open);
            o.search.clone().expect("the dialog is made")
        });
        dialog.update(cx, |p, cx| {
            // The default is the fuzzy search: katakana and hiragana are the same
            p.term = typeset::Editor::new("さーばー 注文書");
            p.search(cx);
        });
        cx.run_until_parked();
        dialog.read_with(cx, |p, _| {
            assert_eq!(p.hits.len(), 1, "{}", p.status);
            assert!(p.hits[0].path.ends_with("乙.md"));
        });
        // Pressing the file opens it as a tab and closes the dialog
        dialog.update(cx, |_, cx| {
            cx.emit(ui::foldersearch::SearchEvent::Open(d.join("乙.md"), 0));
        });
        cx.run_until_parked();
        office.read_with(cx, |o, _| assert!(o.tabs.len() == 1 && !o.home && !o.search_open, "the hit did not open"));
        // The dialog closes with its own event
        office.update(cx, |o, cx| o.home_act(Act::SearchFolder, cx));
        dialog.update(cx, |_, cx| cx.emit(ui::foldersearch::SearchEvent::Close));
        cx.run_until_parked();
        office.read_with(cx, |o, _| assert!(!o.search_open));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The dialog finds text inside docx and xlsx files, and the replace in all files writes only
    /// after its plan; the replace is always exact.
    #[gpui::test]
    fn the_folder_search_dialog_reads_documents_and_replaces_exactly(cx: &mut gpui::TestAppContext) {
        let d = std::env::temp_dir().join(format!("jo-dlg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for f in ["カタログ.docx", "見積書.xlsx"] {
            let src = std::path::Path::new("../sample").join(f);
            if src.exists() {
                std::fs::copy(src, d.join(f)).unwrap();
            }
        }
        std::fs::write(d.join("a.txt"), "foo\r\nbar foo\r\nＦＯＯ\n").unwrap();
        let office = cx.update(|cx| cx.new(|cx| Office::new(Start::Empty, cx)));
        office.update(cx, |o, cx| {
            o.folder = Some(d.clone());
            o.open_folder_search(cx);
        });
        let dlg = office.read_with(cx, |o, _| o.search.clone().unwrap());
        // The default is the fuzzy search: the full width FOO is the same word
        dlg.update(cx, |p, cx| {
            p.term = typeset::Editor::new("foo");
            p.search(cx);
        });
        cx.run_until_parked();
        dlg.read_with(cx, |p, _| {
            assert_eq!(p.hits.len(), 1);
            assert_eq!(p.hits[0].hits.len(), 3, "fuzzy finds the full width text too");
        });
        // The exact search does not
        dlg.update(cx, |p, cx| {
            p.mode = ui::search::Match::Exact;
            p.search(cx);
        });
        cx.run_until_parked();
        dlg.read_with(cx, |p, _| assert_eq!(p.hits[0].hits.len(), 2));
        if d.join("カタログ.docx").exists() {
            dlg.update(cx, |p, cx| {
                p.term = typeset::Editor::new("注文書");
                p.mode = ui::search::Match::Fuzzy;
                p.search(cx);
            });
            cx.run_until_parked();
            dlg.read_with(cx, |p, _| {
                assert!(p.hits.iter().any(|h| h.path.ends_with("カタログ.docx")), "{}", p.status)
            });
        }
        if d.join("見積書.xlsx").exists() {
            dlg.update(cx, |p, cx| {
                p.term = typeset::Editor::new("見積");
                p.search(cx);
            });
            cx.run_until_parked();
            dlg.read_with(cx, |p, _| {
                assert!(p.hits.iter().any(|h| h.path.ends_with("見積書.xlsx")), "{}", p.status)
            });
        }
        // Replace: switching it on switches the search to the exact one; the plan writes nothing
        dlg.update(cx, |p, _| {
            p.mode = ui::search::Match::Fuzzy;
            p.toggle_replace();
            assert_eq!(p.mode, ui::search::Match::Exact);
            p.term = typeset::Editor::new("foo");
            p.glob = typeset::Editor::new("*.txt");
            p.repl = typeset::Editor::new("baz");
            p.replace_plan();
            let plan = p.plan.as_ref().expect("no plan");
            assert_eq!((plan.files(), plan.places()), (1, 2));
            assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "foo\r\nbar foo\r\nＦＯＯ\n");
            p.replace_apply();
            assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "baz\r\nbar baz\r\nＦＯＯ\n");
        });
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A file named on the command line opens as the shown tab, not the home page.
    #[gpui::test]
    fn a_file_argument_shows_its_tab(cx: &mut gpui::TestAppContext) {
        let d = std::env::temp_dir().join(format!("jo-home-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("報告書.md");
        std::fs::write(&f, "# 題\n").unwrap();
        let office = cx.update(|cx| cx.new(|cx| Office::new(Start::File(f.clone()), cx)));
        office.read_with(cx, |o, _| assert!(!o.home && o.tabs.len() == 1));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_open_commands_path_is_what_to_open() {
        let line = "{\"cmd\":\"open\",\"path\":\"/tmp/台帳.sheet.adoc\"}";
        assert_eq!(file_to_open(line).as_deref(), Some("/tmp/台帳.sheet.adoc"));
        assert_eq!(file_to_open("{\"cmd\":\"get\",\"a1\":\"A1\"}"), None);
    }

    /// **The name decides the screen** (the contents are not looked at). An
    /// xlsx goes to the spreadsheet screen to be edited, and to the document
    /// screen to be looked at as its pages when `xlsx_view_only` is set
    #[test]
    fn the_name_decides_sheet_or_document() {
        let p = std::path::Path::new;
        for view in [false, true] {
            assert!(table_by_name(p("/tmp/台帳.sheet.adoc"), view));
            assert!(!table_by_name(p("/tmp/報告書.adoc"), view));
            assert!(!table_by_name(p("/tmp/報告書.docx"), view));
            assert!(!table_by_name(p("/tmp/報告書.doc"), view));
            // An ods is edited on the spreadsheet screen (the document screen cannot read it)
            assert!(table_by_name(p("/tmp/台帳.ods"), view));
        }
        for name in ["台帳.xlsx", "台帳.xlsm", "台帳.xls", "台帳.XLSX"] {
            let path = format!("/tmp/{name}");
            assert!(table_by_name(p(&path), false), "{name} is edited by default");
            assert!(!table_by_name(p(&path), true), "{name} is only looked at with xlsx_view_only");
        }
        // A template is always a new workbook to edit
        assert!(table_by_name(p("/tmp/台帳.xltx"), true));
    }

    /// The settings: `xlsx_view_only = "1"` looks only; the old `xlsx_edit = "0"` means the same
    #[test]
    fn xlsx_is_edited_unless_the_setting_says_view_only() {
        assert!(!xlsx_view_only_for(None, None), "edited by default");
        assert!(xlsx_view_only_for(Some("1"), None));
        assert!(xlsx_view_only_for(Some(" 1 "), None));
        assert!(!xlsx_view_only_for(Some("0"), None));
        assert!(xlsx_view_only_for(None, Some("0")), "the old key xlsx_edit = 0 looks only");
        assert!(!xlsx_view_only_for(None, Some("1")), "the old key xlsx_edit = 1 edits");
        assert!(!xlsx_view_only_for(Some("0"), Some("0")), "the new key wins");
    }

    /// **Two documents in two tabs; a macro started from tab 2 edits tab 2 only.** The macro
    /// library sends `doc` (the path in `OFFICEWORK_DOC`) with every request, so the request goes
    /// to that tab while the person is looking at tab 1, and tab 1 stays as it was.
    #[gpui::test]
    fn a_macro_of_the_second_tab_edits_the_second_tab_only(cx: &mut gpui::TestAppContext) {
        let d = std::env::temp_dir().join(format!("jo-route-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("一つ目.md"), d.join("二つ目.md"));
        std::fs::write(&a, "# 一つ目\n\n甲\n").unwrap();
        std::fs::write(&b, "# 二つ目\n\n乙\n").unwrap();
        let office = cx.update(|cx| {
            cx.new(|cx| Office {
                tabs: vec![Pane::Doc(doc_to_make(Some(a.clone()), cx)), Pane::Doc(doc_to_make(Some(b.clone()), cx))],
                at: 0,
                home: false,
                folder: None,
                files_open: false,
                search: None,
                server_dlg: None,
                server_dlg_open: false,
                server_job: None,
                server_plan: None,
                server_turn: 0,
                server_menu: None,
                search_open: false,
            home_view: Default::default(),
            recover: Vec::new(),
            app_page: None,
                recent: Vec::new(),
                listing: (Vec::new(), 0),
                move_focus: false,
                subs: Vec::new(),
            })
        });
        let send = |cx: &mut gpui::TestAppContext, line: String| office.update(cx, |this, cx| this.handle_it(&line, None, cx));
        let esc = |p: &std::path::Path| ops::jesc(&p.to_string_lossy());
        let adoc = |cx: &mut gpui::TestAppContext, p: &std::path::Path| send(cx, format!("{{\"cmd\":\"adoc\",\"doc\":\"{}\"}}", esc(p)));
        let (before_a, before_b) = (adoc(cx, &a), adoc(cx, &b));
        assert!(before_a.contains("甲") && !before_a.contains("乙"), "{before_a}");
        assert!(before_b.contains("乙") && !before_b.contains("甲"), "{before_b}");

        // The macro of tab 2 adds a paragraph while tab 1 is the one shown
        let r = send(cx, format!("{{\"cmd\":\"insert_blocks\",\"at\":2,\"adoc\":\"丙\\n\",\"doc\":\"{}\"}}", esc(&b)));
        assert!(r.contains("\"ok\":true"), "{r}");
        assert!(adoc(cx, &b).contains("丙"), "tab 2 was not edited");
        assert_eq!(adoc(cx, &a), before_a, "tab 1 was changed by a macro of tab 2");
        office.read_with(cx, |o, _| assert_eq!(o.at, 0, "the shown tab moved"));
        // A request with no `doc` goes to the shown tab (tab 1)
        let r = send(cx, "{\"cmd\":\"insert_blocks\",\"at\":2,\"adoc\":\"丁\\n\"}".to_string());
        assert!(r.contains("\"ok\":true"), "{r}");
        assert!(adoc(cx, &a).contains("丁") && !adoc(cx, &b).contains("丁"), "a request with no doc did not go to the shown tab");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A request of a macro socket goes to the tab of its scope, whatever `doc`
    /// says and whichever tab is shown; it can open nothing and it never reaches
    /// a tab that is gone.
    #[gpui::test]
    fn a_scoped_request_reaches_the_tab_of_its_scope_only(cx: &mut gpui::TestAppContext) {
        let d = std::env::temp_dir().join(format!("jo-scope-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("一つ目.md"), d.join("二つ目.md"));
        std::fs::write(&a, "# 一つ目\n\n甲\n").unwrap();
        std::fs::write(&b, "# 二つ目\n\n乙\n").unwrap();
        let office = cx.update(|cx| {
            cx.new(|cx| Office {
                tabs: vec![Pane::Doc(doc_to_make(Some(a.clone()), cx)), Pane::Doc(doc_to_make(Some(b.clone()), cx))],
                at: 0,
                home: false,
                folder: None,
                files_open: false,
                search: None,
                server_dlg: None,
                server_dlg_open: false,
                server_job: None,
                server_plan: None,
                server_turn: 0,
                server_menu: None,
                search_open: false,
            home_view: Default::default(),
            recover: Vec::new(),
            app_page: None,
                recent: Vec::new(),
                listing: (Vec::new(), 0),
                move_focus: false,
                subs: Vec::new(),
            })
        });
        let ids = office.read_with(cx, |o, cx| (o.tabs[0].tab_id(cx), o.tabs[1].tab_id(cx)));
        assert_ne!(ids.0, ids.1);
        let scope = |tab: u64| ops::Scope { tab, folder: None };
        let send = |cx: &mut gpui::TestAppContext, sc: &ops::Scope, line: String| {
            office.update(cx, |this, cx| this.handle_it(&line, Some(sc), cx))
        };
        let esc = |p: &std::path::Path| ops::jesc(&p.to_string_lossy());
        // The scope names tab 2 while tab 1 is shown, and `doc` names tab 1: tab 2 is edited
        let line = format!("{{\"cmd\":\"insert_blocks\",\"at\":2,\"adoc\":\"丙\\n\",\"doc\":\"{}\"}}", esc(&a));
        let r = send(cx, &scope(ids.1), line);
        assert!(r.contains("\"ok\":true"), "{r}");
        let adoc = |cx: &mut gpui::TestAppContext, p: &std::path::Path| {
            office.update(cx, |this, cx| this.handle_it(&format!("{{\"cmd\":\"adoc\",\"doc\":\"{}\"}}", esc(p)), None, cx))
        };
        assert!(adoc(cx, &b).contains("丙"), "tab 2 was not edited");
        assert!(!adoc(cx, &a).contains("丙"), "tab 1 was edited");
        office.read_with(cx, |o, _| assert_eq!(o.at, 0, "the shown tab moved"));
        // ping reports the kind of the macro's own tab
        let r = send(cx, &scope(ids.1), "{\"cmd\":\"ping\"}".into());
        assert!(r.contains("\"showing\":\"doc\""), "{r}");
        // open is refused and opens no tab
        let line = format!("{{\"cmd\":\"open\",\"path\":\"{}\"}}", esc(&d.join("三つ目.md")));
        let r = send(cx, &scope(ids.0), line);
        assert!(r.contains("not available to a macro"), "{r}");
        office.read_with(cx, |o, _| assert_eq!(o.tabs.len(), 2));
        // A scope whose tab is gone gets the error
        let r = send(cx, &scope(u64::MAX), "{\"cmd\":\"text\"}".into());
        assert!(r.contains("is closed"), "{r}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

//! writer のリボンのボタンと右クリックの受け口(main.rs から純移動 2026-08-08。
//! 部屋割りの5歩目)。run_cmd が1,095行の最大の塊だった。**純移動**

use crate::*;


/// 共通の命令(`ui::appcmd`)が触る面。**欄はここから増やさない** —
/// 命令を1つ移すたびに、あちらの trait と一緒に1つずつ増やす
/// ファイルのページの共通の腕が触る面(統合の段8 の3)。
impl ui::filemenu::FileScreen for Writer {
    fn tab_to_prev(&mut self) {
        self.tab = self.prev_tab;
    }
    fn set_file_view(&mut self, v: u8) {
        // A field of the page left (the Info page) stops taking the keys
        self.file_field = None;
        self.file_view = v;
    }
    fn opened(&self) -> Option<std::path::PathBuf> {
        self.path.clone()
    }
    fn ask_folder_search(&mut self) {
        self.folder_search_request = true;
    }
    fn ask_server(&mut self, ask: ui::serverdlg::Ask) {
        self.server_ask = Some(ask);
    }
    fn unsaved(&self) -> bool {
        self.dirty
    }
    fn new_file(&mut self) -> bool {
        self.new_doc()
    }
    /// **フォルダを開き直す。** 綴りはフォルダなので、仕事を替えるとは
    /// フォルダを替えることです(手引き `docs/ja/commands/ファイル/フォルダーを開く.adoc`)
    fn folder_dialog_now(&mut self, cx: &mut Context<Self>) {
        let start = self
            .path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .or_else(|| ui::settings::get("folder").map(std::path::PathBuf::from));
        let ask = cx.background_executor().spawn(async move {
            let mut d =
                rfd::FileDialog::new().set_title(ui::t!("choose_folder_open"));
            if let Some(s) = start.filter(|d| d.is_dir()) {
                d = d.set_directory(s);
            }
            d.pick_folder()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = r {
                    this.show_folder(d);
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn open_dialog_now(&mut self, cx: &mut Context<Self>) {
        self.open_dialog(cx);
    }
    fn save_now(&mut self, cx: &mut Context<Self>) {
        self.save(false, cx);
    }
    fn save_as_now(&mut self, cx: &mut Context<Self>) {
        self.save_as(cx);
    }
    fn quit_now(&mut self, cx: &mut Context<Self>) {
        self.request_quit(cx);
    }
    fn goto_tab_named(&mut self, name: &str) {
        if let Some(i) = ribbon::skeleton().iter().position(|t| t.name == name) {
            self.prev_tab = i;
            self.tab = i;
        }
    }
}

impl ui::appcmd::Screen for Writer {
    fn zoom_mut(&mut self) -> &mut f32 {
        &mut self.zoom
    }
    /// The document editor walks through its own list (50 to 500 %)
    fn zoom_step(&self, percent: u32, up: bool) -> u32 {
        ui::zoom::step(percent, up)
    }
    fn dark_mut(&mut self) -> &mut bool {
        &mut self.dark
    }
    fn ui_scale_mut(&mut self) -> &mut f32 {
        &mut self.ui_scale
    }
    fn say(&mut self, msg: String) {
        self.status = msg.into();
    }
}

impl Writer {
    /// **一覧が開くボタン。** リボンは ▾ を添える。押すと候補の一覧
    /// (パネル)が出て、選んで終わる。腕の目印: `open_list` を立てる物だけ
    /// Home-tab buttons that are split buttons as Euro-Office's: the icon acts and the arrow
    /// opens the list `sp-<id>`.
    pub(crate) const SPLIT_IDS: &'static [&'static str] = &[
        "markers", "numbering", "multilevels", "paracolor", "borders", "fontcolor", "highlight", "hidenchars",
    ];

    pub(crate) const MENU_IDS: &'static [&'static str] = &[
        "fontname", "fontsize", "parastyle", "inssymbol", "insshape", "pagebreak",
        "pagemargins", "pageorient", "pagesize", "columns", "hyphenation", "hf-menu",
        "instable", "insimage", "pagenum", "add-text", "toc", "changecase", "linespace",
        "review-accept", "review-reject", "review-view",
    ];

    /// **小窓が開くボタン。** リボンは … を添える(メニュー項目末尾の
    /// 「…」=「続きの画面がある」の古い約束)。押すと入力のパネルが開き、
    /// 続きの操作が要る。この旗の総和が [`Self::dialog_open`] —
    /// 印と「小窓中はリボン無効」が同じ一覧を見る(ずれると嘘になる)。
    /// 常駐パネルの表示切替(nav / show-left / show-right / edit-header / replace)は
    /// 「すぐ効く」— 無印で、ここにも入れない
    pub(crate) const DIALOG_IDS: &'static [&'static str] = &[
        "watermark", "bookmarks", "co-addcomment", "co-history",
        "co-chat", "form-combo",
        "form-dropdown", "form-name", "ruby",
        "insequation",
    ];

    /// **小窓(… の側)が開いているか。** [`Self::DIALOG_IDS`] の腕が立てる
    /// 旗の総和 — 印と1対1で揃える。真の間はリボン全体(タブの切替も)を
    /// 無効にする。閉じる道は今のまま(Esc・小窓の中のボタン)。
    /// hf_edit(ヘッダー/フッター)はモード切替なので入れない
    pub(crate) fn dialog_open(&self) -> bool {
        self.macro_dlg.is_some()
            || self.wm_edit
            || self.bm_open
            || self.cmt_edit
            || self.hist_open
            || self.pw_open
            || self.sd_open
            || self.rb_open
            || self.eq_open
            || self.chat_open
    }

    /// Something other than the document has the keyboard or waits for an answer: a dialog,
    /// a prompt, a panel, a list, a menu or a mode. Tab, Shift+Tab and typed letters belong to
    /// it and never reach the paragraph behind it.
    pub(crate) fn keys_belong_elsewhere(&self) -> bool {
        self.in_panel()
            || self.dialog_open()
            || self.menu_at.is_some()
            || self.open_list.is_some()
            || self.gallery_open
            || self.more_open
            || self.zoom_menu_open
            || self.wc_open
            || self.rp_combo.is_some()
            || self.quit_ask
            || self.xr_open
            || self.lk_open
            || self.fm_open
            || self.url_open
            || self.tbl_open
            || self.fl_job.is_some()
            || self.style_new.is_some()
            || self.tab == 0
            || self.painter.is_some()
            || self.shape_draw.is_some()
            || self.tool.is_some()
            || self.sym.is_some()
            || self.hf_edit.is_some()
    }

    /// The same, without the modes (pen, format painter, drawing a shape), in which what is typed
    /// goes back to the text
    pub(crate) fn overlay_open(&self) -> bool {
        self.keys_belong_elsewhere()
            && self.tool.is_none()
            && self.painter.is_none()
            && self.shape_draw.is_none()
    }

    /// The boxes of the open dialog that can be typed in, in the order Tab visits them
    fn dlg_field_order(&self) -> Vec<&'static str> {
        use crate::dialogs::DlgKind as K;
        let Some(d) = self.dlg.as_ref() else { return Vec::new() };
        match (d.kind, d.tab) {
            (K::Hyperlink, _) => {
                if d.n.get("d-hlk").is_some_and(|v| *v > 0.5) {
                    vec!["s-disp", "s-tip"]
                } else {
                    vec!["s-url", "s-disp", "s-tip"]
                }
            }
            (K::ParaAdv, 0) => vec!["d-il", "d-ir", "d-isp", "d-sb", "d-sa", "d-ls"],
            (K::ParaAdv, 1) => vec!["d-cs"],
            (K::ParaAdv, _) => vec!["d-tabpos"],
            (K::TableAdv, 0) => vec![
                if self.dn("d-usepct") > 0.5 { "d-pct" } else { "d-w" },
                "d-mt", "d-ml", "d-mb", "d-mr",
            ],
            (K::TableAdv, 1) => vec!["d-tbind"],
            (K::TableAdv, _) => vec!["s-alttitle", "s-altdesc"],
            (K::ImageAdv, _) => vec!["d-w", "d-h"],
            (K::PageSize, _) => vec!["d-pw", "d-ph"],
            (K::PageMargins, _) => vec!["d-gt", "d-gb", "d-gl", "d-gr"],
            (K::SplitCells, _) => vec!["d-sc", "d-sr"],
            (K::NewFormat, _) => vec!["s-fname"],
            (K::SaveTemplate, _) => vec!["s-tname"],
            (K::Colour, _) => Vec::new(),
        }
    }

    /// Tab or Shift+Tab while something other than the document has the keys. A dialog goes to
    /// its next (previous) box; everything else keeps the key to itself. Returns true when the
    /// key was taken.
    pub(crate) fn tab_for_the_front(&mut self, forward: bool) -> bool {
        if self.dlg.is_some() {
            let order = self.dlg_field_order();
            if !order.is_empty() {
                let at = self.rp_field.and_then(|f| order.iter().position(|o| *o == f));
                let to = match at {
                    Some(i) if forward => (i + 1) % order.len(),
                    Some(i) => (i + order.len() - 1) % order.len(),
                    None if forward => 0,
                    None => order.len() - 1,
                };
                self.rp_begin(order[to]);
            }
            return true;
        }
        if self.find_typing() {
            // The search box and the replace box
            self.find_field = 1 - self.find_field.min(1);
            return true;
        }
        self.keys_belong_elsewhere()
    }

    /// 開いている一覧(▾ の側)を畳む。**他のボタンやタブを押したら閉じ、
    /// 押した操作はそのまま効く**約束(発注者 2026-08-14)
    pub(crate) fn close_menus(&mut self) {
        self.wc_open = false;
        self.open_list = None;
    }

    /// リボンのボタンから命令を出す。**小窓中は何も通さない** — 描画の
    /// 縛り(灰色・無反応)と二重の錠。閉じる道(Esc・小窓の中のボタン・
    /// 鍵盤の割り当て)は run_cmd 直呼びなので今のまま通る
    pub(crate) fn run_from_ribbon(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if self.dialog_open() {
            return;
        }
        // A ribbon command takes the keyboard from the search box (the panel stays open)
        self.find_focus = false;
        // Buttons with a menu in Euro-Office open it; the entries run the command itself
        if matches!(id, "instable" | "insimage" | "pagenum" | "add-text") {
            let opens = self.open_list != Some(id);
            self.open_list = opens.then_some(id);
            self.pick_sel = 0;
            return;
        }
        self.run_cmd(id, cx);
    }

    /// **一覧の仕事を始める。** 名前を打つ欄を出します(2026-08-26)。
    pub(crate) fn fl_start(&mut self, job: crate::FlJob) {
        use crate::FlJob as J;
        let (preamble, guide) = match &job {
            J::NewFolder => (String::new(), ui::t!("type_name_new_folder").to_string()),
            J::NewDoc => (String::new(), ui::t!("type_name_new_document").to_string()),
            J::Rename(p) => (
                p.file_name().unwrap_or_default().to_string_lossy().to_string(),
                ui::t!("type_new_name_press").to_string(),
            ),
            J::Delete(p) => (
                String::new(),
                ui::tf!("delete_enter_delete_esc",
                        p.file_name().unwrap_or_default().to_string_lossy().to_string())
                    .to_string(),
            ),
            // 脚注の欄は footnote_at_cursor が開く(ここは通らない)
            J::Footnote(_) => (String::new(), ui::t!("footnote_type_note_press_enter").to_string()),
        };
        self.fl_ed = Editor::new(&preamble);
        self.fl_job = Some(job);
        self.status = guide.into();
    }

    /// **一覧の仕事を実行する。** 断られたら欄を開いたままにします。
    ///
    /// *ごみ箱には入りません。* 消す前に一度確かめる形にしてあります
    /// (`Delete` は Enter が確かめの返事です)。
    pub(crate) fn fl_commit(&mut self, cx: &mut Context<Self>) {
        use crate::FlJob as J;
        let Some(job) = self.fl_job.clone() else { return };
        let name = self.fl_ed.text().to_string();
        let now = self.folder();
        let result: Result<String, String> = match &job {
            J::NewFolder => match now {
                Some(d) => ui::folder::make_folder(&d, &name)
                    .map(|p| ui::tf!("created",
                        p.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string()),
                None => Err(ui::t!("no_folder_open").to_string()),
            },
            J::NewDoc => match now {
                Some(d) => {
                    // **拡張子は付けます。** 付け忘れた物が「文字だけの
                    // ファイル」になって開けないのを防ぎます
                    let n = if name.trim().ends_with(".adoc") {
                        name.trim().to_string()
                    } else {
                        format!("{}.adoc", name.trim())
                    };
                    let title = name.trim().trim_end_matches(".adoc");
                    ui::folder::make_file(&d, &n, &format!("= {title}
"))
                        .map(|p| ui::tf!("created",
                            p.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string())
                }
                None => Err(ui::t!("no_folder_open").to_string()),
            },
            J::Rename(from) => ui::folder::rename_to(from, &name).map(|to| {
                // **いま開いている物なら、道も付け替えます**
                if self.path.as_deref() == Some(from.as_path()) {
                    self.path = Some(to.clone());
                }
                ui::tf!("renamed",
                    to.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string()
            }),
            J::Footnote(id) => {
                let id = id.clone();
                self.fl_job = None;
                let told = self.footnote_write(&id, name.trim());
                self.status = told.into();
                cx.notify();
                return;
            }
            J::Delete(path) => {
                // **開いたままの物は消しません。** 消してから保存すると
                // 元に戻るので、消えたのか残ったのか分からなくなります
                if self.path.as_deref() == Some(path.as_path()) {
                    Err(ui::t!("cant_delete_file_open").to_string())
                } else {
                    ui::folder::remove_at(path).map(|_| {
                        ui::tf!("deleted",
                            path.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string()
                    })
                }
            }
        };
        match result {
            Ok(told) => {
                self.fl_job = None;
                self.status = told.into();
            }
            // **断られたら開いたまま。** 打ち直せるようにします
            Err(e) => self.status = e.into(),
        }
        cx.notify();
    }

    /// **打った数で表を挿す。**(2026-08-25)
    ///
    /// 受けるのは `行数,列数` です。`3x4` や `3 4` も同じに読みます —
    /// 打ち方で断らないためです。数が読めなければ、そう言って開いたままに
    /// します(黙って 3×3 を入れると、打ち間違いに気づけません)。
    pub(crate) fn tbl_commit(&mut self, cx: &mut Context<Self>) {
        let text = self.tbl_ed.text().to_string();
        let numbers: Vec<usize> = text
            .split(|c: char| !c.is_ascii_digit())
            .filter(|x| !x.is_empty())
            .filter_map(|x| x.parse().ok())
            .collect();
        let (line, row_box) = match numbers.as_slice() {
            [r, c] if *r >= 1 && *c >= 1 => (*r, *c),
            _ => {
                self.status =
                    ui::t!("type_rows_columns_e").into();
                return;
            }
        };
        // **上限を置きます。** 打ち間違いで 999,999 と入れると、
        // 組むのに何分も掛かって固まったように見えます
        if line > 200 || row_box > 50 {
            self.status = ui::t!("too_large_up_200").into();
            return;
        }
        self.tbl_open = false;
        self.table_size = (line, row_box);
        self.run_cmd("instable-go", cx);
    }

    pub fn run_cmd(&mut self, id: &str, cx: &mut Context<Self>) {
        // 一覧(▾)は**他を押したら閉じ、押した操作はそのまま効く**
        // (発注者 2026-08-14)。自分のボタンだけは畳まない — トグル
        // (もう一度押すと閉じる)の動きを壊さないため
        // 自分のボタンだけは畳まない — トグル(もう一度押すと閉じる)の
        // 動きを壊さないため。**旗が1つなので、この判断も1行です**
        if self.open_list != Some(id) {
            self.open_list = None;
        }
        // **打つ欄も、他のボタンを押したら閉じます**(2026-08-25)。
        // 開いたままだと `editor()` が本文でなく欄を返すので、次に押した
        // ボタンが*欄の字*を編集します(試験で「blankpage が戻らない」と
        // して出ました。画面でも同じことが起きます)
        if self.tbl_open && id != "instable-go" {
            self.tbl_open = false;
        }
        // 脚注の欄も同じ。開いたままだと `in_panel()` が真で、
        // 次に押したボタンの控え(Ctrl+Z の1手)が取れません
        if matches!(self.fl_job, Some(FlJob::Footnote(_))) && id != "footnote" {
            self.fl_job = None;
        }
        // **ネイティブ文書では見た目を直に変えさせない**(2026-08-16)。
        // 名前を付けてスタイルにする道へ寄せる — Word の失敗
        // (直接書式が同じくらい簡単なら誰もスタイルを使わない)を
        // 設計で塞ぐ要。互換(docx)は今までどおり
        if self.look_guard(id, cx) {
            return;
        }
        // **一手 = 控え1枚。** 中で打鍵や段落の変更を呼ぶ命令があるので、
        // ここで旗を落とし、最初の1枚だけを通す
        self.acted = false;
        // The page pictures and the PDF are made from the last layout: a
        // command that moves shapes or changes the page colour or the
        // watermark without laying out again would leave them behind
        let dress = (self.doc.shapes.clone(), self.doc.page_color.clone(), self.doc.watermark.clone());
        self.run_cmd_inner(id, cx);
        self.acted = false;
        // A ribbon shown for the moment goes again once the command is done, unless it opened a
        // list or a dialog that belongs to it
        if self.tb_peek && id != "show-toolbar" && self.open_list.is_none() && !self.dialog_open() {
            self.tb_peek = false;
        }
        if self.page_src.is_some()
            && (self.doc.shapes != dress.0 || self.doc.page_color != dress.1 || self.doc.watermark != dress.2)
        {
            self.lay();
        }
    }
    /// What works on a docx shown only: looking at it, finding in it,
    /// copying from it and writing its PDF
    pub(crate) const VIEW_OK: &'static [&'static str] = &[
        "open", "pdf", "replace", "selectall", "copy", "wordcount", "spell", "zoom", "sp-zoom", "zoom-in",
        "zoom-out", "zoom100", "fit-page", "fit-width", "multipage", "printview", "darkmode",
        "ui-bigger", "ui-smaller", "show-toolbar", "show-statusbar", "show-left", "show-right",
        "nav", "terminal", "ruler", "hidenchars", "line-numbers", "co-showcomment",
        "review-view", "review-prev", "review-next", "macros",
    ];

    /// What works on a document that is protected against editing: what works on a document that
    /// is shown only (looking, zooming, the view settings), and saving, the protection itself
    /// and what only talks about the document
    pub(crate) fn readonly_ok(id: &str) -> bool {
        const MORE: &[&str] = &["save", "prot-doc", "coauth-mode", "co-history", "co-chat", "prot-sign"];
        Self::VIEW_OK.contains(&id) || MORE.contains(&id)
    }

    /// Whether the protection of the document refuses the button: the ribbon shows it grey and
    /// pressing it only says why. Protection for comments takes the comment buttons, for forms
    /// the buttons that fill a form (the same button switches and turns); tracked changes take
    /// everything (only stopping the recording is refused, by its own command)
    pub(crate) fn protection_refuses(&self, id: &str) -> bool {
        const COMMENTS_OK: &[&str] = &["co-addcomment", "comment", "co-delcomment"];
        const FORMS_OK: &[&str] =
            &["form-checkbox", "form-radio", "form-combo", "form-dropdown", "undo", "redo"];
        match self.prot_mode() {
            None | Some("trackedChanges") => false,
            Some("comments") => !Self::readonly_ok(id) && !COMMENTS_OK.contains(&id),
            Some("forms") => !Self::readonly_ok(id) && !FORMS_OK.contains(&id),
            Some(_) => !Self::readonly_ok(id),
        }
    }

    fn run_cmd_inner(&mut self, id: &str, cx: &mut Context<Self>) {
        // A macro the user put on the ribbon (an `officework.ribbon` entry of the
        // binder; its button stands in the Plugins tab). It runs as a macro of the
        // dialog does, attached to this document: also where the document is only
        // shown or protected, since what it writes there is refused one edit at a time
        if let Some(name) = id.strip_prefix(face::ribbon::USER_PREFIX) {
            let name = name.to_string();
            self.run_macro_named(pyrun::entry::RIBBON, &name, cx);
            return;
        }
        // A docx shown only: nothing that changes it, and its protection
        // cannot be lifted from the ribbon
        if self.view_only && !Self::VIEW_OK.contains(&id) {
            self.status = self.protection_message().into();
            return;
        }
        // 読み取り専用の保護。文書を変えるボタンはここで断る(見る・出す・
        // 保存・検索の類いは通す)。解除はいつでも「保護」のボタン1手
        let blocked = self.protection_refuses(id);
        if blocked {
            self.status = self.protection_message().into();
            return;
        }
        // In a table that is read from a file only what looks at the document is run, as
        // under the protection against editing
        if self.in_external_table() && !Self::readonly_ok(id) {
            self.refuse_external_table();
            return;
        }
        // The text of an .adoc takes only what works on text: a table, a
        // picture or a look put on it would be lost on saving (src/code.rs).
        // Keys such as Ctrl+B come here as well as the buttons
        if self.code.is_some() && !crate::code::CODE_OK.contains(&id) {
            self.status = ui::t!("code_view_not_here").into();
            return;
        }
        // A Markdown document takes what Markdown can write: the buttons and keys of the others
        // say why and do nothing (src/mdpanel.rs)
        if id.starts_with("mdp-") {
            self.md_press(id, cx);
            return;
        }
        if self.md_refuses(id) {
            self.status = self.not_here_text().into();
            return;
        }
        // **共通の命令は1本の捌き手へ**(2026-08-19)。同じ id の腕を
        // ここに残すと死ぬので、移したら消す
        if ui::appcmd::run(self, id) {
            return;
        }
        match id {
            "open" => self.open_dialog(cx),
            "save" => self.save(false, cx),
            // The same path as Ctrl+Z / Ctrl+Y: the document snapshots, not the
            // editor's own text history (which knows nothing of fields,
            // tables or pictures)
            "undo" => self.undo_step(),
            "redo" => self.redo_step(),
            "selectall" => self.select_all_doc(),
            "spell" => self.run_proof(),
            // 文字書式 — 押すたびに入切する(Word と同じ挙動)。
            // **先にカーソル位置の書式で入か切かを決めて、選択全体に写す** —
            // 混ざった選択で run ごとに反転させない(Word の作法)
            "bold" => {
                let on = !self.fmt_now().bold;
                self.toggle(move |f| f.bold = on);
            }
            "italic" => {
                let on = !self.fmt_now().italic;
                self.toggle(move |f| f.italic = on);
            }
            "underline" => {
                let on = !self.fmt_now().underline;
                self.toggle(move |f| f.underline = on);
            }
            "strikeout" => {
                let on = !self.fmt_now().strike;
                self.toggle(move |f| f.strike = on);
            }
            // 上付きと下付きは同時には成らない
            "superscript" => {
                let on = !self.fmt_now().superscript;
                self.toggle(move |f| {
                    f.superscript = on;
                    if on { f.subscript = false }
                });
            }
            "subscript" => {
                let on = !self.fmt_now().subscript;
                self.toggle(move |f| {
                    f.subscript = on;
                    if on { f.superscript = false }
                });
            }
            // 蛍光ペン。黄 → 緑 → 解除(色を選ぶ小窓はまだ無い)
            // Euro-Office's button is a toggle: pressed it paints with the last colour chosen (the
            // selection now, and the selections made next), pressed again it stops
            "highlight" => {
                if self.pen.is_some() {
                    self.pen = None;
                } else {
                    let colour = self.last_colour_of("sp-highlight");
                    self.choose_split_list("sp-highlight", &colour);
                }
            }
            "paracolor" => {
                let colour = self.last_colour_of("sp-paracolor");
                self.choose_split_list("sp-paracolor", &colour);
            }
            // Clear Formatting: Euro-Office's rules (see `clear_formatting`)
            "clearstyle" => self.clear_formatting(),
            "copystyle" => self.painter_toggle(),
            // 段落の揃え
            "align-left" => self.set_align(Align::Left),
            // A second press of centre, right or justified goes back to left, as in Euro-Office
            "align-center" | "align-right" | "align-just" => {
                let (a, again) = match id {
                    "align-center" => (Align::Center, self.look_pressed("align-center")),
                    "align-right" => (Align::Right, self.look_pressed("align-right")),
                    _ => (Align::Justify, self.look_pressed("align-just")),
                };
                self.set_align(if again { Align::Left } else { a });
            }
            // 均等割付(日本語一級)。最後の行も行長いっぱいに字間を配る
            "align-dist" => self.set_align(Align::Distribute),
            // 縦書き(K4)。sectPr の textDirection=tbRl と往復。
            // 初版の約束: 表・段組みは縦にならず、ASCII は1字ずつ縦に積む
            "direction" => {
                self.flush_target();
                self.checkpoint(false);
                self.doc.vertical = !self.doc.vertical;
                self.dirty = true;
                self.relayout();
                self.status = if self.doc.vertical {
                    let caveat = if self.doc.tables().next().is_some() {
                        ui::t!("tables_not_turn_vertical")
                    } else {
                        ""
                    };
                    ui::tf!("vertical_writing_columns_run", caveat)
                        .into()
                } else {
                    ui::t!("back_horizontal_writing").into()
                };
            }
            // ルビ(日本語一級)。選んだ字の上に半分の大きさで読みを振る
            "ruby" => {
                self.switch_target(Target::Body);
                let sel = self.ed.selection();
                if sel.is_empty() {
                    self.status = ui::t!("select_text_set_ruby").into();
                    return;
                }
                self.rb_range = sel.clone();
                let mut cur = self.doc.char_format_at(sel.clone()).ruby.unwrap_or_default();
                // No reading yet: the Mozc dictionary gives the first guess (hiragana). A document
                // does not keep the kana typed through the IME, as Word does not, so there is
                // no typed reading to offer here. A guess with a kanji it cannot read is not made
                if cur.is_empty() {
                    if let (Some(y), Some(t)) = (lang::ja::yomi::global(), self.ed.text().get(sel.clone())) {
                        let parts = y.parts(t);
                        if !parts.is_empty() && parts.iter().all(|p| p.known) {
                            let r: String = parts.iter().map(|p| p.reading.as_str()).collect();
                            if r != t {
                                cur = r;
                            }
                        }
                    }
                }
                self.rb_ed = Editor::new(&cur);
                self.find_open = false;
                self.hf_edit = None;
                self.cmt_edit = false;
                self.rb_open = true;
                self.status =
                    ui::t!("ruby_type_reading_press").into();
            }
            // 脚注。選んでいなければ、**カーソルの所に印を入れて、注の文を
            // 打つ欄を開く**(Word の作法)。字を選んでいれば、その字を
            // 注へ移して跡に印を置く
            "footnote" => {
                self.switch_target(Target::Body);
                let sel = self.ed.selection();
                if sel.is_empty() {
                    self.footnote_at_cursor();
                    return;
                }
                let at = sel.start;
                self.checkpoint(false);
                match self.doc.make_footnote(sel, false) {
                    Some(_) => {
                        // 字が注へ移ったので、編集中の平文を取り直す
                        self.ed = Editor::new(&self.doc.body_text());
                        let len = self.ed.text().len();
                        self.ed.move_to(at.min(len), false);
                        self.relayout();
                        self.dirty = true;
                        self.status = ui::t!("moved_selected_text_into").into();
                    }
                    None => {
                        self.status =
                            ui::t!("cannot_make_footnote_selection").into();
                    }
                }
            }
            // 文字の大きさの +/−。**一覧と同じ並びを1段ずつ辿る**(±1pt では
            // ない — calc と同じ ui::combo の判断。半端は隣の一覧値へ寄り、端で
            // 止まる)。並びには文書の標準(テンプレートの大きさ。既定 10.5)を
            // 差し込む — 一覧で選べる値には +/− も止まる
            "incfont" => {
                let std = self.base_pt();
                self.size(move |s| ui::combo::step_size_with(Some(std), s, true))
            }
            "decfont" => {
                let std = self.base_pt();
                self.size(move |s| ui::combo::step_size_with(Some(std), s, false))
            }
            // 印刷・PDF。**組み直さない** — 画面と同じ紙面をそのまま写す
            "pdf" => self.save_pdf(cx),
            // 文字色。押すたびに 赤 → 青 → 黒(解除)と回す。
            // 色を選ぶ小窓はまだ無いので、**無い機能を有るように見せず**
            // 使える範囲で回す形にしてある
            // 箇条書き・段落番号。押すたびに入切する
            "markers" => self.list_button(ListKind::Bullet),
            // The multilevel list button is a drop-down only (Euro-Office): it opens the gallery
            // of the arrow. The level of an item is moved by Tab and Shift+Tab
            "multilevels" => {
                let opens = self.open_list != Some("sp-multilevels");
                self.open_list = opens.then_some("sp-multilevels");
                self.pick_sel = 0;
            }
            "numbering" => self.list_button(ListKind::Number),
            // インデント。0〜20段に留める
            "incoffset" => self.indent_button(true),
            "decoffset" => self.indent_button(false),
            // 行間。1.0 → 1.5 → 2.0 → 1.0 と回す(小窓がまだ無いので)
            // この段落の前で改ページ(押すたびに入切)
            // 区切り。一覧から ページ / 節(次のページから) / 節(続き) を選ぶ
            // (2026-09-02。前はページ区切りの入切だけだった)。Ctrl+Enter は
            // 一覧を出さずに `insert_break("page")` を直に呼ぶ
            // The list of a split button's arrow
            "sp-markers" | "sp-numbering" | "sp-multilevels" | "sp-linespace" | "sp-fontcolor" | "sp-highlight"
            | "sp-paracolor" | "sp-borders" | "sp-zoom" | "sp-hidenchars" => {
                let k: &'static str = match id {
                    "sp-markers" => "sp-markers",
                    "sp-numbering" => "sp-numbering",
                    "sp-multilevels" => "sp-multilevels",
                    "sp-linespace" => "sp-linespace",
                    "sp-fontcolor" => "sp-fontcolor",
                    "sp-highlight" => "sp-highlight",
                    "sp-paracolor" => "sp-paracolor",
                    "sp-zoom" => "sp-zoom",
                    "sp-hidenchars" => "sp-hidenchars",
                    _ => "sp-borders",
                };
                let opens = self.open_list != Some(k);
                self.open_list = opens.then_some(k);
                self.pick_sel = 0;
            }
            "pagebreak" => {
                let opens = self.open_list != Some("pagebreak");
                self.open_list = opens.then_some("pagebreak");
                self.pick_sel = 0;
            }
            // Euro-Office's Header & Footer drop-down: edit or remove the header or the footer
            "hf-menu" => {
                let opens = self.open_list != Some("hf-menu");
                self.open_list = opens.then_some("hf-menu");
                self.pick_sel = 0;
            }
            // The border around a paragraph, on and off the way Euro-Office's button does it: when
            // the four sides are drawn already, they are taken off; otherwise the four sides get a
            // 0.5pt line. `border` is what the layout and the writers draw (an odt has no other
            // form); `boxed` is the switch the screen reads. The paragraph then states its border,
            // so that its style's does not come back
            "borders" => self.border_para(|p| {
                let b = p.border;
                let on = (b.top && b.bottom && b.left && b.right) || (p.boxed && !b.aru());
                if on {
                    p.border = Default::default();
                    p.boxed = false;
                } else {
                    p.border = typeset::ParaBorder { w_pt: 0.5, space_pt: 0.0, ..typeset::ParaBorder::kakomi() };
                    p.boxed = true;
                }
                p.border_itta = true;
            }),
            // **表の中のセルの操作**(リボンは1つ。表の画面のボタンが、文章の表の
            // 中では同じ意味で効く。2026-09-04)。表の外では的が無いので灰色
            "top" | "middle" | "bottom" if self.cursor_table().is_some() => {
                let v = match id {
                    "top" => book::VAlign::Top,
                    "middle" => book::VAlign::Middle,
                    _ => book::VAlign::Bottom,
                };
                self.cell(move |c| c.valign = v);
            }
            // セルの塗り。表の外では段落の背景色と同じ回し方
            "fillparag" if self.cursor_table().is_some() => self.cell(|c| {
                c.shade = match c.shade.as_deref() {
                    None => Some("FFF2CC".into()),
                    Some("FFF2CC") => Some("DEEAF6".into()),
                    _ => None,
                }
            }),
            "fillparag" => self.run_cmd("paracolor", cx),
            // ドロップキャップ(頭の1字を大きく。押すたびに入切)
            "dropcap" => {
                self.para(|p| p.dropcap = !p.dropcap);
                self.status =
                    ui::t!("drop_cap_toggled_becomes").into();
            }
            // Image insert: the picture goes below the paragraph (the file
            // dialog runs on a separate thread). Shapes and charts follow
            // the same path: Python (matplotlib) draws them and they are
            // pasted as images. Equations take LaTeX and are typeset by the
            // engine (typst + mitex), not by Python.
            // 打った原文は絵と一緒に持ち越すので、開き直しても直せる
            // **図形の並べ替え・整列・束ね・結合**(2026-08-30)。
            // 文書の図形はページに貼り付くので、重なり順は `doc.shapes` の
            // 並びです(後に描いた方が前)
            "img-movefrwd" | "img-movebkwd" => {
                let Some(i) = self.shape_sel else {
                    self.status = ui::tf!("select_more_shapes_first", 1).into();
                    return;
                };
                let n = self.doc.shapes.len();
                if n <= i {
                    return;
                }
                let j = if id == "img-movefrwd" {
                    (i + 1).min(n - 1)
                } else {
                    i.saturating_sub(1)
                };
                if j != i {
                    self.checkpoint_always();
                    self.doc.shapes.swap(i, j);
                    self.shape_swapped(i, j);
                    self.shape_sel = Some(j);
                    self.dirty = true;
                }
                self.status = if id == "img-movefrwd" {
                    ui::t!("moved_forward").into()
                } else {
                    ui::t!("moved_backward").into()
                };
            }
            "img-group" => self.shape_group(),
            // Merge shapes. The core is the same `book::combine` as on the
            // spreadsheet side.
            //
            // The document side has no menu for this yet, so each press cycles
            // through union, intersect and subtract. The status bar says which one
            // was applied, so pressing it is never a guess.
            "shapes-merge" => {
                self.merge_op = (self.merge_op + 1) % 3;
                let op = match self.merge_op {
                    1 => book::BoolOp::Intersect,
                    2 => book::BoolOp::Subtract,
                    _ => book::BoolOp::Union,
                };
                self.shapes_boolean(op);
            }
            // 揃え方は一覧から選ぶ(左・中央・右・上・中・下)
            "img-align" => {
                if self.shape_sel.is_none() {
                    self.status = ui::tf!("select_more_shapes_first", 1).into();
                    return;
                }
                let opens = self.open_list != Some("img-align");
                self.open_list = opens.then_some("img-align");
                self.pick_sel = 0;
            }
            "insequation" => {
                self.switch_target(Target::Body);
                self.eq_ed = Editor::new("");
                self.find_open = false;
                self.hf_edit = None;
                self.cmt_edit = false;
                self.rb_open = false;
                self.eq_open = true;
                self.status =
                    ui::t!("equation_type_latex_press_enter").into();
            }
            // グラフ: カーソルが表の中なら、その表から Python(matplotlib)が
            // 描いて画像として入れる。表の外なら画像ファイルを選ぶ
            "inschart" if self.cursor_table().is_some() => self.chart_from_table(cx),
            // 図形: 分類の一覧 → 形の一覧の2段(表の画面と同じ)。
            // 選んだ形は Python(matplotlib)が描いて、画像として入れます
            "insshape" => {
                let opens = self.open_list != Some("insshape");
                self.open_list = opens.then_some("insshape");
                self.pick_sel = 0;
                self.status = ui::t!("shape_category").into();
            }
            "insimage" | "inschart" => {
                if id != "insimage" {
                    self.status =
                        ui::t!("draw_figures_python_matplotlib").into();
                }
                let ask = cx.background_executor().spawn(async {
                    rfd::FileDialog::new()
                        .add_filter(ui::t!("images"), &["png", "jpg", "jpeg", "svg"])
                        .pick_file()
                });
                cx.spawn(async move |this, cx| {
                    let r = ask.await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(p) = r {
                            // At the caret, as Euro-Office puts a picture in
                            this.insert_image_sized(&p, None, None, true);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            // テキストボックス = 1×1 の表。枠の中に文字が要る様式は
            // 表で組むのが日本の事務の通り相場(DESIGN)
            "instext" => {
                self.checkpoint(false); // text box
                let empty = typeset::Cellbox {
                    paragraphs: vec![typeset::Paragraph {
                        runs: vec![typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                };
                self.flush_target();
                let t = typeset::Table { col_mm: vec![80.0], rows: vec![vec![empty]], ..Default::default() };
                if let Some(ti) = self.insert_block_at_caret(typeset::Block::Table(t)) {
                    self.retarget_fresh(Target::Cell { table: ti, row: 0, col: 0 });
                }
                self.relayout_keep();
                self.status = ui::t!("1_1_frame_added").into();
            }
            // 大文字小文字。選択の英字を 全部大文字 ⇄ 全部小文字 で切り替える
            // (小文字が混ざっていれば大文字へ。1手で戻せる)
            // Change case: a list under the button, as Euro-Office's
            // The button is a menu button that also opens with nothing selected: the item then
            // changes the word at the caret
            "changecase" => {
                let opens = self.open_list != Some("casemenu");
                self.open_list = opens.then_some("casemenu");
                self.pick_sel = 0;
            }
            // 空白ページの挿入 = 段落を切って、新しい段落を次の頁の頭から
            "blankpage" => {
                self.checkpoint(false); // blank page
                self.blank_page_at_caret();
                self.status = ui::t!("new_page_starts_here").into();
            }
            // 表の挿入。3×3 を末尾に(大きさを選ぶ小窓はまだ無い)。
            // セル編集が入っているので、挿した表はそのまま書ける
            // **表は行数と列数を打ってから挿します**(2026-08-25 発注者
            // 「行×列を選ぶ画面は、数値入力にしないと選択ではだめでしょう」)。
            //
            // 前は 64 個の組を一覧に並べていました。1つずつ選ぶ形なので、
            // 4×6 を出すのに 64 個から目で探すことになり、使えません。
            // **打った数がそのまま大きさ**になる形にします。
            // 表の横幅は文章が書ける幅で、それを列数で割ります
            // (`col_mm` を空で作り、組む側が行長を割ります)
            "instable" => {
                self.tab = self.prev_tab;
                let (r, c) = self.table_size;
                self.tbl_ed = Editor::new(&format!("{r},{c}"));
                self.tbl_open = true;
                self.status = ui::t!("table_size_type_rows").into();
            }
            "instable-go" => {
                self.checkpoint(false); // table
                let (line, row_box) = self.table_size;
                self.insert_table_at_caret(line, row_box);
                self.status = ui::tf!("table_added_end_click", line, row_box).into();
            }
            // 記号の一覧(押すと出る/消える)
            "inssymbol" => {
                self.open_list = (self.open_list != Some("inssymbol")).then_some("inssymbol");
                self.pick_sel = 0;
                if self.open_list.is_some() {
                    self.open_symbol_menu();
                }
            }
            // ファイルからのテキスト。カーソルの位置に差し込む(undo の1手)
            "text-from-file" => {
                let ask = cx.background_executor().spawn(async {
                    rfd::FileDialog::new()
                        .add_filter(ui::t!("text_word_document"), &["txt", "md", "docx"])
                        .pick_file()
                });
                cx.spawn(async move |this, cx| {
                    let r = ask.await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(p) = r {
                            this.insert_text_from(&p);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            // テキストの追加(参考資料)= この段落を目次の材料にする。
            // 押すたびに 標準 → 見出し1 → 2 → 3 → 標準 と回る
            "add-text" => {
                self.checkpoint(false); // 目次に入れる見出し
                let sel = self.ed.selection();
                let now = match self.target {
                    Target::Body => self.doc.para_at(sel).map(|p| p.style).unwrap_or_default(),
                    Target::Cell { .. } => Default::default(),
                };
                let next = match now {
                    typeset::ParaStyle::Heading(n) if n < 3 => n + 1,
                    typeset::ParaStyle::Heading(_) => 0,
                    _ => 1,
                };
                self.set_para_style(next);
            }
            // 置換のパネル。開いている間、打鍵は検索欄に入る
            // Euro-Office opens the search panel at the left with the selected text in the search
            // box and the caret in the replace box. A second press keeps the panel open
            "replace" => {
                let sel = self.ed.selection();
                let picked = (self.target == Target::Body && !sel.is_empty())
                    .then(|| self.ed.text().get(sel.clone()).map(str::to_string))
                    .flatten()
                    .filter(|t| !t.contains('\n'));
                self.lp_select(2);
                if let Some(t) = picked {
                    self.find_ed = Editor::new(&t);
                    self.find_replaced = None;
                }
                self.find_field = 1;
                self.status = ui::t!("type_search_term_enter").into();
            }
            // 画面の倍率。50〜200%。紙は変わらない
            // 見え方だけの切り替え(文書は変わらない)
            // The Link button opens the same window as the Link item of the context menu
            "inshyperlink" => self.dlg_open_link(),
            "hidenchars" => self.show_marks = !self.show_marks,
            // 一覧パネル(フォント・大きさ)。選ぶのはパネルの中
            "fontname" => {
                let opens = self.open_list != Some("fontname");
                self.open_list = opens.then_some("fontname");
                // **絞り込みの欄を開く**(手順2)。数で切らない代わりです
                self.font_filter = opens.then(|| Editor::new(""));
                // **開いたときは今の書体の位置に居る**(表の画面と同じ)。
                // 一覧の頭に飛ぶと、今どれなのかが分からなくなります
                self.pick_sel = if opens {
                    // The name the box shows; a font that is not installed has no row, as in Euro-Office
                    let shown = self.font_now().to_string();
                    self.list_items("fontname").iter().position(|(k, _)| *k == shown).unwrap_or(0)
                } else {
                    0
                };
            }
            // 用紙。向き / サイズ / 余白 / 段組みは**一覧から選ぶ**(2026-09-03。
            // 前は押すたびに回していた)。選んだ値は keys.rs の choose_extra_list が
            // カーソルのある節に効かせる
            "pageorient" | "pagesize" | "pagemargins" | "columns" => {
                let kind: &'static str = match id {
                    "pageorient" => "pageorient",
                    "pagesize" => "pagesize",
                    "pagemargins" => "pagemargins",
                    _ => "columns",
                };
                let opens = self.open_list != Some(kind);
                self.open_list = opens.then_some(kind);
                self.pick_sel = 0;
            }
            "fontsize" => {
                let opens = self.open_list != Some("fontsize");
                self.open_list = opens.then_some("fontsize");
                // The size box is a text field: what is typed goes into it (not into the document)
                // and Enter applies it to the selection as it was
                self.font_filter = opens.then(|| Editor::new(""));
                // The list opens on the current size: that row is marked and in view
                self.pick_sel = if opens {
                    let now = self.size_now();
                    self.list_items("fontsize").iter()
                        .position(|(k, _)| k.parse::<f32>().is_ok_and(|v| (v - now).abs() < 0.01))
                        .unwrap_or(0)
                } else {
                    0
                };
            }
            // 段落のスタイルの一覧(標準・見出し1〜3)
            "parastyle" => self.open_list = (self.open_list != Some("parastyle")).then_some("parastyle"),
            // 目次。挿す・挿し直すは同じ道(Toc の印の連続を置き換える)
            "toc-update" => self.make_toc(),
            // The Table of Contents button opens Euro-Office's gallery of its two styles
            "toc" => {
                let opens = self.open_list != Some("toc");
                self.open_list = opens.then_some("toc");
                self.pick_sel = 0;
            }
            // 図表目次も同じ作法(Tof の印)
            "tof" | "tof-update" => self.make_tof(),
            // Euro-Office's F9 and "Update field" of the context menu: the
            // fields of the selection, or the field at the caret
            "update-field" => self.update_fields_here(),
            // ヘッダー・フッターの編集(パネル。開いている間、打鍵はそこへ)
            "edit-header" => self.open_hf(false),
            "edit-footer" => self.open_hf(true),
            // ページ番号・ページ数。開いているパネル(無ければフッター)の
            // カーソル位置に印を入れる
            "pagenum" | "numpages" => {
                if self.hf_edit.is_none() && self.adoc_cannot_hold() {
                    // (nothing is put in)
                } else if self.hf_edit.is_none() {
                    // Euro-Office: the field goes in at the caret (the page is numbered
                    // there, by the page that holds the line)
                    let (mark, what) = if id == "pagenum" {
                        (typeset::PAGE_MARK, ui::t!("page_number"))
                    } else {
                        (typeset::PAGES_MARK, ui::t!("page_count"))
                    };
                    self.checkpoint(false);
                    self.ed.insert(&mark.to_string());
                    self.on_edited();
                    self.status = ui::tf!("inserted_becomes_field_docx", what).into();
                } else {
                    let (mark, what) = if id == "pagenum" {
                        (typeset::PAGE_MARK, ui::t!("page_number"))
                    } else {
                        (typeset::PAGES_MARK, ui::t!("page_count"))
                    };
                    // `checkpoint` does nothing while a panel is open, so the step is kept here:
                    // the mark can then be undone after the panel is closed
                    let before = Snapshot::of(self);
                    self.rec_flush();
                    self.undo_stack.push(before);
                    self.redo_stack.clear();
                    self.hf_ed.insert(&mark.to_string());
                    self.on_edited();
                    self.status =
                        ui::tf!("inserted_becomes_field_docx", what).into();
                }
            }
            // 日付。**固定の文字**として入れる(開くたび変わるフィールドは、
            // 事務の書類では事故のもと — 提出日が勝手に変わる)
            // **形式の一覧から選びます**(2026-08-25 発注者「形式の一覧は
            // 必要」)。西暦と和暦の両方を出します — 事務の様式は和暦で
            // 書くものが多く、毎回打ち直すのは手間です。
            // **自動更新は作りません** — 印刷した日に文書の日付が変わるのは
            // 事故の元で、固定の字が正です
            "datetime" => {
                self.open_list = (self.open_list != Some("datetime")).then_some("datetime");
                self.pick_sel = 0;
            }
            // **読み飛ばした物をまた出す**(2026-08-26)。断りは閉じられる
            // ようにしたので、見直す道が要ります
            "show-notes" => {
                // **下の帯に並べます。** 浮く小窓は出しません
                self.status = if self.notes.is_empty() {
                    ui::t!("nothing_skipped").into()
                } else {
                    let inner = self
                        .notes
                        .iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join(" / ");
                    ui::tf!("skipped", inner).into()
                };
            }
            "ruler" => self.ruler = !self.ruler,
            "code-view" => self.switch_code_view(),
            // ダークモード。**紙は白いまま**(画面と紙の一致)。周りだけ暗くする
            // ダークモード。**紙は白いまま**(画面と紙の一致)。周りだけ暗くする。
            // 判断と控えは ui::toggle_dark の1本(表と共通) — 前は控えて
            // いなかったので、開き直すと明るさが戻っていた
            // The review commands of Euro-Office's Collaboration tab (review.rs)
            "review-view" => self.review_open_list("review-view"),
            "review-accept" => self.review_open_list("review-accept"),
            "review-reject" => self.review_open_list("review-reject"),
            "review-prev" => self.review_goto(false),
            "review-next" => self.review_goto(true),
            // 変更履歴。記録中の編集は、保存で Word の w:ins / w:del になる
            "track-changes" => {
                // 変更履歴つきの編集だけ、の保護では止められない
                if self.track && self.prot_mode() == Some("trackedChanges") {
                    self.status = ui::t!("tracked_cannot_stop_protected").into();
                    return;
                }
                self.flush_target();
                if self.track {
                    // What was recorded stays in the document as changes when recording stops
                    self.materialize_recorded();
                }
                self.track = !self.track;
                if self.track {
                    self.track_base = Some(crate::track::TrackBase::of(&self.doc));
                    self.status =
                        ui::t!("recording_changes_become_word").into();
                } else {
                    self.track_base = None;
                    self.status =
                        ui::t!("stopped_recording_changes_recorded").into();
                }
            }
            // 描画。ペン・蛍光ペン・消しゴム(もう一度押すか Esc で戻る)。
            // 筆は文書に入り、docx では自由曲線の図形になる(ページに固定)
            "pen" | "highlighter" | "eraser" => {
                let t = match id { "pen" => 0u8, "highlighter" => 1, _ => 2 };
                self.tool = if self.tool == Some(t) { None } else { Some(t) };
                self.ink_cur = None;
                self.status = match self.tool {
                    Some(0) => ui::t!("pen_drag_page_draw").into(),
                    Some(1) => ui::t!("highlighter_drag_mark_light").into(),
                    Some(2) => ui::t!("eraser_trace_line_remove").into(),
                    _ => ui::t!("back_text_editing").into(),
                };
            }
            // 図表番号。カーソルの段落の下に「図 N」を入れる
            // (画像は段落の下に付くので、その下=図の下になる)。
            // 番号は既にある「図 n」の最大 + 1
            "caption" => {
                self.checkpoint(false); // 図表番号
                // 表の中にいるときは、その表の下に「表 n」を入れる
                if self.cursor_table().is_some() {
                    self.table_caption();
                    return;
                }
                self.switch_target(Target::Body);
                self.flush_target();
                let mut n = 0usize;
                // The prefix we search for comes from the same template we insert
                // (see the notes on crate::caption_head)
                let head = crate::caption_head();
                for p in self.doc.paragraphs() {
                    let t: String = p.runs.iter().map(|r| r.text.as_str()).collect();
                    if let Some(rest) = t.trim().strip_prefix(head) {
                        if let Ok(k) = rest.trim().parse::<usize>() {
                            n = n.max(k);
                        }
                    }
                }
                let label = ui::tf!("figure", n + 1);
                let (pi, b0) = self.cursor_para();
                let plen: usize = self
                    .doc
                    .paragraphs()
                    .nth(pi)
                    .map(|p| p.runs.iter().map(|r| r.text.len()).sum())
                    .unwrap_or(0);
                // 編集(undo の1手)と blocks を同じ形で揃える(目次と同じ作法)
                let end = b0 + plen;
                self.ed.move_to(end, false);
                self.ed.move_to(end, true);
                self.ed.insert(&format!("\n{label}"));
                let para_block_idx: Vec<usize> = self
                    .doc
                    .blocks
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
                    .map(|(i, _)| i)
                    .collect();
                let cap = typeset::Paragraph {
                    align: Align::Center,
                    line_spacing: 1.0,
                    runs: vec![typeset::Run {
                        text: label.clone(),
                        size_pt: None,
                        font: None,
                        fmt: Default::default(),
                    }],
                    ..Default::default()
                };
                self.doc.insert_block(para_block_idx[pi] + 1, typeset::Block::Para(cap));
                self.dirty = true;
                self.relayout();
                self.follow_caret();
                self.status = ui::tf!("inserted_centred_paragraph", label).into();
            }
            // 相互参照。しおり一覧から「文字」「ページ」を挿すパネル
            "crossref" => {
                self.xr_open = !self.xr_open;
                if self.xr_open {
                    self.bm_open = false;
                    self.find_open = false;
                    self.hf_edit = None;
                    self.cmt_edit = false;
                    self.wm_edit = false;
                    self.status =
                        ui::t!("cross_reference_pick_bookmark").into();
                }
            }
            // しおり。一覧のパネル(名前を打って追加・押して移動・✕で削除)
            "bookmarks" => {
                self.bm_open = !self.bm_open;
                if self.bm_open {
                    self.find_open = false;
                    self.hf_edit = None;
                    self.cmt_edit = false;
                    self.wm_edit = false;
                    self.bm_ed = Editor::new("");
                    self.status =
                        ui::t!("bookmarks_type_name_add").into();
                }
            }
            // 透かし。パネルで文字を打つ(空にして閉じると外れる)。
            // 文書ではヘッダーの中の VML になり、Word でも斜めの薄い字で出る
            "watermark" => {
                if self.wm_edit {
                    self.wm_edit = false;
                    return;
                }
                if self.doc.header.paragraphs.is_empty() && self.doc.header.part.is_some() {
                    self.status =
                        ui::t!("header_contains_table_no").into();
                    return;
                }
                self.find_open = false;
                self.hf_edit = None;
                self.cmt_edit = false;
                self.wm_ed = Editor::new(self.doc.watermark.as_deref().unwrap_or(""));
                self.wm_edit = true;
                self.wm_stepped = false;
                self.status = ui::t!("editing_watermark_close_empty").into();
            }
            // ページの色。無し → 薄クリーム → 薄青 → 薄緑 → 無し(文書に入り、
            // 保存で残る。紙(PDF)も同じ色に塗る)
            "pagecolor" => {
                self.checkpoint(false); // ページの色
                self.doc.page_color = match self.doc.page_color.as_deref() {
                    None => Some("FFF7DC".into()),
                    Some("FFF7DC") => Some("E8F1F8".into()),
                    Some("E8F1F8") => Some("EAF5EE".into()),
                    _ => None,
                };
                self.dirty = true;
                self.status = match &self.doc.page_color {
                    Some(c) => ui::tf!("page_colour", c).into(),
                    None => ui::t!("page_colour_none").into(),
                };
            }
            // 行番号(見え方だけ)。折り返した行も1行と数える(見た目の行)
            "line-numbers" => self.line_numbers = !self.line_numbers,
            // 欧文のハイフネーション(入切)。日本語は禁則で折るので変わらない
            // 欧文のハイフネーション。一覧から なし / 自動(日本語は禁則で折るので変わらない)
            "hyphenation" => {
                let opens = self.open_list != Some("hyphenation");
                self.open_list = opens.then_some("hyphenation");
                self.pick_sel = 0;
            }
            // Show Comments opens the comments panel of the left strip, or closes it when it is
            // open (the button is pressed while the panel is open)
            "co-showcomment" => {
                if self.nav_open && self.nav_tab == 1 && !self.left_off {
                    self.nav_open = false;
                } else {
                    self.lp_select(1);
                }
            }
            // カーソルの段落のコメントを外す
            "co-delcomment" => {
                self.checkpoint(false); // コメントを消す(Ctrl+Z で戻る)
                self.switch_target(Target::Body);
                let (pi, b0) = self.cursor_para();
                let at = self.ed.cursor().saturating_sub(b0);
                let mut removed = 0usize;
                let mut i = 0usize;
                for b in &mut self.doc.blocks {
                    if let typeset::Block::Para(p) = b {
                        if i == pi {
                            // The comment at the caret: of those whose range holds the caret
                            // (no range: the whole paragraph) the one on the least text
                            let len = p.text_len();
                            let size = |c: &typeset::Comment| c.range.map_or(len + 1, |(s, e)| e - s);
                            let pick = p.comments.iter().enumerate()
                                .filter(|(_, c)| c.range.is_none_or(|(s, e)| s <= at && at <= e))
                                .min_by_key(|(_, c)| size(c))
                                .map(|(k, _)| k);
                            if let Some(k) = pick {
                                p.comments.remove(k);
                                removed = 1;
                            }
                            break;
                        }
                        i += 1;
                    }
                }
                if removed > 0 {
                    self.dirty = true;
                    self.status =
                        ui::tf!("comments_removed_paragraph", removed).into();
                } else {
                    self.status = ui::t!("paragraph_no_comments").into();
                }
            }
            // コメント(段落単位)。カーソルの段落に付ける
            "co-addcomment" | "comment" => {
                if self.cmt_edit {
                    self.cmt_edit = false;
                    return;
                }
                self.switch_target(Target::Body);
                let (pi, b0) = self.cursor_para();
                self.cmt_para = pi;
                // A comment asked for with a selection inside the paragraph is on that text
                let sel = self.ed.selection();
                let plen = self.doc.paragraphs().nth(pi).map_or(0, |p| p.text_len());
                self.cmt_range = (sel.start < sel.end && sel.start >= b0 && sel.end <= b0 + plen && !(sel.start == b0 && sel.end == b0 + plen))
                    .then(|| (sel.start - b0, sel.end - b0));
                let text = self
                    .doc
                    .paragraphs()
                    .nth(pi)
                    .and_then(|p| p.comments.first())
                    .map(|c| c.text.clone())
                    .unwrap_or_default();
                self.cmt_ed = Editor::new(&text);
                self.cmt_orig = self.doc.paragraphs().nth(pi).map(|p| p.comments.clone()).unwrap_or_default();
                self.cmt_opened = book::tz::local_now().1;
                self.find_open = false;
                self.hf_edit = None;
                self.cmt_edit = true;
                self.status =
                    ui::t!("editing_comment_attaches_paragraph").into();
            }
            // 文書の保護。種類(readOnly / comments / trackedChanges / forms)を
            // 一覧から選ぶ。docx の documentProtection と往復する。
            // パスワードは掛けない(**掛けた振りもしない**)— Word でも
            // 「編集の制限」として見え、解除も同じ一覧の「保護しない」
            "prot-doc" => {
                let opens = self.open_list != Some("prot-doc");
                self.open_list = opens.then_some("prot-doc");
                // 開いたときは今の種類の位置に居る
                self.pick_sel = if opens {
                    let now = self.prot_mode().unwrap_or("off").to_string();
                    self.extra_list_items("prot-doc")
                        .iter()
                        .position(|(k, _)| *k == now)
                        .unwrap_or(0)
                } else {
                    0
                };
            }
            // 共同編集モード。実体はファイルの錠(.~lock)による早い者勝ちの
            // 編集権。押すと錠の今を確かめ、先客が去っていれば編集権を取り直す
            "coauth-mode" => match self.path.clone() {
                None => {
                    self.status =
                        ui::t!("not_file_yet_saving").into();
                }
                Some(p) => {
                    if self.my_lock.is_some() {
                        self.status = ui::tf!("hold_editing_rights_whoever", lock_identity())
                        .into();
                    } else {
                        self.acquire_lock(&p);
                        self.status = match &self.locked_by {
                            Some(who) => ui::tf!("editing_can_read_but", who)
                            .into(),
                            None => ui::t!("previous_editor_left_editing").into(),
                        };
                    }
                }
            },
            // バージョン履歴。上書き保存のたびに .jo-history へ残る控えの一覧
            "co-history" => {
                self.hist_open = !self.hist_open;
                if self.hist_open {
                    self.chat_open = false;
                    self.bm_open = false;
                    self.xr_open = false;
                    self.status = if self.path.is_none() {
                        ui::t!("not_file_yet_once").into()
                    } else {
                        ui::t!("version_history_click_open").into()
                    };
                }
            }
            // チャット。文書の隣の申し送り帳(.chat.txt)へ名乗り付きで追記。
            // サーバーは無いので生放送ではない — ファイル越しの言伝(ことづて)
            "co-chat" => {
                self.chat_open = !self.chat_open;
                if self.chat_open {
                    self.hist_open = false;
                    self.bm_open = false;
                    self.xr_open = false;
                    self.find_open = false;
                    self.chat_ed = Editor::new("");
                    self.status =
                        ui::t!("chat_type_press_enter").into();
                }
            }
            // View > Macros: the dialog of the macros
            "macros" => self.open_macros(None),
            // View > Record macro: start; while recording the same button stops. The
            // recording becomes a new macro of the binder and the dialog opens on it
            "macros-record" => {
                if self.rec.is_none() {
                    self.rec_start();
                    return;
                }
                let Some(script) = self.rec_stop() else { return };
                self.ensure_binder();
                // A clean folder is trusted here, because the user starts his own
                // macro in it; a folder with code that is not trusted stays stopped
                let b = match pyrun::folder_for_new_macro() {
                    Ok(b) => b,
                    Err(pyrun::NewMacroErr::NoFolder) => {
                        self.status = ui::t!("macros_save_document_first").into();
                        return;
                    }
                    Err(pyrun::NewMacroErr::Stopped(_)) => {
                        self.status = ui::t!("macros_folder_stopped").into();
                        return;
                    }
                };
                let found = pyrun::entry::discover_here();
                let names: Vec<String> = found.group(pyrun::entry::PLUGINS).map(|e| e.name.clone()).collect();
                let name = ui::macrodlg::next_name(&names, &["Macro", ui::t!("macro_macro")], " ");
                match pyrun::entry::add_entry(&b, pyrun::entry::PLUGINS, &name, Some(&script)) {
                    Ok(_) => {
                        self.open_macros(Some(&name));
                        self.status = ui::tf!("wrote_recording_lines", name, script.lines().count()).into();
                    }
                    Err(e) => self.status = ui::tf!("cannot_write_recording", e).into(),
                }
            }
            // View > Pause recording / Resume recording
            "macros-pause" => self.rec_pause_toggle(),
            // **暗号化を掛けるボタンは無い**(2026-08-18 発注者「暗号化は、
            // 開くだけ残す」)。writer が保存するのは adoc で、zip では
            // ないので包めない。パスワード付きの docx を開く道は
            // `pw_commit` の側に残っている
            // Digital signature: a `.sig` file beside the file (Ed25519). It does not
            // appear in Word's signature line, and it says so. It detects that the
            // content changed after this PC signed it; it does not prove who signed
            // (decided 2026-12-17). Checking never writes. A signature that is not
            // this PC's valid one is replaced only after the warning window is
            // answered with Yes (`MsgYes::SignOver`).
            "prot-sign" => {
                // The work is in `ops` once (2026-08-21); only the texts stay here
                let Some(p) = self.path.clone() else {
                    self.status =
                        ui::t!("not_file_yet_save_first").into();
                    return;
                };
                if self.dirty {
                    self.status =
                        ui::t!("there_unsaved_changes_save_before").into();
                    return;
                }
                match ops::check_signature(&p) {
                    Ok(ops::SigState::Missing) => self.sign_file(&p),
                    Ok(ops::SigState::Mine) => {
                        self.status = ui::t!("signature_mine_valid").into();
                    }
                    Ok(ops::SigState::Other { name, key }) => {
                        self.status = ui::t!("signature_other_status").into();
                        self.ask(ui::tf!("signature_other_key", name, key), MsgYes::SignOver(p));
                    }
                    Ok(ops::SigState::Mismatch) => {
                        self.status = ui::t!("signature_mismatch_status").into();
                        self.ask(ui::t!("signature_mismatch").to_string(), MsgYes::SignOver(p));
                    }
                    Err(ops::SignErr::Read(e)) => self.status = ui::tf!("cant_read", e).into(),
                    Err(ops::SignErr::Write(e)) => {
                        self.status = ui::tf!("cant_write_signature", e).into()
                    }
                    Err(ops::SignErr::Key(e)) => {
                        self.status = ui::tf!("cant_sign", key_err_msg(e)).into()
                    }
                }
            }
            // クリップボード(リボンから。Ctrl+C/X/V と同じ実体)
            "cut" => self.cut_now(cx),
            "copy" => {
                let e = self.editor_ref();
                let sel = e.selection();
                if sel.is_empty() {
                    self.status = ui::t!("nothing_selected").into();
                } else if let Some(t) = e.text().get(sel).map(str::to_string) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(t));
                    self.status = ui::t!("copied_2").into();
                }
            }
            "paste" => match cx.read_from_clipboard().and_then(|i| i.text()) {
                Some(text) if !text.is_empty() => handler::replace(self, None, &text),
                _ => self.status = ui::t!("nothing_paste").into(),
            },
            // 記入欄(コンテンツコントロール)。フォームタブの実体でもある
            "controls" | "form-text" | "form-image" | "form-email" | "form-phone"
            | "form-complex" | "form-signature" | "form-date" => {
                self.checkpoint(false); // 記入欄
                use typeset::SdtKind as K;
                let kind = match id {
                    "form-image" => K::Picture,
                    "form-email" => K::Email,
                    "form-phone" => K::Phone,
                    "form-complex" => K::Complex,
                    "form-signature" => K::Signature,
                    "form-date" => K::Date,
                    _ => K::Text,
                };
                self.insert_sdt(kind, Vec::new());
            }
            // チェックの欄。**同じボタンで入切**(欄の中にカーソルがあるとき)
            "form-checkbox" | "form-radio" => {
                self.checkpoint(false); // 記入欄(チェック・ラジオ)
                self.switch_target(Target::Body);
                if self.toggle_check() {
                    return;
                }
                // 記入だけの保護では、新しい欄は置けない
                if self.prot_mode() == Some("forms") {
                    self.status = ui::t!("put_cursor_inside_field").into();
                    return;
                }
                let kind = if id == "form-radio" {
                    typeset::SdtKind::Radio
                } else {
                    typeset::SdtKind::Checkbox
                };
                // 選んでいなければ ☐ を置いて、それを欄にする
                if self.ed.selection().is_empty() {
                    let at = self.ed.cursor();
                    self.ed.insert("☐");
                    self.on_edited();
                    self.ed.move_to(at, false);
                    self.ed.move_to(at + "☐".len(), true);
                }
                self.insert_sdt(kind, Vec::new());
            }
            // 選ばせる欄。選択肢をパネルで聞いてから挿す
            "form-combo" | "form-dropdown" => {
                // Already in the field: the choice goes round. The field's own text is replaced
                // (not the first place in the document that holds the same word), also after
                // free typing, in one step of undo
                if let Some(sd) = self.sdt_at() {
                    let range = self.doc.sdt_range_at(self.ed.cursor());
                    if let (false, Some(range)) = (sd.items.is_empty(), range) {
                        let text = self.ed.text().to_string();
                        let now = text.get(range.clone()).unwrap_or("").to_string();
                        let next = match sd.items.iter().position(|it| *it == now) {
                            Some(cur) => sd.items[(cur + 1) % sd.items.len()].clone(),
                            None => sd.items[0].clone(),
                        };
                        self.checkpoint(false);
                        self.ed.move_to(range.start, false);
                        self.ed.move_to(range.end, true);
                        self.ed.insert(&next);
                        // A button is not typing (a drop-down is a field that cannot be typed in)
                        self.doc.set_body_text(self.ed.text());
                        // Replacing the text drops the mark of the field: put it back
                        let sd2 = sd.clone();
                        self.doc.apply_char_format(range.start..range.start + next.len(), move |f| {
                            f.sdt = Some(Box::new(sd2.clone()))
                        });
                        self.edited_by_button();
                        self.status = ui::tf!("selected", next).into();
                        return;
                    }
                }
                // 記入だけの保護では、新しい欄は置けない
                if self.prot_mode() == Some("forms") {
                    self.status = ui::t!("put_cursor_inside_field").into();
                    return;
                }
                let kind = if id == "form-radio" {
                    typeset::SdtKind::Radio
                } else {
                    typeset::SdtKind::Checkbox
                };
                // 選んでいなければ ☐ を置いて、それを欄にする
                if self.ed.selection().is_empty() {
                    let at = self.ed.cursor();
                    self.ed.insert("☐");
                    self.on_edited();
                    self.ed.move_to(at, false);
                    self.ed.move_to(at + "☐".len(), true);
                }
                self.insert_sdt(kind, Vec::new());
            }
            // 選ばせる欄。選択肢をパネルで聞いてから挿す
            "form-combo" | "form-dropdown" => {
                // 既にその欄にいるなら、選択肢を順に回す(選び直し)
                if let Some(sd) = self.sdt_at() {
                    if !sd.items.is_empty() {
                        let text = self.ed.text().to_string();
                        let (pi, _) = self.cursor_para();
                        let _ = pi;
                        // いまの中身の次の選択肢へ
                        if let Some(cur) =
                            sd.items.iter().position(|it| text.contains(it.as_str()))
                        {
                            let now = &sd.items[cur];
                            let next = &sd.items[(cur + 1) % sd.items.len()];
                            if let Some(at) = text.find(now.as_str()) {
                                self.ed.move_to(at, false);
                                self.ed.move_to(at + now.len(), true);
                                self.ed.insert(next);
                                // ボタンで回すのは打鍵ではない(ドロップダウンは
                                // 打てない欄なので、打鍵の検査を通さない)
                                self.doc.set_body_text(self.ed.text());
                                // 字を丸ごと入れ替えると欄の印が落ちるので、付け直す
                                let sd2 = sd.clone();
                                self.doc.apply_char_format(at..at + next.len(), move |f| {
                                    f.sdt = Some(Box::new(sd2.clone()))
                                });
                                self.edited_by_button();
                                self.status =
                                    ui::tf!("selected", next).into();
                                return;
                            }
                        }
                    }
                }
                // 記入だけの保護では、新しい欄は置けない
                if self.prot_mode() == Some("forms") {
                    self.status = ui::t!("put_cursor_inside_field").into();
                    return;
                }
                self.sd_kind = if id == "form-combo" {
                    typeset::SdtKind::Combo
                } else {
                    typeset::SdtKind::Dropdown
                };
                self.sd_ed = Editor::new("");
                self.sd_open = true;
                self.status =
                    ui::t!("type_choices_comma_separated").into();
            }
            // 記入欄に名前を付ける(docx の w:alias / w:tag)。
            // 名前がフォームの背骨 — マクロは fill(名前, 値) でこの鍵を引く
            "form-name" => {
                self.switch_target(Target::Body);
                let Some(sd) = self.sdt_at() else {
                    self.status =
                        ui::t!("put_cursor_inside_field").into();
                    return;
                };
                // いまの名前をパネルに前置き(種類の既定名のままなら空)
                let now = if sd.tag == sd.kind.as_tag() {
                    String::new()
                } else {
                    sd.tag.clone()
                };
                let mut ed = Editor::new(&now);
                ed.move_to(now.len(), false);
                self.sd_ed = ed;
                self.sd_naming = true;
                self.sd_open = true;
                self.status =
                    ui::t!("type_field_name_press").into();
            }
            // 配色。**その時の値で塗る**(テーマ部品は作らない — Word で
            // 開いても同じ色に見える正直な形)。見出しの色と紙の色を組で当てる
            "colorschemas" => {
                // (名前, 見出しの色, 紙の色)。照合は添字(self.theme)なので
                // 名前は見せる字だけ — 訳してよい(const を外したのはそのため)
                let themes: [(&'static str, &str, Option<&str>); 6] = [
                    (ui::t!("normal"), "1B1B1B", None),
                    (ui::t!("indigo"), "165E83", None),
                    (ui::t!("green"), "1B6E3C", None),
                    (ui::t!("crimson"), "8E3A46", None),
                    (ui::t!("indigo_unbleached_paper"), "165E83", Some("FBF7EE")),
                    (ui::t!("ink_grey_paper"), "2E3338", Some("F2F2F0")),
                ];
                self.flush_target();
                // An `.adoc` keeps the look in its format: the colours are written there
                if self.native {
                    self.theme = (self.theme + 1) % themes.len();
                    let (name, head, paper) = themes[self.theme];
                    self.status = self.write_colour_scheme(name, head, paper).into();
                    return;
                }
                self.checkpoint(false);
                self.theme = (self.theme + 1) % themes.len();
                let (name, head, paper) = themes[self.theme];
                // 見出しの段落の字に色を当てる(段落ごとの範囲で塗る)
                let mut at = 0usize;
                let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
                for p in self.doc.paragraphs() {
                    let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                    if matches!(p.style, typeset::ParaStyle::Heading(_)) && len > 0 {
                        ranges.push(at..at + len);
                    }
                    at += len + 1;
                }
                let n = ranges.len();
                for r in ranges {
                    let c = head.to_string();
                    self.doc.apply_char_format(r, move |f| {
                        f.color = (c != "1B1B1B").then(|| c.clone())
                    });
                }
                self.doc.page_color = paper.map(str::to_string);
                self.dirty = true;
                self.relayout_keep();
                self.status = ui::tf!("colour_scheme_applied_headings", name, n)
                .into();
            }
            "ai-furigana" => {
                if !self.furigana_by_dict() {
                    self.status = ui::t!("furigana_needs_dictionary").into();
                }
            }
            // 表示(本家の表示タブ)。見え方だけを変える — 文書は変わらない
            "nav" => {
                self.nav_open = !self.nav_open;
                self.status = if self.nav_open {
                    ui::t!("navigation_click_heading_jump").into()
                } else {
                    "".into()
                };
            }
            "multipage" => {
                if self.doc.vertical {
                    self.status = ui::t!("no_spread_view_vertical").into();
                    return;
                }
                self.multipage = !self.multipage;
                self.relayout();
                self.status = if self.multipage {
                    ui::t!("spread_view_two_pages").into()
                } else {
                    ui::t!("back_single_page_view").into()
                };
            }
            "fit-page" => self.fit_zoom(false),
            "fit-width" => self.fit_zoom(true),
            "show-toolbar" => {
                self.show_toolbar = !self.show_toolbar;
                self.tb_peek = false;
                self.status = if self.show_toolbar {
                    ui::t!("toolbar_always_shown").into()
                } else {
                    ui::t!("toolbar_collapsed_click_tab").into()
                };
            }
            "show-statusbar" => self.show_statusbar = !self.show_statusbar,
            // 端末のパネル(2026-09-08 発注者「ターミナルをつくって」)
            "terminal" => self.toggle_terminal(cx),
            // The View tab's Left panel box shows or hides the whole left strip, as in Euro-Office
            "show-left" => {
                self.left_off = !self.left_off;
                if self.left_off {
                    self.nav_open = false;
                    self.find_open = false;
                    self.nav_menu = false;
                }
            }
            "show-right" => {
                self.rp_open = !self.rp_open;
                self.rp_folded = false;
                self.status = if self.rp_open {
                    ui::t!("right_panel_adjust_settings").into()
                } else {
                    "".into()
                };
            }
            // Euro-Office's Line Spacing button is a menu button: it only opens its list
            "linespace" => {
                let opens = self.open_list != Some("sp-linespace");
                self.open_list = opens.then_some("sp-linespace");
                self.pick_sel = 0;
            }
            // 文字カウント。日本語は「単語数」に意味が無いので**文字数**を出す
            "wordcount" => {
                let text = self.ed.text();
                let all = text.chars().filter(|c| *c != '\n').count();
                let ink = text.chars().filter(|c| !c.is_whitespace()).count();
                let paras = text.split('\n').filter(|s| !s.trim().is_empty()).count();
                self.status = ui::tf!("characters_spaces_paragraphs", ink, all, paras).into();
            }
            "fontcolor" => {
                let colour = self.last_colour_of("sp-fontcolor");
                self.choose_split_list("sp-fontcolor", &colour);
            }
            other => {
                // ここに来たら結線漏れ。黙らず画面に出す
                self.status = ui::tf!("unwired_command_bug", other).into();
            }
        }
    }

    // ---- 割り当てられた操作 ----
    /// メニューの項目を実行する。
    pub(crate) fn menu_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_at = None;
        self.menu_sub = None;
        if self.ctx_action(id, window, cx) {
            return;
        }
        match id {
            "cut" => self.cut(&ui::Cut, window, cx),
            "copy" => self.copy(&ui::Copy, window, cx),
            "paste" => self.paste(&ui::Paste, window, cx),
            "selword" => self.select_word(),
            "selline" => self.select_line(),
            "selall" => self.ed.select_all(),
            other => self.run_cmd(other, cx),
        }
        cx.notify();
    }
}

impl Writer {
    /// **ファイルのページに並ぶ物**(統合の段8 の1)。
    ///
    /// 17 個は calc と同じ id・同じ意味で、`URLを開く`・`データを差し込む`・
    /// `adoc 形式にする` が文章の画面だけの物です。
    /// **次の段で aiseed-office がこの表を読んでページを描きます。**
    pub fn file_menu(&self) -> Vec<ui::filemenu::Item> {
        use ui::filemenu::Item as I;
        vec![
            // Euro-Office's order: back; new, template, open, recent; save, save as, download
            // as, print, protect; info; exit. What this program adds follows in a group of its own
            I::new("f-back", ui::t!("back")),
            I::new("f-new", ui::t!("new")).gap(),
            I::new("f-tpl", ui::t!("new_template")).on(self.file_view == 8),
            I::new("f-open", ui::t!("open")),
            I::new("f-recent", ui::t!("recent")).on(self.file_view == 1),
            I::new("f-save", ui::t!("save")).gap(),
            I::new("f-saveas", ui::t!("save_2")),
            // The formats to write, as tiles (Euro-Office's "Download as"); the one entry of
            // the manual `docs/ja/commands/ファイル/名前を付けてダウンロード.adoc`
            I::new("f-export", ui::t!("fm_download_as")).on(self.file_view == 7),
            I::new("f-print", ui::t!("print")).on(self.file_view == 6),
            I::new("f-protect", ui::t!("protect")),
            I::new("f-info", ui::t!("info")).gap().on(self.file_view == 0),
            I::new("f-quit", ui::t!("quit")).gap(),
            // What Euro-Office has no item for, together at the end
            // **フォルダを開き直す**(2026-08-25 発注者)。綴りはフォルダなので、仕事を替えるとは
            // フォルダを替えることです
            I::new("f-folder", ui::t!("open_folder")).gap(),
            // Opens the large dialog of the app, right below "Open folder"
            I::new("f-find", ui::t!("search_folder")),
            I::new("f-download", ui::t!("download_from_server")),
            I::new("f-upload", ui::t!("upload_to_server")),
            I::new("f-url", ui::t!("open_url")),
            // **前に落ちた跡から開き直す**(2026-08-21 の B-3)。控えが無いときは灰色
            {
                let i = I::new("f-recover", ui::t!("recover")).on(self.file_view == 4);
                if ops::stale_recovers("adoc").is_empty() { i.grey() } else { i }
            },
            I::new("f-merge", ui::t!("merge_data_csv")),
            I::new("f-html", ui::t!("export_web_html")),
            // **非可逆なので明示の1手**。もう adoc なら押せない
            {
                let i = I::new("f-distill", ui::t!("convert_adoc_split_text"));
                if self.native { i.grey() } else { i }
            },
            I::new("f-style", ui::t!("fmt_page_title")).on(self.file_view == 5),
            // **Save as template** (LibreOffice's name): the text and the name of its format
            I::new("f-savetpl", ui::t!("save_as_template")),
            I::new("f-place", ui::t!("open_file_location")),
            I::new("f-opts", ui::t!("advanced_settings")).tail().on(self.file_view == 2),
            I::new("f-about", ui::t!("about")).tail().on(self.file_view == 9),
            I::new("f-help", ui::t!("help")).grey().tail(),
            I::new("f-req", ui::t!("feature_request")).grey().tail(),
        ]
    }

    /// **ファイルのページの項目を捌く**(統合の段8 の1)。
    ///
    /// 前は画面の中のその場の閉包でした。1つの `match` に集めたので、
    /// **aiseed-office から id を渡して呼べます**(次の段)。
    pub fn file_menu_click(&mut self, id: &str, cx: &mut Context<Self>) {
        // **共通の腕は ui::filemenu が先に取ります**(段8 の3)。
        // 同じ id の腕をここに残すと向こうが先に取るので、残した腕は死にます
        if ui::filemenu::run(self, id) || ui::filemenu::run_cx(self, id, cx) {
            cx.notify();
            return;
        }
        match id {
            "f-url" => {
                self.tab = self.prev_tab;
                self.url_open = true;
                self.url_ed = Editor::new("http://127.0.0.1:8765/");
                self.status =
                    ui::t!("type_url_press_enter").into();
            }
            "f-style" => self.file_view = 5,
            "f-savetpl" => {
                self.tab = self.prev_tab;
                self.tpl_save_start();
            }
            // Euro-Office opens the print page (settings and the preview); the PDF is written from there
            "f-print" => {
                self.file_view = 6;
                self.print_page = 0;
                self.print_printers = if cfg!(test) { Default::default() } else { paper::spool::printers() };
                let saved = if cfg!(test) { None } else { ui::settings::get("printer") };
                self.print_printer = paper::spool::initial_choice(&self.print_printers, saved.as_deref());
            }
            // The formats as tiles on the page (Euro-Office's "Download as")
            "f-export" => {
                self.file_view = 7;
                self.open_list = None;
            }
            "dl-docx" | "dl-dotx" | "dl-ott" | "dl-html" | "dl-pdf" | "dl-md" | "dl-text" => {
                self.tab = self.prev_tab;
                self.choose_list("f-export", &id[3..], cx);
            }
            "f-tpl" => self.file_view = 8,
            "f-merge" => self.merge_csv(cx),
            "f-html" => self.save_html(cx),
            "f-distill" => {
                self.tab = self.prev_tab;
                self.distill_now();
            }
            _ => {}
        }
    }
}

/// 今日の日付を、形ごとの字にする。**(鍵, 出す字)** の並び。
///
/// 事務の様式は和暦で書くものが多いので、西暦と和暦の両方を出します
/// (2026-08-25 発注者「形式の一覧は必要」)。
/// **自動更新はしません** — 入るのは固定の字です。印刷した日に文書の
/// 日付が変わるのは事故の元で、様式の世界では固定が正です。
///
/// 元号は令和・平成・昭和まで。それより前は西暦のまま出します
/// (様式で使う範囲を超えるので、無理に足しません)。
pub(crate) fn date_shape() -> Vec<(String, String)> {
    let out = std::process::Command::new("date").arg("+%Y %m %d").output();
    let Ok(o) = out else { return Vec::new() };
    if !o.status.success() {
        return Vec::new();
    }
    let t = String::from_utf8_lossy(&o.stdout);
    let mut it = t.split_whitespace().filter_map(|x| x.parse::<i32>().ok());
    let (Some(y), Some(m), Some(d)) = (it.next(), it.next(), it.next()) else {
        return Vec::new();
    };
    let sum = wareki(y, m, d);
    let mut v = vec![
        format!("{y}年{m}月{d}日"),
        format!("{y}/{m:02}/{d:02}"),
        format!("{y}-{m:02}-{d:02}"),
    ];
    if let Some((era, abbrev, year_of)) = sum {
        v.push(format!("{era}{year_of}年{m}月{d}日"));
        v.push(format!("{abbrev}{year_of}.{m}.{d}"));
    }
    v.into_iter().map(|x| (x.clone(), x)).collect()
}

/// 西暦から元号と年を出す。(元号, 略号, 年)。範囲の外なら None
pub(crate) fn wareki(y: i32, m: i32, d: i32) -> Option<(&'static str, &'static str, i32)> {
    // (始まりの年, 月, 日, 元号, 略号)
    const GENERATION: &[(i32, i32, i32, &str, &str)] = &[
        (2019, 5, 1, "令和", "R"),
        (1989, 1, 8, "平成", "H"),
        (1926, 12, 25, "昭和", "S"),
    ];
    for (yy, mm, dd, era, abbrev) in GENERATION {
        if (y, m, d) >= (*yy, *mm, *dd) {
            let n = y - yy + 1;
            // 元年は「1年」ではなく「元年」と書きますが、様式では
            // 数で書くものも多いので数のまま出します
            return Some((era, abbrev, n));
        }
    }
    None
}

impl Writer {
    /// **カーソルの所に脚注の印を入れ、注の文を打つ欄を開く。**
    ///
    /// 印だけの run を作る道が無いので、仮の字(※)を1字入れてから
    /// それを注へ移し、注の中身を空にします。欄で打った文が注になります
    pub(crate) fn footnote_at_cursor(&mut self) {
        self.checkpoint(false); // 脚注(印と文で1手)
        // With a selection the mark stands after it, and the selected text stays (as in Word)
        let end = self.ed.selection().end;
        self.ed.move_to(end, false);
        let at = self.ed.cursor();
        let before = self.ed.text().to_string();
        self.ed.insert("※");
        self.doc.set_body_text(self.ed.text());
        match self.doc.make_footnote(at..at + "※".len(), false) {
            Some(fr) => {
                if let Some(f) = self
                    .doc
                    .footnotes
                    .iter_mut()
                    .find(|f| f.id == fr.id && f.endnote == fr.endnote)
                {
                    typeset::set_paras_text(&mut f.paragraphs, "");
                }
                self.ed = Editor::new(&self.doc.body_text());
                let len = self.ed.text().len();
                self.ed.move_to(at.min(len), false);
                self.relayout();
                self.dirty = true;
                self.fl_ed = Editor::new("");
                self.fl_job = Some(FlJob::Footnote(fr.id));
                self.status = ui::t!("footnote_type_note_press_enter").into();
            }
            None => {
                self.doc.set_body_text(&before);
                self.ed = Editor::new(&before);
                self.ed.move_to(at.min(before.len()), false);
                self.status = ui::t!("cannot_make_footnote_selection").into();
            }
        }
    }

    /// Put the text typed in the box into the footnote (`id`). Returns the message for
    /// the status bar
    pub(crate) fn footnote_write(&mut self, id: &str, text: &str) -> String {
        let Some(f) = self.doc.footnotes.iter_mut().find(|f| f.id == id && !f.endnote) else {
            return ui::t!("no_footnote_found").to_string();
        };
        typeset::set_paras_text(&mut f.paragraphs, text);
        self.dirty = true;
        self.relayout_keep();
        if text.is_empty() {
            ui::t!("footnote_mark_placed_empty").to_string()
        } else {
            ui::t!("footnote_written").to_string()
        }
    }

    /// 表の下に「表 n」の段落を入れる(カーソルが表の中にあるとき)。
    /// 番号は既にある「表 n」の最大 + 1
    pub(crate) fn table_caption(&mut self) {
        let Some((ti, _, _, _, _)) = self.cursor_table() else { return };
        self.switch_target(Target::Body);
        let head = crate::table_caption_head();
        let mut n = 0usize;
        for p in self.doc.paragraphs() {
            let t: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            if let Some(rest) = t.trim().strip_prefix(head) {
                if let Ok(k) = rest.trim().parse::<usize>() {
                    n = n.max(k);
                }
            }
        }
        let label = ui::tf!("table_caption", n + 1).to_string();
        // 表のブロックの直後に段落を差す
        let Some(bi) = self
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, typeset::Block::Table(_)))
            .nth(ti)
            .map(|(i, _)| i)
        else {
            return;
        };
        let cap = typeset::Paragraph {
            align: Align::Center,
            line_spacing: 1.0,
            runs: vec![typeset::Run {
                text: label.clone(),
                size_pt: None,
                font: None,
                fmt: Default::default(),
            }],
            ..Default::default()
        };
        self.doc.insert_block(bi + 1, typeset::Block::Para(cap));
        // 差した段落の頭の位置(前にある段落の字の数から)
        let at: usize = self.doc.blocks[..bi + 1]
            .iter()
            .filter_map(|b| match b {
                typeset::Block::Para(p) => Some(p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1),
                _ => None,
            })
            .sum();
        self.ed = Editor::new(&self.doc.body_text());
        let len = self.ed.text().len();
        self.ed.move_to((at + label.len()).min(len), false);
        self.dirty = true;
        self.relayout();
        self.follow_caret();
        self.status = ui::tf!("inserted_centred_paragraph", label).into();
    }
}

/// 表からグラフの指図(JSON)を組む。1列目が項目名、2列目からが系列。
/// 先頭行の2列目以降が数でなければ見出し行(系列の名前)。
/// 数が1つも無ければ None
pub(crate) fn chart_spec(table: &typeset::Table, font: &str, out: &str) -> Option<String> {
    let text = |c: &typeset::Cellbox| cell_text(c).trim().to_string();
    let num = |t: &str| t.replace([',', '，'], "").trim_end_matches('%').trim().parse::<f64>().ok();
    let rows: Vec<Vec<String>> = table
        .rows
        .iter()
        .map(|r| r.iter().map(text).collect())
        .filter(|r: &Vec<String>| r.iter().any(|t| !t.is_empty()))
        .collect();
    let first = rows.first()?;
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if cols < 2 {
        return None;
    }
    let header = first.iter().skip(1).any(|t| !t.is_empty() && num(t).is_none());
    let body: &[Vec<String>] = if header { &rows[1..] } else { &rows[..] };
    if body.is_empty() {
        return None;
    }
    let esc = |t: &str| t.replace('\\', "\\\\").replace('"', "\\\"");
    let labels: Vec<String> = body
        .iter()
        .map(|r| format!("\"{}\"", esc(r.first().map(String::as_str).unwrap_or(""))))
        .collect();
    let mut series = Vec::new();
    let mut any = false;
    for c in 1..cols {
        let name = if header { first.get(c).cloned().unwrap_or_default() } else { String::new() };
        let values: Vec<String> = body
            .iter()
            .map(|r| match r.get(c).and_then(|t| num(t)) {
                Some(v) => {
                    any = true;
                    format!("{v}")
                }
                None => "null".into(),
            })
            .collect();
        series.push(format!(
            "{{\"name\":\"{}\",\"values\":[{}]}}",
            esc(&name),
            values.join(",")
        ));
    }
    if !any {
        return None;
    }
    Some(format!(
        "{{\"kind\":\"bar\",\"labels\":[{}],\"series\":[{}],\"font\":\"{}\",\"out\":\"{}\"}}",
        labels.join(","),
        series.join(","),
        esc(font),
        esc(out)
    ))
}

impl Writer {
    /// **カーソルの表からグラフを描いて、画像として入れる。** 描くのは
    /// Python(matplotlib)。表の外の段落の下に付く
    pub(crate) fn chart_from_table(&mut self, cx: &mut Context<Self>) {
        let Some((ti, _, _, _, _)) = self.cursor_table() else { return };
        self.flush_target();
        let dir = pyrun::cage_work_dir("chart");
        let out = dir.join("chart.png");
        let font = typeset::font::for_document(None)
            .ok()
            .map(|(fam, _)| fam.path.to_string_lossy().to_string())
            .unwrap_or_default();
        let Some(spec) = self
            .doc
            .tables()
            .nth(ti)
            .and_then(|t| chart_spec(t, &font, &out.to_string_lossy()))
        else {
            self.status = ui::t!("table_has_no_numbers").into();
            return;
        };
        self.status = ui::t!("drawing_chart_from_table").into();
        self.run_py_image(pyrun::CHART_PY, "chart", spec, out, None, cx);
    }

    /// Insert a shape as a shape of the document: a preset shape (`kind` is its prstGeom name)
    /// standing on the page at the caret, which Word, LibreOffice and Euro-Office open as a shape
    /// they can edit (docx `wps:wsp` with `a:prstGeom`, odt `draw:custom-shape`). `name` is the
    /// title shown in the status bar. It is picked after it is put, so it can be moved at once.
    pub(crate) fn shape_image(&mut self, kind: &str, name: &str, _cx: &mut Context<Self>) {
        self.shape_put(kind, name, None, false);
    }

    /// Insert > Shape: the pointer waits for the page. A drag draws the shape from corner to
    /// corner, a plain click puts it in Euro-Office's default size, Esc cancels
    pub(crate) fn shape_draw_start(&mut self, kind: &str, name: &str) {
        if self.code.is_some() {
            self.status = ui::t!("code_view_not_here").into();
            return;
        }
        if self.view_only {
            self.status = self.protection_message().into();
            return;
        }
        self.shape_draw = Some((kind.to_string(), name.to_string()));
        self.shape_draw_rect = None;
        self.status = name.to_string().into();
    }

    pub(crate) fn shape_draw_press(&mut self, x: f32, y_roll: f32) {
        let (page, y) = self.page_of_roll(y_roll);
        self.shape_draw_rect = Some((page, x, y, x, y, y_roll - y));
    }

    pub(crate) fn shape_draw_move(&mut self, x: f32, y_roll: f32) {
        if let Some(r) = self.shape_draw_rect.as_mut() {
            r.3 = x;
            r.4 = y_roll - r.5;
        }
    }

    /// The press is let go: the shape is put where it was drawn (a click is a drag of nothing)
    pub(crate) fn shape_draw_release(&mut self) {
        let (Some((kind, name)), Some((page, x0, y0, x1, y1, _))) = (self.shape_draw.take(), self.shape_draw_rect.take()) else { return };
        let (w, h) = ((x1 - x0).abs(), (y1 - y0).abs());
        let rect = if w < 2.0 && h < 2.0 {
            let (w, h) = crate::shapedefaults::clicked_size(&kind);
            (page, x0, y0, w, h)
        } else {
            (page, x0.min(x1), y0.min(y1), w, h)
        };
        // A line dragged up and to the right (or down and to the left) runs from the lower left
        // to the upper right: `a:xfrm flipV` in docx (ECMA-376 20.1.7.6), mirrored in odt
        let flip_v = matches!(kind.as_str(), "line" | "straightConnector1") && (x1 - x0) * (y1 - y0) < 0.0 && w >= 2.0 && h >= 2.0;
        self.shape_put(&kind, &name, Some(rect), flip_v);
    }

    /// Puts the shape; `rect` is (page, x, y, w, h) in mm, else 50 x 30 mm at the caret
    pub(crate) fn shape_put(&mut self, kind: &str, name: &str, rect: Option<(usize, f32, f32, f32, f32)>, flip_v: bool) {
        if self.code.is_some() {
            self.status = ui::t!("code_view_not_here").into();
            return;
        }
        if self.view_only {
            self.status = self.protection_message().into();
            return;
        }
        self.checkpoint(false);
        let (page, x_mm, y_mm, w, h) = match rect {
            Some(r) => r,
            None => {
                let (x, y, _) = self.caret_xy();
                let page = self.page_offsets.iter().rposition(|o| y + 0.01 >= *o).unwrap_or(0);
                let oy = self.page_offsets.get(page).copied().unwrap_or(0.0);
                let paper = self.page_papers.get(page).copied().unwrap_or(paper::Paper::from_page(&self.pg));
                // A line has no height; any other shape is 50 x 30 mm
                let line = matches!(kind, "line" | "straightConnector1");
                let (w, h) = (50.0f32, if line { 0.0 } else { 30.0 });
                (page, x.min(paper.width_mm - w - 5.0).max(0.0), (y - oy + 6.0).min(paper.height_mm - h - 5.0).max(0.0), w, h)
            }
        };
        let line = matches!(kind, "line" | "straightConnector1");
        let accent = self.doc.theme_colors.get(4).cloned().unwrap_or_else(|| "4472C4".to_string());
        let sp = typeset::DocShape {
            page,
            x_mm,
            y_mm,
            w_mm: w,
            h_mm: h,
            look: book::SheetShape {
                kind: kind.to_string(),
                // Euro-Office's default style: the accent colour with a darker line
                fill: (!line).then(|| accent.clone()),
                line: Some(darker(&accent)),
                line_w: 1.0,
                alpha: 1.0,
                flip_v,
                ..Default::default()
            },
            z: 0,
        };
        self.doc.shapes.push(sp);
        let i = self.doc.shapes.len() - 1;
        self.shape_sel = Some(i);
        self.shape_pick = vec![i];
        self.dirty = true;
        self.lay();
        self.status = name.to_string().into();
    }

    /// Run the bundled Python script on another thread with its instructions (JSON),
    /// and insert the resulting image below the paragraph the cursor is in. On failure
    /// the reason is shown in the status bar. If `w_mm` is given, the image is placed
    /// at that width (the height follows in proportion)
    fn run_py_image(
        &mut self,
        script: &'static str,
        name: &'static str,
        spec: String,
        out: std::path::PathBuf,
        w_mm: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        // The work folder is the one the caller made `out` in (every call of
        // cage_work_dir gives a new folder, so it is not asked for again here)
        let dir = out.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| pyrun::cage_work_dir(name));
        let work = dir.clone();
        let task = cx.background_executor().spawn(async move {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let json_path = dir.join(format!("{name}.json"));
            let py_path = dir.join(format!("{name}.py"));
            let _ = std::fs::remove_file(&out);
            std::fs::write(&json_path, spec)
                .and_then(|_| std::fs::write(&py_path, script))
                .map_err(|_| ui::t!("cant_write_temporary_file").to_string())?;
            let py = pyrun::find_python();
            // The .venv of the binder is shown inside the sandbox (as for equations).
            // A bundled script is ours, so where no sandbox can be built (bwrap
            // cannot make a user namespace, say) it runs with a plain Python, the
            // same as a macro of calc (2026-09-02). Code from elsewhere does not
            // go this way
            let mut c = pyrun::binder_command(&py, &dir, pyrun::work_dir().as_deref(), false, &[]);
            let o = c
                .arg(&py_path)
                .arg(&json_path)
                .output()
                .map_err(|e| ui::tf!("cant_start_python", e).to_string())?;
            if !o.status.success() {
                let err = String::from_utf8_lossy(&o.stderr);
                let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
                return Err(if err.contains("No module named") {
                    ui::tf!("matplotlib_missing_install", pyrun::pip_hint("matplotlib")).to_string()
                } else {
                    ui::tf!("python_could_not_draw", last).to_string()
                });
            }
            if out.exists() {
                Ok(out)
            } else {
                Err(ui::t!("python_left_no_picture").to_string())
            }
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(p) => {
                        // ボタンの外(別のスレッドの帰り)なので、命令の旗を倒して控える
                        this.acted = false;
                        this.switch_target(Target::Body);
                        this.insert_image_with(&p, w_mm);
                        this.acted = false;
                    }
                    Err(e) => this.status = e.into(),
                }
                cx.notify();
            });
            // The picture has been read into the document (or the run failed):
            // the work folder is not needed any more
            let _ = std::fs::remove_dir_all(&work);
        })
        .detach();
    }
}

impl Writer {
    /// **端末のパネルを出す・閉じる。** 最初に開く時にシェルを起こす(開いている
    /// 文書のフォルダで)。閉じてもシェルは生かしておく
    pub(crate) fn toggle_terminal(&mut self, cx: &mut Context<Self>) {
        if self.terminal_open {
            self.terminal_open = false;
            return;
        }
        if self.terminal.is_none() {
            let cwd = self.path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()));
            let us = self.ui_scale;
            let t = cx.new(|cx| term::TermView::new(cwd, us, cx));
            if let Some(e) = t.read(cx).error() {
                self.status = format!("{} — {e}", ui::t!("terminal_cannot_start")).into();
                return;
            }
            self.terminal = Some(t);
        }
        self.terminal_open = true;
        self.terminal_focus = true;
    }
}

/// A colour (RRGGBB) a quarter darker: the line of a shape that has a fill
fn darker(rgb: &str) -> String {
    let v = u32::from_str_radix(rgb.trim_start_matches('#'), 16).unwrap_or(0x4472C4);
    let k = |c: u32| ((c & 0xFF) as f32 * 0.75).round() as u32;
    format!("{:02X}{:02X}{:02X}", k(v >> 16), k(v >> 8), k(v))
}

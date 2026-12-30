//! **盤面の状態。** シート・undo・選択・並べ替え・貼り付け。

use crate::*;

/// The setting of the math autocorrect (on, unless `settings.toml` says "0").
pub(crate) fn autocorrect_setting() -> bool {
    ui::settings::get("math_autocorrect").is_none_or(|v| v != "0")
}

impl Calc {
    /// **いま押せるか**(2026-08-21 の B-5「灰色をボタン単位に」)。
    ///
    /// `ready` は「作ってあるか」で、こちらは「**いまの状況で意味があるか**」
    /// です。絞り込みが掛かっていないのに「フィルターを解除」が黒いと、
    /// 押してから「掛かっていません」と言われることになります。
    /// *できないものを、できるように見せない* の一段細かい形です。
    ///
    /// **判定を新しく考えません。** 既に画面のどこかで数えている物だけを
    /// 使います。ここで独自の条件を書くと、腕の側と食い違ったときに
    /// 「黒いのに断られる」「灰色なのに押せば動く」が起きます。
    pub(crate) fn can_press(&self, id: &str) -> bool {
        match id {
            // Euro-Office enables Clear filter only while a filter is applied
            // (Toolbar.js: ruleDelFilter, `asc_getIsApplyAutoFilter`): a filter that is
            // set but has no condition yet does not count
            "clear-filter" => self.filter_active(),
            // Euro-Office disables Breaks while the active cell is A1 and the sheet has no
            // page break (sdkjs `asc_GetPageBreaksDisableType`: `all`)
            "pagebreak" => {
                let sh = self.sheet();
                !(self.cursor == Pos::new(0, 0) && sh.row_breaks.is_empty() && sh.col_breaks.is_empty())
            }
            // Text to columns takes one column (Euro-Office DataTab.js lock: multiselectCols)
            "text-column" => {
                let (a, b) = self.sel_rect();
                // A merged cell on its own spans its columns (A1:D1 here)
                let (a, b) = match self.merge_of(self.cursor).filter(|_| self.anchor.is_none()) {
                    Some(m) => m,
                    None => (a, b),
                };
                a.col == b.col
            }
            // Sheet View lists the hidden sheets, so it waits until one is hidden
            "sheet-view" => self.book.sheets.iter().any(|s| s.hidden),
            // トレースの矢印が出ているときだけ
            "remove-arrows" | "remove-arrows-now" => !self.trace.is_empty(),
            // Euro-Office dims the arrange buttons of the Layout tab until a picture or a
            // shape is selected (Toolbar.js: lockToolbar with selRange)
            "img-movefrwd" | "img-movebkwd" | "img-align" | "img-group" | "shapes-merge" => {
                self.shape_sel.is_some() || self.img_sel.is_some() || !self.shape_multi.is_empty()
            }
            _ => true,
        }
    }

    /// **控えを取る頃合いか**(2026-08-21)。統合アプリが全部のタブを
    /// 見て回るので、判定はここに出します。
    ///
    /// *前は見張りが `run()` の中にありました* — 単体を起こしたときしか
    /// 動かず、**配っている aiseed-office では控えが1つも取れていません
    /// でした**(実機で確かめた)。
    pub fn recover_due(&self) -> bool {
        self.recover_secs > 0
            && self.dirty
            && self.recover_at.elapsed().as_secs() >= self.recover_secs
    }

    /// 見に行く間隔(控えの間隔より細かく。ただし毎秒は回さない)
    pub fn recover_poll(&self) -> u64 {
        self.recover_secs.clamp(5, 30)
    }

    /// 控えを取る(原本は上書きしません)
    pub fn take_recover(&mut self, cx: &mut Context<Self>) {
        self.write_recover(cx);
    }

    /// **書きかけがあるか**(`officework` が持ち替えの前に聞きます)。
    /// ブックは1冊なので、この画面の `dirty` がそのまま答えです
    pub fn has_unsaved(&self) -> bool {
        self.dirty
    }

    /// Show a message in the status bar (used to say why a switch was refused).
    pub fn say(&mut self, msg: impl Into<gpui::SharedString>) {
        self.status = msg.into();
    }

    /// **`officework` の中に埋め込まれたと伝える**(統合の段1)。
    ///
    /// これを立てると、一覧のクリックは自分で開かず `open_request` に置きます。
    pub fn set_embedded(&mut self) {
        self.embedded = true;
    }

    /// **いまファイルのページを出しているか**(統合の段8)。
    ///
    /// 埋め込みのときは、このページを描くのは aiseed-office です。
    /// 左の列は aiseed-office が持ち、右側だけ [`Self::file_pane`] で返します
    pub fn on_file_page(&self) -> bool {
        self.tab == 0
    }

    /// **ボタンの場所の控え**(点検の道具が座標を当てずに押せるように)。
    ///
    /// aiseed-office がファイルのページを描くとき、左の列の位置を控えるのは
    /// この箱です。渡さないと、実機の点検が座標を当てるしかなくなります
    /// (2026-09-04。統合の段8)
    pub fn btn_boxes(&self) -> ui::filemenu::Boxes {
        self.btn_box.clone()
    }

    /// **いま選んでいるリボンの段**(`officework` が画面をまたいで持ち越す)。
    /// **入切のボタンが、いま入っているか**(2026-08-21 発注者
    /// 「押せるボタンだけでなくトグルボタンを作って」)。
    ///
    /// 入っている物は押された形で描きます。*見れば分かる*ようにするためで、
    /// 押してみないと分からない、をやめます。
    pub(crate) fn is_on(&self, id: &str) -> bool {
        match id {
            "formula-bar" => self.show_formula_bar,
            "show-toolbar" => self.show_toolbar,
            "print-gridlines" => self.sheet().print_gridlines,
            // Locked cell: the cell under the cursor is locked (the default) unless it was released
            "cell-lock" => !self.sheet().get(self.cursor).is_some_and(|c| c.fmt.unlocked),
            // Hidden formulas: the cell under the cursor has its formula hidden
            "cell-hide-formula" => self.sheet().get(self.cursor).is_some_and(|c| c.fmt.formula_hidden),
            "print-headings" => self.sheet().print_headings,
            "show-zeros" => self.show_zeros,
            "show-gridlines" => self.gridlines,
            "show-headings" => self.show_headers,
            "show-left" => self.left_open,
            "show-right" => self.right_open,
            // 印が付いている間は押された形(2026-08-21 の D群)
            "dv-mark" => !self.dv_marks.is_empty(),
            // 分割している間は押された形(2026-08-21 の D群)
            "split" => self.split.is_some(),
            "darkmode" => self.dark,
            // The active cell shows its phonetic guide
            "phonetic-show" => self.sheet().phonetic_show.contains(&self.cursor),
            _ => false,
        }
    }

    pub fn ribbon_tab(&self) -> usize {
        self.tab
    }

    /// リボンの段を選ぶ。**この画面に無い段は動かしません**。
    pub fn set_ribbon_tab(&mut self, i: usize) {
        if i < ui::ribbon::calc_tabs().len() {
            self.tab = i;
            self.part_leave_file_tab();
        }
    }

    /// 画面が暗い側か(`officework` がタブの行の色を合わせるのに使う)。
    pub fn is_dark(&self) -> bool {
        self.dark
    }

    /// **いま開いているファイルの道**(`officework` がタブを引き当てるのに使う)。
    /// まだ名前が無ければ `None` です。
    pub fn opened_path(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }

    /// The file whose name the title and the tab show: the saved path, else the old-format
    /// file or the template the workbook was opened from.
    pub fn shown_path(&self) -> Option<&std::path::Path> {
        self.path.as_deref().or(self.shown_src.as_deref())
    }

    /// **このブックを開く**(`officework` が頼む口。統合の段1)。
    pub fn open_path(&mut self, p: PathBuf) {
        self.open(p);
    }

    /// **いま開いているフォルダ。** 右パネルのファイル一覧が並べる場所です。
    /// 開いているブックの親を使い、無ければ前に使ったフォルダです。
    /// パネルに焦点があり、木への打鍵を受けるか。編集の小窓が開いている
    /// 間は受けない(矢印はそちらの物)
    pub(crate) fn fl_takes_keys(&self) -> bool {
        self.fl_focus
            && self.right_open
            && self.right_face == 2
            && self.macro_dlg.is_none()
            && self.fn_args.is_none()
            && self.fn_dlg.is_none()
            && self.fl_job.is_none()
    }

    /// 木で選ばれている物を開く(Enter)。フォルダなら開閉
    pub(crate) fn fl_open_selected(&mut self) {
        let Some(p) = self.fl_tree.selected.clone() else { return };
        if p.is_dir() {
            self.fl_tree.toggle(&p);
            return;
        }
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let kind = ui::folder::kind_of(&name);
        self.remember_folder();
        if !kind.can_open() {
            self.status = ui::open_listed_file(&p).into();
            return;
        }
        if self.embedded || kind.is_doc() {
            self.open_request = Some(p);
        } else {
            self.open(p);
        }
    }

    /// **一覧の仕事を始める。** 名前を打つ欄を出します(2026-08-26)。
    pub(crate) fn fl_start(&mut self, job: crate::FlJob) {
        use crate::FlJob as J;
        let (preamble, guide) = match &job {
            J::NewFolder => (String::new(), ui::t!("type_name_new_folder").to_string()),
            J::NewSheet => (String::new(), ui::t!("type_name_new_sheet").to_string()),
            J::Rename(p) => (
                p.file_name().unwrap_or_default().to_string_lossy().to_string(),
                ui::t!("type_new_name_press").to_string(),
            ),
            J::Delete(p) => (
                String::new(),
                ui::tf!("delete_enter_delete_esc",
                        p.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string(),
            ),
        };
        // **calc の「打って Enter」の口に乗せます**(`finish_prompt`)。
        // 自前の欄を足すと、Esc と打鍵の行き先を2重に持つことになります
        self.fl_job = Some(job);
        self.prompt = Some(("fl-name", Editor::new(&preamble)));
        self.status = guide.into();
    }

    /// **一覧の仕事を実行する。** 断られたら欄を開いたままにします。
    pub(crate) fn fl_commit(&mut self, name: String) {
        use crate::FlJob as J;
        let Some(job) = self.fl_job.clone() else { return };
        let now = self.folder();
        let result: Result<String, String> = match &job {
            J::NewFolder => match now {
                Some(d) => ui::folder::make_folder(&d, &name).map(|p| {
                    ui::tf!("created",
                        p.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string()
                }),
                None => Err(ui::t!("no_folder_open").to_string()),
            },
            J::NewSheet => match now {
                Some(d) => {
                    // **拡張子は付けます。** `.sheet.adoc` でないと表として開きません
                    let t = name.trim();
                    let n = if t.ends_with(".sheet.adoc") {
                        t.to_string()
                    } else {
                        format!("{}.sheet.adoc", t.trim_end_matches(".adoc"))
                    };
                    let title = t.trim_end_matches(".sheet.adoc").trim_end_matches(".adoc");
                    ui::folder::make_file(&d, &n, &format!("= {title}\n"))
                        .map(|p| ui::tf!("created",
                            p.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string())
                }
                None => Err(ui::t!("no_folder_open").to_string()),
            },
            J::Rename(from) => ui::folder::rename_to(from, &name).map(|to| {
                if self.path.as_deref() == Some(from.as_path()) {
                    self.path = Some(to.clone());
                    if let Some(s) = self.seen.as_mut() {
                        s.moved(from, &to);
                    }
                }
                ui::tf!("renamed",
                    to.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string()
            }),
            J::Delete(path) => {
                // **開いたままの物は消しません**(文章の画面と同じ)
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
            Err(e) => self.status = e.into(),
        }
    }

    /// **フォルダを開く。** 文章の画面の `Writer::show_folder` と同じ物
    /// (手引き `docs/ja/commands/ファイル/フォルダーを開く.adoc`)。
    ///
    /// 綴りはフォルダなので、開くと*右の一覧にフォルダの中身*が出ます。
    /// 綴りの `.venv` を Python の第一候補にするのも同じで、
    /// 同じフォルダを見ている道具が同じ Python を使うようにするためです。
    pub(crate) fn show_folder(&mut self, dir: PathBuf) {
        // **選んだことを覚えます**(2026-08-26)
        self.chosen_folder = Some(dir.clone());
        ui::settings::set("folder", &dir.display().to_string());
        pyrun::set_work_dir(Some(dir.clone()));
        self.right_open = true;
        self.right_face = 2; // フォルダの中身
        self.status =
            ui::tf!("opened_pick_file_list", dir.display().to_string())
                .into();
    }

    /// 一覧に出すフォルダ。**人が選んだ物がいちばん強い**(2026-08-26)
    pub(crate) fn folder(&self) -> Option<PathBuf> {
        if let Some(d) = self.chosen_folder.as_ref().filter(|d| d.is_dir()) {
            return Some(d.clone());
        }
        if let Some(p) = self.path.as_ref().and_then(|p| p.parent()) {
            return Some(p.to_path_buf());
        }
        ui::settings::get("folder").map(PathBuf::from).filter(|p| p.is_dir())
    }

    /// フォルダを覚える(次に起動したときここを開きます)。
    pub(crate) fn remember_folder(&self) {
        // **埋め込みのときは書きません**(統合の段4)。開いていた場所を
        // 覚えるのは aiseed-office の `session.txt` の仕事になりました。
        // 両方が書くと、食い違ったときにどちらが正しいか誰にも言えません
        if self.embedded {
            return;
        }
        if let Some(d) = self.folder() {
            ui::settings::set("folder", &d.display().to_string());
            // **綴りの .venv を Python の第一候補に**(writer と同じ)
            pyrun::set_work_dir(Some(d.clone()));
        }
    }

    /// The identity of this book tab (see `ops::next_tab_id`)
    pub fn tab_id(&self) -> u64 {
        self.tab_id
    }

    pub fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Calc {
        #[cfg(test)]
        crate::tests::scratch_home();
        let mut c = Calc {
            tab_id: ops::next_tab_id(),
            press: None,
            keys: None,
            keys_busy: false,
            last_tab: None,
            enter_up: false,
            focus: cx.focus_handle(),
            book: Book::new(),
            active: 0,
            cursor: Pos::new(0, 0),
            anchor: None,
            sel_box: None,
            edit_rich: None,
            drag: None,
            size_drag: None,
            head_drag: None,
            img_cache: Default::default(),
            cut_pictures: Default::default(),
            find_term: None,
            pivot_pend: None,
            pivot_suggests: Vec::new(),
            sort_pend: None,
            pick_note: None,
            pivot_flt: None,
            pivot_one_step: false,
            dedup_pend: None,
            cond_pend: None,
            import_pend: None,
            border_pal: None,
            border_sub: None,
            border_style_only: false,
            rec: None,
            rec_fmt_partial: false,
            rec_sel: None,
            rec_sheets: Vec::new(),
            rec_paused: false,
            fill_drag: None,
            pane_box: std::cell::Cell::new((0.0, 0.0, 0.0, 0.0)),
            ime_told: std::cell::Cell::new(None),
            pop_at: None,
            open_btn: None,
            tab_first: 0,
            more_open: false,
            msg_box: None,
            pop_press: None,
            pop_prev: Default::default(),
            gallery_open: false,
            sort_dlg: None,
            form: None,
            ranges_open: Default::default(),
            filter_sub: 0,
            vbar: ui::scrollbar::BarState::new(),
            thin_filter: ui::thinbar::ThinBar::new(),
            thin_fn: ui::thinbar::ThinBar::new(),
            thin_ac: ui::thinbar::ThinBar::new(),
            hbar: ui::scrollbar::BarState::new(),
            zoom_open: false,
            filter_backup: None,
            fbar_expand: false,
            sb_show: [true; 6],
            menu_direct: false,
            edits: 0,
            long_warned: Default::default(),
            long_check: false,
            fmt_refusal: None,
            btn_box: Rc::new(std::cell::RefCell::new(HashMap::new())),
            pop_btn_w: std::cell::Cell::new(0.0),
            pop_top: std::cell::Cell::new(0.0),
            fonts_want: Default::default(),
            fonts_added: Default::default(),
            fonts_key: None,
            font_name: typeset::font::for_document(None)
                .map(|(fam, _)| gpui::SharedString::from(fam.name.clone()))
                .unwrap_or_else(|_| "Noto Sans JP".into()),
            pen_style: book::BStyle::default(),
            pen_color: None,
            pen_theme: None,
            hf_pend: None,
            name_new: None,
            brush: None,
            brush_paint: None,
            menu_head: None,
            menu_rib: None,
            menu_rib_at: (0.0, 0.0),
            root_origin: Default::default(),
            root_w: Default::default(),
            slicers: Vec::new(),
            slicer_sel: 0,
            slicer_cfg: false,
            slicer_drag: None,
            show_comments: true,
            cm_hover: None,
            cm_pin: None,
            cm_card_rect: std::cell::Cell::new(None),
            // 器は settings.toml。書いていなければ入(綴りは "0" で切)
            autocorrect: autocorrect_setting(),
            comment_list: None,
            key_hint: None,
            alt_armed: false,
            pick_paths: Vec::new(),
            encrypt_pw: None,
            pw_pending: None,
            pw_recover: None,
            recovered_from: None,
            pw_first: None,
            damaged: Vec::new(),
            seen: None,
            reading: None,
            save_hint: None,
            want_xlsx: false,
            shown_src: None,
            chart_dest: None,
            repair_pend: None,
            goal: None,
            py_spills: Default::default(),
            udf_stamp: Default::default(),
            udf_busy: false,
            macro_dlg: None,
            rpc_batch: false,
            trace: Vec::new(),
            trace_prec: true,
            my_lock: None,
            template_src: None,
            locked_by: None,
            shape_sel: None,
            rsel: None,
            rdrag: None,
            grabbed: false,
            shape_edit: None,
            shape_drag: None,
            shape_rot: None,
            point_edit: None,
            pt_drag: None,
            shape_multi: Vec::new(),
            menu_shape: false,
            shape_clip: None,
            shape_clip_live: false,
            dt_col: None,
            track_from: None,
            img_sel: None,
            img_drag: None,
            wheel: (0.0, 0.0),
            view_w_px: 0.0,
            view_h_px: 0.0,
            edit_armed: false,
            edit_enter: false,
            typed: Default::default(),
            ref_kb: None,
            edit_drag: 0,
            caret_on: true,
            caret_sig: Default::default(),
            rot_cache: Default::default(),
            bar_edit: false,
            edit_hit: Default::default(),
            shape_hit: Default::default(),
            bar_hit: Default::default(),
            bar_box: Rc::new(std::cell::Cell::new((0.0, 0.0, 0.0, 0.0))),
            name_edit: None,
            zoom_typing: false,
            pick_checked: Vec::new(),
            fn_dlg: None,
            fn_args: None,
            ref_pick: None,
            quit_ask: false,
            folder_notice_closed: None,
            menu_at: None,
            menu_sub: None,
            pick: None,
            pick_kind: "value",
            pick_filter: None,
            pick_sel: 0,
            pick_kbd: false,
            sheet_menu_at: None,
            fmt_panel: None,
            prompt: None,
            prop_add: None,
            pw_show: false,
            show_formulas: false,
            view: Pos::new(0, 0),
            frozen: None,
            freeze_shadow: true,
            split: None,
            split_view: Pos::new(0, 0),
            auto_filter: None,
            more_filters: Vec::new(),
            large_kept: Vec::new(),
            filter_vals_cache: std::cell::RefCell::new(None),
            filter_file_rows: false,
            filter_panel: None,
            dv_dlg: None,
            ui_scale: ui::ui_scale(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            sheet_ui: Vec::new(),
            clip: None,
            clip_cells: None,
            clip_ph: Vec::new(),
            clip_range: None,
            clip_cut: false,
            gridlines: true,
            input: Editor::new(""),
            input_base: String::new(),
            path: None,
            status: "".into(),
            status_seen: None,
            notes: Vec::new(),
            dirty: false,
            msg_yes: None,
            msg_info: false,
            split_pending: None,
            tab: 1, // ファイルは全面ページになったので、開きはホーム
            prev_tab: 1,
            hover_hint: None,
            file_view: 0,
            print: None,
            pdf_opts: None,
            zoom: 1.0,
            show_formula_bar: true,
            show_toolbar: true,
            tb_peek: false,
            show_headers: true,
            show_zeros: true,
            show_breaks: false,
            page_preview: false,
            // 既定は5分。JO_RECOVER_SECS で縮められる(点検と、
            // 落ちやすい環境での駆け込み用)
            recover_secs: std::env::var("JO_RECOVER_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(300),
            recover_at: std::time::Instant::now(),
            csv_kind: "utf_8_bom_comma",
            sym_quick: Vec::new(),
            sym_menu: None,
            recent_fonts: Vec::new(),
            dark: ui::dark_at_start(),
            auto_calc: true,
            watch: Vec::new(),
            dv_marks: Vec::new(),
            left_open: false,
            right_open: false,
            terminal: None,
            terminal_open: false,
            terminal_focus: false,
            py_picking: None,
            chosen_folder: None,
            fl_job: None,
            fl_tree: ui::tree::Tree::default(),
            fl_focus: false,
            right_face: 0,
            last_font_color: Some("FF0000".into()),
            last_border: "outline".into(),
            last_vert: "sub",
            last_fill_color: Some("FFFF00".into()),
            recent_colors: Vec::new(),
            sp: Default::default(),
            sp_focus: false,
            sheet_menu_x: 0.0,
            open_request: None,
            open_dialog_request: false,
            folder_search_request: false,
            server_ask: None,
            embedded: false,
            part: None,
            tool: None,
            ink_cur: None,
            shape_pending: None,
            shape_rubber: None,
        };
        if let Some(p) = path {
            c.open(p);
        } else {
            // 新規は空白のブック(発注者 2026-08-06。見本を入れない —
            // 試験は自前で表を作り、触れる見本は sample/*.xlsx にある)
            c.status = ui::t!("pick_cell_type_enter").into();
        }
        c.sync_input();
        // 読み取り専用の勧めは、開いたときに言わないと意味がない
        if c.book.read_only_rec {
            c.status = ui::t!(
                "book_suggests_read_only"
            )
            .into();
        }
        // **前回落ちた跡があれば黙っていない。** 自動復旧の控えが
        // 残っているのは、前回きちんと保存せずに終わったということ
        let stale = Self::stale_recovers();
        if !stale.is_empty() {
            c.status = ui::tf!(
                "books_ended_without_saving",
                stale.len()
            )
            .into();
        }
        // settings.toml の key.* に読めない行があれば、開いた時に言う
        // (黙って捨てると、効かない理由を利用者が探せない)
        if let Some(w) = ui::key_warnings().first() {
            c.status = w.clone().into();
        }
        c.start_caret_blink(cx);
        c
    }

    pub(crate) fn sheet(&self) -> &book::Sheet {
        &self.book.sheets[self.active]
    }
    pub(crate) fn sheet_mut(&mut self) -> &mut book::Sheet {
        let a = self.active;
        &mut self.book.sheets[a]
    }

    /// The cell of the active sheet as the screen shows it. A large-table sheet has no
    /// cells, so the cell is made from the column store and the column's format; an
    /// ordinary sheet lends its own cell. Every reader that shows or copies a cell
    /// uses this instead of `sheet().get(p)`.
    pub(crate) fn shown_cell(&self, p: Pos) -> Option<std::borrow::Cow<'_, book::Cell>> {
        crate::util::shown(self.sheet(), p)
    }

    /// 参照の見せ方(R1C1 のときはカーソル基準の R[..]C[..] に)
    pub(crate) fn ref_disp(&self, p: Pos) -> String {
        if self.book.r1c1 {
            book::formula_to_r1c1(&p.a1(), self.cursor)
        } else {
            p.a1()
        }
    }

    /// 記録に1行足す(記録していなければ何もしない)。
    /// **Python の言葉で書く** — officework.app.sheet(xlwings 流)の形。
    /// 記録した物がそのまま走るのが要件なので、画面の言葉に訳さない
    pub(crate) fn rec_line(&mut self, line: String) {
        // While recording is paused, what is done is not written
        if self.rec_paused {
            return;
        }
        // **選んでいる所が変わっていたら、先に選択の行を置く**(2026-08-16
        // 発注者「セルの選択等セル操作についても同じ」)。矢印キーやマウスの
        // 一手ごとに書くと洪水になるので、**何かを記録する直前に**、前に
        // 書いた選択と違っていたら1行入れる。Excel の記録も選択を残す
        if self.rec.is_some() {
            let (a, b) = self.sel_rect();
            let now = if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) };
            if self.rec_sel.as_deref() != Some(now.as_str()) {
                let sheet = self.book.sheets[self.active].name.clone();
                let v = sheet_var(&sheet);
                if let Some(r) = &mut self.rec {
                    r.push(format!("s{v}[{now:?}].select()"));
                }
                self.rec_note_sheet(&sheet);
                self.rec_sel = Some(now);
            }
        }
        // A line that starts with `s`, `s_Data`, ... refers to a sheet: remember which
        if self.rec.is_some() {
            self.rec_note_line(&line);
        }
        if let Some(r) = &mut self.rec {
            // 同じ行が続くのは押し間違い(太字を2回など)。畳まない —
            // **打った通りを残す**のが記録で、整えるのは人の仕事
            r.push(line);
        }
    }

    /// Remember a sheet the recording refers to.
    fn rec_note_sheet(&mut self, name: &str) {
        if !self.rec_sheets.iter().any(|n| n == name) {
            self.rec_sheets.push(name.to_string());
        }
    }

    /// The sheet a recorded line starts with (`s["A1"]...` is Sheet1,
    /// `s_Data["A1"]...` the sheet Data), looked up among the sheets as they
    /// are now. A sheet renamed later keeps the name it had when it was recorded.
    fn rec_note_line(&mut self, line: &str) {
        let Some(rest) = line.strip_prefix('s') else { return };
        let var: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !matches!(rest[var.len()..].chars().next(), Some('[') | Some('.')) {
            return;
        }
        let name = self
            .book
            .sheets
            .iter()
            .map(|sh| sh.name.clone())
            .find(|n| sheet_var(n) == var);
        if let Some(n) = name {
            self.rec_note_sheet(&n);
        }
    }

    /// セルへの書き込みを記録する。値は Python のリテラルにする
    pub(crate) fn rec_set(&mut self, p: Pos, text: &str) {
        if self.rec.is_none() || self.rec_paused {
            return;
        }
        let sheet = self.book.sheets[self.active].name.clone();
        let lit = if text.is_empty() {
            "None".to_string()
        } else if text.starts_with('=') {
            py_str(text)
        } else if text.parse::<f64>().is_ok() && !text.contains(['_', 'n', 'N', 'i', 'I']) {
            text.to_string()
        } else {
            py_str(text)
        };
        self.rec_line(format!("s{}[{:?}].value = {}", sheet_var(&sheet), p.a1(), lit));
    }

    /// 記録を始める(前の記録は捨てる)
    pub(crate) fn rec_start(&mut self) {
        self.rec = Some(Vec::new());
        self.rec_sel = None;
        self.rec_sheets.clear();
        self.rec_paused = false;
        self.status = ui::t!(
            "recording_started_what_becomes"
        )
        .into();
    }

    /// Stop recording and return the recording as a macro module that runs as it stands.
    ///
    /// The module has the header (what was recorded and where) as its docstring,
    /// then `def main():` which attaches to the book that is open in calc
    /// (`officework.app.sheet`, the way a hand-written macro does), binds a variable
    /// to each sheet the lines refer to, and then the recorded lines.
    /// On 2026-08-16 the recording was made only a description (it opened the
    /// book with `xw.Book(path)`, which calc refuses while it has the book open);
    /// attaching to the live book does not have that problem. A line for an
    /// operation Python cannot do yet stays a comment.
    pub(crate) fn rec_stop(&mut self) -> Option<String> {
        let lines = self.rec.take()?;
        self.rec_paused = false;
        let sheet = self.book.sheets[self.active].name.clone();
        // 何をどこで記録したかは**記録の一部**。まだファイルになっていない
        // ブックは行ごと出さない(空の「ブック:」を出すくらいなら黙る。
        // 訳の鍵も増やさない — これは画面ではなくファイル)
        let book = self
            .path
            .as_ref()
            .map(|p| format!("ブック: {}\n", p.display()))
            .unwrap_or_default();
        let mut out = format!(
            "\"\"\"シートの操作の記録。\n\n{book}シート: {sheet}\n\"\"\"\n\nfrom officework.app import sheet as xw\n\n\ndef main():\n    b = xw.Book.attach()\n"
        );
        // One variable per sheet, in the order the lines came
        for name in std::mem::take(&mut self.rec_sheets) {
            out.push_str(&format!("    s{} = b.sheets[{}]\n", sheet_var(&name), py_str(&name)));
        }
        if lines.is_empty() {
            out.push_str("    # 記録された操作はありません\n");
        } else {
            for l in &lines {
                out.push_str("    ");
                out.push_str(l);
                out.push('\n');
            }
        }
        Some(out)
    }

    /// The text the input box shows for a cell: the cell as it is edited, in the notation the
    /// workbook shows (R1C1, the braces of an array formula)
    pub(crate) fn input_text_of(&self, at: Pos) -> String {
        let mut s = self.edit_text(at);
        // R1C1: 見せるときだけ変換(中身は A1 のまま)
        if self.book.r1c1 {
            if let Some(body) = s.strip_prefix('=') {
                s = format!("={}", book::formula_to_r1c1(body, at));
            }
        }
        // **昔ながらの配列数式は { } で囲んで見せる。** 普通の式と
        // 見分けがつかないと、直そうとして Enter で潰してしまう
        if self.sheet().cse.contains_key(&at) && s.starts_with('=') {
            s = format!("{{{s}}}");
        }
        s
    }

    /// The input box still holds what it was loaded with, but the cell has been changed by
    /// something else (a command that writes cells). Writing the box back would put the old value
    /// over the new one, so the box has to be loaded again.
    pub(crate) fn input_is_stale(&self) -> bool {
        self.input.text() == self.input_base && self.input_text_of(self.active_cell()) != self.input_base
    }

    /// Loads the box again when a command changed the cell behind it (see `input_is_stale`)
    pub(crate) fn refresh_stale_input(&mut self) {
        if self.input_is_stale() {
            self.load_input();
        }
    }

    pub(crate) fn sync_input(&mut self) {
        self.load_input();
        self.input_messages();
    }

    fn load_input(&mut self) {
        let at = self.active_cell();
        let s = self.input_text_of(at);
        self.input_base = s.clone();
        // The runs of a cell with rich text, for the buttons that format a part of the text
        self.edit_rich = self
            .sheet()
            .rich_runs
            .get(&at)
            .filter(|rs| rs.iter().map(|r| r.text.as_str()).collect::<String>() == s)
            .map(|rs| (self.active, at, richedit::RichEdit::from_runs(rs)));
        self.input = Editor::new(&s);
        self.typed_begin(true);
        self.edit_armed = false; // セルを移った=編集は仕切り直し
        self.edit_enter = false;
        self.bar_edit = false;
        *self.bar_hit.borrow_mut() = None;
        if self.pick_kind == "fn-complete" {
            self.close_pick(); // 補完の一覧も畳む
        }
    }

    fn input_messages(&mut self) {
        let at = self.active_cell();
        // 入力メッセージ付きの規則のセルに乗ったら、その説明を出す
        if let Some((t, m)) = self
            .sheet()
            .validation_at(at)
            .and_then(|v| v.input_msg.clone())
        {
            self.status = if t.is_empty() {
                m.into()
            } else if m.is_empty() {
                t.into()
            } else {
                format!("{t}: {m}").into()
            };
        } else if let Some(i) = self.pivot_at(self.cursor) {
            // ピボットに乗ったら、名前と操作の場所を言う(文脈タブの案内)
            let name = self.book.pivots[i].name.clone();
            self.status = ui::tf!(
                "use_pivot_table_tab",
                if name.is_empty() { ui::t!("pivot").to_string() } else { name }
            )
            .into();
        }
    }

    /// 数式バーの内容をセルに入れて再計算する。
    /// いまの表を控える(次の操作を戻せるように)。やり直しの控えは捨てる。
    pub(crate) fn checkpoint(&mut self) {
        self.checkpoint_sheet(self.active);
    }

    /// The same as [`Self::checkpoint`] for any sheet (the menu of a sheet tab works on
    /// a sheet that is not the shown one)
    pub(crate) fn checkpoint_sheet(&mut self, i: usize) {
        if i == self.active {
            self.mirror_frozen();
        }
        let before = self.book.sheets[i].clone();
        self.push_undo_sheet(i, before);
    }

    /// Puts sheet `before` (as sheet `i` was) on the undo list. For an operation that makes its
    /// copy first and finds only afterwards whether it is refused.
    pub(crate) fn push_undo_sheet(&mut self, i: usize, before: book::Sheet) {
        self.edits += 1;
        self.long_check = true;
        let mut step = vec![crate::UndoStep::WholeBook(i, Box::new(before))];
        // The pivot tables go with the step, so that Undo brings back their settings as well
        if !self.book.pivots.is_empty() || !self.book.carried_pivots.is_empty() {
            step.push(self.pivot_step(i));
        }
        self.undo_stack.push(step);
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.trim_large_undo();
    }

    /// **触るセルだけを控える。** シートを丸ごと写しません
    /// (2026-08-31 発注者)。20 万セルの表で、丸ごとの写しは1回 36ms
    /// 掛かっていました。
    ///
    /// 使えるのは**セルの中身しか変えない操作**です。列幅・結合・
    /// 入力規則のように構造が動く操作は [`checkpoint`](Self::checkpoint) で
    /// 丸ごと控えます。
    pub(crate) fn checkpoint_cells(&mut self, a: Pos, b: Pos) {
        self.edits += 1;
        self.long_check = true;
        let sh = &self.book.sheets[self.active];
        let mut cells = Vec::with_capacity(((b.row - a.row + 1) * (b.col - a.col + 1)) as usize);
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                let p = Pos::new(r, c);
                cells.push((p, crate::util::shown(sh, p).map(|c| c.into_owned())));
            }
        }
        // The heights of the rows too (typing can make a row taller), with the automatic ones: a
        // height put back without its mark would count as set by hand
        let height: Vec<(u32, Option<f32>, Option<f32>)> = (a.row..=b.row)
            .map(|r| (r, sh.row_height.get(&r).copied(), sh.row_height_auto.get(&r).copied()))
            .collect();
        let ph: Vec<(Pos, Option<book::PhData>)> = cells.iter().map(|(p, _)| (*p, sh.ph_get(*p))).collect();
        self.undo_stack.push(vec![crate::UndoStep::Changes(self.active, cells, height, ph)]);
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// 全シートを1手として控える(Python の実行など、どこを変えるか
    /// 分からない操作の前に)。
    /// A step of Undo that holds the protection of the workbook structure as well as the shown
    /// sheet (the flag and its password belong to the book, not to a sheet)
    pub(crate) fn checkpoint_lock(&mut self) {
        self.checkpoint();
        let flag = crate::UndoStep::LockStructure(self.active, self.book.lock_structure, self.book.lock_key.clone());
        if let Some(step) = self.undo_stack.last_mut() {
            step.push(flag);
        }
    }

    /// The list of sheets as it is now, as a step of Undo (`UndoStep::Layout`)
    pub(crate) fn layout_step(&self) -> crate::UndoStep {
        crate::UndoStep::Layout(
            self.active,
            Box::new(crate::Layout {
                sheets: self.book.sheets.clone(),
                names_raw: self.book.names_raw.clone(),
                pivots: self.book.pivots.clone(),
                carried_pivots: self.book.carried_pivots.clone(),
                ui: self.sheet_ui.clone(),
            }),
        )
    }

    /// Call before the list of sheets changes (insert, delete, copy, move, hide): one Undo
    /// brings the list back, as in Euro-Office
    pub(crate) fn checkpoint_layout(&mut self) {
        self.edits += 1;
        self.long_check = true;
        self.remember_ui();
        let step = self.layout_step();
        self.undo_stack.push(vec![step]);
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.trim_large_undo();
    }

    /// The pivot tables as an undo step keeps them, filed under the sheet `i`
    fn pivot_step(&self, i: usize) -> crate::UndoStep {
        crate::UndoStep::Pivots(i, Box::new((self.book.pivots.clone(), self.book.carried_pivots.clone())))
    }

    pub(crate) fn checkpoint_book(&mut self) {
        self.edits += 1;
        self.long_check = true;
        let mut step: Vec<crate::UndoStep> = self
            .book
            .sheets
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, sh)| crate::UndoStep::WholeBook(i, Box::new(sh)))
            .collect();
        // Also when there are none: a pivot table made by the step goes away with Undo
        step.push(self.pivot_step(self.active));
        step.push(crate::UndoStep::NamesRaw(self.active, self.book.names_raw.clone()));
        self.undo_stack.push(step);
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.trim_large_undo();
    }

    /// 控えたシートを見せる(別のシートの操作を戻したなら、そこへ移る —
    /// 見えない場所で表が変わるのは事故のもと)。
    pub(crate) fn show_sheet(&mut self, idx: usize) {
        if idx != self.active && idx < self.book.sheets.len() {
            self.remember_ui();
            self.sync_filter_rows();
            self.active = idx;
            self.restore_ui();
            self.anchor = None;
            self.filter_panel = None;
            self.load_filter_with(true);
        }
    }

    /// **控えの裏返しを作る。** いまの中身を、戻せる形で取ります
    /// (取り消しと やり直しは同じ物を行き来します)
    fn reverse_step(&self, h: &crate::UndoStep) -> crate::UndoStep {
        match h {
            crate::UndoStep::ColWidth(i, cols) => {
                let sh = &self.book.sheets[*i];
                let now = |c: u32| (c, sh.col_mm.get(&c).copied(), sh.col_mm_auto.get(&c).copied());
                crate::UndoStep::ColWidth(*i, cols.iter().map(|x| now(x.0)).collect())
            }
            crate::UndoStep::Format(i, _) => crate::UndoStep::Format(*i, self.book.format.clone()),
            crate::UndoStep::ReadOnlyRec(i, _) => crate::UndoStep::ReadOnlyRec(*i, self.book.read_only_rec),
            crate::UndoStep::Theme(i, _) => crate::UndoStep::Theme(*i, self.book.theme.clone()),
            crate::UndoStep::Pivots(i, _) => self.pivot_step(*i),
            crate::UndoStep::NamesRaw(i, _) => crate::UndoStep::NamesRaw(*i, self.book.names_raw.clone()),
            crate::UndoStep::Layout(..) => self.layout_step(),
            crate::UndoStep::LockStructure(i, _, _) => {
                crate::UndoStep::LockStructure(*i, self.book.lock_structure, self.book.lock_key.clone())
            }
            crate::UndoStep::WholeBook(i, _) => {
                crate::UndoStep::WholeBook(*i, Box::new(self.book.sheets[*i].clone()))
            }
            crate::UndoStep::Changes(i, cells, height, ph) => crate::UndoStep::Changes(
                *i,
                cells
                    .iter()
                    .map(|(p, _)| (*p, crate::util::shown(&self.book.sheets[*i], *p).map(|c| c.into_owned())))
                    .collect(),
                height
                    .iter()
                    .map(|(r, _, _)| (*r, self.book.sheets[*i].row_height.get(r).copied(), self.book.sheets[*i].row_height_auto.get(r).copied()))
                    .collect(),
                ph.iter().map(|(p, _)| (*p, self.book.sheets[*i].ph_get(*p))).collect(),
            ),
        }
    }

    /// 控えをシートへ当てる
    fn apply(&mut self, h: crate::UndoStep) {
        match h {
            crate::UndoStep::ColWidth(i, cols) => {
                let sh = &mut self.book.sheets[i];
                for (c, mm, auto) in cols {
                    for (table, w) in [(&mut sh.col_mm, mm), (&mut sh.col_mm_auto, auto)] {
                        match w {
                            Some(w) => table.insert(c, w),
                            None => table.remove(&c),
                        };
                    }
                }
            }
            crate::UndoStep::Format(_, name) => self.book.format = name,
            crate::UndoStep::ReadOnlyRec(_, on) => self.book.read_only_rec = on,
            crate::UndoStep::Theme(_, colours) => self.book.theme = colours,
            crate::UndoStep::Pivots(_, lists) => (self.book.pivots, self.book.carried_pivots) = *lists,
            crate::UndoStep::NamesRaw(_, list) => self.book.names_raw = list,
            crate::UndoStep::Layout(at, l) => {
                let mut l = *l;
                for sh in &mut l.sheets {
                    if let Some(now) = self.book.sheets.iter().find(|s| s.file_id.is_some() && s.file_id == sh.file_id) {
                        charts_back(sh, now);
                    }
                }
                self.book.sheets = l.sheets;
                self.book.names_raw = l.names_raw;
                self.book.pivots = l.pivots;
                self.book.carried_pivots = l.carried_pivots;
                self.sheet_ui = l.ui;
                self.active = at.min(self.book.sheets.len() - 1);
                self.watch.retain(|w| w.0 < self.book.sheets.len());
                self.clip_range = None;
                self.restore_ui();
                crate::recalc_all(&mut self.book);
            }
            crate::UndoStep::LockStructure(_, on, key) => {
                self.book.lock_structure = on;
                self.book.lock_key = key;
            }
            crate::UndoStep::WholeBook(i, mut sh) => {
                charts_back(&mut sh, &self.book.sheets[i]);
                self.book.sheets[i] = *sh;
            }
            crate::UndoStep::Changes(i, cells, height, ph) => {
                for (p, g) in ph {
                    self.book.sheets[i].ph_set(p, g);
                }
                let sh = &mut self.book.sheets[i];
                for (r, h, auto) in height {
                    match h {
                        Some(h) => sh.row_height.insert(r, h),
                        None => sh.row_height.remove(&r),
                    };
                    match auto {
                        Some(h) => sh.row_height_auto.insert(r, h),
                        None => sh.row_height_auto.remove(&r),
                    };
                }
                for (p, c) in cells {
                    match c {
                        Some(c) => self.book.sheets[i].set(p, c),
                        // **無かったセルは消します。** 素のセルを置くと、
                        // 表の範囲が広がったままになります
                        None if self.book.sheets[i].data.is_some() => {
                            // A large table keeps no cell map: a place that held nothing
                            // gets an empty value back
                            self.book.sheets[i].set(p, Cell::default());
                        }
                        None => {
                            self.book.sheets[i].cells.remove(&p);
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn undo_sheet(&mut self) {
        let Some(batch) = self.undo_stack.pop() else {
            self.status = ui::t!("nothing_undo").into();
            return;
        };
        self.mirror_frozen();
        let mut redo = Vec::new();
        let mut put_back = Vec::new();
        let first = batch.first().map(|h| h.sheet());
        for h in batch {
            let idx = h.sheet();
            let layout = matches!(h, crate::UndoStep::Layout(..));
            if idx >= self.book.sheets.len() && !layout {
                continue;
            }
            redo.push(self.reverse_step(&h));
            self.apply(h);
            if !layout {
                put_back.push(idx);
            }
        }
        self.recalc_put_back(put_back);
        self.redo_stack.push(redo);
        if let Some(i) = first {
            self.show_sheet(i);
        }
        self.adopt_frozen();
        self.adopt_sheet_view();
        self.dirty = true;
        self.sync_input();
        self.status = ui::t!("undone").into();
    }

    /// Calculates the sheets an undo or redo put back, and then once the sheets that read them
    fn recalc_put_back(&mut self, sheets: Vec<usize>) {
        for i in &sheets {
            book::calc::recalc_one(&mut self.book, *i);
        }
        book::calc::recalc_readers(&mut self.book, &sheets);
        sheet::xlsx::refresh_read_charts(&mut self.book);
    }

    pub(crate) fn redo_sheet(&mut self) {
        let Some(batch) = self.redo_stack.pop() else {
            self.status = ui::t!("nothing_redo").into();
            return;
        };
        self.mirror_frozen();
        let mut undo = Vec::new();
        let mut put_back = Vec::new();
        let first = batch.first().map(|h| h.sheet());
        for h in batch {
            let idx = h.sheet();
            let layout = matches!(h, crate::UndoStep::Layout(..));
            if idx < self.book.sheets.len() || layout {
                undo.push(self.reverse_step(&h));
                self.apply(h);
                if !layout {
                    put_back.push(idx);
                }
            }
        }
        self.recalc_put_back(put_back);
        self.undo_stack.push(undo);
        if let Some(i) = first {
            self.show_sheet(i);
        }
        self.adopt_frozen();
        self.adopt_sheet_view();
        self.dirty = true;
        self.sync_input();
        self.status = ui::t!("redone").into();
    }

    /// いまのシートのカーソル・窓・固定を控える。
    pub(crate) fn remember_ui(&mut self) {
        while self.sheet_ui.len() < self.book.sheets.len() {
            self.sheet_ui.push((Pos::new(0, 0), Pos::new(0, 0), None));
        }
        self.sheet_ui[self.active] = (self.cursor, self.view, self.frozen);
    }

    /// The gridlines, the row and column headings and the zeros of the shown sheet, from what
    /// the sheet holds (`sheetView@showGridLines`, `showRowColHeaders`, `showZeros`: 18.3.1.88).
    /// Each sheet has its own; a sheet that says nothing shows all three.
    pub(crate) fn adopt_sheet_view(&mut self) {
        let sh = self.sheet();
        let flag = |k: &str| sh.view_extra.iter().find(|(n, _)| n == k).map(|(_, v)| !matches!(v.as_str(), "0" | "false"));
        let (g, h, z) = (
            sh.show_gridlines.unwrap_or(true),
            flag("showRowColHeaders").unwrap_or(true),
            sh.shows_zeros(),
        );
        self.gridlines = g;
        self.show_headers = h;
        self.show_zeros = z;
    }

    /// A change of the gridlines, headings or zeros goes into the shown sheet, so that a save
    /// writes it and each sheet keeps its own.
    pub(crate) fn store_sheet_view(&mut self) {
        let (g, h, z) = (self.gridlines, self.show_headers, self.show_zeros);
        let sh = self.sheet_mut();
        if sh.show_gridlines.unwrap_or(true) != g {
            sh.show_gridlines = Some(g);
        }
        for (k, v) in [("showRowColHeaders", h), ("showZeros", z)] {
            let had = sh.view_extra.iter().position(|(n, _)| n == k);
            let cur = had.map(|i| !matches!(sh.view_extra[i].1.as_str(), "0" | "false")).unwrap_or(true);
            if cur != v {
                let val = if v { "1" } else { "0" }.to_string();
                match had {
                    Some(i) => sh.view_extra[i].1 = val,
                    None => sh.view_extra.push((k.to_string(), val)),
                }
            }
        }
    }

    pub(crate) fn restore_ui(&mut self) {
        let (c, v, f) = self
            .sheet_ui
            .get(self.active)
            .copied()
            .unwrap_or((Pos::new(0, 0), Pos::new(0, 0), None));
        self.cursor = c;
        self.view = v;
        self.frozen = f;
        self.adopt_sheet_view();
    }

    /// ファイルの固定枠を画面へ移す。**ブックを入れ替えた直後に呼ぶ。**
    /// これが無いと、「見出し行を固定」と書いてあるファイルを固定なしで開く —
    /// 画面とファイルが別のことを言う状態になる
    pub(crate) fn freeze_from_book(&mut self) {
        self.sheet_ui = self
            .book
            .sheets
            .iter()
            .map(|sh| {
                let f = sh.freeze.map(|f| Pos::new(f.frozen_rows, f.frozen_columns));
                (Pos::new(0, 0), Pos::new(0, 0), f)
            })
            .collect();
        self.frozen = self.sheet_ui.get(self.active).and_then(|u| u.2);
        self.adopt_sheet_view();
    }

    /// The frozen panes of the shown sheet into its model, so that a step of Undo holds them
    /// (the other sheets are written by `freeze_into_book` when the file is saved)
    pub(crate) fn mirror_frozen(&mut self) {
        let f = self.frozen.and_then(|p| {
            (p.row > 0 || p.col > 0).then_some(book::FreezePane { frozen_rows: p.row, frozen_columns: p.col })
        });
        if self.sheet().freeze != f {
            self.sheet_mut().freeze = f;
        }
    }

    /// After an undo or redo: the panes the restored sheet holds are the ones on the screen
    pub(crate) fn adopt_frozen(&mut self) {
        let f = self.sheet().freeze.map(|f| Pos::new(f.frozen_rows, f.frozen_columns));
        if f != self.frozen {
            self.frozen = f;
            self.split = None;
        }
        while self.sheet_ui.len() < self.book.sheets.len() {
            self.sheet_ui.push((Pos::new(0, 0), Pos::new(0, 0), None));
        }
        self.sheet_ui[self.active].2 = self.frozen;
    }

    /// 画面の固定枠をモデルへ移す。**保存の直前に呼ぶ。**
    /// これが無いと、calc で固定してもファイルに載らない。
    /// `frozen` は画面の状態なので、シートごとの控え(`sheet_ui`)から集める —
    /// いま見ていないシートの固定も落とさないため
    pub(crate) fn freeze_into_book(&mut self) {
        self.remember_ui();
        for (i, sh) in self.book.sheets.iter_mut().enumerate() {
            sh.freeze = self.sheet_ui.get(i).and_then(|u| u.2).and_then(|p| {
                // (0, 0) は「固定していない」— 空の固定枠を書かない
                (p.row > 0 || p.col > 0).then_some(book::FreezePane {
                    frozen_rows: p.row,
                    frozen_columns: p.col,
                })
            });
        }
    }

    /// 画面に出ている行の並び(絞り込み中はその行だけ。グループ化で畳んだ行は
    /// 飛ばす)。描画と当たり判定で共有する。
    /// コメントの一覧に並べる行(**ブック全体**)。並べ方は板が持つ。
    ///
    /// 板を開いていなければ空 — 開いていない板のために毎回全シートを
    /// 舐めない
    pub(crate) fn comment_rows(&self) -> Vec<CommentRow> {
        let Some(cl) = &self.comment_list else { return Vec::new() };
        let mut rows: Vec<CommentRow> = Vec::new();
        for (si, sh) in self.book.sheets.iter().enumerate() {
            for (at, th) in &sh.comments {
                let head = th.entries.first();
                rows.push(CommentRow {
                    sheet: si,
                    at: *at,
                    who: head.map(|e| e.who.clone()).unwrap_or_default(),
                    when: head.map(|e| e.when.clone()).unwrap_or_default(),
                    done: th.done,
                    text: head.map(|e| e.text.clone()).unwrap_or_default(),
                    replies: th.entries.len().saturating_sub(1),
                });
            }
        }
        sort_comments(&mut rows, cl.sort, cl.desc);
        rows
    }

    /// コメントを消す。範囲は本家と同じ3つ(`here` / `mine` / `all`)。
    ///
    /// **`mine` は筋ごと消さない。** 自分の発言だけを抜いて、他の人の返信は
    /// 残す — 自分が頭を書いた筋でも、付いた返信は他人の言葉なので
    /// 黙って落とさない。頭が抜けたら、残った先頭がその筋の頭になる。
    ///
    /// **`all` はブック全体。** 一覧の板と範囲を揃えてある
    pub(crate) fn delete_comments(&mut self, scope: &str) {
        // 名乗りは器(settings.toml)から。**取るのはここだけ** —
        // 芯は名前を引数で受けるので、試験は設定ファイルを触らない
        let me = ui::settings::get("user_name").unwrap_or_default();
        self.delete_comments_by(scope, me.trim());
    }

    /// [`Self::delete_comments`] の芯(`me` = 自分の名乗り)
    pub(crate) fn delete_comments_by(&mut self, scope: &str, me: &str) {
        match scope {
            "here" => {
                let p = self.cursor;
                if self.sheet().comments.contains_key(&p) {
                    self.checkpoint();
                    self.book.sheets[self.active].comments.remove(&p);
                    self.dirty = true;
                    self.status =
                        ui::tf!("removed_comment_ctrl_z", p.a1()).into();
                } else {
                    self.status = ui::t!("cell_no_comment").into();
                }
            }
            "mine" => {
                // 名乗りが決まっていないと「自分の」が決まらない。
                // **名無しの発言を自分のものと決めつけない**
                if me.is_empty() {
                    self.status = ui::t!("no_name_set_fill").into();
                    return;
                }
                let (mut said, mut threads) = (0usize, 0usize);
                for sh in &self.book.sheets {
                    for th in sh.comments.values() {
                        let n = th.entries.iter().filter(|e| e.who == me).count();
                        said += n;
                        if n == th.entries.len() {
                            threads += 1;
                        }
                    }
                }
                if said == 0 {
                    self.status =
                        ui::tf!("there_no_comments", me).into();
                    return;
                }
                self.checkpoint_book();
                for sh in &mut self.book.sheets {
                    for th in sh.comments.values_mut() {
                        th.entries.retain(|e| e.who != me);
                    }
                    // 空になった筋は消す(空の筋は「コメントが無い」と同じ)
                    sh.comments.retain(|_, th| !th.entries.is_empty());
                }
                self.dirty = true;
                self.status = ui::tf!(
                    "deleted_own_entries_whole",
                    said, threads
                )
                .into();
            }
            _ => {
                let n: usize = self.book.sheets.iter().map(|s| s.comments.len()).sum();
                if n == 0 {
                    self.status = ui::t!("workbook_no_comments").into();
                    return;
                }
                self.checkpoint_book();
                for sh in &mut self.book.sheets {
                    sh.comments.clear();
                }
                self.dirty = true;
                self.status =
                    ui::tf!("deleted_all_comments_workbook", n)
                        .into();
            }
        }
    }

    /// スライサーで残る行か(選びが空なら全部残る)。1行目=見出しは常に残す。
    ///
    /// **板が何枚あっても、全部の板を通った行だけ残る**(かつ)。
    /// Excel と同じ — 「品目=りんご」と「店=北」を別々の板で押したら
    /// 両方に当てはまる行だけが見える
    pub(crate) fn slicer_keeps(&self, r: u32) -> bool {
        if r == 0 {
            return true; // 見出しの行は常に残す
        }
        self.slicers.iter().all(|sl| self.slicer_keeps_one(sl, r))
    }

    /// スライサー1枚ぶんの判定([`Self::slicer_keeps`] の中身)
    pub(crate) fn slicer_keeps_one(&self, sl: &Slicer, r: u32) -> bool {
        if sl.sel.is_empty() {
            return true;
        }
        sl.sel.contains(&self.slicer_value(sl, r))
    }

    /// **そのスライサーがこの行をどう呼ぶか。**
    ///
    /// 粒(月・四半期・年)が入っていれば束の札、入っていなければ値そのものです。
    /// 並べるとき・絞るとき・ピボットへ押し出すときの**3か所ともここを通します** —
    /// 別々に書くと、並んでいる札を押しても何も絞られない、が起きます。
    pub(crate) fn slicer_value(&self, sl: &Slicer, r: u32) -> String {
        let cell = self.sheet().get(Pos::new(r, sl.col));
        let text = cell.map(|c| c.value.display()).unwrap_or_default();
        // **空は粒に関わらず「空白」。** ピボットを右に置くとシートの広さが
        // そちらまで伸びるので、日付の列の下に空の行ができます。これを
        // 「日付ではありません」の束にすると、実際には無い札が並びます
        // (2026-08-22 実機で見た)
        if text.trim().is_empty() {
            return ui::t!("blank").to_string();
        }
        if !sl.grain.is_empty() {
            let serial = cell.and_then(|c| match &c.value {
                book::Value::Number(n) => Some(*n),
                _ => None,
            });
            if let Some(b) =
                crate::util::date_bucket(serial, &text, &sl.grain, self.book.date1904)
            {
                return b;
            }
            // 日付として読めない行。**どこかの束へ勝手に入れません**
            return ui::t!("not_date").to_string();
        }
        if text.is_empty() { ui::t!("blank").to_string() } else { text }
    }

    // ---- Alt のキーヒント(2026-08-13、台帳「Alt キーヒント」)----

    /// キーヒントを出す/畳む(Alt を単独で押して離したとき)
    pub(crate) fn toggle_key_hints(&mut self) {
        if self.key_hint.take().is_some() {
            self.status = ui::t!("key_hints_closed").into();
            return;
        }
        // 小窓中はリボンが無効 — 押せない物に札を配らない
        if self.dialog_open() {
            return;
        }
        self.key_hint = Some(String::new());
        self.status =
            ui::t!("key_hints_type_badge")
                .into();
    }

    /// いま札を配る相手。**段を選ぶ前は段、選んだあとはその段のボタン。**
    ///
    /// 返すのは (札, 引き当ての鍵)。段なら鍵は段の番号、ボタンなら命令の id。
    /// **押せないボタンには札を配らない** — 押しても何も起きない札を
    /// 見せるのは「できないものを、できるように見せない」に反する
    pub(crate) fn hint_targets(&self) -> Vec<(String, HintTo)> {
        let tabs = ribbon::calc_tabs();
        let Some(typed) = &self.key_hint else { return Vec::new() };
        // 段の札(隠れている文脈タブは配らない)
        let visible: Vec<usize> = (0..tabs.len())
            .filter(|i| !self.ctx_tab_hidden(&tabs[*i]))
            .collect();
        if typed.is_empty() || !typed.starts_with('#') {
            return ui::key_hints(visible.len())
                .into_iter()
                .zip(visible.into_iter().map(HintTo::Tab))
                .collect();
        }
        // 段を選んだあと(頭に # を付けて見分ける)。押せるボタンだけ
        let ids: Vec<&'static str> = tabs[self.tab]
            .cmds
            .iter()
            .filter(|c| Calc::HANDLED.contains(&c.id))
            .map(|c| c.id)
            .collect();
        ui::key_hints(ids.len())
            .into_iter()
            .zip(ids.into_iter().map(HintTo::Cmd))
            .collect()
    }

    /// キーヒントに1文字打たれた。**当たれば実行、外れれば畳む** —
    /// 当たらない札を打ったまま居座ると、次に打つ字が格子へ行くのか
    /// 札へ行くのか分からなくなる
    pub(crate) fn hint_type(&mut self, ch: &str, cx: &mut Context<Self>) {
        let Some(typed) = self.key_hint.clone() else { return };
        let head = typed.starts_with('#');
        let now = format!("{}{}", typed.trim_start_matches('#'), ch.to_uppercase());
        let targets = self.hint_targets();
        // 打った分で始まる札が無ければ、打ち間違い
        if !targets.iter().any(|(h, _)| h.starts_with(&now)) {
            self.key_hint = None;
            self.status = ui::tf!("there_no_such_badge", ch).into();
            cx.notify();
            return;
        }
        match targets.iter().find(|(h, _)| *h == now) {
            Some((_, HintTo::Tab(i))) => {
                let i = *i;
                self.prev_tab = self.tab;
                self.tab = i;
                self.key_hint = Some("#".into()); // 段の中の札へ進む
                self.status = ui::tf!("tab_type_badge_letter",
                    ribbon::calc_tabs()[i].name).into();
            }
            Some((_, HintTo::Cmd(id))) => {
                let id = *id;
                self.key_hint = None;
                // The same as a press on the button: its menu opens when it has one
                self.run_from_ribbon(crate::view_ribbon::opened_id(id).unwrap_or(id), 0.0, cx);
            }
            // まだ途中(2文字の札の1文字目)
            None => self.key_hint = Some(format!("{}{now}", if head { "#" } else { "" })),
        }
        cx.notify();
    }

    /// 文脈タブ(ピボット・表のデザイン)がいま隠れているか。
    /// 描くところと同じ見分け方を使う — 別々に書くと札とタブがずれる
    pub(crate) fn ctx_tab_hidden(&self, tb: &ribbon::Tab) -> bool {
        Self::ctx_tab_hidden_with(
            tb,
            self.pivot_at(self.cursor).is_some(),
            self.sheet().tables.iter().any(|t| t.contains(self.cursor)),
        )
    }

    /// [`Self::ctx_tab_hidden`] の芯。描くところは `self` を借りたまま
    /// `self.tab` を書き換えるので、旗を先に取ってからこちらを呼ぶ
    pub(crate) fn ctx_tab_hidden_with(tb: &ribbon::Tab, on_pivot: bool, in_table: bool) -> bool {
        (tb.cmds.iter().any(|c| c.id == "pivot-layout") && !on_pivot)
            || (tb.cmds.iter().any(|c| c.id == "td-header") && !in_table)
    }

    /// 板の左上(格子の面の px)。`at` が無ければ**右から順に自動で並べる**。
    ///
    /// 自動のときも数で返す — ドラッグの始まりに「いまどこに居るか」が要る。
    /// `.right()` で置くと、掴んだ瞬間に位置が分からない
    pub(crate) fn slicer_origin(&self, i: usize) -> (f32, f32) {
        let Some(sl) = self.slicers.get(i) else { return (0.0, 0.0) };
        if let Some(at) = sl.at {
            return at;
        }
        // 自分より前の板の幅を足して、右端から左へ寄せる
        let pane_w = self.pane_box.get().2;
        let mut right = 24.0;
        for j in 0..i {
            right += self.slicers[j].w + 8.0;
        }
        ((pane_w - right - sl.w).max(0.0), EST_ROW_H + 16.0)
    }

    /// 板の大きさを変える。**一定の比率**が入っていれば、片方を動かすと
    /// もう片方も同じ率で動く(本家の「一定の割合」)
    pub(crate) fn slicer_resize(&mut self, i: usize, is_w: bool, d: f32) {
        let Some(sl) = self.slicers.get_mut(i) else { return };
        let (w0, h0) = (sl.w, sl.h);
        if is_w {
            sl.w = (w0 + d).clamp(120.0, 640.0);
            if sl.ratio && w0 > 0.0 {
                sl.h = (h0 * sl.w / w0).clamp(80.0, 900.0);
            }
        } else {
            sl.h = (h0 + d).clamp(80.0, 900.0);
            if sl.ratio && h0 > 0.0 {
                sl.w = (w0 * sl.h / h0).clamp(120.0, 640.0);
            }
        }
        let (w, h) = (sl.w, sl.h);
        self.status = ui::tf!("size_px_2", format!("{w:.0}"), format!("{h:.0}")).into();
    }

    /// 板を掴んだ(見出しの上でマウスを押した)
    pub(crate) fn slicer_grab(&mut self, i: usize, x: f32, y: f32) {
        let o = self.slicer_origin(i);
        self.slicer_drag = Some((i, (x, y), o));
    }

    /// 板を引いている。**格子の面から出さない** — 面の外へ出すと掴み直せない
    pub(crate) fn slicer_drag_at(&mut self, x: f32, y: f32) {
        let Some((i, (gx, gy), (ox, oy))) = self.slicer_drag else { return };
        let (_, _, pw, ph) = self.pane_box.get();
        let Some(sl) = self.slicers.get_mut(i) else { return };
        let nx = (ox + (x - gx)).clamp(0.0, (pw - sl.w).max(0.0));
        let ny = (oy + (y - gy)).clamp(0.0, (ph - 40.0).max(0.0));
        sl.at = Some((nx, ny));
    }

    /// いま触っている板を1枚閉じる(Esc)。閉じたら true。
    pub(crate) fn close_slicer(&mut self) -> bool {
        if self.slicers.is_empty() {
            return false;
        }
        let i = self.slicer_sel.min(self.slicers.len() - 1);
        let col = self.slicers.remove(i).col;
        self.slicer_sel = i.min(self.slicers.len().saturating_sub(1));
        // 板が全部無くなったら設定の板も畳む(相手のいない設定は出さない)
        self.slicer_cfg &= !self.slicers.is_empty();
        self.status = ui::tf!("closed_slicer_column", col_name(col)).into();
        true
    }

    /// いま触っている板。**番号がずれていたら最後の板**に寄せる —
    /// 板を閉じたあとに Alt+S が何も起こさないのを避ける
    pub(crate) fn slicer_cur(&mut self) -> Option<&mut Slicer> {
        if self.slicers.is_empty() {
            return None;
        }
        if self.slicer_sel >= self.slicers.len() {
            self.slicer_sel = self.slicers.len() - 1;
        }
        self.slicers.get_mut(self.slicer_sel)
    }

    /// 窓に入る行数。**セルの大きさは固定**で、窓が大きいほど多くの行が
    /// 見える(発注者 2026-08-06)。まだ窓の大きさを知らない(描画前・試験)
    /// なら従来の既定。少し多めに数えても、はみ出しは器が刈る
    pub(crate) fn rows_fit(&self) -> u32 {
        self.rows_fit_in(self.view_h_px)
    }

    pub(crate) fn rows_fit_in(&self, budget: f32) -> u32 {
        if self.view_h_px <= 0.0 {
            return ROWS; // 描画前・試験は従来の既定
        }
        let (mut h, mut n, mut r) = (0.0f32, 0u32, self.view.row);
        // The cap only guards against rows of no height; 10 % zoom needs about 400 rows
        while h < budget && n < 1500 {
            h += self.row_px(r);
            r += 1;
            n += 1;
        }
        n.max(3)
    }

    /// For edge scrolling and page moves: the number of rows that are certainly fully
    /// visible, with the parts that are not content (ribbon, formula bar, sheet tabs,
    /// status bar) subtracted
    pub(crate) fn rows_snug(&self) -> u32 {
        // The application's ribbon, formula bar, tabs and status bar take about
        // 270; a part has the grid pane only (its header row and a row that may
        // be cut off are left out)
        let chrome = if self.part.is_some() { self.head_h() + EST_ROW_H } else { 270.0 };
        self.rows_fit_in(self.view_h_px - chrome)
    }

    /// 窓に入る列数(rows_fit と同じ役割)
    pub(crate) fn cols_fit(&self) -> u32 {
        self.cols_fit_in(self.view_w_px)
    }

    pub(crate) fn cols_fit_in(&self, budget: f32) -> u32 {
        if self.view_w_px <= 0.0 {
            return COLS;
        }
        let (mut w, mut n, mut c) = (0.0f32, 0u32, self.view.col);
        // The cap only guards against columns of no width; 10 % zoom needs about 200 columns
        while w < budget && n < 600 {
            w += self.col_px(c);
            c += 1;
            n += 1;
        }
        n.max(2)
    }

    pub(crate) fn cols_snug(&self) -> u32 {
        self.cols_fit_in(self.view_w_px - self.head_w() - 24.0)
    }

    /// **最終版の札が付いているか**(2026-08-22。台帳の [小])。
    ///
    /// Excel と同じく `docProps/custom.xml` の `_MarkAsFinal` を見ます。
    /// **鍵ではありません** — 開いた人に「もう直さないでください」と伝える
    /// お願いです。掛けた振りはしません。
    pub(crate) fn final_mark(&self) -> bool {
        self.book.props.custom.iter().any(|p| {
            p.name == "_MarkAsFinal" && matches!(p.value, book::CustomVal::Bool(true))
        })
    }

    /// 最終版の札を入切する。
    pub(crate) fn toggle_final_mark(&mut self) {
        let before = self.final_mark();
        self.book.props.custom.retain(|p| p.name != "_MarkAsFinal");
        if !before {
            self.book.props.custom.push(book::CustomProp {
                name: "_MarkAsFinal".into(),
                value: book::CustomVal::Bool(true),
                link: None,
            });
        }
        self.dirty = true;
        self.status = if before {
            ui::t!("final_mark_removed").into()
        } else {
            ui::t!("marked_final_not_lock_can")
                .into()
        };
    }

    /// 画面の上の帯 — (行数, 先頭行)。分割していればそちら、していなければ固定。
    /// **両方は同時に立ちません**(片方を入れるともう片方を外します)
    pub(crate) fn top_band(&self) -> Option<(u32, u32)> {
        match self.split {
            Some(s) => Some((s.row, self.split_view.row)),
            None => self.frozen.map(|f| (f.row, 0)),
        }
    }

    /// 画面の左の帯 — (列数, 先頭列)。上の帯と同じ役割です。
    pub(crate) fn left_band(&self) -> Option<(u32, u32)> {
        match self.split {
            Some(s) => Some((s.col, self.split_view.col)),
            None => self.frozen.map(|f| (f.col, 0)),
        }
    }

    pub(crate) fn shown_value(&self, p: Pos) -> Value {
        self.sheet().cells.get(&p).map_or(Value::Empty, |c| c.value.clone())
    }

    /// The borders and the fill colour of a cell as drawn on the screen: its own format
    /// over the table style it lies in, and the conditional formats over both. The neighbours of a cell use it to draw a shared
    /// border once and to cover the grid line between filled cells
    pub(crate) fn edge_look(&self, p: Pos, cond: &[(book::CondRule, book::CondAux)]) -> (book::Borders, Option<String>) {
        let cell_hold = self.shown_cell(p);
        let cell = cell_hold.as_deref();
        let mut f = cell.map(|c| c.fmt.clone()).unwrap_or_default();
        book::table_style::dress(self.sheet(), &self.book.theme, &|n| self.book.cell_style(n), p, &mut f);
        let ck = typeset::look::resolve_cond(cond, p, &self.shown_value(p));
        ck.dress(&mut f);
        ck.dress_shared(cond, p, |q| self.shown_value(q), &mut f.borders);
        (f.borders, f.fill)
    }

    pub(crate) fn visible_rows(&self) -> Vec<u32> {
        let hidden = &self.sheet().row_hidden;
        let fit = self.rows_fit();
        let slicing = self.slicers.iter().any(|sl| !sl.sel.is_empty());
        if self.filter_active() || slicing {
            // The rows that stay, from the top row of the window on (the window scrolls over
            // them; the frozen or split rows come first, as without a filter). The rows after
            // the data and the filter range follow to the end of the sheet, as they do in
            // Euro-Office and Excel (a slicer or filter hides nothing there).
            let (rows, _) = self.sheet().extent();
            let last = if self.filter_active() { self.filters().map(|f| f.range.1.row + 1).max().unwrap_or(0) } else { 0 };
            let end = rows.max(last);
            let keeps = |r: u32| !hidden.contains(&r) && self.filter_keeps(r) && (r >= rows || self.slicer_keeps(r));
            let (f, s) = self.top_band().unwrap_or((0, 0));
            let mut out: Vec<u32> = (s..s + f.min(fit)).filter(|r| keeps(*r)).collect();
            let start = if s == 0 { self.view.row.max(f) } else { self.view.row };
            let room = (fit as usize).saturating_sub(out.len());
            if self.is_large() {
                // The kept rows of a large table are listed: no walk over a million rows
                let i = self.large_kept.partition_point(|r| *r < start);
                out.extend(self.large_kept[i..].iter().copied().filter(|r| keeps(*r)).take(room));
            } else {
                out.extend((start..end).filter(|r| keeps(*r)).take(room));
            }
            let room = (fit as usize).saturating_sub(out.len());
            out.extend((start.max(end)..1_048_576).filter(|r| keeps(*r)).take(room));
            return out;
        }
        // 畳んだ行のぶん多めに見て、画面の行数まで詰める
        let extra = hidden.len() as u32;
        grid_rows(self.top_band(), self.view, fit + extra)
            .into_iter()
            .filter(|r| !hidden.contains(r))
            .take(fit as usize)
            .collect()
    }

    /// 画面に出ている列の並び(畳んだ列は飛ばす)。visible_rows と同じ役割。
    pub(crate) fn visible_cols(&self) -> Vec<u32> {
        let hidden = &self.sheet().col_hidden;
        let extra = hidden.len() as u32;
        let fit = self.cols_fit();
        let mut v: Vec<u32> = grid_cols(self.left_band(), self.view, fit + extra)
            .into_iter()
            .filter(|c| !hidden.contains(c))
            .take(fit as usize)
            .collect();
        if self.sheet().rtl {
            // 右から左のシートは列を逆順に並べる。**描画も当たり判定も
            // この一点を通る**ので、掴む場所と見える場所がずれない
            v.reverse();
        }
        v
    }

    /// 格子の中の位置(px、格子領域の左上原点)からセルを逆算する。
    /// 見出しの行の上なら None。
    pub(crate) fn cell_at(&self, x: f32, y: f32) -> Option<Pos> {
        if x < self.head_w() || y < self.head_h() {
            return None;
        }
        Some(Pos { row: self.row_at(y)?, col: self.col_at(x)? })
    }

    /// この x はどの列の上か(見出し・セルのどちらでも)。
    /// The pointer moved over the grid without a button: finds the cell it rests on and keeps
    /// it when that cell has a comment (the card shows), also while the pointer is on the card.
    /// Returns true when the card to show changed.
    pub(crate) fn hover_comment_at(&mut self, x: f32, y: f32) -> bool {
        if let Some((cx0, cy0, w, h)) = self.cm_card_rect.get() {
            if self.cm_hover.is_some() && x >= cx0 && x <= cx0 + w && y >= cy0 && y <= cy0 + h {
                return false;
            }
        }
        let cell = if x >= self.head_w() && y >= self.head_h() {
            match (self.col_at(x), self.row_at(y)) {
                (Some(c), Some(r)) => Some(Pos::new(r, c)),
                _ => None,
            }
        } else {
            None
        };
        let new = cell.filter(|p| self.sheet().comments.contains_key(p));
        if self.cm_hover != new {
            self.cm_hover = new;
            return true;
        }
        false
    }

    pub(crate) fn col_at(&self, x: f32) -> Option<u32> {
        let cols: Vec<(u32, f32)> = self.visible_cols()
            .into_iter()
            .map(|c| (c, self.col_px(c)))
            .collect();
        index_at(&cols, self.head_w(), x)
    }

    pub(crate) fn row_at(&self, y: f32) -> Option<u32> {
        let rows: Vec<(u32, f32)> = self
            .visible_rows()
            .into_iter()
            .map(|r| (r, self.row_px(r)))
            .collect();
        index_at(&rows, self.head_h(), y)
    }

    /// The active cell. It is the cursor, except after a click on a column header: the selection
    /// then runs from the last row up to row 0 (the cursor sits on row 0), and the active cell
    /// is the first row that is in view below the frozen rows, as in Euro-Office, so that the
    /// formula bar, the name box and the figures of the status bar describe a cell that is seen.
    pub(crate) fn active_cell(&self) -> Pos {
        match self.whole_line_origin() {
            Some(p) => p,
            None => self.cursor,
        }
    }

    /// The first cell of a selection of whole columns or whole rows (Euro-Office: the first
    /// shown row below the frozen rows of the first column, or the first column of the first
    /// row). None for any other selection.
    pub(crate) fn whole_line_origin(&self) -> Option<Pos> {
        let a = self.anchor?;
        if a == Pos::new(LAST_ROW, LAST_COL) {
            return None; // the whole sheet: the cell stays where it is
        }
        if a.row == LAST_ROW && self.cursor.row == 0 {
            let frozen = self.frozen.map(|f| f.row).unwrap_or(0);
            let row = self.visible_rows().into_iter().find(|r| *r >= frozen).unwrap_or(0);
            return Some(Pos::new(row, a.col));
        }
        if a.col == LAST_COL && self.cursor.col == 0 {
            return Some(Pos::new(a.row, 0));
        }
        None
    }

    /// 列をまるごと選ぶ(使われている高さまで)。`a` が起点、`b` が動く側。
    /// 列をまるごと選ぶ。**表の端まで**(使われている範囲で止めない —
    /// 発注者 2026-08-14。列の見出しを押したら、その列は全部が対象。
    /// 空の行に書式を掛ける・貼り付ける、が普通にできる)
    pub(crate) fn select_cols(&mut self, a: u32, b: u32) {
        self.anchor = Some(Pos::new(LAST_ROW, a));
        self.cursor = Pos::new(0, b);
        self.sync_input();
        let (lo, hi) = (a.min(b), a.max(b));
        self.status = if lo == hi {
            ui::tf!("selected_column_whole_column", col_name(lo)).into()
        } else {
            ui::tf!("selected_columns_whole_columns", col_name(lo), col_name(hi)).into()
        };
    }

    /// 行をまるごと選ぶ。**表の端まで**(列と同じ決め)
    pub(crate) fn select_rows(&mut self, a: u32, b: u32) {
        self.anchor = Some(Pos::new(a, LAST_COL));
        self.cursor = Pos::new(b, 0);
        self.sync_input();
        let (lo, hi) = (a.min(b), a.max(b));
        self.status = if lo == hi {
            ui::tf!("selected_row_whole_row", lo + 1).into()
        } else {
            ui::tf!("selected_rows_whole_rows", lo + 1, hi + 1).into()
        };
    }

    /// 見出しの行の上の、列幅・行高の取っ手(境界 ±GRIP px)。Some((列か, 番号))。
    /// 描画・cell_at と同じ並び(固定・窓・絞り込み)を使う —
    /// ずれると別の境界を掴んでしまう。
    pub(crate) fn size_grip_at(&self, x: f32, y: f32) -> Option<(bool, u32)> {
        if !self.show_headers {
            return None; // 見出しが無ければ掴む縁も無い
        }
        let (ow, oh) = (self.og_w(), self.og_h());
        if y >= oh && y < oh + self.head_row_h() && x >= ow + self.head_w_full() {
            let cols: Vec<(u32, f32)> = self.visible_cols()
                .into_iter()
                .map(|c| (c, self.col_px(c)))
                .collect();
            return grip_hit(&cols, ow + self.head_w_full(), x).map(|c| (true, c));
        }
        if x >= ow && x < ow + self.head_w_full() && y >= oh + self.head_row_h() {
            let rows: Vec<(u32, f32)> = self
                .visible_rows()
                .into_iter()
                .map(|r| (r, self.row_px(r)))
                .collect();
            return grip_hit(&rows, oh + self.head_row_h(), y).map(|r| (false, r));
        }
        None
    }

    /// 境界を掴んだまま動いた。列幅・行高をその場で変える(見ながら合わせる)。
    /// 最小幅で止める — ゼロにすると列が消えて掴み直せない。
    pub(crate) fn size_drag_at(&mut self, x: f32, y: f32) {
        if std::env::var_os("JO_MOUSE_LOG").is_some() {
            eprintln!("move x={x:.1} y={y:.1} size_drag={}", self.size_drag.is_some());
        }
        let Some(d) = &self.size_drag else { return };
        let (col, idx, grab, base, moved) = (d.col, d.idx, d.grab, d.base, d.moved);
        if !moved {
            self.checkpoint();
            if let Some(d) = &mut self.size_drag {
                d.moved = true;
            }
        }
        if col {
            // Dragged in pixels, kept in millimetres; the status shows the
            // width the way Excel does, in digits and pixels
            let mm = (base + x - grab).max(9.0) / PX_PER_MM;
            let mm = (mm * 100.0).round() / 100.0;
            self.sheet_mut().col_mm.insert(idx, mm);
            let chars = self.book.col_basis.mm_to_chars(mm);
            self.status = ui::tf!("column_width_px", col_name(idx), (chars * 100.0).round() / 100.0, (mm * PX_PER_MM).round())
            .into();
        } else {
            // Dragged in pixels, kept in points, at the scale `row_px` draws
            let pt = ((base + y - grab) / self.zoom).max(6.0) / PX_PER_PT;
            let pt = (pt * 100.0).round() / 100.0;
            self.sheet_mut().row_height.insert(idx, pt);
            self.status = ui::tf!("row_height_pt_px", idx + 1, pt, pt * PX_PER_PT)
            .into();
        }
        self.dirty = true;
    }

    /// マウスの左を押した(格子領域の座標)。押したセルが選択の始まり。
    /// メニューが出ていたら閉じる(項目の上の押下は stop_propagation でここに来ない)。
    pub(crate) fn mouse_down_at(&mut self, x: f32, y: f32, shift: bool, ctrl: bool, clicks: usize) {
        // The text of a shape is edited: a press on that shape stays in it, a press elsewhere
        // leaves it (and goes on as an ordinary press)
        if self.shape_text_active() {
            let on = self
                .shape_edit
                .as_ref()
                .and_then(|e| self.shape_by(e.target))
                .and_then(|sp| self.shape_rect(sp))
                .is_some_and(|(sx, sy, w, h)| x >= sx && x <= sx + w && y >= sy && y <= sy + h);
            if on {
                // The caret goes where the pointer is; a double click takes the word, a triple click all
                let at = self.shape_hit.borrow().as_ref().map(|h| h.byte_at(x, y));
                if let Some((_, ed)) = &mut self.prompt {
                    if let Some(at) = at {
                        ed.move_to(at.min(ed.text().len()), shift);
                    }
                    match clicks {
                        2 => {
                            ed.select_word();
                        }
                        n if n >= 3 => ed.select_all(),
                        _ => {}
                    }
                }
                // A drag after a double or triple click keeps the word or the text selected
                self.edit_drag = if clicks == 1 { 3 } else { 0 };
                self.caret_on = true;
                return;
            }
            self.finish_shape_text();
        }
        // A click on the editor box of the cell being edited puts the caret there
        if self.edit_click(x, y, shift, clicks) {
            self.bar_edit = false;
            return;
        }
        // 表を押したらパネルから焦点が離れる(打鍵は表へ戻る)
        self.fl_focus = false;
        self.menu_at = None;
        self.menu_direct = false;
        self.close_pick();
        self.border_pal = None;
        self.sp_focus = false;
        // mouse-up を取り逃していても、新しい押下で必ず仕切り直す(自癒)
        self.size_drag = None;
        self.drag = None;
        self.head_drag = None;
        self.fill_drag = None;
        self.shape_drag = None;
        self.img_drag = None;
        self.grabbed = false;
        self.rdrag = None;
        self.shape_rot = None;
        self.pt_drag = None;
        if std::env::var_os("JO_MOUSE_LOG").is_some() {
            eprintln!(
                "down x={x:.1} y={y:.1} clicks={clicks} grip={:?}",
                self.size_grip_at(x, y)
            );
        }
        // A shape from the gallery waits: the press starts its rectangle
        if self.shape_pending.is_some() && x >= self.head_w() && y >= self.head_h() {
            self.shape_rubber = Some(((x, y), (x, y)));
            return;
        }
        // 描画の道具が出ていれば筆が最優先(セルは触らない)
        if let Some(t) = self.tool {
            if x >= self.head_w() && y >= self.head_h() {
                if t == 2 {
                    // 消しゴム: なぞった線を1筆消す
                    match self.ink_at(x, y) {
                        Some(i) => {
                            self.checkpoint();
                            self.sheet_mut().shapes_new.remove(i);
                            self.dirty = true;
                            self.status = ui::t!("one_stroke_erased_ctrl").into();
                        }
                        None => self.status = ui::t!("trace_along_stroke").into(),
                    }
                } else {
                    self.ink_cur = Some(vec![(x, y)]);
                }
                return;
            }
        }
        // ポイント編集の取っ手。**図形の体より先に見る** — 点は図形の
        // 上に載っているので、先に見ないと枠のドラッグに取られる
        if let Some(i) = self.point_edit {
            if ctrl {
                // Ctrl+クリック = 頂点の追加/削除。当たれば終わり
                if self.point_add_or_remove(x, y) {
                    return;
                }
            } else if let Some((k, kind)) = self.point_hit(i, x, y) {
                self.commit();
                // **頂点のダブルクリックで角 ⇄ 曲線。** 制御点を出す口が
                // 他に無いと、曲げられない図形しか作れない
                if clicks >= 2 && kind == PtHandle::Vertex {
                    self.point_toggle_curve(k);
                    return;
                }
                self.grabbed = true;
                self.pt_drag = Some((k, kind));
                self.status = ui::t!("holding_point_ctrl_click").into();
                return;
            }
        }
        // 選択中の図形の回転の取っ手(枠の上の丸)。図形の体より先に見る
        if let Some(i) = self.shape_sel {
            if let Some((hx, hy)) = self.shape_rot_handle(i) {
                if (x - hx).hypot(y - hy) <= 9.0 {
                    self.commit();
                    self.grabbed = true;
                    self.shape_rot = Some(i);
                    self.status = ui::t!("rotates_shift_15_steps").into();
                    return;
                }
            }
        }
        // The shapes come first: they are drawn over the cells
        if let Some((i, (sx, sy), corner)) = self.shape_at(x, y) {
            self.commit();
            // A picture or a shape of the file that was selected is so no longer: Delete would
            // take it after the shape
            self.img_sel = None;
            self.rsel = None;
            // Ctrl+クリック = 選択に足す/外す(整列・分布の下ごしらえ)
            if ctrl {
                if self.shape_sel == Some(i) {
                    self.shape_sel = if self.shape_multi.is_empty() {
                        None
                    } else {
                        Some(self.shape_multi.remove(0))
                    };
                } else if let Some(k) = self.shape_multi.iter().position(|&m| m == i) {
                    self.shape_multi.remove(k);
                } else if self.shape_sel.is_none() {
                    self.shape_sel = Some(i);
                } else {
                    self.shape_multi.push(i);
                }
                let n = self.shape_sel.is_some() as usize + self.shape_multi.len();
                self.status = ui::tf!(
                    "shapes_selected_right_click",
                    n
                )
                .into();
                return;
            }
            self.shape_sel = Some(i);
            // A double click puts the caret in the text of the shape
            if clicks >= 2 && self.begin_shape_text() {
                return;
            }
            self.grabbed = true;
            self.shape_multi.clear();
            self.shape_drag = Some((i, (x, y), (sx, sy), corner));
            self.status = if corner {
                ui::t!("drag_bottom_right_corner").into()
            } else {
                ui::t!("shape_selected_drag_move").into()
            };
            return;
        }
        self.shape_sel = None;
        // 選択が外れたらポイント編集も畳む — 残すと、選んでいない図形の
        // 点だけが浮いて、押しても何も起きない取っ手になる
        self.point_edit = None;
        self.pt_drag = None;
        self.shape_multi.clear();
        // A shape or text box that another program put into the file
        if self.rshape_press(x, y, clicks) {
            return;
        }
        if self.rsel.is_none() && self.rshape_at(x, y).is_some() {
            return; // part of a group, a diagram or a chart: the status bar says so
        }
        // 浮いている画像(グラフ)も同じ扱い
        if let Some((i, (sx, sy), corner)) = self.image_at(x, y) {
            self.commit();
            self.grabbed = true;
            self.img_sel = Some(i);
            self.img_drag = Some((i, (x, y), (sx, sy), corner));
            self.status = if corner {
                ui::t!("drag_corner_resize_aspect").into()
            } else {
                ui::t!("image_selected_drag_move").into()
            };
            return;
        }
        self.img_sel = None;
        if self.read_image_at(x, y) {
            // 読み込んだ画像は原文持ち越しが正 — 動かせないと正直に言う
            self.status = ui::t!(
                "images_loaded_file_cant"
            )
            .into();
        }
        // フィルハンドル(選択枠の右下の小さな四角)。セルの選択より先に見る。
        // ダブルクリック = 隣の列の長さに合わせて下へ(本家と同じ)。
        // ドラッグ = 引いた所まで写す。発注者 2026-08-14「Excel では
        // そんな変な操作はしない」— 本家の手はこれ、が発端
        if self.tool.is_none() && self.fn_args.is_none() && self.ref_pick.is_none() {
            let (fa, fb) = self.fill_corner();
            if let Some((_, _, x1, y1)) = self.range_px(fa, fb) {
                if (x - x1).abs() <= 5.0 && (y - y1).abs() <= 5.0 {
                    self.commit();
                    if clicks >= 2 {
                        self.fill_handle_auto();
                    } else {
                        self.fill_drag = Some((fa, fb, fb, ctrl));
                        self.status =
                            ui::t!("drag_down_right_copy")
                                .into();
                    }
                    return;
                }
            }
        }
        // 見出しの境界の取っ手が最優先(セルの当たり判定より先に見る)。
        // **ダブルクリックの自動調整は撤去した**(2026-08-03 発注者報告)。
        // 押し直し・掴み直しは 400ms 以内なら click_count が 2,3,… と数えられる
        // (Wayland の仕様)ので、クリック数で分岐するとやり直しのドラッグを
        // 自動調整が横取りする — ドラッグは常にドラッグでなければならない
        let _ = clicks;
        if let Some((is_col, idx)) = self.size_grip_at(x, y) {
            self.commit();
            if std::env::var_os("JO_MOUSE_LOG").is_some() {
                eprintln!("grip: col={is_col} idx={idx} x={x:.0} y={y:.0}");
            }
            self.size_drag = Some(SizeDrag {
                col: is_col,
                idx,
                grab: if is_col { x } else { y },
                base: if is_col { self.col_px(idx) } else { self.row_px(idx) },
                moved: false,
            });
            return;
        }
        // 見出しの左上の角 = **全部のセルを選ぶ**(Excel の作法。
        // 発注者 2026-08-14)。行の見出しでも列の見出しでもない唯一のセル
        // The outline area (buttons act through their own handlers; the rest does nothing)
        if self.show_headers && (x < self.og_w() || y < self.og_h()) {
            return;
        }
        if x < self.head_w() && y < self.head_h() && self.show_headers {
            if !self.commit() {
                return;
            }
            // **表の端まで**(列・行の見出しと同じ決め — 発注者 2026-08-14)。
            // Ctrl+A は「使われている範囲」で別の道具。角は列と行の交わりなので、
            // 列ぜんぶ × 行ぜんぶ = 表ぜんぶが筋
            self.anchor = Some(Pos::new(LAST_ROW, LAST_COL));
            self.cursor = Pos::new(0, 0);
            self.sync_input();
            self.status = ui::t!("selected_whole_sheet").into();
            return;
        }
        // 見出しのクリック = 列・行の選択(Excel の作法)。撫でれば複数列・行
        if y < self.head_h() && x >= self.head_w() {
            if let Some(c) = self.col_at(x) {
                if !self.commit() {
                    return;
                }
                if shift {
                    // いまの選択の起点の列から伸ばす
                    let a = if self.whole_line_selected() { self.anchor.map_or(self.cursor.col, |p| p.col) } else { self.cursor.col };
                    self.select_cols(a, c);
                } else {
                    self.select_cols(c, c);
                    self.head_drag = Some((true, c));
                }
            }
            return;
        }
        if x < self.head_w() && y >= self.head_h() {
            if let Some(r) = self.row_at(y) {
                if !self.commit() {
                    return;
                }
                if shift {
                    let a = if self.whole_line_selected() { self.anchor.map_or(self.cursor.row, |p| p.row) } else { self.cursor.row };
                    self.select_rows(a, r);
                } else {
                    self.select_rows(r, r);
                    self.head_drag = Some((false, r));
                }
            }
            return;
        }
        // 左上の角 = 使われている範囲の全選択(Ctrl+A と同じ)
        if x < self.head_w() && y < self.head_h() {
            if !self.commit() {
                return;
            }
            let (rows, cols) = self.sheet().extent();
            if rows > 0 {
                self.anchor = Some(Pos::new(rows - 1, cols.saturating_sub(1)));
                self.cursor = Pos::new(0, 0);
                self.sync_input();
                self.status = ui::tf!("a1_selected", self.anchor.unwrap_or(self.cursor).a1()).into();
            }
            return;
        }
        let Some(p) = self.cell_at(x, y) else { return };
        // 結合の中はどこを押しても左上(Excel と同じ)。呑まれた見えない
        // セルにカーソルが立つと、そこへ書けてしまう — 帳票の事故
        let p = self.merge_of(p).map(|(a, _)| a).unwrap_or(p);
        // 関数の引数の画面が開いている間は、セルのクリックで
        // **いまの欄に参照が入る**。そのままドラッグすると範囲(A1:C9)になる
        if self.fn_args.is_some() {
            let a1 = p.a1();
            if let Some(a) = &mut self.fn_args {
                if a.eds.is_empty() {
                    return;
                }
                let i = a.focus.min(a.eds.len() - 1);
                a.eds[i] = Editor::new(&a1);
                a.eds[i].move_to(a1.len(), false);
                a.pick_from = Some(p);
            }
            self.fn_args_recalc();
            return;
        }
        // 式の直入力中は、セルのクリックで**参照がカーソルに入る**(Excel の
        // 作法)。入るのは参照を待つ場所(= ( , 演算子の直後)のときだけ —
        // それ以外の場所でのクリックは、従来どおり確定して移動
        if (self.editing() || self.edit_armed) && self.input.text().starts_with('=') {
            // A reference put in by the keys or by a click is replaced by the next click
            let live = self.ref_kb_live_range();
            if live.is_some() || self.ref_expected() {
                let a1 = self.ref_disp(p);
                if let Some(r) = live {
                    let mut t = self.input.text().to_string();
                    t.replace_range(r.clone(), &a1);
                    self.input = Editor::new(&t);
                    self.input.move_to(r.start + a1.len(), false);
                } else {
                    self.input.insert(&a1);
                }
                let end = self.input.cursor();
                self.ref_pick = Some((p, end - a1.len()..end));
                self.ref_kb = Some((p, p, end - a1.len()..end));
                return;
            }
        }
        // Ctrl+クリックはリンクを開く(基幹網の外は既定のブラウザに任せる)
        if ctrl && !shift {
            if let Some(url) = self.sheet().links.get(&p).cloned() {
                if let Some(loc) = url.strip_prefix('#') {
                    // 帳面の中の場所(#Sheet2!B5 / #B5 / #A1:C9)へ跳ぶ
                    let (name, refs) = match loc.split_once('!') {
                        Some((n, r)) => (Some(n.trim_matches('\'')), r),
                        None => (None, loc),
                    };
                    if let Some(n) = name {
                        match self.book.sheets.iter().position(|s| s.name == n) {
                            Some(i) => self.active = i,
                            None => {
                                self.status = ui::tf!("sheet_not_found", n).into();
                                return;
                            }
                        }
                    }
                    let mut it = refs.split(':');
                    let a = it.next().and_then(Pos::parse);
                    let b = it.next().and_then(Pos::parse);
                    if let Some(a) = a {
                        self.anchor = b;
                        self.cursor = a;
                        self.sync_input();
                        self.status = ui::tf!("jumped_link_target", loc).into();
                    } else {
                        self.status = ui::tf!("link_target_not_valid", loc).into();
                    }
                    return;
                }
                // Only http, https and mailto links go to the OS; a received
                // workbook can carry file:, program paths or other schemes.
                if !ui::link_goes_outside(&url) {
                    self.status = ui::tf!("link_not_opened", url).into();
                    return;
                }
                self.status = match ui::open_outside(&url) {
                    ui::Opened::Yes => ui::tf!("opening", url).into(),
                    ui::Opened::JustNow => {
                        ui::t!("just_opened_give_window").into()
                    }
                    ui::Opened::Failed => {
                        ui::tf!("no_application_associated_file", url).into()
                    }
                };
                return;
            }
        }
        if !self.commit() {
            // 入力規則で戻された。移動すると打った文字が黙って消えるので留まる
            return;
        }
        // 刷毛(書式のコピー)を持っていたら、押した先に塗って手放す
        if let Some(f) = self.brush.take() {
            // A large table has a format for each column, not for each cell
            if self.is_large() {
                self.cursor = p;
                self.sync_input();
                self.large_refuse();
                return;
            }
            self.checkpoint();
            // A click paints an area as big as the source range; a selection gets the pattern
            // repeated over it (Euro-Office)
            let (a, b) = if shift && self.anchor.is_some() {
                self.sel_rect()
            } else {
                let (h, w) = (f.len() as u32, f.first().map_or(1, |r| r.len()) as u32);
                (p, Pos::new(p.row + h.max(1) - 1, p.col + w.max(1) - 1))
            };
            self.paint_brush(&f, a, b);
            self.brush_paint = Some((f, (a, b)));
            self.cursor = p;
            // A drag from here selects the range that is painted when the button goes up
            if !shift {
                self.anchor = None;
                self.drag = Some(p);
            }
            self.sync_input();
            self.status = ui::tf!("format_painted_onto_ctrl", p.a1()).into();
            return;
        }
        if shift {
            // Shift+click extends from the active cell: it stays, the far corner goes to the click
            if let Some(origin) = self.whole_line_origin() {
                self.cursor = origin;
            }
            self.sel_box = None;
            self.anchor = Some(p);
        } else {
            self.anchor = None;
            self.drag = Some(p);
            self.cursor = p;
        }
        self.sync_input();
        // ダブルクリックはその場で編集(次の打鍵が追記になる — Excel の作法)
        if clicks >= 2 {
            self.edit_enter = false;
            self.bar_edit = false;
            self.edit_armed = true;
            self.input.move_to(self.input.text().len(), false);
            self.status = ui::t!("editing_typing_appends_cell").into();
        }
    }

    /// 押したまま動いた。通り過ぎたセルまで選択を広げる。
    pub(crate) fn mouse_drag_at(&mut self, x: f32, y: f32) {
        if let Some((_, end)) = &mut self.shape_rubber {
            *end = (x, y);
            return;
        }
        // 式の直入力のセル掴み: 入れた参照を「起点:いま」の範囲に置き換える
        if let Some((from, range)) = self.ref_pick.clone() {
            let Some(p) = self.cell_at(x, y) else { return };
            let (ra, rb) = (from.row.min(p.row), from.row.max(p.row));
            let (ca, cb) = (from.col.min(p.col), from.col.max(p.col));
            let text = if from == p {
                self.ref_disp(p)
            } else {
                format!(
                    "{}:{}",
                    self.ref_disp(Pos::new(ra, ca)),
                    self.ref_disp(Pos::new(rb, cb))
                )
            };
            let mut t = self.input.text().to_string();
            if range.end <= t.len() {
                t.replace_range(range.clone(), &text);
                self.input = Editor::new(&t);
                self.input.move_to(range.start + text.len(), false);
                self.ref_pick = Some((from, range.start..range.start + text.len()));
                self.ref_kb = Some((from, p, range.start..range.start + text.len()));
            }
            return;
        }
        // 関数の引数のセル掴み: なぞった範囲「起点:いま」を欄に入れる
        if self.fn_args.as_ref().is_some_and(|a| a.pick_from.is_some()) {
            let Some(p) = self.cell_at(x, y) else { return };
            if let Some(a) = &mut self.fn_args {
                let Some(from) = a.pick_from else { return };
                let i = a.focus.min(a.eds.len().saturating_sub(1));
                let (ra, rb) = (from.row.min(p.row), from.row.max(p.row));
                let (ca, cb) = (from.col.min(p.col), from.col.max(p.col));
                let text = if from == p {
                    p.a1()
                } else {
                    format!("{}:{}", Pos::new(ra, ca).a1(), Pos::new(rb, cb).a1())
                };
                a.eds[i] = Editor::new(&text);
                a.eds[i].move_to(text.len(), false);
            }
            self.fn_args_recalc();
            return;
        }
        if self.tool == Some(2) {
            // 消しゴムはなぞっている間ずっと効く
            if let Some(i) = self.ink_at(x, y) {
                self.checkpoint();
                self.sheet_mut().shapes_new.remove(i);
                self.dirty = true;
            }
            return;
        }
        if let Some(pts) = &mut self.ink_cur {
            // 近すぎる点は捨てる(点の数を抑える)
            let far = pts
                .last()
                .map(|(lx, ly)| (x - lx).abs() + (y - ly).abs() > 2.0)
                .unwrap_or(true);
            if far {
                pts.push((x, y));
            }
            return;
        }
        if let Some((is_col, start)) = self.head_drag {
            // 見出しから始めた選択は、どこを通っても列・行の選択のまま
            if is_col {
                if let Some(c) = self.col_at(x) {
                    if self.cursor.col != c {
                        self.select_cols(start, c);
                    }
                }
            } else if let Some(r) = self.row_at(y) {
                if self.cursor.row != r {
                    self.select_rows(start, r);
                }
            }
            return;
        }
        let Some(start) = self.drag else { return };
        let Some(p) = self.cell_at(x, y) else { return };
        if self.anchor.unwrap_or(self.cursor) == p {
            return;
        }
        // The first cell stays the active one (the cursor); the far corner follows the mouse
        self.cursor = start;
        self.sel_box = None;
        self.anchor = if p == start { None } else { Some(p) };
        if self.anchor.is_some() {
            let (a, b) = self.sel_rect();
            self.status = format!("{}:{}", a.a1(), b.a1()).into();
        }
        self.sync_input();
    }

    /// 離した。ドラッグ選択はここで確定する。
    /// フィルハンドルのドラッグ中。下か右の**どちらか**に伸ばす(本家と同じ)
    pub(crate) fn fill_drag_at(&mut self, x: f32, y: f32) {
        let Some((a, b, _, ctrl)) = self.fill_drag else { return };
        let Some(p) = self.cell_at(x, y) else { return };
        let to = if p.row > b.row {
            Pos::new(p.row, b.col)
        } else if p.col > b.col {
            Pos::new(b.row, p.col)
        } else {
            b
        };
        self.fill_drag = Some((a, b, to, ctrl));
    }

    /// Paints the formats of the Copy Style source over `a..=b`, the pattern repeated
    fn paint_brush(&mut self, f: &[Vec<CellFormat>], a: Pos, b: Pos) {
        let (h, w) = (f.len().max(1) as u32, f.first().map_or(1, |r| r.len()).max(1) as u32);
        for r in a.row..=b.row {
            for cch in a.col..=b.col {
                let q = Pos::new(r, cch);
                let fmt = f.get(((r - a.row) % h) as usize).and_then(|row| row.get(((cch - a.col) % w) as usize));
                let mut cell = self.sheet().get(q).cloned().unwrap_or_default();
                cell.fmt = fmt.cloned().unwrap_or_default();
                self.sheet_mut().set(q, cell);
            }
        }
        self.dirty = true;
    }

    pub(crate) fn mouse_up(&mut self) {
        // The brush was dragged over a range: that range gets the formats, in the same undo step
        if let Some((f, painted)) = self.brush_paint.take() {
            if self.anchor.is_some() {
                let (a, b) = self.sel_rect();
                if (a, b) != painted {
                    // What the click painted outside the range goes back to the sheet's own
                    // cells only through undo; the range is painted over
                    self.paint_brush(&f, a, b);
                    self.sync_input();
                }
            }
        }
        // フィルハンドルを離した = 写す(伸ばしていなければ何もしない)
        if let Some((a, b, to, ctrl)) = self.fill_drag.take() {
            if to != b {
                self.fill_handle_apply(a, b, to, ctrl);
            }
            return;
        }
        // 関数の引数・式の直入力のセル掴みは、離した所で終わり
        if let Some(a) = &mut self.fn_args {
            a.pick_from = None;
        }
        self.ref_pick = None;
        self.edit_drag = 0;
        if let Some(((x0, y0), (x1, y1))) = self.shape_rubber.take() {
            self.finish_shape_draw((x0, y0), (x1, y1));
            return;
        }
        if let Some(pts) = self.ink_cur.take() {
            self.finish_ink(pts);
            return;
        }
        if std::env::var_os("JO_MOUSE_LOG").is_some() {
            eprintln!(
                "up size_drag={} moved={:?}",
                self.size_drag.is_some(),
                self.size_drag.as_ref().map(|d| d.moved)
            );
        }
        if self.size_drag.take().is_some() {
            // 幅・高さの確定。status は size_drag_at が出している
            return;
        }
        if self.head_drag.take().is_some() {
            return; // 列・行の選択の確定。status は select_* が出している
        }
        self.grabbed = false;
        if self.pt_drag.take().is_some() {
            return; // 点の移動の確定。status はつまんだ時に出している
        }
        if self.shape_rot.take().is_some() {
            return; // 回転の確定。status はドラッグ中に出している
        }
        if self.shape_drag.take().is_some() {
            return;
        }
        if self.rdrag.take().is_some() {
            return; // a read shape moved or resized
        }
        if self.img_drag.take().is_some() {
            return; // 画像の移動・大きさの確定。status はドラッグ中に出している
        }
        if self.slicer_drag.take().is_some() {
            return; // スライサーの板の移動の確定
        }
        if self.drag.take().is_some() && self.anchor.is_some() {
            let (a, b) = self.sel_rect();
            self.status = format!("{}:{}", a.a1(), b.a1()).into();
        }
    }

    /// 右クリック。選択の中ならその選択への操作、外ならそのセルへ移ってから
    /// メニューを出す(Excel の作法)。
    pub(crate) fn right_click_at(&mut self, x: f32, y: f32) {
        self.menu_shape = false;
        // 浮いている図形の上 = 図形の専用メニュー(本家の作法)。
        // 図形はセルの上に描かれているので、セルより先に見る
        if let Some((i, _, _)) = self.shape_at(x, y) {
            self.commit();
            // Ctrl+クリックで束ねた選択の中なら保つ(整列へ続く)。外なら選び直す
            if self.shape_sel != Some(i) && !self.shape_multi.contains(&i) {
                self.shape_multi.clear();
                self.shape_sel = Some(i);
            }
            self.img_sel = None;
            self.rsel = None;
            self.menu_at = Some((x, y));
            self.menu_sub = None;
            self.menu_head = None;
            self.menu_shape = true;
            return;
        }
        // The outline area has no menu
        if self.show_headers && (x < self.og_w() || y < self.og_h()) {
            return;
        }
        // A right click on a heading selects that column or row before the menu opens. The
        // selection stays only when it holds the whole column or row (Euro-Office:
        // changeSelectionStartPointRightClick). A selected row crosses every column, and
        // "Delete" in the menu of one column would take them all.
        if y < self.head_h() && x >= self.head_w() {
            if let Some(c) = self.col_at(x) {
                let (a, b) = self.sel_rect();
                if !(self.anchor.is_some() && a.row == 0 && b.row >= LAST_ROW && (a.col..=b.col).contains(&c)) {
                    if !self.commit() {
                        return;
                    }
                    self.select_cols(c, c);
                }
                self.menu_at = Some((x, y));
                self.menu_sub = None;
                self.menu_head = Some(true);
            }
            return;
        }
        if x < self.head_w() && y >= self.head_h() {
            if let Some(r) = self.row_at(y) {
                let (a, b) = self.sel_rect();
                if !(self.anchor.is_some() && a.col == 0 && b.col >= LAST_COL && (a.row..=b.row).contains(&r)) {
                    if !self.commit() {
                        return;
                    }
                    self.select_rows(r, r);
                }
                self.menu_at = Some((x, y));
                self.menu_sub = None;
                self.menu_head = Some(false);
            }
            return;
        }
        if let Some(p) = self.cell_at(x, y) {
            let (a, b) = self.sel_rect();
            let inside = self.anchor.is_some()
                && (a.row..=b.row).contains(&p.row)
                && (a.col..=b.col).contains(&p.col);
            if !inside && p != self.cursor {
                if !self.commit() {
                    // 入力規則で戻された。移動せずメニューも出さない
                    return;
                }
                self.anchor = None;
                self.cursor = p;
                self.sync_input();
            }
        }
        self.menu_at = Some((x, y));
        self.menu_head = None;
        self.menu_sub = None;
    }

    /// 範囲の見えている部分の px 矩形 (x0, y0, x1, y1)。全部画面の外なら None。
    /// フィルハンドルを描く(押す)ときの選択の角。角のセルが結合に
    /// 呑まれていたら**結合の外周**まで広げる — 親セル1個分の角に描くと、
    /// 結合の真ん中に緑の四角が浮く(発注者 2026-08-14「中央にゴミ」)
    pub(crate) fn fill_corner(&self) -> (Pos, Pos) {
        let (a, b) = self.sel_rect();
        let a = self.merge_of(a).map(|(ma, _)| ma).unwrap_or(a);
        let b = self.merge_of(b).map(|(_, mb)| mb).unwrap_or(b);
        (a, b)
    }

    /// 分割の仕切りの位置 — (上の帯の下端 y, 帯どうしの境目 x, 帯が右か)。
    /// 格子の面の左上からの px です。分割していなければどちらも None。
    ///
    /// `range_px` は使いません。分割では**同じ行が二度出ることがある**ので、
    /// 行番号で引くと最初の1つを拾ってしまい、線が別の場所に出ます。
    /// ここは並びの何番目かで数えます。
    ///
    /// 右から左のシートは列の並びが逆になるので、帯は右側に来ます。
    pub(crate) fn split_edge(&self) -> (Option<f32>, Option<f32>, bool) {
        let Some(sp) = self.split else { return (None, None, false) };
        let rtl = self.sheet().rtl;
        let y = (sp.row > 0).then(|| {
            let rows = self.visible_rows();
            self.head_h() + rows.iter().take(sp.row as usize).map(|&r| self.row_px(r)).sum::<f32>()
        });
        let x = (sp.col > 0).then(|| {
            let cols = self.visible_cols();
            let just_before = if rtl { cols.len().saturating_sub(sp.col as usize) } else { 0 };
            let n = if rtl { just_before } else { sp.col as usize };
            self.head_w() + cols.iter().take(n).map(|&c| self.col_px(c)).sum::<f32>()
        });
        (y, x, rtl)
    }

    pub(crate) fn range_px(&self, a: Pos, b: Pos) -> Option<(f32, f32, f32, f32)> {
        let (mut x0, mut x1) = (None, None);
        let mut x = self.head_w();
        for c in self.visible_cols() {
            let w = self.col_px(c);
            if c >= a.col && c <= b.col {
                if x0.is_none() {
                    x0 = Some(x);
                }
                x1 = Some(x + w);
            }
            x += w;
        }
        let (mut y0, mut y1) = (None, None);
        let mut y = self.head_h();
        for r in self.visible_rows() {
            let h = self.row_px(r);
            if r >= a.row && r <= b.row {
                if y0.is_none() {
                    y0 = Some(y);
                }
                y1 = Some(y + h);
            }
            y += h;
        }
        Some((x0?, y0?, x1?, y1?))
    }

    /// **一覧やパレットを出す場所(格子の面の px)。**
    ///
    /// リボンのボタンから開いたときは押したボタンの真下、キー操作や格子の
    /// 上からならいまのセルの下。以前はどこから開いても必ずセルの下に出て
    /// いて、リボンで書体を選ぼうとすると一覧が画面の下の方に飛んでいた
    /// (発注者報告 2026-08-08)。**一覧は押した場所の近くに出す。**
    ///
    pub(crate) fn pop_anchor(&self) -> (f32, f32) {
        // 開くたびに取り直す。リボンから来ていなければ 0(セルに合わせる)
        if self.pop_at.is_none() {
            self.pop_btn_w.set(0.0);
        }
        if let Some(at) = self.pop_at {
            // 上へ開くときの基準(ボタンの上辺)は run_from_ribbon が入れてある
            return at;
        }
        // セルから開くときは**そのセルの上辺**が上へ開くときの基準になる。
        // 下に入らなければセルの上に出す(いちばん下の行で効く)
        let (x, y) = self
            .cell_origin_px(self.cursor)
            .unwrap_or((self.head_w() + 16.0, self.head_h() + 16.0));
        self.pop_top.set(y);
        (x, y + self.row_px(self.cursor.row))
    }

    /// いまのセルの書体名(指定が無ければ既定)。コンボを開くとき今の位置へ送るのに使う
    pub(crate) fn cur_font_name(&self) -> String {
        let f = self.sheet().get(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
        self.eff_font(&f).unwrap_or_else(|| "Noto Sans JP".to_string())
    }

    /// いまのセルの文字の大きさ(pt)。指定が無ければ既定 11pt
    pub(crate) fn cur_size_pt(&self) -> f32 {
        self.sheet()
            .get(self.cursor)
            .and_then(|c| c.fmt.size_c)
            .map(|c| c as f32 / 100.0)
            .unwrap_or(self.default_pt())
    }

    /// **小窓(… の側)が開いているか。** `DIALOG_IDS` の腕が立てる
    /// 旗の総和 — 印(…)と1対1で揃える(ずれると印が嘘になる)。
    /// `fn_args` は「関数を挿入」の第2段(引数の画面)なので同じ小窓の続き。
    /// 真の間はリボン全体(タブの切替も)を無効にする — 小窓を出したまま
    /// 他の操作が走って状態が二重になるのを防ぐ。閉じる道は今のまま
    /// (Esc・小窓の中のボタン)。
    pub(crate) fn dialog_open(&self) -> bool {
        // The text of a shape is edited on the sheet, so the ribbon stays usable (its font,
        // size, colour and alignment buttons act on the text)
        (self.prompt.is_some() && !self.shape_text_active())
            || self.msg_box.is_some()
            || self.fn_dlg.is_some()
            || self.fn_args.is_some()
            || self.fmt_panel.is_some()
            || self.dv_dlg.is_some()
            || self.sort_dlg.is_some()
            || self.form.is_some()
    }

    /// 開いている一覧(▾ の側)を畳む。**他のボタンやタブを押したら閉じ、
    /// 押した操作はそのまま効く**約束(発注者 2026-08-14)。セルの押下は
    /// mouse_down_at が既に畳んでいる — 穴だったリボンの側をこれで塞ぐ。
    pub(crate) fn close_menus(&mut self) {
        self.close_pick();
        self.tb_peek = false;
        self.menu_at = None;
        self.menu_rib = None;
        self.menu_direct = false;
        self.border_pal = None;
        self.sym_menu = None;
    }

    /// リボンのボタンから命令を出す。**押したボタンの場所を控えてから**
    /// run_cmd に渡すので、開いた一覧はそのボタンの真下に出る
    /// ([`Self::pop_anchor`] / [`pop_under`])。
    pub(crate) fn run_from_ribbon(&mut self, id: &'static str, at_x: f32, cx: &mut Context<Self>) {
        // 小窓中はリボンから何も通さない(描画の縛りと二重 — 鍵盤の
        // Alt ヒント経由など、ボタンの絵を通らない道からも入るため)
        if self.dialog_open() {
            return;
        }
        // Any other button leaves the text of a shape first
        if self.shape_text_active()
            && !(Self::FORMAT_CMDS.contains(&id) || id.starts_with("font") || id.starts_with("align") || id == "bold")
        {
            self.finish_shape_text();
        }
        // 開いている一覧は畳んでから走らせる(一覧を開くボタンなら
        // run_cmd が開き直すので、置き換えの動きも自然に出る)
        self.close_menus();
        let pane = self.pane_box.get();
        let btn = self.btn_box.borrow().get(id).copied();
        // 描く前に鍵から呼ばれた等でボタンの場所が無ければ押した点を使う
        self.pop_btn_w.set(btn.map(|b| b.2).unwrap_or(0.0));
        // 上へ開くときの基準はボタンの上辺(面を基準にした y)。
        // 場所が分からない逃げ道では、押した点をボタンの上辺と見なす
        self.pop_top.set(match btn {
            Some(b) => b.1 - pane.1,
            None => -2.0,
        });
        self.pop_at = Some(match btn {
            Some(b) => pop_under(b, pane),
            None => pop_at_click(at_x, pane),
        });
        self.run_cmd(id, cx);
        self.pop_at = None;
        self.open_btn = self.list_open().then_some(id);
        // The panel of the More button closes when a command in it is chosen (unless the command
        // opened a list under its button)
        if !self.list_open() {
            self.more_open = false;
        }
    }

    /// A drop-down list, menu or palette that a ribbon button opens is showing
    pub(crate) fn list_open(&self) -> bool {
        self.pick.is_some() || self.menu_rib.is_some() || self.border_pal.is_some() || self.gallery_open || self.sym_menu.is_some()
    }

    /// **このセルは保護で堰き止められるか。** 保護していないなら誰でも書ける。
    /// 保護中は、`unlocked` を立てたセル(=書式で「ロックを外した」セル)
    /// だけが書ける — 帳票の「記入欄だけ開ける」作法(Excel と同じ)。
    ///
    /// **「範囲を保護する」で登録した範囲の中は、保護中でも書けます**
    /// (Excel の「範囲の編集を許可」と同じ意味。xlsx の protectedRanges)。
    /// 範囲の外は、セルのロックの設定どおりに止めます。
    pub(crate) fn cell_locked(&self, p: Pos) -> bool {
        // A read-only part (the Flet control's `read_only`) refuses every cell
        if self.part_ro() {
            return true;
        }
        if !self.sheet().protected {
            return false;
        }
        if self.in_allowed_range(p) {
            return false;
        }
        !self.sheet().get(p).map(|c| c.fmt.unlocked).unwrap_or(false)
    }

    /// このセルは「範囲を保護する」で登録した許す範囲の中か。
    /// A range with a password counts only after it was unlocked in this session.
    pub(crate) fn in_allowed_range(&self, p: Pos) -> bool {
        self.sheet().protect_ranges.iter().any(|(the_name, sq)| {
            if self.range_key(the_name).is_some() && !self.range_is_open(the_name) {
                return false;
            }
            sq_contains(sq, p)
        })
    }

    /// The password of the protected range `name` of the active sheet, when the file gave one
    /// (`hashValue` with its salt, or the old `password`; ECMA-376 18.3.1.79)
    pub(crate) fn range_key(&self, name: &str) -> Option<book::ProtectKey> {
        let k = self.sheet().protect_range_keys.get(name)?;
        let xlsx: Vec<(String, String)> = k.iter().filter(|(n, _)| n != "securityDescriptor").cloned().collect();
        if !xlsx.iter().any(|(n, _)| n == "hashValue" || n == "password") {
            return None;
        }
        Some(book::ProtectKey { xlsx, ods: None })
    }

    pub(crate) fn range_is_open(&self, name: &str) -> bool {
        self.ranges_open.contains(&(self.sheet().name.clone(), name.to_string()))
    }

    /// The first range with a password, not yet unlocked, that the selection touches (index in
    /// `protect_ranges`). Only a protected sheet asks.
    pub(crate) fn range_pw_hit(&self) -> Option<usize> {
        if !self.sheet().protected {
            return None;
        }
        let (a, b) = self.sel_rect();
        self.sheet().protect_ranges.iter().position(|(the_name, sq)| {
            if self.range_key(the_name).is_none() || self.range_is_open(the_name) {
                return false;
            }
            let Some((x, y)) = sq.split_once(':') else { return false };
            let (Some(c), Some(d)) = (Pos::parse(x), Pos::parse(y)) else { return false };
            c.row.min(d.row) <= b.row && c.row.max(d.row) >= a.row && c.col.min(d.col) <= b.col && c.col.max(d.col) >= a.col
        })
    }

    /// An edit was refused because of the protection: says so in the status, and asks for the
    /// password when the cells are in a range that has one (Euro-Office's "Unlock range").
    pub(crate) fn refuse_locked(&mut self) {
        self.status = Self::protected_msg().into();
        if self.form.is_none() {
            if let Some(i) = self.range_pw_hit() {
                self.open_range_pw(i);
            }
        }
    }

    /// The sheet is protected with a password: what the protection allows, and the ranges it
    /// leaves open, change only after it is released with the password. Says so in the status.
    pub(crate) fn password_holds_protection(&mut self) -> bool {
        if self.sheet().protected && self.sheet().protect_key.is_some() {
            self.status = ui::t!("pw_unprot_sheet_desc").into();
            true
        } else {
            false
        }
    }

    /// A cell in the selected rows (in the columns the sheet uses) is locked
    pub(crate) fn sel_rows_have_locked(&self) -> bool {
        let (a, b) = self.sel_rect();
        let cols = self.sheet().extent().1.max(1);
        (a.row..=b.row).any(|r| (0..cols).any(|c| self.cell_locked(Pos::new(r, c))))
    }

    /// A cell in the selected columns (in the rows the sheet uses) is locked
    pub(crate) fn sel_cols_have_locked(&self) -> bool {
        let (a, b) = self.sel_rect();
        let rows = self.sheet().extent().0.max(1);
        (a.col..=b.col).any(|c| (0..rows).any(|r| self.cell_locked(Pos::new(r, c))))
    }

    /// 選んでいる範囲に、保護で書けないセルが1つでもあるか
    pub(crate) fn sel_locked(&self) -> bool {
        if !self.sheet().protected && !self.part_ro() {
            return false;
        }
        let (a, b) = self.sel_rect();
        (a.row..=b.row).any(|r| (a.col..=b.col).any(|c| self.cell_locked(Pos::new(r, c))))
    }

    /// 保護中に断ったときの言い分。**何をすれば通るかまで言う**
    pub(crate) fn protected_msg() -> String {
        ui::t!("sheet_protected_unlock_cell").into()
    }

    /// いま表示されているセルの左上(格子領域の px)。画面の外なら None。
    pub(crate) fn cell_origin_px(&self, p: Pos) -> Option<(f32, f32)> {
        let mut x = self.head_w();
        let mut cfound = false;
        for c in self.visible_cols() {
            if c == p.col {
                cfound = true;
                break;
            }
            x += self.col_px(c);
        }
        let mut y = self.head_h();
        let mut rfound = false;
        for r in self.visible_rows() {
            if r == p.row {
                rfound = true;
                break;
            }
            y += self.row_px(r);
        }
        (cfound && rfound).then_some((x, y))
    }

    /// 形式を選択して貼り付け。mode: values / formulas / formats / transpose
    /// Whether a paste of `rows` by `cols` cells at the cursor must not go on, as for Ctrl+V: a
    /// cell of it is locked, or it would cut an array formula in two. The reason is said
    pub(crate) fn paste_blocked(&mut self, rows: usize, cols: usize) -> bool {
        let at = self.cursor;
        let end = Pos::new(
            (at.row + rows.max(1) as u32 - 1).min(crate::LAST_ROW),
            (at.col + cols.max(1) as u32 - 1).min(crate::LAST_COL),
        );
        if self.part_ro() || self.sheet().protected {
            let locked = (at.row..=end.row).any(|r| (at.col..=end.col).any(|c| self.cell_locked(Pos::new(r, c))));
            if locked {
                self.refuse_locked();
                return true;
            }
        }
        if self.range_cuts_array(at, end) {
            self.status = ui::t!("cant_change_array").into();
            return true;
        }
        false
    }

    pub(crate) fn paste_special(&mut self, mode: &str, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) else {
            self.status = ui::t!("nothing_paste").into();
            return;
        };
        if text.is_empty() {
            return;
        }
        // アプリ内のコピーか(系のクリップボードと控えの突き合わせ)
        let internal = matches!(&self.clip, Some((_, t)) if *t == text) && self.clip_cells.is_some();
        let at = self.cursor;
        let (rows, cols) = match (&self.clip_cells, internal) {
            (Some(g), true) => (g.len(), g.iter().map(|r| r.len()).max().unwrap_or(0)),
            _ => {
                let g = tsv_grid(&text);
                (g.len(), g.iter().map(|r| r.len()).max().unwrap_or(0))
            }
        };
        let (rows, cols) = if mode == "transpose" { (cols, rows) } else { (rows, cols) };
        if self.paste_blocked(rows, cols) {
            return;
        }
        if self.is_large() {
            self.large_paste_special(mode, &text, internal, at);
            return;
        }
        let n = match mode {
            "values" => {
                self.commit();
                self.checkpoint();
                if internal {
                    let cells = self.clip_cells.clone().unwrap_or_default();
                    paste_values_cells(&mut self.book.sheets[self.active], at, &cells)
                } else {
                    let grid = tsv_grid(&text);
                    crate::util::paste_typed_text(&mut self.book.sheets[self.active], at, &grid, self.book.date1904)
                }
            }
            "formulas" => {
                // 式を**ずらさずそのまま**貼る(普通の貼り付けはずらす方)
                self.commit();
                self.checkpoint();
                let grid = tsv_grid(&text);
                paste_grid(&mut self.book.sheets[self.active], at, &grid, None)
            }
            "formats" => {
                if !internal {
                    self.status =
                        ui::t!("formatting_cant_come_another").into();
                    return;
                }
                self.commit();
                self.checkpoint();
                let cells = self.clip_cells.clone().unwrap_or_default();
                paste_formats(&mut self.book.sheets[self.active], at, &cells)
            }
            "transpose" => {
                // 行と列を入れ替えて、値を貼る(式は計算結果の値になる —
                // 転置で参照を正しく回すのは別の話なので、黙って混ぜない)
                self.commit();
                self.checkpoint();
                if internal {
                    let cells = transpose(&self.clip_cells.clone().unwrap_or_default());
                    paste_values_cells(&mut self.book.sheets[self.active], at, &cells)
                } else {
                    let grid = transpose(&tsv_grid(&text));
                    crate::util::paste_typed_text(&mut self.book.sheets[self.active], at, &grid, self.book.date1904)
                }
            }
            _ => return,
        };
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = match mode {
            "values" => ui::tf!("values_pasted_into_cells", n),
            "formulas" => ui::tf!("formulas_pasted_into_cells", n),
            "formats" => ui::tf!("formatting_copied_onto_cells", n),
            _ => ui::tf!("cells_pasted_transposed_formulas", n),
        }
        .into();
    }

    pub(crate) fn a_paste_values(&mut self, _: &ui::PasteValues, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_values_now(cx);
    }

    /// Ctrl+Shift+V (the part that needs no window). While text is typed (a cell, a shape, the
    /// macro dialog) the characters go there, as with Ctrl+V
    pub(crate) fn paste_values_now(&mut self, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() || self.shape_text_active() || self.editing() || self.object_selected() {
            self.paste_now(cx);
            return;
        }
        self.paste_special("values", cx);
        cx.notify();
    }

    /// The cells a sort of the whole table acts on, and whether their first row is a heading.
    /// Inside the range of a filter that is the filter's range. Otherwise it is the block of
    /// data around the selection (one cell: the table it stands in, as Euro-Office takes it),
    /// and the heading is guessed from the first two rows.
    pub(crate) fn sort_target(&self) -> (Pos, Pos, bool) {
        for f in self.filters() {
            let (a, b) = f.range;
            if (a.row..=b.row).contains(&self.cursor.row) && (a.col..=b.col).contains(&self.cursor.col) {
                return (a, b, true);
            }
        }
        let (a, b) = if self.anchor.is_some() { self.sel_rect() } else { (self.cursor, self.cursor) };
        let (a, b) = self.sheet().current_region(a, b);
        (a, b, self.sheet().guess_header(a, b))
    }

    /// A merged cell that touches the range stops a sort: the sort moves cells, not merges, and
    /// Euro-Office refuses too when the merges are not all of one size (it says so, and nothing
    /// changes). True when the sort must not go on.
    pub(crate) fn sort_blocked_by_merge(&mut self, a: Pos, b: Pos) -> bool {
        // A protected sheet is sorted only when it allows sorting and no cell of the range is
        // locked (Euro-Office: ChangeOnProtectedSheet); a sort moves the cells that are locked
        if (self.sheet().protected || self.part_ro())
            && (self.part_ro()
                || !self.sheet().protect_allow.sort
                || (a.row..=b.row).any(|r| (a.col..=b.col).any(|c| self.cell_locked(Pos::new(r, c)))))
        {
            self.refuse_locked();
            return true;
        }
        // A range that holds an array formula, or a part of one, is not sorted (Euro-Office:
        // CannotChangeFormulaArray)
        if self.sheet().cse.iter().any(|(o, (h, w))| {
            o.row <= b.row && o.row + h - 1 >= a.row && o.col <= b.col && o.col + w - 1 >= a.col
        }) {
            self.status = ui::t!("cant_change_array").into();
            return true;
        }
        let hit = self.sheet().merges.iter().any(|(x, y)| {
            x.row <= b.row && y.row >= a.row && x.col <= b.col && y.col >= a.col
        });
        if hit {
            self.warn(ui::t!("sort_merged_cells"));
        }
        hit
    }

    /// Sorts `a..=b` by the column `c` (one undo step, formulas follow their rows) and shows
    /// what was done. False when the column is not in the range.
    fn sort_cells(&mut self, a: Pos, b: Pos, header: bool, c: u32, asc: bool, only: bool) -> bool {
        if c < a.col || c > b.col {
            self.warn(ui::t!("range_cannot_apply"));
            return false;
        }
        self.commit();
        if self.sort_blocked_by_merge(a, b) {
            return false;
        }
        self.checkpoint();
        self.book.sheets[self.active].sort_region(a, b, &[(c, asc)], header, false, false, true);
        self.note_sort(vec![book::SortKey { index: c, desc: !asc }], false, false);
        self.dirty = true;
        recalc_book(&mut self.book, self.active);
        if self.auto_filter.is_some() {
            self.sync_filter_hidden();
        }
        // The formula bar holds the cell as it was before the sort; without this the next
        // commit writes the old value back
        self.sync_input();
        let order = if asc { ui::t!("ascending") } else { ui::t!("descending") };
        self.status = if only {
            ui::tf!("sorted_range_only_ctrl", a.a1(), b.a1(), order).into()
        } else {
            ui::tf!("sorted_column_order", Pos::new(0, c).a1().trim_end_matches('1'), order).into()
        };
        true
    }

    /// Ascending or descending on the column of the cursor (the ribbon and the context menu)
    pub(crate) fn sort_active(&mut self, asc: bool) {
        // A large table is always sorted whole, by the column of the cursor: the question
        // about the selection is not asked
        if self.is_large() {
            return self.sort_col(self.cursor.col, asc);
        }
        if self.sort_range_empty() {
            return;
        }
        let (a, b) = if self.anchor.is_some() { self.sel_rect() } else { (self.cursor, self.cursor) };
        // One cell: the table around it, with no question (Euro-Office)
        if a == b {
            return self.sort_col(self.cursor.col, asc);
        }
        // Several rows and columns: just those cells
        if b.row > a.row && b.col > a.col {
            return self.sort_range_now(a, b, asc);
        }
        // One row or column: when the table goes on beside it, ask whether to take it in
        let (ra, rb) = self.sheet().current_region(self.cursor, self.cursor);
        let grows = !((a, b) == (ra, rb) || (ra == rb) || (a.col == ra.col && b.col == rb.col));
        if grows {
            let at = self.pop_anchor();
            self.sort_pend = Some(asc);
            self.pick_kind = "sort-expand";
            self.pick = Some((
                menu(&[
                    ui::item!("expand_selection_neighbouring_columns"),
                    ui::item!("sort_selection_only_fall"),
                    ui::item!("cancel"),
                ]),
                at,
            ));
            self.status = ui::t!("there_data_next_selection").into();
            return;
        }
        self.sort_range_now(a, b, asc);
    }

    /// The table around the selection, with the selection grown to it (after "Expand the selection")
    pub(crate) fn sort_expanded(&mut self, asc: bool) {
        let (a, b) = if self.anchor.is_some() { self.sel_rect() } else { (self.cursor, self.cursor) };
        let (a, b) = self.sheet().current_region(a, b);
        let header = self.sheet().guess_header(a, b);
        self.sort_cells(a, b, header, self.cursor.col, asc, false);
    }

    /// Sorts the cells that are selected, and only those (the heading is guessed). Also after
    /// the answer "Continue with the current selection".
    pub(crate) fn sort_range_now(&mut self, a: Pos, b: Pos, asc: bool) {
        let header = self.sheet().guess_header(a, b);
        let c = self.cursor.col.clamp(a.col, b.col);
        self.sort_cells(a, b, header, c, asc, true);
    }

    /// カーソルのセルの色(塗り/文字色)を上に集める並べ替え
    pub(crate) fn sort_color_top(&mut self, use_fill: bool) {
        // A large table has no cell colours
        if self.is_large() {
            return self.large_refuse();
        }
        let fmt = self.sheet().get(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
        let Some(target) = (if use_fill { fmt.fill } else { fmt.color }) else {
            self.status = if use_fill {
                ui::t!("cell_no_fill_colour").into()
            } else {
                ui::t!("cell_no_font_colour").into()
            };
            return;
        };
        self.commit();
        let (a, b, header) = self.sort_target();
        if self.sort_blocked_by_merge(a, b) {
            return;
        }
        self.checkpoint();
        let col = self.cursor.col;
        self.book.sheets[self.active].sort_color_region(a, b, col, use_fill, &target, header);
        self.dirty = true;
        recalc_book(&mut self.book, self.active);
        self.sync_input(); // 古い控えの書き戻しを防ぐ(sort_col と同じ)
        self.status = if use_fill {
            ui::t!("rows_same_cell_colour").into()
        } else {
            ui::t!("rows_same_font_colour").into()
        };
    }

    /// 指定の列で並べ替え(▼のパネルの昇順/降順もここに来る)
    pub(crate) fn sort_col(&mut self, c: u32, asc: bool) {
        if self.is_large() {
            // polars sorts the whole table (the header stays, empties go last, one undo step)
            if self.large_sort(&[(c, asc)], false) {
                self.note_sort(vec![book::SortKey { index: c, desc: !asc }], false, false);
                self.status = ui::tf!("sorted_column_order", Pos::new(0, c).a1().trim_end_matches('1'), if asc { ui::t!("ascending") } else { ui::t!("descending") })
                    .into();
            }
            return;
        }
        self.commit();
        let (a, b, header) = self.sort_target();
        self.sort_cells(a, b, header, c, asc, false);
    }

    /// 数式バーの内容をセルへ。**入力規則(list)に合わない値は入れない**
    /// (Excel と同じ)。false を返したら呼び側は移動しないこと —
    /// 打った文字が黙って消える。Esc でセルの保存内容に戻せる。
    /// 描いた1筆(格子の px の列)を図形(折れ線)にして置く。
    /// **既にある図形の仕組みに乗せる** — xlsx へは custGeom で入り、
    /// Excel でも線に見え、消しゴムも移動も Ctrl+Z も全部そのまま効く
    /// The pointer was lifted after drawing the shape of the gallery: a drag makes it as large as
    /// the rectangle, a plain click puts it in the default size at the point (Euro-Office).
    pub(crate) fn finish_shape_draw(&mut self, a: (f32, f32), b: (f32, f32)) {
        let Some((kind, pts, name)) = self.shape_pending.take() else { return };
        let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
        let dragged = (a.0 - b.0).abs() + (a.1 - b.1).abs() >= 6.0;
        let z = self.zoom.max(0.01);
        let (w, h) = if dragged { ((a.0 - b.0).abs() / z, (a.1 - b.1).abs() / z) } else { (160.0, 100.0) };
        let at = self.cell_at(x0, y0).unwrap_or(self.view);
        let (ox, oy) = self.cell_origin_px(at).unwrap_or((self.head_w(), self.head_h()));
        self.checkpoint();
        let text_box = name == "__textbox";
        let mut sp = book::SheetShape {
            at,
            dx_px: (x0 - ox) / z,
            dy_px: (y0 - oy) / z,
            width_px: w,
            height_px: h,
            kind: kind.into(),
            fill: None,
            line: Some("1B6E3C".into()),
            points: pts,
            ..Default::default()
        };
        if text_box {
            // A text box: no fill, a thin outline, no centring
            sp.line = Some("7F7F7F".into());
            if !dragged {
                sp.width_px = 200.0;
                sp.height_px = 80.0;
            }
        } else if sp.points.is_empty() && !matches!(kind, "line" | "ink" | "marker") {
            Self::default_shape_look(&mut sp);
        }
        // The text typed in it is set in the workbook's font, measured, drawn and printed the same
        sp.text_fmt.font = self.book.default_font.as_ref().map(|(n, _)| n.clone()).filter(|n| !n.is_empty());
        self.sheet_mut().shapes_new.push(sp);
        self.shape_sel = Some(self.sheet().shapes_new.len() - 1);
        self.dirty = true;
        if text_box {
            // The caret is in the box, as in Euro-Office
            self.begin_shape_text();
        } else {
            self.status = ui::tf!("placed_drag_move_bottom", name, at.a1()).into();
        }
    }

    pub(crate) fn finish_ink(&mut self, pts: Vec<(f32, f32)>) {
        if pts.len() < 2 {
            return; // 点を打っただけ(線にならない)
        }
        let (mut x0, mut y0) = (f32::MAX, f32::MAX);
        let (mut x1, mut y1) = (f32::MIN, f32::MIN);
        for (x, y) in &pts {
            x0 = x0.min(*x);
            y0 = y0.min(*y);
            x1 = x1.max(*x);
            y1 = y1.max(*y);
        }
        let z = self.zoom.max(0.01);
        let (w, h) = ((x1 - x0).max(4.0), (y1 - y0).max(4.0));
        // アンカーは左上の点があるセル。そこからのずらしで位置を覚える
        let at = self.cell_at(x0, y0).unwrap_or(self.view);
        let (ox, oy) = self.cell_origin_px(at).unwrap_or((self.head_w(), self.head_h()));
        let marker = self.tool == Some(1);
        self.checkpoint();
        self.sheet_mut().shapes_new.push(book::SheetShape {
            at,
            dx_px: (x0 - ox) / z,
            dy_px: (y0 - oy) / z,
            width_px: w / z,
            height_px: h / z,
            kind: if marker { "marker".into() } else { "ink".into() },
            fill: None,
            line: Some(if marker { "FFD54A".into() } else { "1B1B1B".into() }),
            points: pts
                .iter()
                .map(|(x, y)| book::PathPoint::at((x - x0) / w, (y - y0) / h))
                .collect(),
            ..Default::default()
        });
        self.dirty = true;
        self.status = if marker {
            ui::t!("highlighted_ctrl_z_undoes").into()
        } else {
            ui::t!("pen_stroke_drawn_ctrl").into()
        };
    }

    /// この位置にある手描きの線(いちばん上のもの)。消しゴムが使う
    pub(crate) fn ink_at(&self, x: f32, y: f32) -> Option<usize> {
        let sh = self.sheet();
        for (i, sp) in sh.shapes_new.iter().enumerate().rev() {
            if !matches!(sp.kind.as_str(), "ink" | "marker" | "spark") {
                continue;
            }
            let Some((ox, oy)) = self.cell_origin_px(sp.at) else { continue };
            let z = self.zoom;
            let (x0, y0) = (ox + sp.dx_px * z, oy + sp.dy_px * z);
            let near = if sp.kind == "marker" { 7.0 } else { 4.0 };
            let hit = sp.points.iter().any(|pp| {
                let (px_, py_) = (&pp.at.0, &pp.at.1);
                let (cx, cy) = (x0 + px_ * sp.width_px * z, y0 + py_ * sp.height_px * z);
                (cx - x).abs() <= near && (cy - y).abs() <= near
            });
            if hit {
                return Some(i);
            }
        }
        None
    }

    /// いまの計算方法で再計算する(手動なら何もしない — 「計算」で回す)
    pub(crate) fn recalc_if_auto(&mut self) {
        if self.auto_calc {
            recalc_book(&mut self.book, self.active);
        }
    }

    /// A new entry into a cell begins. `keep` holds the text the cell has (and its reading);
    /// typed over, nothing is kept.
    pub(crate) fn typed_begin(&mut self, keep: bool) {
        let at = self.active_cell();
        let base = if keep && !self.input.text().starts_with('=') {
            self.sheet().phonetics.get(&at).map(|r| (self.input.text().to_string(), r.clone()))
        } else {
            None
        };
        self.typed.begin(base.as_ref().map(|(t, r)| (t.as_str(), r.as_str())));
    }

    /// The marked text of the IME became text
    pub(crate) fn typed_commit(&mut self, text: Option<&str>) {
        self.typed.commit(text);
    }

    /// The reading (furigana) of the cell at `at` after its text became `text`: what was typed
    /// through the IME. Applied to the sheet; the cell without one has none.
    /// Returns whether the readings of the cell changed.
    fn set_typed_reading(&mut self, at: Pos, reading: Option<String>) -> bool {
        let sh = self.sheet_mut();
        let old = sh.phonetics.get(&at).cloned();
        if old == reading {
            return false;
        }
        match reading {
            Some(r) => {
                sh.phonetics.insert(at, r);
            }
            None => {
                sh.phonetics.remove(&at);
            }
        }
        // Parts of the old reading do not fit the new one
        sh.phonetic_seg.remove(&at);
        true
    }

    pub(crate) fn commit(&mut self) -> bool {
        // The text typed into a shape goes into the shape first, whatever asks (saving, printing,
        // exporting, the socket and Python side): the caret stays where it is
        self.settle_shape_text();
        // A command changed the cell while the box still held its old text: nothing was typed
        if self.input_is_stale() {
            self.load_input();
            return true;
        }
        // **仕舞うときにも数学オートコレクトを掛ける。** Enter は区切りの
        // 打鍵ではないので、これが無いと「\alpha と打って Enter」— いちばん
        // 普通の終わり方 — だけ替わらない。区切りは足さない(空)
        // 見るのは**セルの打ちかけ**(`self.input`)そのもの — 小窓が開いて
        // いると `editor_ref()` はそちらを指すので、ここでは使わない
        if self.autocorrect && !self.input.text().starts_with('=') {
            self.input.autocorrect_math("");
        }
        let (cur, mut text) = (self.active_cell(), self.input.text().to_string());
        // R1C1 で打った式は A1 に戻して仕舞う(中身はいつも A1)
        if self.book.r1c1 {
            if let Some(body) = text.strip_prefix('=') {
                text = format!("={}", book::formula_from_r1c1(body, cur));
            }
        }
        // { } は見せるための飾り(配列数式の印)。中身は = から始まる式
        if text.starts_with("{=") && text.ends_with('}') {
            text = text[1..text.len() - 1].to_string();
        }
        // The runs of the text as edited (known only for the cell they were made for); without
        // them the cell keeps the runs it has
        let rich_have: Option<Vec<book::RichRun>> = self
            .sheet()
            .rich_runs
            .get(&cur)
            .filter(|rs| rs.iter().map(|r| r.text.as_str()).collect::<String>() == text)
            .cloned();
        let rich_new: Option<Vec<book::RichRun>> = if text.starts_with('=') {
            None
        } else {
            match &mut self.edit_rich {
                Some((si, at, r)) if *si == self.active && *at == cur => {
                    r.reconcile(&text);
                    Some(r.runs.clone()).filter(|v| !v.is_empty())
                }
                _ => rich_have.clone(),
            }
        };
        // 変わっていなければ何もしない(移動のたびに履歴が積まれるのを防ぐ)
        let now = self.edit_text(cur);
        // The reading typed through the IME (Excel keeps it as the phonetic guide of the cell)
        let typed_reading = if text.starts_with('=') || text.starts_with('\'') {
            None
        } else {
            self.typed.reading_of(&text)
        };
        if now == text {
            // Only the look of a part of the text changed (a button on a selection in the cell)
            let text_cell = matches!(self.sheet().get(cur).map(|c| &c.value), Some(Value::Text(_)))
                && self.sheet().get(cur).is_some_and(|c| c.formula.is_none());
            if rich_new != rich_have && text_cell && self.sheet().data.is_none() && !self.cell_locked(cur) {
                self.checkpoint();
                match rich_new {
                    Some(rs) => {
                        self.sheet_mut().rich_runs.insert(cur, rs);
                    }
                    None => {
                        self.sheet_mut().rich_runs.remove(&cur);
                    }
                }
                self.dirty = true;
                return true;
            }
            // The same text typed again with a reading the cell did not have
            if typed_reading.is_some()
                && self.sheet().phonetics.get(&cur) != typed_reading.as_ref()
                && self.sheet().data.is_none()
                && !self.cell_locked(cur)
                && self.sheet().cse_anchor(cur).is_none()
            {
                self.checkpoint();
                self.set_typed_reading(cur, typed_reading);
                self.dirty = true;
            }
            return true;
        }
        // **配列数式の一部は書き換えさせない**(Excel と同じ)。
        // 黙って普通の式に落とすと、範囲の残りが古い値のまま取り残される
        if let Some(o) = self.sheet().cse_anchor(cur) {
            self.sync_input();
            self.status = ui::tf!(
                "part_array_formula_anchored",
                o.a1()
            )
            .into();
            return false;
        }
        // The values of a pivot table are made by it: a number typed over one would be gone at
        // the next refresh (Excel refuses: "cannot change this part of a PivotTable")
        if self.pivot_at(cur).is_some() {
            self.sync_input();
            self.status = ui::t!("not_available_pivot_table").into();
            return false;
        }
        // シートの保護。打ちかけは捨てて元に戻す(黙って通さない)。
        // **セル単位のロックを見る** — ロックを外したセルは保護中でも書ける
        if self.cell_locked(cur) {
            self.sync_input();
            self.refuse_locked();
            return false;
        }
        // 空白は「空白を無視」(allowBlank)が付いていれば許す(既定)。
        // 式は結果が変わり得るので通す
        if !text.starts_with('=') {
            // 判定は Validation::passes(判定できない規則は堰き止めない)。
            // 文言は規則に付いたエラーの文言が正、無ければ規則の言い直し
            let verdict = self.sheet().validation_at(cur).map(|v| v.for_cell(cur)).and_then(|v| {
                let ok = if text.trim().is_empty() {
                    v.allow_blank
                } else {
                    v.passes_in(&self.book, self.active, text.trim())
                };
                if ok {
                    None
                } else {
                    let fallback = if v.kind == "list" {
                        format!("候補: {}", v.options_in(&self.book, self.active).join(" / "))
                    } else {
                        v.describe()
                    };
                    Some((v.error_msg.clone(), fallback))
                }
            });
            if let Some((em, fallback)) = verdict {
                // **既定は「停止」**(2026-08-26 発注者「excel の標準どおりで
                // いい。嫌だったら使わない」)。ECMA-376 の `errorStyle` も
                // 既定は stop で、Excel の画面で規則を作ると停止が選ばれます。
                //
                // 止まるのは**打ったときだけ**です。再計算で式の値が範囲を
                // 外れても、何も起きません(打つときに式は通しています)。
                // 外れている値は「無効データに印」で見つけます
                let stop = em.as_ref().map(|(s, _, _)| s == "stop").unwrap_or(true);
                let said = match &em {
                    Some((_, t, m)) if !t.is_empty() || !m.is_empty() => {
                        if t.is_empty() {
                            m.clone()
                        } else if m.is_empty() {
                            t.clone()
                        } else {
                            format!("{t}: {m}")
                        }
                    }
                    _ => fallback,
                };
                if stop {
                    self.status = ui::tf!(
                        "fails_data_validation_rule",
                        text.trim(), said
                    )
                    .into();
                    return false;
                }
                // 警告・情報は通すが言う(Excel の「警告」で続行した形)
                self.status = ui::tf!("fails_data_validation_rule_but", said).into();
            }
        }
        // **打鍵は1つのセルしか変えません**(2026-08-31 発注者「編集の
        // たびにシートを丸ごと写すのはやめられるでしょう」)。20 万セルの
        // 表で、丸ごとの写しは1回 36ms 掛かっていました
        // **書式は据え置く。** 打ち直しただけで罫線や塗りが消えるのは帳票の事故
        let large = self.sheet().data.is_some();
        let fmt = self.shown_cell(cur).map(|c| c.fmt.clone()).unwrap_or_default();
        let old = self.shown_cell(cur).map(|c| c.into_owned());
        // Euro-Office writes function names and references in upper case
        // A `=df(...)` is written in polars syntax, where case matters (`pl.when`,
        // `.cum_sum()`), so it stays as typed
        let text = if text.starts_with('=') && !book::calc::is_df_formula(&text) { upcase_formula(&text) } else { text };
        let mut cell = Cell::input(&text);
        // A number the way a person typing it means it (dates, times, percents, yen, era
        // dates, full-width digits); `book::calc::typed` has the rules
        let general = fmt.number_format.as_deref().map_or(true, |f| f == "General" || f.is_empty());
        let text_cell = fmt.number_format.as_deref() == Some("@");
        let mut auto_fmt: Option<String> = None;
        if let Value::Number(n) = cell.value {
            // `inf` and `nan` are words, not numbers
            if !n.is_finite() {
                cell.value = Value::Text(text.clone());
            }
        }
        if cell.formula.is_none() && (text_cell || text.starts_with('\'')) {
            // A text cell keeps what is typed; a leading apostrophe forces text and is not kept
            let keep = if text.starts_with('\'') && !text_cell { text[1..].to_string() } else { text.clone() };
            cell.value = Value::Text(keep);
        } else if cell.formula.is_none() && !matches!(cell.value, Value::Bool(_)) {
            if let Some(t) = book::calc::typed::interpret(&text, self.book.date1904) {
                cell.value = Value::Number(t.value);
                if general {
                    auto_fmt = t.format;
                }
            }
        }
        // A date or a percentage edited in the form `edit_text` showed stays a number
        if let (Some(old), Value::Text(_)) = (&old, &cell.value) {
            if let Some(n) = reparse_edit_text(&text, old, self.book.date1904) {
                cell.value = Value::Number(n);
            }
        }
        cell.fmt = fmt;
        if auto_fmt.is_some() {
            cell.fmt.number_format = auto_fmt;
        }
        // Alt+Enter の改行が入っていたら折り返しも立てる(Excel と同じ)
        if text.contains('\n') {
            cell.fmt.wrap = true;
        }
        // 記録(始めていれば)。**書けた物だけを残す** — 断られた入力や
        // 保護で戻された物は台本に入れない(走らせて同じにならない物を書かない)
        if large {
            // A large table takes a value that fits its column. The header row takes the
            // typed text as it is (a number there is a name, not a value). A refusal
            // leaves the cell and the undo list as they were.
            if cur.row == 0 && cell.formula.is_none() {
                cell.value = Value::Text(text.clone());
            }
            if let Err(why) = self.sheet().check_put(&[(cur, &cell)]) {
                self.sync_input();
                self.status = why.into();
                return false;
            }
            self.checkpoint_cells(cur, cur);
            self.rec_set(cur, &text);
            let _ = self.sheet_mut().set_checked(cur, cell);
            self.large_recalc();
            self.dirty = true;
            self.clip_range = None;
            return true;
        }
        // The reading is kept for a text cell only. A change of the readings is undone with the
        // whole sheet, since the one-cell undo does not hold them
        let reading = if matches!(cell.value, Value::Text(_)) && cell.formula.is_none() { typed_reading } else { None };
        if reading.is_some() || self.sheet().phonetics.contains_key(&cur) || rich_have.is_some() || rich_new.is_some() {
            self.checkpoint();
        } else {
            self.checkpoint_cells(cur, cur);
        }
        self.rec_set(cur, &text);
        let rich_ok = matches!(cell.value, Value::Text(_)) && cell.formula.is_none();
        let wrap = cell.fmt.wrap;
        self.sheet_mut().set(cur, cell);
        match rich_new.filter(|_| rich_ok) {
            Some(rs) => {
                self.sheet_mut().rich_runs.insert(cur, rs);
            }
            None => {
                self.sheet_mut().rich_runs.remove(&cur);
            }
        }
        self.set_typed_reading(cur, reading);
        // 計算方法が手動なら待たされない(F9 / Shift+F9 で手回し)。
        // 今までは常に再計算していて「手動」が効いていなかった
        self.recalc_if_auto();
        // A cell that wraps makes its row as high as its lines, as Excel does, unless the height
        // was set by hand
        if wrap {
            self.refit_rows(cur.row..=cur.row);
        }
        self.widen_cols(cur, cur);
        self.dirty = true;
        // 中身を変えたらコピーの破線は消す(Excel と同じ)
        self.clip_range = None;
        true
    }

    /// A row's height on screen. It is the height the file gives the row,
    /// else the sheet's default (`sheetFormatPr@defaultRowHeight`), else
    /// `book::DEFAULT_ROW_PT`, at `PX_PER_PT` like the text and the columns.
    ///
    /// Whole pixels, as in Excel: GPUI draws each row in whole pixels, so with fractions the merged
    /// cells, the pictures and the place of a click moved away from the rows, more with each row
    pub(crate) fn row_px(&self, r: u32) -> f32 {
        let sh = self.sheet();
        let pt = sh.row_height.get(&r).copied().or(sh.default_row_height).unwrap_or(book::DEFAULT_ROW_PT);
        whole_px(pt * PX_PER_PT * self.zoom)
    }
}

/// A Python string literal for `text`. Rust's `{:?}` writes `\u{..}` for some
/// characters, which Python reads differently, so the escapes are written here.
pub(crate) fn py_str(text: &str) -> String {
    let mut o = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => o.push_str(&format!("\\x{:02x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// シート名を変数の後ろに付ける形にする。**普通のシート名なら空**
/// (`s["A1"]` と書ける)。2枚目以降や記号の入った名前のときだけ番号を足す
pub(crate) fn sheet_var(name: &str) -> String {
    if name == "Sheet1" || name.is_empty() {
        String::new()
    } else {
        let safe: String = name
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect();
        format!("_{safe}")
    }
}

impl Calc {
    /// 塗りを選択に掛ける。**色を選ぶ = べた塗り** — 柄と虹は外す
    /// (選んだ物と見える物が食い違わないように。picks.rs の一覧と同じ決め)
    #[cfg(test)]
    pub(crate) fn set_fill(&mut self, hex: Option<&str>, label: &str) {
        let c = hex.map(|h| h.to_string());
        self.fmt(move |f| {
            f.fill = c.clone();
            f.fill_pattern = None;
            f.fill_bg = None;
            f.fill_grad = None;
        });
        self.status = if hex.is_some() {
            ui::tf!("fill_set", label).into()
        } else {
            ui::t!("fill_removed").into()
        };
    }

    /// 文字の向き(xlsx と同じ数え方 — 上向きが正。255 = 縦書き)
    pub(crate) fn set_rotation(&mut self, deg: i32, label: &str) {
        let r = if deg == 0 { None } else { Some(deg) };
        self.fmt(move |f| f.rotation = r);
        self.status = ui::tf!("text_orientation_set", label).into();
    }

    /// 字下げを増やす・減らす(xlsx の alignment indent。1段 = 全角約1字)。
    ///
    /// **模型は前から持っていたのに、掛ける道が無かった**(2026-08-13 に
    /// 足したのは読み書きだけ)。右パネルで初めて人の手が届く。
    /// 0 より下げず、15 で止める(xlsx の上限)
    pub(crate) fn bump_indent(&mut self, d: i8) {
        let now = self.sheet().get(self.cursor).map(|c| c.fmt.indent).unwrap_or(0);
        let next = (now as i16 + d as i16).clamp(0, 15) as u8;
        if next == now {
            self.status = if d < 0 {
                ui::t!("indent_cannot_go_any").into()
            } else {
                ui::t!("indent_cannot_go_any_wider").into()
            };
            return;
        }
        self.fmt(move |f| f.indent = next);
        self.status = ui::tf!("indent_set", next).into();
    }

    /// Puts a number format on the selection; an empty one takes it off
    #[cfg(test)]
    pub(crate) fn set_number_format(&mut self, code: &str) {
        // A large table has one number format for each column
        if self.is_large() {
            let c = code.to_string();
            self.fmt(move |f| f.number_format = if c.is_empty() { None } else { Some(c.clone()) });
            return;
        }
        let c = code.to_string();
        self.fmt(move |f| f.number_format = if c.is_empty() { None } else { Some(c.clone()) });
        self.dirty = true;
    }
}

/// Is the cell in the range "A1:B2"?
fn sq_contains(sq: &str, p: Pos) -> bool {
    let Some((x, y)) = sq.split_once(':') else { return false };
    let (Some(a), Some(b)) = (Pos::parse(x), Pos::parse(y)) else { return false };
    (a.row.min(b.row)..=a.row.max(b.row)).contains(&p.row) && (a.col.min(b.col)..=a.col.max(b.col)).contains(&p.col)
}

/// A sheet that Undo or Redo brings back: a chart of the file that is elsewhere now is marked as
/// moved, so that the next save writes its place (the file may have been saved in between)
fn charts_back(back: &mut book::Sheet, now: &book::Sheet) {
    for (c, n) in back.read_charts.iter_mut().zip(&now.read_charts) {
        c.moved |= n.moved || c.at != n.at || c.off != n.off || c.to != n.to;
        c.sized |= n.sized || c.size != n.size || c.to != n.to;
    }
}

/// A height or a width in whole pixels; only a hidden row or column has none
pub(crate) fn whole_px(v: f32) -> f32 {
    if v > 0.0 { v.round().max(1.0) } else { 0.0 }
}

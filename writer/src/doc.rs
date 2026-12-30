//! **文書とファイル。** 開く・保存・版・チャット・記入欄。

use crate::*;

/// 素の文字として扱う拡張子。**マクロの .py は .py のまま往復する**
/// (発注者 2026-08-14「pyedit は使うな、writer を使え」)。
/// docx に化けさせない — 化けたら plugins から読めなくなる
/// コードを見せる等幅の書体。**入っていなければ font.rs の代替が効く**
/// (系統を保って選び直す)ので、ここは名指しでよい
pub(crate) const MONO: &str = "BIZ UDゴシック";

/// **ネイティブ文書の拡張子**(2026-08-16)。意味だけを持つ AsciiDoc。
/// `.adoc` が正、`.asciidoc` も受ける(AsciiDoc の世間の綴り)
pub(crate) const MACRO_LIMIT_SECS: u64 = 60;

/// A number for each work folder of a macro run
pub(crate) fn next_macro_run() -> u64 {
    MACRO_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The command that runs one entry of the binder: a script in a work folder that
/// puts the code folder on `sys.path`, imports the module and calls the function.
/// It is the sandbox of `pyrun::binder_command` where there is one (the data folder
/// writable, and the folder of the macro's own socket writable so that the macro
/// reaches the open document and nothing else), a plain Python where there is none.
/// `OFFICEWORK_SOCK` names that socket and `OFFICEWORK_DOC` tells the macro its
/// document. The socket is returned with the command: it must live until the
/// process has ended. It is None when it could not be opened (the macro then
/// runs, and its calls fail with "cannot connect").
///
/// `code` is the trusted folder whose macros run (on `sys.path`); `data` is the
/// open folder as a place for files (shown to the sandbox, `OFFICEWORK_BINDER`).
pub(crate) fn macro_command(
    code: Option<&std::path::Path>,
    data: Option<&std::path::Path>,
    module: &str,
    attr: &str,
    doc: Option<&std::path::Path>,
    tab_id: u64,
) -> Result<(std::process::Command, PathBuf, Option<ops::MacroSock>), String> {
    let script = pyrun::entry::run_script(code, module, attr);
    let dir = pyrun::cage_work_dir(&format!("jo-wmacro{}", next_macro_run()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let py_path = dir.join("run.py");
    std::fs::write(&py_path, script).map_err(|e| e.to_string())?;
    let py = find_python();
    let sock = ops::MacroSock::open(ops::Scope { tab: tab_id, folder: data.map(|d| d.to_path_buf()) }).ok();
    let rw: Vec<PathBuf> = sock.iter().map(|s| s.dir().to_path_buf()).collect();
    let mut cmd = pyrun::binder_command(&py, &dir, data, true, &rw);
    if let Some(s) = &sock {
        cmd.env("OFFICEWORK_SOCK", s.path());
    }
    cmd.arg(&py_path);
    if let Some(p) = doc {
        cmd.env("OFFICEWORK_DOC", p);
    }
    Ok((cmd, dir, sock))
}

/// Numbers the work folders of the macro runs
static MACRO_RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn is_native_ext(e: &str) -> bool {
    e.eq_ignore_ascii_case("adoc") || e.eq_ignore_ascii_case("asciidoc")
}

/// Whether the path names an odt (a text document of ODF) or an ott (its template type,
/// which holds the same content)
pub(crate) fn is_odt(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("odt") || e.eq_ignore_ascii_case("ott"))
}

/// Whether the extension names a Markdown file. It is opened as a document and saved back
/// as Markdown (docs/design/markdown.ja.adoc), so it is not one of the plain text files.
pub(crate) fn is_md_ext(e: &str) -> bool {
    e.eq_ignore_ascii_case("md")
}

pub(crate) fn is_plain_ext(e: &str) -> bool {
    ["py", "txt", "toml", "json", "csv"]
        .iter()
        .any(|k| e.eq_ignore_ascii_case(k))
}

/// **組みの姿** — 紙面を1回組むのに要るものだけを持つ小さな器。
///
/// `self` を借りずに組めるようにするためにある。発表(跨がない)は写しに
/// 改ページの印を足しながら**何度も組み直す**ので、その間 `self` の側は
/// 書ける形でなければならない(2026-08-17)。
pub(crate) struct Look {
    pub pg: typeset::PageSetup,
    pub vertical: bool,
    pub group: typeset::theme::Setting,
    pub view_w_px: f32,
    /// Lay out by the document's own sections, as the PDF does: page 1 on
    /// the first section's paper and pushed by its header, not `pg` (the
    /// last section's). A docx is shown this way so the screen's pages are
    /// the PDF's (docs/design/display-as-picture.ja.adoc)
    pub sections: bool,
}

impl Look {
    /// 1回ぶんの組み(合成済みの写し → 紙面)。**組みの本体は paper::layout_doc の
    /// 1箇所**(2026-09-08 発注者「画面と PDF はできるだけ共通ルーチンを使って」)。
    /// ここは画面の都合(横幅=可変・区切り=なし・画面が持つ用紙)を渡すだけ。
    /// 縦書き・段組みの折りも向こうで、PDF と同じ座標になる
    pub(crate) fn lay_once(&self, src: &Document, run_fonts: &[(String, Vec<u8>)]) -> Result<paper::LaidDoc, String> {
        self.lay_once_memo(src, run_fonts, None).map(|(l, _)| l)
    }

    /// [`lay_once`](Self::lay_once) that puts in again the lines of the blocks `reuse` names,
    /// and returns what the next layout can reuse
    pub(crate) fn lay_once_memo(
        &self,
        src: &Document,
        run_fonts: &[(String, Vec<u8>)],
        reuse: Option<(typeset::Reuse, String)>,
    ) -> Result<(paper::LaidDoc, typeset::LayoutMemo), String> {
        // **組み方の3値**(2026-08-16 の決め、2026-08-17 に通した)。
        // 横幅=可変 なら紙の幅ではなく窓の幅で組み、区切り=なし なら
        // ページに折らない(1本の流れ = Web の姿)。
        // 区切り=節(発表)は**合成の側**で見出し1 に改ページの印が
        // 付いているので、ここでは何もしない — 折り手がそこで割る
        let measure_mm = (self.group.fluid && !self.vertical).then(|| {
            // 画面の画素 → mm(紙の幅は使わない)。**余白は紙と同じだけ
            // 左右に空ける** — 前は 16mm 決め打ちで、窓が広い機械では
            // 本文と表が紙からはみ出していた(2026-08-18 実機で見つけた)
            let margins = self.pg.left_mm + self.pg.right_mm;
            ((self.view_w_px / crate::PX_PER_MM) - margins).max(40.0)
        });
        paper::layout_doc_memo(
            src,
            &paper::DocOpts {
                measure_mm,
                page: (!self.sections).then_some(self.pg),
                endless: self.group.endless(),
                page_labels: false,
            },
            run_fonts,
            reuse.as_ref().map(|(r, f)| (*r, f.as_str())),
        )
    }
}

/// The setting of the math autocorrect (on, unless `settings.toml` says "0").
pub(crate) fn autocorrect_setting() -> bool {
    ui::settings::get("math_autocorrect").is_none_or(|v| v != "0")
}

/// The unit of the rulers in `settings.toml`.
pub(crate) fn ruler_unit_setting() -> ui::ruler::Unit {
    match ui::settings::get("ruler_unit").as_deref() {
        Some("pt") | Some("point") => ui::ruler::Unit::Point,
        Some("inch") | Some("in") => ui::ruler::Unit::Inch,
        _ => ui::ruler::Unit::Cm,
    }
}

/// The cells a table command works on ([`Writer::table_block`])
pub(crate) struct TableBlock {
    pub table: usize,
    pub r0: usize,
    pub r1: usize,
    /// The grid columns
    pub grid: std::ops::Range<usize>,
    /// The cells (row, place in the row), with the lower parts of merged ones
    pub cells: Vec<(usize, usize)>,
}

/// Where the caret was before a change of the document (see [`Writer::hold_caret`])
pub(crate) struct HeldCaret {
    /// The table of the caret, as it was
    table: Option<typeset::Table>,
    /// How many tables the document had
    tables: usize,
    /// The byte of the body where the paragraphs before the table end
    before: usize,
}

/// The place in `new` of the byte `at` of `old`: a place before or after what changed stays at
/// the same characters, a place in it goes to its end
fn carried(old: &str, new: &str, at: usize) -> usize {
    let head = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    if at <= head {
        return at;
    }
    let room = old.len().min(new.len()) - head;
    let tail = old.bytes().rev().zip(new.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
    new.len() - (old.len() - at).min(tail)
}

impl Writer {
    /// The identity of this document tab (see `ops::next_tab_id`)
    pub fn tab_id(&self) -> u64 {
        self.tab_id
    }

    pub fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Writer {
        let mut w = Writer {
            tab_id: ops::next_tab_id(),
            press: None,
            focus: cx.focus_handle(),
            doc: Document { kinsoku_rules: typeset::KinsokuRules::high(), ..Default::default() },
            docs: Vec::new(),
            doc_at: 0,
            open_request: None,
            open_dialog_request: false,
            folder_search_request: false,
            server_ask: None,
            // 器は settings.toml。書いていなければ入(綴りは "0" で切)。
            // **calc と同じ綴りを見ます** — 片方で切ったらもう片方でも切れる
            autocorrect: autocorrect_setting(),
            find_file: false,
            embedded: false,
            files: Vec::new(),
            file_at: 0,
            ed: Editor::new(""),
            page: Page::default(),
            path: None,
            status: "".into(),
            notes: Vec::new(),
            dirty: false,
            drag_select: false,
            pressed: None,
            extent: None,
            goal_x: None,
            find_note: None,
            para_picked: None,
            menu_at: None,
            form_pop: None,
            menu_origin_y: 0.0,
            recent_colours: Vec::new(),
            pal_state: ui::colordlg::PickerState::new(),
            menu_sub: None,
            tab: 1, // ファイルは全面ページなので、開きはホーム(calc と同じ)
            zoom: 1.0,
            scroll_mm: 0.0,
            scroll_x_px: 0.0,
            gallery_open: false,
            dlg_pos: None,
            dlg_grab: None,
            hf_ribbon: false,
            hf_seen: false,
            painter: None,
            pen: None,
            text_press: false,
            last_colour: Default::default(),
            bd_width: 0.5,
            bd_colour: None,
            bd_last: "outer",
            more_open: false,
            pop_press: None,
            pop_prev: Default::default(),
            bars_on: Default::default(),
            vbar_state: ui::scrollbar::BarState::new(),
            hbar_state: ui::scrollbar::BarState::new(),
            sect_view: 0,
            caret_on: true,
            view_h_px: 800.0,
            target: Target::Body,
            show_marks: false,
            show_table_lines: true,
            ruler: view_setting("ruler", true),
            ruler_org: Default::default(),
            ruler_drag: None,
            ruler_tab: ui::ruler::TabKind::Left,
            ruler_unit: ruler_unit_setting(),
            // The tests do not read the settings of the developer
            image_from: if cfg!(test) { Default::default() } else { ui::image_from() },
            web_job: None,
            show_comments: true,
            open_list: None,
            sym: None,
            sym_quick: Vec::new(),
            // 次の起動も同じ明暗で(表と同じ器)
            dark: ui::dark_at_start(),
            ui_scale: ui::ui_scale(),
            // 既定は5分ごと(表と同じ)。試験は環境変数で縮める
            recover_secs: std::env::var("JO_RECOVER_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(300),
            recover_at: std::time::Instant::now(),
            image_cache: Default::default(),
            foreign: Vec::new(),
            page_flat: None,
            page_nums: None,
            flat_pagination: None,
            pages_made: None,
            page_src: None,
            lay_cache: None,
            lay_incremental_runs: 0,
            laid_page: typeset::PageSetup::default(),
            layout_gen: 0,
            pic_gen: 0,
            pic_ink: (0, 0),
            pic_leaves: None,
            pic_have: None,
            pic_stale: false,
            lay_at: std::time::Instant::now(),
            pic_faces_key: 0,
            pic_fp: Default::default(),
            pic_items: Default::default(),
            pic_part: Default::default(),
            pic_cache: Default::default(),
            pic_drop: Vec::new(),
            pic_faces: None,
            code: None,
            opened: 0,
            view_only: false,
            code_open: !cfg!(test) && crate::code::code_on_open(),
            fonts_pending: Vec::new(),
            fonts_added: Default::default(),
            thumb_fonts: Default::default(),
            wc_open: false,
            tbl_hover: (0, 0),
            font_bytes: std::sync::Arc::new(font_data().to_vec()),
            pg: typeset::PageSetup::default(),
            btn_box: Default::default(),
            ui_dump_last: Default::default(),
            rp_drawn: Default::default(),
            win_wh: Default::default(),
            part: None,
            pane_box: Default::default(),
            root_box: Default::default(),
            ime_told: Default::default(),
            native: false,
            odt_source: false,
            new_md: false,
            doc_hint: None,
            damaged: Vec::new(),
            seen: None,
            shown_src: None,
            style_new: None,
            style_ed: Editor::new(""),
            tmpl: typeset::theme::default_theme(),
            tmpl_path: None, // 同梱の既定を着ている
            find_open: false,
            find_focus: false,
            find_field: 0,
            find_ed: Editor::new(""),
            repl_ed: Editor::new(""),
            hf_edit: None,
            note_slot: None,
            hf_ed: Editor::new(""),
            hf_page: 0,
            hf_slot: (None, typeset::HfPart::Default),
            hf_cell: None,
            hf_cell_boxes: Default::default(),
            pick_sel: 0,
            pick_kbd: false,
            find_replaced: None,
            list_scroll: Default::default(),
            table_size: (3, 3),
            chosen_folder: None,
            fl_job: None,
            fl_ed: Editor::new(""),
            fl_tree: ui::tree::Tree::default(),
            fl_focus: false,
            tbl_open: false,
            tbl_ed: Editor::new(""),
            font_filter: None,
            cmt_name_edit: false,
            cmt_name_ed: Editor::new(""),
            cmt_edit: false,
            cmt_ed: Editor::new(""),
            cmt_para: 0,
            cmt_range: None,
            cmt_orig: Vec::new(),
            cmt_at: 0,
            cmt_target: Target::Body,
            cmt_was: None,
            cmt_opened: String::new(),
            wm_edit: false,
            wm_stepped: false,
            hf_stepped: false,
            hf_typed_to: 0,
            wm_ed: Editor::new(""),
            bm_open: false,
            bm_ed: Editor::new(""),
            hist_open: false,
            macro_dlg: None,
            macro_batch: None,
            rec: None,
            hover_hint: None,
            file_notice: None,
            view_w_px: 900.0,
            nav_open: false,
            nav_tab: 0,
            nav_font: 1,
            nav_wrap: false,
            nav_menu: false,
            find_scope_menu: false,
            left_off: !view_setting("left", true),
            nav_folded: Vec::new(),
            rp_tab: 0,
            rp_open: view_setting("right", true),
            rp_folded: false,
            rp_user_kind: None,
            rp_auto_last: crate::rpanel::RpKind::Paragraph,
            rp_field: None,
            rp_ed: Editor::new(""),
            rp_combo: None,
            dlg: None,
            find_case: false,
            print_page: 0,
            print_range: 0,
            print_pages: String::new(),
            print_open: None,
            print_printers: paper::spool::Printers::default(),
            print_printer: None,
            print_copies: "1".into(),
            last_margins: if cfg!(test) { None } else { ui::settings::get("last_margins").and_then(|t| parse_margins(&t)) },
            pdf_pages: None,
            zoom_menu_open: false,
            find_whole: false,
            show_toolbar: view_setting("toolbar", true),
            tb_peek: false,
            show_statusbar: view_setting("statusbar", true),
            prev_tab: 1,
            file_view: 0,
            file_field: None,
            prop_ed: Editor::new(""),
            html_forms: Vec::new(),
            html_links: Vec::new(),
            html_origin: None,
            html_base: None,
            lk_open: false,
            fm_open: false,
            fm_field: None,
            fm_ed: Editor::new(""),
            url_open: false,
            url_ed: Editor::new(""),
            theme: 0,
            terminal: None,
            terminal_open: false,
            terminal_focus: false,
            py_picking: None,
            app_page: None,
            zone_edit: false,
            app_pressed: Vec::new(),
            app_changed: false,
            recovered_from: None,
            recover_written: None,
            multipage: false,
            sd_open: false,
            sd_ed: Editor::new(""),
            sd_kind: typeset::SdtKind::Text,
            sd_naming: false,
            quit_ask: false,
            fmt_ask: None,
            sjis: None,
            msg_box: None,
            msg_yes: None,
            folder_notice_closed: None,
            rb_open: false,
            rb_ed: Editor::new(""),
            rb_range: 0..0,
            eq_open: false,
            eq_ed: Editor::new(""),
            encrypt_pw: None,
            ink_svg_count: 0,
            form_notes: Vec::new(),
            pw_open: false,
            pw_unprotect: false,
            pw_ed: Editor::new(""),
            pw_pending: None,
            pw_recover: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            typing_run: false,
            typing_at: None,
            pending_fmt: None,
            acted: false,
            chat_open: false,
            chat_ed: Editor::new(""),
            xr_open: false,
            tool: None,
            ink_cur: None,
            track: false,
            track_base: None,
            review_mode: Default::default(),
            review_stash: None,
            review_cur: None,
            my_lock: None,
            template_src: None,
            locked_by: None,
            ink_undo: Vec::new(),
            page_offsets: vec![0.0],
            shape_cache: Default::default(),
            shape_sel: None,
            shape_text: None,
            box_text: false,
            box_kind: paper::BoxKind::Anchor,
            doc_no: crate::fmtscope::next_doc_no(),
            shape_ed: Editor::new(""),
            shape_draw: None,
            shape_draw_rect: None,
            shape_pick: Vec::new(),
            list_cat: "basic_shapes",
            merge_op: 2,
            shape_drag: None,
            table_drag: None,
            table_hover: None,
            draw_sel: None,
            draw_drag: None,
            draw_grp: Vec::new(),
            shape_group_click: None,
            drawing_boxes: Vec::new(),
            page_starts: vec![f32::NEG_INFINITY],
            page_notes: vec![Vec::new()],
            page_tops: vec![0.0],
            fold_gap_mm: PAGE_GAP_PX / PX_PER_MM,
            zoom_seen: 1.0,
            zoom_old: 1.0,
            page_lefts: Vec::new(),
            para_deco: Vec::new(),
            page_papers: Vec::new(),
            dress_hf: Default::default(),
            hf_source: Default::default(),
            dress_page: (None, None),
            header_lines: Vec::new(),
            hf_kinds: Vec::new(),
            footer_lines: Vec::new(),
            font_name: typeset::font::for_document(None)
                .map(|(f, _)| SharedString::from(f.name.clone()))
                .unwrap_or_else(|_| "sans-serif".into()),
            proof: Vec::new(),
            proof_msg: "".into(),
            checker: {
                let mut c = ui::check::Checker::default();
                c.set_off_from_setting(ui::settings::get(ui::check::Checker::SETTING).as_deref());
                c
            },
        };
        match path {
            Some(p) => w.open(p),
            None => {
                // **新しい文書は adoc 形式で始めます**(2026-08-17 発注者
                // 「構造が不明確というのが docx の基本的な問題でしょう。
                // もう、adoc からはじめましょう」)。
                //
                // docx は本文と書式が混ざるので、後から機械で構造を拾い直す
                // ことになります。最初から分けて書けば、その作業が要りません。
                // 受け取った docx は今までどおり開けます。
                w.native = true;
                w.tmpl = typeset::theme::default_theme();
                w.set_doc(Document {
                    kinsoku_rules: typeset::KinsokuRules::high(),
                    ..Document::plain(
                        "ここに打てます。日本語入力(IME)もそのまま使えます。\n\
                         Ctrl+S で保存、Ctrl+O で開く。書式は名前を付けて使います。",
                    )
                });
                w.dirty = false;
            }
        }
        // settings.toml の key.* に読めない行があれば、開いた時に言う
        // (calc と同じ — 黙って捨てない)
        if let Some(warn) = ui::key_warnings().first() {
            w.status = warn.clone().into();
        }
        // カーソルの点滅。530 ミリ秒は Windows の既定と同じ間隔です。
        // OFFICEWORK_NO_BLINK is set by tools/screen_regression.py: the caret then stays shown, so that
        // two shots of the same screen are equal
        if std::env::var_os("OFFICEWORK_NO_BLINK").is_none() {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(530))
                        .await;
                    if this
                        .update(cx, |this, cx| {
                            this.caret_on = !this.caret_on;
                            cx.notify();
                        })
                        .is_err()
                    {
                        break; // 窓が閉じた
                    }
                }
            })
            .detach();
        }
        w
    }

    pub(crate) fn set_doc(&mut self, doc: Document) {
        self.review_reset();
        // A new document is edited in its body, not in the cell of the one it replaces
        self.target = Target::Body;
        (self.hf_edit, self.note_slot) = (None, None);
        if matches!(self.fl_job, Some(FlJob::Footnote(_))) {
            self.fl_job = None;
        }
        self.ed = Editor::new(&doc.body_text());
        // A document opens with the caret at its top, as in Euro-Office
        self.ed.move_to(0, false);
        self.doc = doc;
        self.doc_no = crate::fmtscope::next_doc_no();
        self.relayout();
    }

    /// 編集中のテキストを文書に反映してから組み直す。
    /// いまの編集内容を、編集先(本文かセル)へ書き戻す。
    pub(crate) fn flush_target(&mut self) {
        match self.target {
            Target::Body => self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice()),
            Target::Cell { table, row, col } => {
                let text = self.ed.text().to_string();
                if let Some(typeset::Block::Table(tb)) = self
                    .doc
                    .blocks
                    .iter_mut()
                    .filter(|b| matches!(b, typeset::Block::Table(_)))
                    .nth(table)
                {
                    if let Some(cell) = tb.rows.get_mut(row).and_then(|r| r.get_mut(col)) {
                        set_cell_text(cell, &text, self.ed.last_splice());
                    }
                }
            }
        }
    }

    /// いま表の中にいるか。いるなら (表の番号, 行, 列, 行数, 列数)。
    ///
    /// 右パネルが**いる場所に追従する**ための入口(2026-08-15)。
    /// 表そのものの選択という状態は持たない — カーソルの居場所で決める
    pub(crate) fn cursor_table(&self) -> Option<(usize, usize, usize, usize, usize)> {
        let Target::Cell { table, row, col } = self.target else { return None };
        let t = self.doc.tables().nth(table)?;
        let rows = t.rows.len();
        let cols = t.rows.iter().map(|r| r.len()).max().unwrap_or(0);
        Some((table, row, col, rows, cols))
    }

    /// Is the caret in a cell of a table that is read from a file (`table::`)? The cells of such
    /// a table are shown and never edited: its data is changed in the spreadsheet or in Python.
    pub(crate) fn in_external_table(&self) -> bool {
        match self.target {
            Target::Cell { table, .. } => crate::exttable::is_external(&self.doc, table),
            Target::Body => false,
        }
    }

    /// Says in the status bar that the table at this number is read from a file and not
    /// edited here
    pub(crate) fn say_table_read_only(&mut self, table: usize) {
        let file = self
            .doc
            .tables()
            .nth(table)
            .and_then(|t| t.external.as_ref())
            .map(|e| e.target.clone())
            .unwrap_or_default();
        self.status = ui::tf!("table_file_read_only", file).into();
    }

    /// When the caret is in a table that is read from a file: says why it is not edited and
    /// returns true. The table commands and the formatting commands start with this.
    pub(crate) fn refuse_external_table(&mut self) -> bool {
        match self.target {
            Target::Cell { table, .. } if crate::exttable::is_external(&self.doc, table) => {
                self.say_table_read_only(table);
                true
            }
            _ => false,
        }
    }

    /// 行を足す(`below` なら下、でなければ上)。
    ///
    /// **表の操作はここが最初**(2026-08-15)。それまで writer には
    /// 3×3 を末尾に置く「表の挿入」しか無く、**行の足し方が無かった** —
    /// 帳票は必ず行が増えるので、これが無いと表は使い物にならない
    pub(crate) fn table_add_row(&mut self, below: bool) {
        if self.refuse_external_table() {
            return;
        }
        let Some(TableBlock { table: ti, r0, r1, .. }) = self.table_block() else { return };
        let col = self.cursor_table().map_or(0, |c| c.2);
        self.checkpoint(false);
        self.flush_target();
        let (like, count) = (if below { r1 } else { r0 }, r1 - r0 + 1);
        if let Some(tb) = self.table_mut(ti) {
            tb.insert_rows(like, below, count);
        }
        self.extent = None;
        // The caret goes to the new row, as in Euro-Office (and the editor takes the text of
        // the new cell: the old text must not be written into it)
        let at = if below { like + 1 } else { like };
        self.caret_to_cell(ti, at, col);
        self.dirty = true;
        self.relayout_keep();
        self.status = if below {
            ui::t!("added_row_below").into()
        } else {
            ui::t!("added_row_above").into()
        };
    }

    /// The cells that a table command works on: the selected block of cells, or the cell with the
    /// caret
    pub(crate) fn table_block(&self) -> Option<TableBlock> {
        let (ti, row, col, ..) = self.cursor_table()?;
        if let Some(h) = self.range_of().filter(|h| !h.mark.is_empty()) {
            if let Some((table, r0, r1, ..)) = h.cells {
                return Some(TableBlock { table, r0, r1, grid: h.grid, cells: h.mark });
            }
        }
        let t = self.doc.tables().nth(ti)?;
        let grid = t.grid_of(row, col);
        Some(TableBlock { table: ti, r0: row, r1: row, cells: t.block_cells(row..row + 1, &grid), grid })
    }

    /// Puts the caret into a cell that stands there now, without writing the text of the cell it
    /// was in back to the document. In a merged cell it goes to the cell that holds the words
    fn caret_to_cell(&mut self, table: usize, row: usize, col: usize) {
        let Some(t) = self.doc.tables().nth(table) else { return };
        let row = row.min(t.rows.len().saturating_sub(1));
        let col = col.min(t.rows[row].len().saturating_sub(1));
        let top = t.merge_rows(row, col).start;
        let col = t.cell_at_grid(top, t.grid_of(row, col).start);
        self.retarget_fresh(Target::Cell { table, row: top, col });
    }

    /// 列を足す(`right` なら右、でなければ左)。列幅の表も一緒に伸ばす
    pub(crate) fn table_add_col(&mut self, right: bool) {
        if self.refuse_external_table() {
            return;
        }
        let Some(TableBlock { table: ti, r0, r1, grid, cells }) = self.table_block() else { return };
        self.checkpoint(false);
        self.flush_target();
        let row = self.cursor_table().map_or(0, |c| c.1);
        let mut col = 0;
        if let Some(tb) = self.table_mut(ti) {
            // As many columns as cells are selected in the first row, as wide as the cell they
            // stand by
            let count = cells.iter().filter(|c| c.0 == r0).count().max(1);
            let (at, by) = if right { (grid.end, grid.end - 1) } else { (grid.start, grid.start) };
            let near = if right { r1 } else { r0 };
            let like = tb.grid_of(near, tb.cell_at_grid(near, by));
            tb.insert_cols(at, like, count);
            col = tb.cell_at_grid(row.min(tb.rows.len() - 1), at);
        }
        self.extent = None;
        self.caret_to_cell(ti, row, col);
        self.dirty = true;
        self.relayout_keep();
        self.status = if right {
            ui::t!("added_column_right").into()
        } else {
            ui::t!("added_column_left").into()
        };
    }

    /// Takes the selected rows, or the row with the caret, out. The table goes with its last row,
    /// as in Euro-Office
    pub(crate) fn table_del_row(&mut self) {
        if self.refuse_external_table() {
            return;
        }
        let Some(TableBlock { table: ti, r0, r1, .. }) = self.table_block() else { return };
        if r0 == 0 && self.doc.tables().nth(ti).is_some_and(|t| r1 + 1 >= t.rows.len()) {
            self.extent = None;
            self.table_delete();
            return;
        }
        self.checkpoint(false);
        self.flush_target();
        if let Some(tb) = self.table_mut(ti) {
            tb.delete_rows(r0, r1);
        }
        self.extent = None;
        // The caret goes to the row that took the place
        self.caret_to_cell(ti, r0, 0);
        self.dirty = true;
        self.relayout_keep();
        self.status = ui::t!("row_deleted_ctrl_z").into();
    }

    /// Takes the selected columns, or the column of the caret, out. The table goes with its last
    /// column
    pub(crate) fn table_del_col(&mut self) {
        if self.refuse_external_table() {
            return;
        }
        let Some(TableBlock { table: ti, r0, grid, .. }) = self.table_block() else { return };
        self.checkpoint(false);
        self.flush_target();
        let mut left = true;
        let mut at = 0;
        if let Some(tb) = self.table_mut(ti) {
            at = grid.start;
            left = tb.delete_cols(grid);
        }
        self.extent = None;
        if !left {
            self.table_delete();
            return;
        }
        let col = self.doc.tables().nth(ti).map_or(0, |t| t.cell_at_grid(r0.min(t.rows.len() - 1), at));
        self.caret_to_cell(ti, r0, col);
        self.dirty = true;
        self.relayout_keep();
        self.status = ui::t!("column_deleted_ctrl_z").into();
    }

    /// Makes the selected columns (or all of them) equally wide
    pub(crate) fn table_same_cols(&mut self) {
        if self.refuse_external_table() {
            return;
        }
        let Some(TableBlock { table: ti, r0, grid, cells, .. }) = self.table_block() else { return };
        let w = self.rp_text_w_mm();
        let native = self.native;
        self.checkpoint(false);
        self.flush_target();
        if let Some(tb) = self.table_mut(ti) {
            // One cell chosen means the whole table
            let one = cells.iter().filter(|c| c.0 == r0).count() < 2;
            let g = if one { 0..tb.grid_width() } else { grid };
            tb.distribute_cols(g, w);
            if native {
                tb.widths_as_ratio();
            }
        }
        self.dirty = true;
        self.relayout_keep();
    }

    /// **書き戻さずに**編集先を移す。消した行・列の後始末に使う。
    ///
    /// `switch_target` は移る前に今の文章を書き戻すが、**もう無い場所へ
    /// 書き戻すと事故になる**。2026-08-15 実機で踏んだ: 行を消したあと
    /// `target` を Body に置いてから switch_target を呼んだら、手元に
    /// 残っていたセルの字が**本文の1段落目を潰した**(「表のある文書」が
    /// 「2-2」になった)。消したあとは書き戻す先が無い — 読み直すだけ
    pub(crate) fn retarget_fresh(&mut self, next: Target) {
        self.target = next;
        let text = match next {
            Target::Body => self.doc.body_text(),
            Target::Cell { table, row, col } => self
                .doc
                .tables()
                .nth(table)
                .and_then(|t| t.rows.get(row))
                .and_then(|r| r.get(col))
                .map(cell_text)
                .unwrap_or_default(),
        };
        self.ed = Editor::new(&text);
    }

    /// 表を番号で引く(本文の流れの中の何番目の表か)
    pub(crate) fn table_mut(&mut self, i: usize) -> Option<&mut typeset::Table> {
        self.doc
            .blocks
            .iter_mut()
            .filter_map(|b| match b {
                typeset::Block::Table(t) => Some(t),
                _ => None,
            })
            .nth(i)
    }

    /// The text of the body or of a cell, as the editor holds it. `None`: there is no such cell
    pub(crate) fn target_text(&self, target: Target) -> Option<String> {
        match target {
            Target::Body => Some(self.doc.body_text()),
            Target::Cell { table, row, col } => {
                self.doc.tables().nth(table).and_then(|t| t.rows.get(row)).and_then(|r| r.get(col)).map(cell_text)
            }
        }
    }

    /// Where the caret is, before a change that is made to the document and not through the
    /// editor (by a program, by a merge). [`Self::take_text_again`] uses it after the change
    pub(crate) fn hold_caret(&self) -> HeldCaret {
        let table = match self.target {
            Target::Body => None,
            Target::Cell { table, .. } => self.doc.tables().nth(table).cloned(),
        };
        let mut before = 0;
        if let Target::Cell { table, .. } = self.target {
            let mut tables = 0;
            for b in &self.doc.blocks {
                match b {
                    typeset::Block::Table(_) if tables == table => break,
                    typeset::Block::Table(_) => tables += 1,
                    typeset::Block::Para(p) => before += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1,
                }
            }
        }
        HeldCaret { table, tables: self.doc.tables().count(), before: before.saturating_sub(1) }
    }

    /// After a change made to the document itself, the editor takes the text of the document
    /// again. It has to be the text of the place that is edited: with the text of the body and
    /// the caret in a cell, the next key wrote the whole body into the cell. The caret stays
    /// where it was; when its table is gone it goes to the body, where the table stood.
    pub(crate) fn take_text_again(&mut self, held: HeldCaret) {
        if let Target::Cell { table, row, col } = self.target {
            let shifted = (table + self.doc.tables().count()).checked_sub(held.tables);
            let same = |i: &usize| held.table.is_some() && self.doc.tables().nth(*i) == held.table.as_ref();
            // Its table as it was, there or moved by the tables put in and taken out before it;
            // else the table in its place, changed
            let now = [Some(table), shifted].into_iter().flatten().find(same).or((shifted == Some(table)).then_some(table));
            let next = now.map(|table| Target::Cell { table, row, col }).filter(|t| self.target_text(*t).is_some());
            if let Some(next) = next {
                self.target = next;
            } else {
                self.target = Target::Body;
                self.ed = Editor::new(&self.doc.body_text());
                self.ed.move_to(held.before, false);
                return;
            }
        }
        let text = self.target_text(self.target).unwrap_or_default();
        let selected = self.ed.selection();
        let backwards = self.ed.cursor() < selected.end;
        let (from, to) = (carried(self.ed.text(), &text, selected.start), carried(self.ed.text(), &text, selected.end));
        self.ed = Editor::new(&text);
        self.ed.move_to(if backwards { to } else { from }, false);
        self.ed.move_to(if backwards { from } else { to }, true);
    }

    /// 編集先を切り替える。いまの内容を書き戻してから、次の文章を持つ。
    pub(crate) fn switch_target(&mut self, next: Target) {
        if self.target == next {
            return;
        }
        self.flush_target();
        self.target = next;
        self.ed = Editor::new(&self.target_text(next).unwrap_or_default());
        // Euro-Office says nothing in the status bar when the caret moves between the body and a
        // table cell
        self.status = Default::default();
    }

    /// The gap between two pages in mm at the zoom now: 20 screen px at every zoom, as in
    /// Euro-Office (`viewBetweenPagesVer`).
    pub(crate) fn page_gap_mm(&self) -> f32 {
        PAGE_GAP_PX / (PX_PER_MM * self.zoom.max(0.01))
    }

    /// The paper of each page, for the fold that stacks the pages.
    fn fold_papers(&self) -> Vec<typeset::PageSetup> {
        self.page_papers.iter()
            .map(|q| typeset::PageSetup {
                w_mm: q.width_mm, h_mm: q.height_mm,
                left_mm: q.margin_mm, right_mm: q.margin_mm,
                top_mm: self.pg.top_mm, bottom_mm: self.pg.bottom_mm,
                columns: self.pg.columns, line_pitch_pt: self.pg.line_pitch_pt,
                header_mm: self.pg.header_mm, footer_mm: self.pg.footer_mm,
                char_grid: self.pg.char_grid, char_space_pt: self.pg.char_space_pt,
                top_fixed: self.pg.top_fixed, bottom_fixed: self.pg.bottom_fixed,
                first_top_mm: self.pg.first_top_mm, first_bottom_mm: self.pg.first_bottom_mm, even_top_mm: self.pg.even_top_mm, even_bottom_mm: self.pg.even_bottom_mm, page_fmt: self.pg.page_fmt, header_gap_mm: self.pg.header_gap_mm, footer_gap_mm: self.pg.footer_gap_mm, gap_gives: self.pg.gap_gives, borders: self.pg.borders, col_spec: self.pg.col_spec, line_num: self.pg.line_num })
            .collect()
    }

    /// Half the height of the view in mm of the document at a zoom, counted from the top of the
    /// first page (the pages start `TOP_GAP` px below the top of the view)
    fn half_view_mm(&self, zoom: f32) -> f32 {
        (self.view_h_px * 0.5 - crate::pagebox::TOP_GAP) / (PX_PER_MM * zoom.max(0.01))
    }

    /// When the zoom changed: the place at the centre of the view as (page, mm below the page's
    /// top), taken before the gap between the pages follows the new zoom. `None` when the zoom
    /// did not change.
    pub(crate) fn zoom_anchor(&mut self) -> Option<(usize, f32)> {
        let old = self.zoom_seen;
        if (old - self.zoom).abs() < 1e-6 {
            return None;
        }
        self.zoom_seen = self.zoom;
        // The scroll is the top of the view in mm of the document
        let half_old = self.half_view_mm(old);
        let centre = self.scroll_mm + half_old;
        let (page, inner) = self.page_of_roll(centre);
        self.zoom_old = old;
        Some((page, inner))
    }

    /// Scrolls so that the anchor from [`zoom_anchor`](Self::zoom_anchor) stays at the centre of
    /// the view, as Euro-Office does.
    pub(crate) fn zoom_restore(&mut self, anchor: (usize, f32)) {
        let half_new = self.half_view_mm(self.zoom);
        let (page, inner) = anchor;
        let stacked = self.sheets() && self.page_tops.len() > 1 && self.page_tops.len() == self.page_offsets.len();
        let centre = if stacked {
            self.page_tops.get(page).copied().unwrap_or(0.0) + inner
        } else {
            // No stacked pages: the document's own mm do not change with the zoom
            let half_old = self.half_view_mm(self.zoom_old);
            self.scroll_mm + half_old
        };
        self.scroll_mm = (centre - half_new).max(0.0);
    }

    /// Keeps the gap between stacked pages at 20 screen px after the zoom changed: the pages
    /// that are already folded move to the tops that the new gap gives (the fold is run again
    /// on the folded sheet, with the old tops as the pages' origins), and the scroll keeps the
    /// page it was on.
    pub(crate) fn sync_page_gap(&mut self) {
        let want = self.page_gap_mm();
        if (want - self.fold_gap_mm).abs() < 1e-4 {
            return;
        }
        if self.multipage {
            // The spread folds from the layout itself
            self.relayout();
            return;
        }
        if !self.sheets() || self.page_tops.len() <= 1 || self.page_tops.len() != self.page_offsets.len() {
            self.fold_gap_mm = want;
            return;
        }
        let old = self.page_tops.clone();
        let mut starts = old.clone();
        starts[0] = f32::NEG_INFINITY;
        let papers = self.fold_papers();
        let page_now = old.iter().rposition(|t| self.scroll_mm >= *t - 0.01).unwrap_or(0);
        let inner = self.scroll_mm - old[page_now];
        let new = typeset::fold_print(&mut self.page, &papers, &old, &starts, want);
        self.scroll_mm = new.get(page_now).copied().unwrap_or(0.0) + inner;
        self.page_tops = new;
        self.fold_gap_mm = want;
    }

    pub(crate) fn relayout(&mut self) {
        let mut lap = paper::timing::Lap::new("relayout");
        self.flush_target();
        lap.mark("flush_target");
        self.lay();
        lap.mark("lay");
    }

    /// **組み直しの本体。** 合成も組み方の3値もここにしかありません。
    ///
    /// [`relayout`](Self::relayout) との違いは、編集中の字を本文へ戻すかどうか
    /// だけです。前は組み直しが2箇所にあり、片方(`relayout_keep`)が
    /// **テンプレートを合成していませんでした** — 書式を触った直後や、数式を
    /// 組んだ直後だけ、色や書体が消えた紙面になっていました(2026-08-18 に
    /// 見本を実機で見て気づきました)。
    pub(crate) fn lay(&mut self) {
        // **画面は常に「本文×テンプレート」の合成**(2026-08-16)。
        // 合成は写しの上で行い、`self.doc`(意味の正本)は触らない —
        // 保存されるのは意味だけ、が守られる。
        //
        // **合成・書体の解決・組みは paper の共通ルーチン**(2026-09-08 発注者
        // 「画面と PDF はできるだけ共通ルーチンを使って」)。互換の文書(docx)は
        // 同梱の既定のテンプレートで合成する(フォルダのテンプレートを docx に
        // 着せないのは前からの決め)。PDF と PNG も同じ関数を通るので、画面だけが
        // 素通しで行が重なる(2026-09-08 の朝の不具合)はもう起きない
        let theme: typeset::theme::Theme = if self.native {
            self.tmpl.clone()
        } else {
            typeset::theme::default_theme()
        };
        let theme = &theme;
        self.record_now();
        let mut lap = paper::timing::Lap::new("lay");
        self.lay_at = std::time::Instant::now();
        // **A layout of the blocks that changed only**, when the last layout can be built on
        let inc = match self.lay_cache.take() {
            Some(cache) if self.lay_incremental_ok() => self.lay_incremental(cache, theme),
            _ => None,
        };
        lap.mark(if inc.is_some() { "compose (changed blocks)" } else { "no incremental" });
        let (mut composed, run_fonts, inc) = match inc {
            Some(i) => {
                self.form_notes = Vec::new();
                lap.mark("forms+formulas");
                let (composed, run_fonts) = (i.composed, i.run_fonts);
                let rest = (i.cache, i.from, i.old_to, i.new_to, i.reuse_head, i.reuse_new_tail, i.reuse_old_tail);
                (composed, run_fonts, Some(rest))
            }
            None => {
        let mut composed = paper::compose_doc(&self.doc, Some(theme));
        lap.mark("compose");
        // **The form (its cells) is built on the copy** (2026-08-18). The body keeps
        // `項目:: 値` as it is, so cells do not leak into the body when you save.
        // Items with no match and cells left empty are taken here for the status bar.
        self.form_notes = if self.native {
            typeset::theme::apply_forms(&mut composed, &self.tmpl)
        } else {
            Vec::new()
        };
        // **表の式を計算して、見せる字にします**(2026-08-19)。
        // 写しの上だけで置き換えるので、保存されるのは `=SUM(…)` の式のまま
        // です(式が正本)
        if ops::table::has_formula(&composed) {
            ops::table::fill_with(&mut composed, ui::calc_iter_setting());
        }
        // run の書体を、この機械にある名前に解決する(画面はその名前で描き、
        // PDF はその名前の書体を埋める — 決め方は typeset::font の1か所)
        // The text of an .adoc is shown in a fixed-width face, flowing to
        // the width of its pane (src/code.rs). Only the laid-out copy
        // carries the face; the file keeps its characters
        if self.code.is_some() {
            for b in &mut composed.blocks {
                if let typeset::Block::Para(para) = b {
                    para.align = Default::default();
                    for r in &mut para.runs {
                        r.font = Some(MONO.into());
                        r.size_pt = Some(10.5);
                    }
                }
            }
        }
        lap.mark("forms+formulas");
        let run_fonts = paper::resolve_run_fonts(&mut composed);
        lap.mark("run_fonts");
        (composed, run_fonts, None)
            }
        };
        let group = self.setting();
        // **ページの飾りは合成の写しから取ります**(2026-08-18)。
        // テンプレートに書いたヘッダー・透かし・縦書きが画面と紙に出ます。
        // `self.doc` は意味だけのまま(保存に漏れない)
        let deco = &composed;
        // 段落の背景色と囲みは**合成後**の段落から控える(画面の帯の元)
        self.para_deco = {
            let mut v = Vec::new();
            let mut at = 0usize;
            for p in deco.paragraphs() {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                if p.shade.is_some() || p.boxed {
                    v.push((at..at + len, p.shade.clone(), p.boxed));
                }
                at += len + 1;
            }
            v
        };
        self.dress_hf = (deco.header.clone(), deco.footer.clone());
        // The styles the header and the footer are laid out against, the
        // same ones the paper side passes (see `hf_source`)
        self.hf_source = typeset::Document {
            size_pt: deco.size_pt,
            styles: deco.styles.clone(),
            styles_new: deco.styles_new.clone(),
            list_defs: deco.list_defs.clone(),
            kinsoku_rules: deco.kinsoku_rules.clone(),
            font: deco.font.clone(),
            font_latin: deco.font_latin.clone(),
            color: deco.color.clone(),
            space_after_pt: deco.space_after_pt,
            line_spacing: deco.line_spacing,
            theme_colors: deco.theme_colors.clone(),
            // The parts themselves, and which section names which
            header: deco.header.clone(),
            footer: deco.footer.clone(),
            first_header: deco.first_header.clone(),
            first_footer: deco.first_footer.clone(),
            title_pg: deco.title_pg,
            even_odd: deco.even_odd,
            even_header: deco.even_header.clone(),
            even_footer: deco.even_footer.clone(),
            sect_hf: deco.sect_hf.clone(),
            ..Default::default()
        };
        self.dress_page = (deco.watermark.clone(), deco.page_color.clone());
        let vertical = deco.vertical;
        let snapshot =
            Look {
                pg: self.pg,
                vertical,
                group,
                view_w_px: if self.code.is_some() { self.code_text_w() } else { self.view_w_px },
                sections: !self.native && self.code.is_none(),
            };
        lap.mark("deco");
        // The lines of the blocks that did not change are put in again
        let reuse = inc.as_ref().map(|(cache, _, _, _, head, new_tail, old_tail)| {
            (typeset::Reuse { memo: &cache.memo, head: *head, new_tail: *new_tail, old_tail: *old_tail }, self.font_name.to_string())
        });
        let laid = snapshot.lay_once_memo(&composed, &run_fonts, reuse);
        let (laid, memo) = match laid {
            Ok((l, m)) => (Ok(l), Some(m)),
            Err(e) => (Err(e), None),
        };
        let had_reuse = inc.is_some();
        self.take_laid(laid);
        lap.mark("lay_once");
        self.refresh_hf();
        lap.mark("refresh_hf");
        // **跨がない**(発表)。折った結果を見て、境をまたいだ段落があれば
        // 写しにその段落の改ページの印を足し、**折り手に折り直させる**。
        // refresh_hf の後でないと頁の境が分からない
        if group.keep {
            self.keep_paragraphs_whole(&mut composed, &snapshot, &run_fonts);
        }
        // The same extras the paper side adds before printing: floating
        // pictures placed by their anchors, and the document's drawings
        // (bands, rules, boxes) as shapes on the page (2026-09-20). They
        // come after the last layout, because each layout hands back a new
        // sheet and the pictures live on that sheet
        lap.mark("keep");
        let pn = self.sheet_pagination();
        paper::anchored_pictures_pg(&composed, &mut self.page, self.pg, &pn);
        lap.mark("anchored");
        self.foreign = paper::foreign_shapes_pg(&composed, &self.page, self.pg, &pn);
        lap.mark("foreign_shapes");
        // Where the drawings that stand on paragraphs are, for picking them. Only when the
        // laid-out copy holds the same drawings as the document (the numbers are the same)
        // (a page with no anchored drawing and no inline one has nothing to look through)
        let anchored = !self.page.anchors_at.is_empty();
        self.drawing_boxes = if anchored && composed.drawing_anchors() == self.doc.drawing_anchors() {
            paper::drawing_boxes_pg(&composed, &self.page, self.pg, &pn)
        } else {
            Vec::new()
        };
        // The pictures and drawings in the line, from where the layout put them
        if (!self.page.images.is_empty() || !self.page.inline_shapes.is_empty())
            && composed.inline_drawings().len() == self.doc.inline_drawings().len()
        {
            self.drawing_boxes.extend(paper::inline_boxes(&composed, &self.page));
        }
        lap.mark("drawing_boxes");
        // The drawings of the header or the footer, only while it is being edited: Euro-Office
        // takes a press on them for its own only then (the press is the text's otherwise)
        self.refresh_hf_boxes();
        // The shapes of the groups, which a second press picks
        if !self.drawing_boxes.is_empty() {
            let anchors = composed.drawing_anchors();
            let kids = drawing_pick::child_boxes(&anchors, &self.drawing_boxes);
            self.drawing_boxes.extend(kids);
        }
        if self.draw_sel.is_some_and(|k| !self.drawing_boxes.iter().any(|b| (b.kind, b.index) == k))
            || self.draw_grp.iter().any(|i| !self.drawing_boxes.iter().any(|b| (b.kind, b.index) == (paper::BoxKind::Anchor, *i)))
        {
            self.draw_sel = None;
            self.draw_drag = None;
            self.draw_grp.clear();
        }
        lap.mark("boxes");
        self.fonts_pending = self.faces_to_add(&run_fonts);
        lap.mark("faces_to_add");
        // What the page pictures and the PDF are made from: the same steps
        // the paper side takes after its layout, on this layout
        let cacheable = memo.is_some() && self.lay_cacheable(&composed);
        if paper::timing::on() && !cacheable {
            eprintln!("[timing] no layout cache: memo {} cacheable {}", memo.is_some(), self.lay_cacheable(&composed));
        }
        self.page_src = self.page_flat.take().map(|sheet| paper::PageSource {
            doc: composed,
            sheet,
            page: self.laid_page,
            family: self.font_name.to_string(),
            font: self.font_bytes.clone(),
            run_fonts,
            bg: self.dress_page.1.as_deref().map(|c| (hex(c, 0), hex(c, 1), hex(c, 2))),
            // What `refresh_hf` paginated is the sheet the pages are made from
            pagination: self.flat_pagination.take(),
        });
        self.layout_gen = self.layout_gen.wrapping_add(1);
        self.code_touched();
        lap.mark("page_src");
        // What the next layout builds on
        self.lay_cache = None;
        if let (true, Some(memo), Some(_)) = (cacheable, memo, self.page_src.as_ref()) {
            let cache = match inc {
                Some((mut cache, from, old_to, new_to, _, _, _)) => {
                    cache.src.splice(from..old_to, self.doc.blocks[from..new_to].iter().cloned());
                    cache.memo = memo;
                    cache
                }
                None => incr::LayCache {
                    key: self.lay_key(),
                    src_nb: incr::bare(&mut self.doc),
                    src: self.doc.blocks.clone(),
                    memo,
                },
            };
            self.lay_cache = Some(cache);
        }
        if had_reuse {
            self.lay_incremental_runs += 1;
        }
        lap.mark("cache");
    }

    /// How the screen lays the document out: the template's way for an
    /// .adoc on its pages, one flowing column for an .adoc's text, and
    /// pages for everything else
    pub(crate) fn setting(&self) -> typeset::theme::Setting {
        if self.code.is_some() {
            typeset::theme::Setting { fluid: true, br: typeset::theme::Break::None, keep: false }
        } else if self.native {
            self.tmpl.setting
        } else {
            Default::default()
        }
    }

    /// The font faces the screen still has to register, for the families the
    /// layout resolved and for the document's own default family.
    ///
    /// Every face of a family goes in, not only the regular one
    /// (2026-09-20). The screen asks GPUI for a family name and a weight, so
    /// with only the regular face registered a bold run drew regular, while
    /// the PDF, which picks the face file itself, was right. The key is the
    /// file and the face number, because two faces of one family share the
    /// family name.
    fn faces_to_add(&self, run_fonts: &[(String, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
        let mut want: Vec<(String, Vec<u8>)> = Vec::new();
        let names = run_fonts
            .iter()
            .map(|(n, _)| typeset::font::plain_name(n).to_string())
            .chain(std::iter::once(self.font_name.to_string()));
        for name in names {
            let faces = typeset::font::faces(&name);
            if faces.is_empty() {
                // The family is not on this machine under that name. Keep the
                // bytes the layout handed back, as before
                if let Some((n, b)) = run_fonts.iter().find(|(n, _)| n.starts_with(&name)) {
                    if !self.fonts_added.contains(n) && !want.iter().any(|(k, _)| k == n) {
                        want.push((n.clone(), b.clone()));
                    }
                }
                continue;
            }
            for f in faces {
                let key = format!("{}#{}", f.path.display(), f.index);
                if self.fonts_added.contains(&key) || want.iter().any(|(k, _)| *k == key) {
                    continue;
                }
                if let Ok(b) = typeset::font::load(f) {
                    want.push((key, b));
                }
            }
        }
        want
    }

    /// 組んだ結果を受け取る。**測った書体は画面の書体でもある**(キャレットや
    /// 字の幅は同じ Metrics から出す)ので、変わっていれば持ち替える
    fn take_laid(&mut self, laid: Result<paper::LaidDoc, String>) {
        match laid {
            Ok(l) => {
                if !std::sync::Arc::ptr_eq(&self.font_bytes, &l.font) {
                    self.font_bytes = l.font;
                }
                self.font_name = SharedString::from(l.family);
                // The pages are made from the sheet before it is stacked
                self.page_flat = Some(l.sheet.clone());
                self.page_nums = None;
                self.laid_page = l.page;
                self.page = l.sheet;
            }
            Err(e) => {
                self.status = e.into();
            }
        }
    }

    /// **段落が枚を跨がないように送る**(発表の組み方)。
    ///
    /// 折ってみて、境をまたいだ段落があれば**写しのその段落に改ページの印を
    /// 付けて組み直す**。自分で頁の高さを数えないのは、本物の折り手
    /// (脚注が本文の底を上げる)と食い違わないため。1回につき1段落なので、
    /// 段落の数で必ず止まる。
    ///
    /// **印を付けて組み直す**のがこの手の要。組んだ後の `breaks` に境だけ
    /// 足しても、行は巻物の位置のまま動かない(2026-08-17 の踏み跡)。
    fn keep_paragraphs_whole(&mut self, c: &mut Document, snapshot: &Look, run_fonts: &[(String, Vec<u8>)]) {
        let n = c.paragraphs().count();
        for _ in 0..n.min(200) {
            let Some(i) = self.straddling_para(c) else { return };
            let Some(p) = c.paragraphs_mut().nth(i) else { return };
            if p.page_break_before {
                // 既に改めている所で跨いでいる = その段落だけで1枚に
                // 収まらない。送っても直らないので諦める
                return;
            }
            p.page_break_before = true;
            self.take_laid(snapshot.lay_once(c, run_fonts));
            self.refresh_hf();
        }
    }

    /// 頁の境を跨いでいる最初の段落(番号)。無ければ None。
    fn straddling_para(&self, c: &Document) -> Option<usize> {
        if self.page_offsets.len() <= 1 {
            return None;
        }
        // 段落の頭のバイト位置(本文の流れ)
        let mut at = 0usize;
        let starts: Vec<usize> = c
            .paragraphs()
            .map(|p| {
                let s = at;
                at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
                s
            })
            .collect();
        for (i, &s) in starts.iter().enumerate() {
            let e = starts.get(i + 1).copied().unwrap_or(usize::MAX);
            let mut pages: Vec<usize> = Vec::new();
            for line in &self.page.lines {
                if !line.from_body || line.byte0 < s || line.byte0 >= e {
                    continue;
                }
                let (pg, _) = self.page_of_roll(line.y_mm);
                if !pages.contains(&pg) {
                    pages.push(pg);
                }
            }
            if pages.len() > 1 {
                return Some(i);
            }
        }
        None
    }

    /// いまの紙面の総頁(紙と同じ折り方で数える)。
    pub(crate) fn total_pages(&self) -> usize {
        self.page_offsets.len().max(1)
    }

    /// **セクションごとの頁の範囲。** 返すのはセクションごとの
    /// (最初の頁, 最後の頁)で、どちらも 0 から数えます。
    ///
    /// 区切りは docx の節(`w:sectPr`、ECMA-376 17.6.17)です。節は用紙の
    /// 向きだけでなく、ヘッダー・フッターと頁番号の付け方も変えます
    /// (`w:pgNumType`、17.6.12)。事業計画書の型紙 `e22e6b47` は表紙と
    /// 目次に頁番号を付けないので、そこが別の節になっています。だから
    /// 用紙ではなく節で区切ります。
    ///
    /// 節の区切りは紙を改めます。同じ紙の上で続ける `w:type="continuous"`
    /// は、用紙が同じなら頁を割らないので、ここにも出てきません。
    pub(crate) fn sections(&self) -> Vec<(usize, usize)> {
        let pages = self.total_pages();
        let mut head_at = vec![0usize];
        if self.sheets() {
            for (at, _) in &self.page.sect_pages {
                if *at <= 0.01 {
                    continue;
                }
                // その節の最初の行を持つ頁。頁割りは節の区切りで紙を改めるので、
                // 節の頭はいつもどれかの頁の頭です
                if let Some(k) = self.page_starts.iter().position(|y| *y >= *at - 0.01) {
                    if k > 0 && !head_at.contains(&k) {
                        head_at.push(k);
                    }
                }
            }
        }
        head_at.sort_unstable();
        head_at.retain(|k| *k < pages);
        (0..head_at.len())
            .map(|i| (head_at[i], head_at.get(i + 1).map(|n| n - 1).unwrap_or(pages - 1)))
            .collect()
    }

    /// **画面に出しているセクションの上端と下端**(紙の座標 mm)。
    ///
    /// 画面はセクションを 1 つずつ見せます(Excel のシートと同じ)。
    /// セクションが 1 つだけの文書と、紙を 1 枚ずつ積まない見せ方
    /// (Web の形・縦書き・見開き)では、文書全体がそのまま範囲です
    pub(crate) fn sect_span_mm(&self) -> (f32, f32) {
        let groups = self.sections();
        if !self.sheets() || groups.len() < 2 {
            return (0.0, self.content_mm());
        }
        let (first, last) = groups[self.sect_view.min(groups.len() - 1)];
        let above = self.page_tops.get(first).copied().unwrap_or(0.0);
        let h = self.page_papers.get(last).map(|q| q.height_mm).unwrap_or(self.pg.h_mm);
        let lower = self.page_tops.get(last).copied().unwrap_or(0.0) + h;
        (above, lower)
    }

    /// その頁を持つセクションの番号
    pub(crate) fn sect_of_page(&self, k: usize) -> usize {
        self.sections()
            .iter()
            .position(|(a, b)| k >= *a && k <= *b)
            .unwrap_or(0)
    }

    /// セクションを選んで、その先頭を出す(下のタブを押したとき)
    pub(crate) fn show_section(&mut self, gi: usize) {
        self.sect_view = gi;
        if let Some((first, _)) = self.sections().get(gi).copied() {
            self.scroll_to_page(first);
        }
    }

    /// その頁の上端まで送る(紙の束のタブを押したとき)
    pub(crate) fn scroll_to_page(&mut self, k: usize) {
        let y = self
            .page_tops
            .get(k)
            .or_else(|| self.page_offsets.get(k))
            .copied()
            .unwrap_or(0.0);
        self.scroll_mm = y.max(0.0);
    }

    /// 巻物の y → (ページ, ページの中の y)。筆はページに固定する。
    ///
    /// **枚は `page_starts`(その枚の最初の行)で決め、枚の中の位置は
    /// `page_offsets`(紙の上端)から測る。** 2つの物差しが要るのは、
    /// 巻物が空きを詰めて流れるため — 詳しくは `page_starts` の註。
    pub(crate) fn page_of_roll(&self, y: f32) -> (usize, f32) {
        // Where the pages stand as sheets, the lines are at the places of the sheets (`fold_print`
        // puts what is on page k at `page_tops[k]`), so the page and the place on it are found by
        // the tops of the sheets. This holds for one page too: its body can be pushed down by a
        // tall header, and then `page_offsets[0]` is not its top
        if self.sheets() && !self.page_tops.is_empty() && self.page_tops.len() == self.page_offsets.len() {
            let p = self.page_tops.iter().rposition(|t| y >= *t - 0.01).unwrap_or(0);
            return (p, y - self.page_tops[p]);
        }
        let p = self.page_starts.iter().rposition(|s| y >= *s - 0.01).unwrap_or(0);
        (p, y - self.page_offsets.get(p).copied().unwrap_or(0.0))
    }

    /// The pages of the sheet that is shown: the ones the layout was cut into, at the places where
    /// they stand on the screen
    pub(crate) fn sheet_pagination(&self) -> paper::Pagination {
        match &self.pages_made {
            Some(pn) if self.sheets() && self.page_lefts.is_empty() && self.page_tops.len() == pn.offsets.len() && self.page.lines.len() == pn.pages.len() => pn.folded(&self.page_tops),
            _ => paper::paginate_full(&self.page, paper::Paper::from_page(&self.pg)),
        }
    }

    /// The top of the paper of page `k` in the roll (mm): what a place on the page is counted from.
    /// The pages stand under each other with a gap, at `page_tops`; only a view without separate
    /// pages has them at the offsets of the layout
    pub(crate) fn page_top(&self, k: usize) -> f32 {
        let tops = if self.page_tops.len() == self.page_offsets.len() { &self.page_tops } else { &self.page_offsets };
        tops.get(k).copied().unwrap_or(k as f32 * self.pg.h_mm)
    }

    /// The left margin of the page a stacked y falls on (mm).
    ///
    /// Stacked pages keep each section's own margin, as print does, so a
    /// line's x counts from its page's margin, not from the first
    /// section's `pg.left_mm`. The JST plan's first page stood 4.5mm apart
    /// from the print picture before this (2026-09-27)
    pub(crate) fn left_at(&self, y: f32) -> f32 {
        if self.sheets() && self.page_tops.len() > 1 && self.page_tops.len() == self.page_papers.len() {
            let p = self.page_tops.iter().rposition(|t| y >= *t - 0.01).unwrap_or(0);
            return self.page_papers[p].margin_mm;
        }
        self.pg.left_mm
    }

    // ---- 描画(ペン・蛍光ペン・消しゴム) ----

    pub(crate) fn ink_begin(&mut self, x: f32, y_roll: f32) {
        let Some(tool) = self.tool else { return };
        if tool == 2 {
            self.ink_erase(x, y_roll);
            return;
        }
        let (page, y) = self.page_of_roll(y_roll);
        self.ink_cur = Some(typeset::Stroke {
            page,
            highlighter: tool == 1,
            points: vec![(x, y)],
        });
    }

    pub(crate) fn ink_move(&mut self, x: f32, y_roll: f32) {
        if self.tool == Some(2) {
            self.ink_erase(x, y_roll);
            return;
        }
        let oy = self.ink_cur.as_ref().map_or(0.0, |st| self.page_top(st.page));
        let Some(st) = self.ink_cur.as_mut() else { return };
        let y = y_roll - oy;
        if let Some((lx, ly)) = st.points.last() {
            if (x - lx).abs() + (y - ly).abs() < 0.4 {
                return; // 細かすぎる点は間引く
            }
        }
        st.points.push((x, y));
    }

    pub(crate) fn ink_end(&mut self) {
        if let Some(st) = self.ink_cur.take() {
            if st.points.len() >= 2 {
                self.key_checkpoint(false); // 1筆 = Ctrl+Z の1手
                self.ink_undo.push(self.doc.ink.clone());
                self.doc.ink.push(st);
                self.dirty = true;
            }
        }
    }

    /// 消しゴム。なぞった近く(3mm)に点を持つ筆を丸ごと消す。
    pub(crate) fn ink_erase(&mut self, x: f32, y_roll: f32) {
        let (page, y) = self.page_of_roll(y_roll);
        let near = |st: &typeset::Stroke| {
            st.page == page
                && st.points.iter().any(|(sx, sy)| (sx - x).abs() < 3.0 && (sy - y).abs() < 3.0)
        };
        if self.doc.ink.iter().any(near) {
            self.key_checkpoint(false); // 消しゴムの1回 = Ctrl+Z の1手
            self.ink_undo.push(self.doc.ink.clone());
            self.doc.ink.retain(|st| !near(st));
            self.dirty = true;
        }
    }

    /// 保存用の写し。筆(ペン)を、そのページに載っている段落の控えへ
    /// 図形(自由曲線)として差し込む。モデル本体は触らない —
    /// 保存のたびに増えないように、写しに差す。
    /// **その高さ(巻物の座標、mm)に居る段落**の通し番号。
    /// 筆の線を本文のどこに結びつけるかを決めるのに使います
    pub(crate) fn para_at_y(&self, y_mm: f32) -> usize {
        let mut starts: Vec<usize> = Vec::new();
        let mut at = 0usize;
        for p in self.doc.paragraphs() {
            starts.push(at);
            at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
        }
        let Some(l) = self
            .page
            .lines
            .iter()
            .rfind(|l| l.from_body && l.y_mm <= y_mm)
        else {
            return 0;
        };
        starts.iter().rposition(|s| *s <= l.byte0).unwrap_or(0)
    }

    /// **ページ → そのページに最初に載る段落**の対応。返りは
    /// (ページ番号(0始まり) → 段落の通し番号, 段落の通し番号 → ブロックの番号)。
    ///
    /// 筆(手描きの線)はページの座標で持っているので、本文のどこに
    /// 結びつけるかを決めるのにこれが要ります。docx の図形と adoc の画像で
    /// 同じ答えを使います
    pub(crate) fn page_head_paras(
        &self,
        doc: &Document,
    ) -> (std::collections::BTreeMap<usize, usize>, Vec<usize>) {
        let pages = self.sheet_pagination().pages;
        let mut starts: Vec<usize> = Vec::new();
        let mut at = 0usize;
        for p in doc.paragraphs() {
            starts.push(at);
            at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
        }
        let mut page_para: std::collections::BTreeMap<usize, usize> = Default::default();
        for (l, pg) in self.page.lines.iter().zip(&pages) {
            if !l.from_body {
                continue;
            }
            let pi = starts.iter().rposition(|s| *s <= l.byte0).unwrap_or(0);
            page_para.entry(pg - 1).or_insert(pi);
        }
        let para_block_idx: Vec<usize> = doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
            .map(|(i, _)| i)
            .collect();
        (page_para, para_block_idx)
    }

    /// `tmpl` を渡すと、そのテンプレートの**ページの飾り**(用紙・ヘッダー・
    /// フッター・透かし・ページの色・縦書き)を写しに入れます。段落の書式は
    /// 入れません — そちらは `styles.xml` が持ちます
    /// (`ooxml::write_with_theme` と対になっています)。
    pub(crate) fn doc_for_save(&self, tmpl: Option<&typeset::theme::Theme>) -> Document {
        // Also while a mode that only shows the document is on: the file is the
        // real document
        let mut doc = self.real_doc().clone();
        if let Some(th) = tmpl {
            typeset::theme::compose_page(&mut doc, th);
            // **様式(セル)は docx にも出します。** 画面と同じ表になります
            typeset::theme::apply_forms(&mut doc, th);
        }
        // A docx keeps the result a field has until the user updates it (F9 or
        // "Update field", as in Euro-Office): saving does not work a
        // cross reference out again. An .adoc is different: the text of an
        // `<<name>>` it holds is only the name, so the result is worked out
        // for the docx that is made from it
        if self.native {
            let labels = std::cell::RefCell::new(None);
            doc.refresh_fields(|name, page| self.ref_value_with(name, page, &mut labels.borrow_mut()));
        }
        // **表の式は docx へ値で焼く**(2026-08-20 発注者。DESIGN「3段目」)。
        //
        // いままで docx には `=SUM(B2:B4)` の字がそのまま出ていました。
        // Word で開いた相手には**答えでなく式が見えます** — 画面・HTML・紙は
        // 写しの値を見せているので、docx だけが素通しでずれていました。
        //
        // **`.adoc` の正本は式のまま**です(この写しの上でだけ焼く)。
        // docx は受け渡しの形式で、往復の正本ではありません — docx にした物を
        // 開き直しても式は戻りません(値になっています)。
        // 式が無ければ写しも作りません(いまの組みと同じ倹約)
        if ops::table::has_formula(&doc) {
            ops::table::fill_with(&mut doc, ui::calc_iter_setting());
        }
        // Tracked changes: the difference from the text when recording began is put
        // in the copy as revisions of the model (ECMA-376 17.13.5), which the docx
        // writer writes as `w:ins` and `w:del` with the author and the time of
        // saving. The recording is per paragraph (a changed paragraph has the
        // characters between the common head and tail replaced). Changes the
        // document already had are kept: a run that has a change of its own is
        // not marked again.
        doc.docx_settings.track_revisions = self.track;
        if self.track {
            if let Some(base) = &self.track_base {
                track::apply_recorded(&mut doc, base);
            }
        }
        if doc.ink.is_empty() {
            return doc;
        }
        let homes = paper::PageHomes::of_pages(&doc, &self.page, &self.sheet_pagination().pages);
        let ink = std::mem::take(&mut doc.ink);
        for (i, st) in ink.iter().enumerate() {
            homes.put(&mut doc, st.page, ooxml::ink_anchor_run(st, 9001 + i));
        }
        doc
    }

    /// **紙面に出すヘッダー・フッターの行を、頁ごとに組み直す。**
    ///
    /// どの部品を使うかは頁で変わり(`w:titlePg` の先頭頁、節ごとの
    /// `w:headerReference`)、頁番号もその頁の番号が入ります。紙と同じ
    /// [`paper::doc_hf_pairs`] から受け取るので、画面と印刷が食い違いません。
    pub(crate) fn refresh_hf(&mut self) {
        // **区切りなし(Web の組み方)は頁に数えない。** 組み手が折らないのに
        // 数え手だけ折ると、1本のはずの流れが「3ページ」と言われる
        // (2026-08-17 に踏んだ)
        self.flat_pagination = None;
        self.pages_made = None;
        if self.setting().endless() {
            self.page_offsets = vec![0.0];
            self.page_starts = vec![f32::NEG_INFINITY];
            self.page_notes.clear();
            self.page_papers.clear();
            self.page_tops.clear();
            self.page_lefts.clear();
            return;
        }
        // **紙と同じ折り方を、同じ関数から受け取る。** 脚注はその頁の
        // 本文の底を上げるので、別に数えると画面と PDF がずれる
        // The paper the pages are made on is the one the layout was made for: the top and the
        // bottom are pushed by the header and the footer, and the first page's and the even
        // pages' own are set when the parts are taller (`paper::doc_laid`). `self.pg` holds
        // the margins of the file alone, so the body of the even pages stood under the header
        // of the even pages in the spread (2026-11-04)
        let pushed = typeset::PageSetup {
            top_mm: self.laid_page.top_mm,
            bottom_mm: self.laid_page.bottom_mm,
            first_top_mm: self.laid_page.first_top_mm,
            first_bottom_mm: self.laid_page.first_bottom_mm,
            even_top_mm: self.laid_page.even_top_mm,
            even_bottom_mm: self.laid_page.even_bottom_mm,
            ..self.pg
        };
        let mut lap = paper::timing::Lap::new("refresh_hf");
        let pushed_paper = paper::Paper::from_page(&pushed);
        // The page number fields of the body are worked out again on every pagination
        if let Some((n, saved)) = self.page_nums.take() {
            if n == self.page.lines.len() {
                paper::restore_page_numbers(&mut self.page, saved);
            }
        }
        let pn = paper::paginate_full(&self.page, pushed_paper);
        lap.mark("paginate");
        let saved = paper::put_page_numbers(&self.doc, &mut self.page, &pn, self.pg.page_fmt);
        if !saved.is_empty() {
            self.page_nums = Some((self.page.lines.len(), saved));
        }
        // **頁ごとのヘッダー・フッターは、紙と同じ関数から受け取ります。**
        // 折る前の紙面で引きます(折った後は頁の数え方が変わるため)
        type Part = (Vec<typeset::Line>, Vec<typeset::CellBox>);
        let hf: Vec<[Part; 2]> = {
            let number_of = pn.offsets.len().max(1);
            // (the header and footer pages are paginated at the paper of the file; the same
            // paper gives the same pages)
            let own;
            let hf_pn: &paper::Pagination = if paper::Paper::from_page(&self.pg) == pushed_paper {
                &pn
            } else {
                own = paper::paginate_full(&self.page, paper::Paper::from_page(&self.pg));
                &own
            };
            let pairs = paper::doc_hf_cells_pn(&self.hf_source, &self.font_bytes, &self.page, self.pg, hf_pn);
            match pairs {
                Ok(f) => (1..=number_of).map(f).collect(),
                Err(_) => Vec::new(),
            }
        };
        lap.mark("hf pairs");
        self.hf_kinds = paper::page_hf_kinds(&self.hf_source, &self.page, &pn.starts, self.pg.page_fmt);
        lap.mark("kinds");
        // The rules that close a table fragment at the foot of a page, found before the fold
        // moves the sheet
        let split_edges = paper::split_edges(&self.page, &pn);
        lap.mark("split_edges");
        let pn = std::sync::Arc::new(pn);
        self.flat_pagination = Some((pushed_paper, pn.clone()));
        self.pages_made = Some(pn.clone());
        self.page_offsets = pn.offsets.clone();
        self.page_starts = pn.starts.clone();
        self.page_notes = pn.notes.clone();
        self.page_papers = pn.papers.clone();
        // **紙を1枚ずつ積む**(2026-09-02 からこれが普通の表示。前は
        // 「印刷レイアウト」の切り替えでした)。折らないと紙の絵と中身が
        // 重なる(頁の間隔は紙の高さより詰まっているため)。節で紙が変わる
        // 文書は、この形で紙の大きさの違いが出ます
        self.fold_gap_mm = self.page_gap_mm();
        self.page_tops = if self.sheets() {
            let offs = self.page_offsets.clone();
            let sts = self.page_starts.clone();
            let papers = self.fold_papers();
            typeset::fold_print(&mut self.page, &papers, &offs, &sts, self.fold_gap_mm)
        } else {
            vec![0.0]
        };
        lap.mark("fold_print");
        // 複数ページ(見開き)。**画面だけ**の折り方 — PDF は 1ページずつ
        // (save_pdf は組み直してから写す)。縦書きとは併せない
        //
        // The header and the footer of each page are not in the sheet: they are drawn from
        // `header_lines` at the corner of their own page, which the fold tells (`page_tops` and
        // `page_lefts`), the same way the stacked pages tell theirs
        self.page_lefts.clear();
        if self.multipage && !self.page.vertical {
            let offs = self.page_offsets.clone();
            let sts = self.page_starts.clone();
            let corners = typeset::fold_pages(&mut self.page, &self.pg, &offs, &sts, 2, self.fold_gap_mm);
            self.page_tops = corners.iter().map(|c| c.1).collect();
            self.page_lefts = corners.iter().map(|c| c.0).collect();
        }
        // The screen's dashed "hidden table borders" are drawn where no rule lies along a cell
        // edge, so the rule under the last row of a page needs to be in the folded sheet too
        // (the layout gives it once, to the page after)
        if self.sheets() {
            for (k, mut r) in split_edges {
                let (Some(&top), dx) = (self.page_tops.get(k), self.page_lefts.get(k).copied().unwrap_or(0.0)) else { continue };
                r.at = [r.at[0] + dx, r.at[1] + top, r.at[2] + dx, r.at[3] + top];
                self.page.rules.push(r);
            }
        }
        let (head, foot): (Vec<Part>, Vec<Part>) = hf.into_iter().map(|[h, f]| (h, f)).unzip();
        let (head, foot): ((Vec<_>, Vec<_>), (Vec<_>, Vec<_>)) = (head.into_iter().unzip(), foot.into_iter().unzip());
        (self.header_lines, self.footer_lines) = (head.0, foot.0);
        self.hf_cell_boxes = [head.1, foot.1];
        lap.mark("rest");
        self.fix_view();
    }

    /// **見せているセクションを、組み直した後の頁に合わせる。**
    ///
    /// 字を打つと頁が増え減りするので、番号がセクションの数を超えることが
    /// あります。送り(`scroll_mm`)もそのセクションの紙の中へ戻します —
    /// 外に出たままだと、紙の無い所を見て画面が白くなります
    pub(crate) fn fix_view(&mut self) {
        let n = self.sections().len();
        if self.sect_view >= n {
            self.sect_view = n.saturating_sub(1);
        }
        let (above, lower) = self.sect_span_mm();
        let pxmm = crate::PX_PER_MM * self.zoom;
        let view_mm = (self.view_h_px / pxmm).max(20.0);
        self.scroll_mm = self.scroll_mm.clamp(above, (lower + 20.0 - view_mm).max(above));
    }

    /// The boxes of the drawings of the header or footer that is being edited (none otherwise)
    pub(crate) fn refresh_hf_boxes(&mut self) {
        self.drawing_boxes.retain(|b| !matches!(b.kind, paper::BoxKind::HeadFoot(..)));
        if let Some(footer) = self.hf_open() {
            let setups = paper::page_setups(&self.page, self.pg, &self.sheet_pagination());
            let boxes = paper::hf_drawing_boxes(&self.doc, &setups, &self.hf_kinds, footer);
            self.drawing_boxes.extend(boxes);
        }
        if matches!(self.draw_sel, Some((paper::BoxKind::HeadFoot(..), _))) && !self.drawing_boxes.iter().any(|b| Some((b.kind, b.index)) == self.draw_sel) {
            self.draw_sel = None;
            self.draw_drag = None;
        }
    }

    /// ヘッダー・フッターの編集のパネルを開く(もう一度で閉じる)。
    pub(crate) fn open_hf(&mut self, footer: bool) {
        if self.hf_open() == Some(footer) {
            self.hf_edit = None;
            self.refresh_hf_boxes();
            return;
        }
        self.note_slot = None;
        // The part of the page being looked at is the one that is edited: the first page's own,
        // the even pages', or the one of the page's section
        let page = self.page_in_view();
        let kind = self.hf_kinds.get(page).copied().unwrap_or_default();
        let slot = (kind.key, kind.part);
        // (a page without a part of its own gets an empty one)
        self.doc.hf_part_mut(slot.0, slot.1, footer);
        self.find_open = false;
        self.hf_edit = Some(footer);
        self.extent = None;
        self.hf_load(slot, None);
        // The page being looked at holds the caret, and its header or footer is brought into view
        self.hf_page = page;
        self.show_hf(self.hf_page, footer);
        self.refresh_hf_boxes();
        self.hf_status(footer);
    }

    /// The page that holds the caret of the header shows another part than before (different first
    /// page or even pages was switched): that part is the one that is edited from now on
    pub(crate) fn hf_follow_page(&mut self) {
        let Some(footer) = self.hf_open() else { return };
        let Some(kind) = self.hf_kinds.get(self.hf_page).copied() else { return };
        if (kind.key, kind.part) == self.hf_slot {
            return;
        }
        self.doc.hf_part_mut(kind.key, kind.part, footer);
        self.hf_load((kind.key, kind.part), None);
        self.hf_status(footer);
    }

    /// Say in the status bar which header or footer is being edited: the label of the page that
    /// holds the caret, and "shared by all pages" only when the document has one part for all
    pub(crate) fn hf_status(&mut self, footer: bool) {
        let shared = self.hf_kinds.iter().all(|k| k.part == typeset::HfPart::Default && k.even.is_none() && k.section.is_none());
        if shared {
            let which = if footer { ui::t!("footer") } else { ui::t!("header") };
            self.status = ui::tf!("editing_shared_all_pages", which).into();
        } else {
            let label = self.hf_label(footer, self.hf_page);
            self.status = ui::tf!("editing_hf_part", label).into();
        }
    }

    /// The page the top of the view is on (the page whose body is being looked at)
    fn page_in_view(&self) -> usize {
        let pages = self.page_offsets.len().max(1);
        self.page_of_roll(self.scroll_mm + 10.0).0.min(pages - 1)
    }

    /// The top and the bottom of the body on page `k` (mm from the page's top): where the dashed
    /// line of the header and the one of the footer stand. A header or a footer taller than the
    /// margin pushes its line past it
    pub(crate) fn hf_band(&self, k: usize) -> (f32, f32) {
        let h = self.page_papers.get(k).map(|q| q.height_mm).unwrap_or(self.pg.h_mm);
        let top = self.header_lines.get(k).into_iter().flatten()
            .map(|l| l.y_mm + 1.5).fold(self.pg.top_mm, f32::max);
        let bottom = self.footer_lines.get(k).into_iter().flatten()
            .map(|l| l.y_mm - 4.5).fold(h - self.pg.bottom_mm, f32::min);
        (top, bottom)
    }

    /// Whether the roll position `y` (mm) lies in the header band (`Some(false)`) or the footer
    /// band (`Some(true)`) of its page, outside the body
    pub(crate) fn hf_band_at(&self, y: f32) -> Option<bool> {
        let (k, local) = self.page_of_roll(y);
        let h = self.page_papers.get(k).map(|q| q.height_mm).unwrap_or(self.pg.h_mm);
        let (top, bottom) = self.hf_band(k);
        if local >= 0.0 && local < top {
            Some(false)
        } else if local > bottom && local <= h {
            Some(true)
        } else {
            None
        }
    }

    /// The corner of page `k` in the roll and the paper it is made on: (x of the left edge, y of
    /// the top edge, paper). The pages are stacked (the left edge is 0) or, in the spread, side by
    /// side; what the page draws outside the sheet (header, footer, notes and the marks of the
    /// header being edited) is placed from this corner
    pub(crate) fn page_corner(&self, k: usize) -> (f32, f32, paper::Paper) {
        let top = self.page_tops.get(k).or_else(|| self.page_offsets.get(k)).copied().unwrap_or(0.0);
        let left = self.page_lefts.get(k).copied().unwrap_or(0.0);
        let q = self.page_papers.get(k).copied().unwrap_or(paper::Paper::from_page(&self.pg));
        (left, top, q)
    }

    /// The label of the header or the footer of page `k` while it is edited, as Euro-Office
    /// words it: "Header", "First Page Header", and the number of the section when the document
    /// has more than one
    pub(crate) fn hf_label(&self, footer: bool, k: usize) -> String {
        let kind = self.hf_kinds.get(k).copied().unwrap_or_default();
        hf_label_text(footer, kind.first, kind.even, kind.section)
    }

    /// Scroll so that the header or the footer of page `k` is in the view
    pub(crate) fn show_hf(&mut self, k: usize, footer: bool) {
        let top = self.page_tops.get(k).or_else(|| self.page_offsets.get(k)).copied().unwrap_or(0.0);
        let (above, lower) = self.hf_band(k);
        let y = top + if footer { lower } else { above };
        let view_mm = (self.view_h_px / (crate::PX_PER_MM * self.zoom)).max(20.0);
        if y < self.scroll_mm + 5.0 || y > self.scroll_mm + view_mm - 5.0 {
            self.scroll_mm = if footer { y - view_mm * 0.6 } else { top - 5.0 }.max(0.0);
            self.fix_view();
        }
    }

    /// A press on the roll at (`x_mm` from the text area's left, `y_mm`) while a header or a footer
    /// is edited: when it is in the band of that part, the caret goes to the nearest letter of the
    /// text there and the page becomes the one that holds the caret. Returns whether it was
    pub(crate) fn hf_press(&mut self, x_mm: f32, y_mm: f32) -> bool {
        let Some(footer) = self.hf_open() else { return false };
        let (k, y_in) = self.page_of_roll(y_mm);
        let (above, lower) = self.hf_band(k);
        if !(if footer { y_in > lower } else { y_in < above }) {
            return false;
        }
        // A page that shows another part (the first page's, the even pages', another section's)
        // makes that part the one that is edited
        let kind = self.hf_kinds.get(k).copied().unwrap_or_default();
        // The cell the pointer is in, when it is in a table
        let boxes = self.hf_cell_boxes[footer as usize].get(k).map_or(&[][..], |b| b.as_slice());
        let cell = boxes.iter()
            .find(|b| x_mm >= b.x_mm && x_mm <= b.x_mm + b.w_mm && y_in >= b.top_mm && y_in <= b.top_mm + b.h_mm)
            .map(|b| (b.table, b.row, b.col));
        if (kind.key, kind.part) != self.hf_slot || cell != self.hf_cell {
            self.doc.hf_part_mut(kind.key, kind.part, footer);
            self.hf_load((kind.key, kind.part), cell);
        }
        self.hf_page = k;
        self.hf_status(footer);
        self.hf_point_to(x_mm, y_mm, false);
        true
    }

    /// Where the caret of the header or footer being edited stands, in the roll: (x from the
    /// text area's left, y of the baseline, size in pt). The caret is in the line of the text
    /// that holds the byte the editor's cursor is at; a part with no text yet has it at the
    /// start of the first line
    pub(crate) fn hf_caret(&self) -> Option<(f32, f32, f32)> {
        let footer = self.hf_edit?;
        let k = self.hf_page.min(self.page_offsets.len().max(1) - 1);
        let top = self.page_tops.get(k).or_else(|| self.page_offsets.get(k)).copied().unwrap_or(0.0);
        let lines = self.hf_lines();
        let cur = self.hf_ed.cursor();
        let mut here = lines.iter().filter(|l| l.cell == self.hf_cell);
        let first = here.clone().next();
        let line = here.rfind(|l| l.byte0 <= cur).or(first);
        let base = self.doc.base_pt();
        match line {
            Some(l) => {
                let x = l.x_at(cur.saturating_sub(l.byte0).min(l.byte_end().saturating_sub(l.byte0)));
                let pt = l.cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max);
                let dx = self.page_lefts.get(k).copied().unwrap_or(0.0);
                Some((dx + x, top + l.y_mm + l.dip_mm, if pt > 0.0 { pt } else { base }))
            }
            None => {
                let y = if footer { self.pg.h_mm - self.pg.footer_mm } else { self.pg.header_mm + base * 25.4 / 72.0 };
                Some((0.0, top + y, base))
            }
        }
    }

    /// 文書の書体を実体に結ぶ。無ければ系統を保って代替し、**そう言う**。
    pub(crate) fn adopt_font(&mut self) {
        // **文書が何も言っていなければ、テンプレートの書体を使います**
        // (2026-08-26)。前は文書しか見ていなかったので、フォルダの
        // テンプレートに書体を書いても画面は変わりませんでした。
        //
        // ここで `self.doc.font` に写さないのが大事です。写すと、文書が
        // 自分で言っていないことを言い出して、保存したときに書体が本文へ
        // 焼き付いてしまいます。
        let wanted = self.doc.font.clone().or_else(|| self.tmpl.font.clone());
        // **文中の字も渡します**(2026-09-08)。文書の書体が Arial のような
        // 欧文の書体だと、名前どおりに取った書体に日本語の字が無く、字の幅を
        // 半分ほどに測って行が右へはみ出していました(PDF は前から
        // `for_text` で組める書体に換えていました)
        match typeset::font::for_text(wanted.as_deref(), self.doc.chars()) {
            Ok((fam, exact)) => {
                if let Ok(b) = typeset::font::load(fam) {
                    self.font_bytes = std::sync::Arc::new(b);
                    self.font_name = SharedString::from(fam.name.clone());
                }
                if !exact {
                    if let Some(w) = &wanted {
                        // **下の帯に出します**(2026-08-26 発注者「メッセージで
                        // ダイアログを出すな。下にパネルに表示でいいのでは」)。
                        // 前は紙の右上に浮く小窓で、閉じる道がありませんでした
                        self.notes.push(
                            ui::tf!("font_missing_showing", w, fam.name).into(),
                        );
                        // A long message about the file goes to a notice, not the status bar
                        self.file_notice =
                            Some(ui::tf!("font_not_installed_used", w, fam.name).into());
                    }
                }
            }
            Err(e) => self.status = e.into(),
        }
    }

    /// パスワードのパネルの Enter。開き待ちがあれば解いて開き、
    /// 無ければ「次の保存から暗号化」を決める(空なら解除)
    pub(crate) fn pw_commit(&mut self) {
        let pw = self.pw_ed.text().to_string();
        if let Some(p) = self.pw_pending.take() {
            let bytes = match std::fs::read(&p) {
                Ok(b) => b,
                Err(e) => {
                    self.pw_open = false;
                    self.status = ui::tf!("cant_open", e).into();
                    return;
                }
            };
            match ooxml::crypt::decrypt(&bytes, &pw) {
                Ok(plain) if self.pw_recover.as_ref().is_some_and(|(rp, _)| *rp == p) => {
                    self.pw_open = false;
                    let name = self.pw_recover.take().map(|(_, n)| n).unwrap_or_default();
                    self.open_recover_plain(&p, plain, name, Some(pw));
                }
                Ok(plain) => {
                    self.pw_open = false;
                    let opened = self.opened;
                    self.open_plain(p.clone(), plain);
                    if self.opened != opened && self.path.as_deref() == Some(p.as_path()) {
                        self.seen = Some(ops::Seen::of(&p, bytes));
                        self.encrypt_pw = Some(pw);
                        self.status = ui::tf!("saving_keeps_same_password", self.status)
                        .into();
                    }
                }
                Err(e) => {
                    // パネルは開いたまま。打ち直せる
                    self.pw_pending = Some(p);
                    self.pw_ed = Editor::new("");
                    self.status = e.into();
                }
            }
        } else {
            // **こちらから暗号化を掛ける道はありません**(2026-08-18)。
            // このパネルが開くのは、暗号化された docx を開くときだけです
            self.pw_open = false;
        }
    }

    /// 原本の中身(暗号化されていれば解いた平文)。部品の持ち越しに使う
    pub(crate) fn original_plain(&self) -> Option<Vec<u8>> {
        // An odt has no parts of a docx to carry over
        if self.path.as_ref().is_some_and(|p| is_odt(p)) {
            return None;
        }
        // A damaged docx carries parts over from what was read, not from the faulty file
        let source = self.path.as_deref().or(self.template_src.as_deref());
        if let Some(d) = ops::damaged_at(&self.damaged, source) {
            return d.original.clone();
        }
        // As it was read: the file on the disk may be another one by now, or gone
        let read = self.path.as_deref().and_then(|p| self.seen.as_ref().filter(|s| s.is_for(p))?.package());
        let bytes = match read {
            Some(b) => b,
            None => std::fs::read(self.path.as_ref().or(self.template_src.as_ref())?).ok()?,
        };
        if ooxml::crypt::is_encrypted(&bytes) {
            let pw = self.encrypt_pw.as_ref()?;
            ooxml::crypt::decrypt(&bytes, pw).ok()
        } else {
            Some(bytes)
        }
    }

    /// **If the form (its cells) has something to report, it goes to the status bar.**
    /// Dropping items with no match and cells left empty silently produces an
    /// application form full of blanks (2026-08-18).
    pub(crate) fn form_status(&self) -> Option<String> {
        (!self.form_notes.is_empty()).then(|| self.form_notes.join("・"))
    }

    /// 読み取り専用の保護が掛かっているか(保護タブの「保護」で入切)
    pub(crate) fn protected(&self) -> bool {
        self.view_only || self.part_ro() || self.review_locked() || self.doc.protection.is_some()
    }

    /// Whether a docx opens to be shown only. A docx opens for editing by default (so that a
    /// Python macro can edit it); `docx_view_only = "1"` in settings.toml opens it to be
    /// shown only. The old key `docx_edit = "0"` still means the same. The tests edit docx files
    ///
    /// In a part (the Flet `Doc` control) only the control's `read_only`
    /// decides (2026-10-21): the part is never view-only here, and
    /// `part_ro` refuses typing when the control is read only.
    pub(crate) fn docx_view_only(&self) -> bool {
        Self::docx_view_only_for(
            self.part.is_some(),
            !cfg!(test),
            ui::settings::get("docx_view_only").as_deref(),
            ui::settings::get("docx_edit").as_deref(),
        )
    }

    /// [`Writer::docx_view_only`] for the given state: `part` is whether the
    /// view is a part, `app` whether settings.toml applies (it does not in
    /// the tests), `view_only` and `docx_edit` are the settings' values.
    pub(crate) fn docx_view_only_for(part: bool, app: bool, view_only: Option<&str>, docx_edit: Option<&str>) -> bool {
        let on = |v: Option<&str>, want: &str| v.is_some_and(|v| v.trim() == want);
        !part && app && (on(view_only, "1") || (view_only.is_none() && on(docx_edit, "0")))
    }

    /// Runs one macro of the binder. The macro attaches to the open document
    /// through the socket (`officework.app.doc`) and reads and writes it by block,
    /// so only the blocks it addresses change. Python is the sandbox of
    /// `pyrun::binder_command` where there is one, with the binder writable (a
    /// macro the user pressed may write files next to the document); there is a
    /// limit of 60 seconds. Everything the run does is one step of Ctrl+Z.
    ///
    /// `report` is `Some(debug)` when the macros dialog asked for the run: what
    /// the macro printed and the whole error text go to its pane, and the line of
    /// the error is read from the traceback (the macro is imported as a module,
    /// so the traceback names its own file).
    pub(crate) fn run_macro_file(
        &mut self,
        entry: pyrun::entry::Entry,
        report: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        self.flush_target();
        self.run_macro_entry(entry.module.clone(), entry.attr.clone(), entry.name.clone(), report, cx);
    }

    /// [`Writer::run_macro_file`] for an entry named by module and attribute (the
    /// ribbon buttons of the Plugins tab come here too).
    pub(crate) fn run_macro_entry(
        &mut self,
        module: String,
        attr: String,
        name: String,
        report: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if self.macro_batch.is_some() {
            self.status = ui::tf!("running", name).into();
            self.macro_stopped();
            return;
        }
        let binder = crate::py::binder();
        let data = crate::py::data_dir();
        let doc_path = self.path.clone();
        let (mut cmd, dir, sock) = match macro_command(binder.as_deref(), data.as_deref(), &module, &attr, doc_path.as_deref(), self.tab_id) {
            Ok(c) => c,
            Err(e) => {
                self.status = ui::tf!("macro", e).into();
                self.macro_stopped();
                return;
            }
        };
        // Everything the run changes is one step of Ctrl+Z: the first edit takes
        // the checkpoint and the rest joins it (a run that changes nothing leaves none)
        self.macro_batch = Some(std::time::Instant::now());
        self.acted = false;
        let steps = self.undo_stack.len();
        self.status = if pyrun::cage_works() {
            ui::tf!("running_macro_python_sandbox", name.clone()).into()
        } else {
            ui::tf!("running", name.clone()).into()
        };
        let task = cx.background_executor().spawn(async move {
            // The socket lives until the process has ended
            let _sock = sock;
            let r = pyrun::run_with_timeout(&mut cmd, MACRO_LIMIT_SECS).map_err(|e| match e {
                pyrun::RunErr::Spawn(e) => ui::tf!("cant_start_python", e).to_string(),
                pyrun::RunErr::Timeout(s) => ui::tf!("stopped_after_seconds_endless", s).to_string(),
                pyrun::RunErr::Wait(e) => e,
            });
            let _ = std::fs::remove_dir_all(&dir);
            r
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                this.macro_batch = None;
                this.acted = false;
                this.rec_resync();
                this.macro_stopped();
                // The pane of the dialog: what it printed and the whole error text
                if let (Some(debug), Some(d)) = (report, this.macro_dlg.as_mut()) {
                    match &r {
                        Ok((ok, out, err)) => d.set_result(*ok, out, err, debug),
                        Err(e) => d.set_result(false, "", e, debug),
                    }
                }
                let changed = this.undo_stack.len() > steps;
                this.status = match r {
                    Ok((true, out, _)) => {
                        let out = out.trim();
                        match (changed, out.is_empty()) {
                            (true, true) => ui::tf!("ran_macro_ctrl_z", name).into(),
                            (true, false) => ui::tf!("macro_ctrl_z_undoes", name, out.lines().last().unwrap_or_default()).into(),
                            (false, true) => ui::tf!("macro", name).into(),
                            (false, false) => format!("{name}: {}", out.lines().last().unwrap_or_default()).into(),
                        }
                    }
                    Ok((false, _, err)) => {
                        let last = err
                            .lines()
                            .rev()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or(ui::t!("cause_unknown"))
                            .to_string();
                        ui::tf!("macro", last).into()
                    }
                    Err(e) => ui::tf!("macro", e).into(),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// The dialog is told that a run did not start (it takes no second press while one runs).
    pub(crate) fn macro_stopped(&mut self) {
        if let Some(d) = self.macro_dlg.as_mut() {
            d.running = false;
        }
    }

    /// 最近使ったファイルは **face::recent の1つの一覧**(統合の段8)。
    /// 文章と表で分けません — 使う人から見ればファイルはファイルです
    pub(crate) fn note_recent(p: &std::path::Path) {
        ui::recent::note(p);
    }

    pub(crate) fn recent_list() -> Vec<PathBuf> {
        ui::recent::list()
    }

    /// The templates File > New from template lists: those of the folder shown in the panel,
    /// then the user's templates folder
    pub(crate) fn template_list(&self) -> Vec<PathBuf> {
        ui::template::list(ui::template::TEXT, ui::template::PLAIN_TEXT, self.folder().as_deref())
    }

    /// A new untitled document made from a template (File > New from template). Unsaved
    /// changes stop it, as for File > New.
    pub fn new_from_template(&mut self, p: PathBuf) {
        if self.dirty {
            self.status = ui::t!("there_unsaved_changes_save").into();
            return;
        }
        self.tab = self.prev_tab;
        self.open_as(p, true);
    }

    /// 新しい文書。未保存の変更があるときは作らない(黙って捨てない)。
    /// 返り値: 作ったか
    pub(crate) fn new_doc(&mut self) -> bool {
        if self.dirty {
            self.status =
                ui::t!("there_unsaved_changes_save").into();
            return false;
        }
        self.release_lock();
        self.locked_by = None;
        self.path = None;
        self.odt_source = false;
        self.new_md = false;
        self.doc_hint = None;
        self.shown_src = None;
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.recover_written = None;
        self.notes = Vec::new();
        self.target = Target::Body;
        self.pg = typeset::PageSetup::default();
        self.code = None;
        self.view_only = false;
        self.set_doc(Document { kinsoku_rules: typeset::KinsokuRules::high(), ..Document::plain("") });
        self.dirty = false;
        self.status = ui::t!("new_document").into();
        true
    }

    /// **形を決めてから保存先を聞く**(手引き
    /// `docs/ja/commands/ファイル/名前を付けてダウンロード.adoc`)。
    ///
    /// 「名前を付けて保存」と違って、*保存先は変わりません* — 書き出しは
    /// 別の形に写す操作で、いま書いている文書はそのままです。
    pub(crate) fn export_as(&mut self, cx: &mut Context<Self>, ext: &'static str) {
        let name = match ext {
            "docx" => ui::t!("word_document"),
            "dotx" => "DOTX",
            "ott" => "OTT",
            "md" => "Markdown",
            _ => ui::t!("plain_text_file"),
        };
        let src_of = self.path.clone();
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new().add_filter(name, &[ext]);
            if let Some(p) = src_of.as_ref().and_then(|p| p.parent()) {
                d = d.set_directory(p);
            }
            if let Some(n) = src_of.as_ref().and_then(|p| p.file_stem()) {
                d = d.set_file_name(format!("{}.{ext}", n.to_string_lossy()));
            }
            d.save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(mut p) = r {
                    if p.extension().is_none() {
                        p.set_extension(ext);
                    }
                    // **書き出しの先は覚えません。** いま書いている文書の
                    // 保存先は元のままです(保存とは別の操作)
                    let src_path = this.path.clone();
                    let was_plain = this.native;
                    let seen = this.seen.clone();
                    this.save_to(p);
                    this.seen = seen;
                    this.path = src_path;
                    this.native = was_plain;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 名前を付けて保存(いつでもダイアログ。別のスレッド — rfd は同期)
    pub(crate) fn save_as(&mut self, cx: &mut Context<Self>) {
        let proposal = self.save_proposal();
        let docx_first = self.is_new_docx();
        let md_first = self.is_new_md();
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new();
            if let Some((dir, name)) = proposal {
                d = d.set_directory(dir).set_file_name(&name);
            } else if docx_first {
                d = d.set_file_name(format!("{}.docx", ui::t!("untitled_document")));
            } else if md_first {
                d = d.set_file_name(format!("{}.md", ui::t!("untitled_document")));
            }
            // A new Word document proposes .docx and a new Markdown document .md: their filter
            // comes first
            if md_first {
                d = d.add_filter("Markdown", &["md"]).add_filter(ui::t!("officework_document"), &["adoc"])
                    .add_filter(ui::t!("word_document"), &["docx"]);
            } else if docx_first {
                d = d.add_filter(ui::t!("word_document"), &["docx"])
                    .add_filter(ui::t!("officework_document"), &["adoc"]);
            } else {
                d = d.add_filter(ui::t!("officework_document"), &["adoc"])
                    .add_filter(ui::t!("word_document"), &["docx"]);
            }
            d = d.add_filter(ui::t!("odt_document"), &["odt"])
                // The template types, labelled as Euro-Office labels them in its Save as list
                .add_filter("DOTX", &["dotx"])
                .add_filter("OTT", &["ott"]);
            if !md_first {
                d = d.add_filter("Markdown", &["md"]);
            }
            d.save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(mut p) = r {
                    if p.extension().is_none() {
                        // **No extension typed keeps the kind being written.**
                        // An .adoc saved as a docx would burn its look into
                        // the text, and the text of an .adoc into paragraphs
                        let is_md = this.is_new_md()
                            || this.path.as_ref().and_then(|q| q.extension()).is_some_and(|e| is_md_ext(&e.to_string_lossy()));
                        p.set_extension(if is_md {
                            "md"
                        } else if this.native || this.code.is_some() {
                            "adoc"
                        } else if this.odt_source {
                            "odt"
                        } else {
                            "docx"
                        });
                    }
                    this.save_to(p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 文書の情報の欄を確定する(Enter)
    pub(crate) fn commit_prop(&mut self) {
        let Some(i) = self.file_field.take() else { return };
        if self.protected() {
            self.status =
                ui::t!("protected_read_only_protection").into();
            return;
        }
        let text = self.prop_ed.text().to_string();
        let pr = &mut self.doc.props;
        match i {
            // The typed pages of File > Print
            10 => {
                self.print_pages = text;
                return;
            }
            // The copies of File > Print: a whole number from 1 to 32767
            11 => {
                let n = text.trim().parse::<u32>().unwrap_or(1).clamp(1, 32767);
                self.print_copies = n.to_string();
                return;
            }
            0 => pr.creator = text,
            1 => pr.title = text,
            2 => pr.keywords = text,
            3 => pr.subject = text,
            _ => pr.description = text,
        }
        self.dirty = true;
        self.status = ui::t!("document_info_recorded_goes").into();
    }

    /// ルビのパネルの Enter。控えた範囲に読みを付ける(空なら外す)
    pub(crate) fn rb_commit(&mut self) {
        self.rb_open = false;
        let text = self.rb_ed.text().trim().to_string();
        let range = self.rb_range.clone();
        if range.is_empty() {
            return;
        }
        self.acted = false;
        self.checkpoint(false);
        self.acted = false;
        self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        let ruby = (!text.is_empty()).then(|| text.clone());
        self.doc.apply_char_format(range, move |f| f.ruby = ruby.clone());
        self.dirty = true;
        self.relayout_keep();
        self.status = if text.is_empty() {
            ui::t!("ruby_removed").into()
        } else {
            ui::tf!("ruby_set_saved_w", text).into()
        };
    }

    /// 数式のパネルの Enter。**組むのはエンジン(typst)** — 打った LaTeX を
    /// 渡して絵をもらい、カーソルの段落に置く。原文も一緒に持たせるので、
    /// 開き直しても直せる(絵だけだと消して打ち直しになる)
    pub(crate) fn eq_commit(&mut self) {
        self.eq_open = false;
        let tex = self.eq_ed.text().trim().to_string();
        if tex.is_empty() {
            self.status = "".into();
            return;
        }
        let size = self.doc.size_pt.unwrap_or(SIZE_PT);
        match crate::py::set_formula_from(&tex, size, self.doc.font.as_deref()) {
            Ok((bytes, w_mm, h_mm)) => {
                self.checkpoint(false);
                let im = typeset::InlineImage { shape: None,
                    bytes: std::sync::Arc::new(bytes),
                    w_mm,
                    h_mm,
                    tex: Some(tex.clone()),
                    src: None,
                    off: 0,
                    fill: None,
                    parts: Vec::new(), valign: Default::default(),
                };
                // 挿すのはカーソルの段落。**images_new にだけ入れる** —
                // 組版(layout)は images と images_new の両方を描くので、
                // 両方に入れると画面に二つ出る(実機で踏んだ)。
                // images は「読み込んだ絵」の持ち場で、保存では書かれない
                let cur = self.ed.selection().start;
                self.ed.move_to(cur, false);
                // At the caret, in the paragraph's own text
                let mut im = im;
                if self.target == Target::Body {
                    let (_, b0) = self.cursor_para();
                    im.off = cur.saturating_sub(b0);
                }
                self.para(|p| p.images_new.push(im.clone()));
                self.dirty = true;
                self.status = ui::tf!("equation_placed_typeset",
                                      crate::py::formula_engine()).into();
            }
            // **黙って何も起きない、をしない。** 組めない理由をそのまま見せる
            Err(e) => {
                self.status = ui::tf!("cannot_typeset_equation", e).into();
            }
        }
    }

    /// 上書きの前に、いまの中身を控える(最大9世代)。**中身は `ops::history`**
    /// — writer と calc で同じ物を使います
    pub(crate) fn keep_version(&self, p: &std::path::Path) {
        // A part whose program asked for no history writes none
        if !self.part_keeps_history() {
            return;
        }
        ops::history::keep(p);
    }

    /// 控えの一覧(新しい順)。(表示名, パス)
    pub(crate) fn versions(&self) -> Vec<(String, PathBuf)> {
        ops::history::list(self.path.as_deref())
    }

    /// 控えを開く。いまのファイルは動かさず、**名無しの複製**として読む
    /// (保存すると名前を聞く。元へ戻したいなら同じ名前で保存する — 
    /// 黙って元のファイルを書き戻したりしない)
    pub(crate) fn open_version(&mut self, q: &std::path::Path) {
        // The document is replaced by the copy: what was typed since the last save would be
        // lost with no way back (undo does not reach across the swap), so it is asked first
        if self.dirty {
            self.hist_open = false;
            self.ask(ui::t!("history_unsaved_ask"), MsgYes::OpenVersion(q.to_path_buf()));
            return;
        }
        self.open_version_now(q);
    }

    /// [`Self::open_version`] after the question was answered
    pub(crate) fn open_version_now(&mut self, q: &std::path::Path) {
        let bytes = match std::fs::read(q) {
            Ok(b) => b,
            Err(e) => {
                self.status = ui::tf!("cant_read_copy", e).into();
                return;
            }
        };
        // Any other kind of file than a docx is read as its file is, from the folder of the file
        // (the pictures and the format are looked for there), and then has no name
        let docx = q.extension().and_then(|e| e.to_str()).is_none_or(|e| {
            ["docx", "docm", "dotx", "dotm"].iter().any(|x| e.eq_ignore_ascii_case(x))
        });
        if let Some(at) = ops::history::original_of(q).filter(|_| !docx) {
            let was = self.code.take();
            let opened = self.opened;
            self.open_bytes(at.clone(), bytes);
            let read = self.opened != opened;
            self.after_open(opened, was);
            if read {
                self.release_lock();
                self.locked_by = None;
                self.hist_open = false;
                self.path = None;
                self.seen = None;
                self.new_md = is_md_ext(at.extension().and_then(|e| e.to_str()).unwrap_or(""));
                self.dirty = true;
                self.status = ui::t!("opened_copy_untitled_saving").into();
            }
            return;
        }
        let bytes = if ooxml::crypt::is_encrypted(&bytes) {
            match self.encrypt_pw.as_ref().map(|pw| ooxml::crypt::decrypt(&bytes, pw)) {
                Some(Ok(b)) => b,
                _ => {
                    self.status =
                        ui::t!("copy_encrypted_current_password").into();
                    return;
                }
            }
        } else {
            bytes
        };
        match ooxml::read(std::io::Cursor::new(bytes)) {
            Ok((doc, rep)) => {
                self.release_lock();
                self.locked_by = None;
                self.hist_open = false;
                self.target = Target::Body;
                self.notes = rep
                    .unsupported
                    .iter()
                    .map(|(n, c)| SharedString::from(format!("{n} × {c}")))
                    .collect();
                self.pg = doc.page.unwrap_or_default();
                self.set_doc(doc);
                self.adopt_font();
                self.relayout_keep();
                self.path = None;
                self.dirty = true;
                self.status = ui::t!("opened_copy_untitled_saving").into();
            }
            Err(e) => self.status = ui::tf!("cant_read_copy", e).into(),
        }
    }

    /// チャット(申し送り帳)の置き場。文書の隣の 名前.docx.chat.txt
    pub(crate) fn chat_path(&self) -> Option<PathBuf> {
        self.path.as_ref().map(|p| {
            let mut os = p.as_os_str().to_owned();
            os.push(".chat.txt");
            PathBuf::from(os)
        })
    }

    /// 申し送りの最近の行(古い順で最大12行)
    pub(crate) fn chat_lines(&self) -> Vec<String> {
        let Some(cp) = self.chat_path() else { return Vec::new() };
        let Ok(text) = std::fs::read_to_string(cp) else { return Vec::new() };
        let mut v: Vec<String> =
            text.lines().rev().take(12).map(str::to_string).collect();
        v.reverse();
        v
    }

    /// 申し送り帳に名乗りと日時つきで1行書き足す
    pub(crate) fn chat_send(&mut self) {
        let text = self.chat_ed.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(cp) = self.chat_path() else {
            self.status =
                ui::t!("not_file_yet_save").into();
            return;
        };
        let stamp = ui::now_stamp();
        let line = format!("[{stamp}] {}: {text}\n", lock_identity());
        use std::io::Write as _;
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&cp)
            .and_then(|mut f| f.write_all(line.as_bytes()))
        {
            Ok(_) => {
                self.chat_ed = Editor::new("");
                self.status =
                    ui::t!("message_left_chat_txt").into();
            }
            Err(e) => self.status = ui::tf!("cant_write_chat", e).into(),
        }
    }

    /// 自分のロックを外す(閉じる・別のファイルへ移るとき)。
    pub(crate) fn release_lock(&mut self) {
        if let Some(lp) = self.my_lock.take() {
            let _ = std::fs::remove_file(lp);
        }
    }

    /// このファイルのロックを見て、先客が居れば警告、居なければ自分が取る。
    pub(crate) fn acquire_lock(&mut self, p: &std::path::Path) {
        self.release_lock();
        match foreign_lock(p) {
            Some(who) => {
                self.locked_by = Some(who);
                // ロックは取らない(先客の邪魔をしない)
            }
            None => {
                self.locked_by = None;
                let lp = lock_path_for(p);
                // LibreOffice と同じ気持ちの中身(名乗りだけ)
                if std::fs::write(&lp, format!("{},;", lock_identity())).is_ok() {
                    self.my_lock = Some(lp);
                }
            }
        }
    }

    pub(crate) fn open(&mut self, p: PathBuf) {
        let template = ui::template::is_template(&p);
        self.open_as(p, template);
    }

    /// Opens a file. With `template` the file is a template: the document made from it has
    /// its content, is not yet a file, and saving asks for a name and never writes over the
    /// template. A template is a `.dotx` or `.ott`, or an `.adoc` chosen from a template
    /// folder in File > New from template. An `.adoc` template holds the content only and names
    /// its format with `:書式:`; the format is looked for from the folder being worked in, and
    /// a copy is put into the folder the document is saved to.
    fn open_as(&mut self, p: PathBuf, template: bool) {
        // The split view of an .adoc belongs to the file shown. It goes only
        // when another file is in its place: after a file that cannot be
        // opened, or that waits for its password, the text is still the
        // file shown and must still be saved as text
        let was = self.code.take();
        let opened = self.opened;
        self.template_src = None;
        // Taken before the file is read: a change in between is asked about, not missed
        let seen = ops::Seen::now(&p);
        self.open_file(p.clone());
        if self.opened != opened && self.path.as_deref() == Some(p.as_path()) {
            self.seen = seen;
        }
        // A template (.dotx, .ott, .adoc) opens as a new untitled document with its content:
        // saving asks for a name and never writes over the template
        if template && self.opened != opened && self.path.as_deref() == Some(p.as_path()) {
            self.release_lock();
            self.locked_by = None;
            self.path = None;
            self.shown_src = Some(p.clone());
            self.dirty = false;
            self.new_md = p.extension().and_then(|e| e.to_str()).is_some_and(is_md_ext);
            if ui::template::is_plain_text(&p) {
                // The format was looked for beside the template; look again from the folder
                // being worked in, where the new document will most likely be saved
                self.reload_template();
            } else if !is_odt(&p) {
                self.template_src = Some(p);
            }
        }
        self.after_open(opened, was);
    }

    /// What follows an open: when another file is in place the steps to undo and
    /// the split view of the file before go; else the split view stays.
    pub(crate) fn after_open(&mut self, opened: u64, was: Option<crate::code::CodeView>) {
        if self.opened != opened {
            // The steps to undo belong to the file before
            self.undo_stack.clear();
            self.redo_stack.clear();
            if let Some(mut c) = was {
                self.pic_drop.extend(c.cache.drain().map(|(_, v)| v));
                self.pic_drop.append(&mut c.drop_later);
            }
        } else if self.code.is_none() {
            self.code = was;
        }
    }

    /// Open a recovery copy (File > Recover). The copy is opened, not the original: the
    /// document has no path, so saving asks for a name and never writes over the
    /// original. A copy made of a password-protected document is wrapped in the same
    /// container as a protected file; it asks for the password in the same panel, and
    /// stays where it is when the password is wrong or the panel is cancelled.
    pub fn open_recover(&mut self, p: PathBuf, name: String) {
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => {
                self.status = ui::tf!("cant_open", e).into();
                return;
            }
        };
        if ooxml::crypt::is_encrypted(&bytes) {
            self.pw_pending = Some(p.clone());
            self.pw_recover = Some((p, name));
            self.pw_open = true;
            self.pw_ed = Editor::new("");
            self.status = ui::t!("document_encrypted_type_password").into();
            return;
        }
        let copy = p.clone();
        self.open(p);
        if self.path.as_deref() != Some(copy.as_path()) {
            return; // not read; the status says why
        }
        self.recovered(&copy, &name);
        // The copy of a damaged document goes on guarding the original
        if let Some(d) = ops::recover_damaged(&copy) {
            let parts = d.parts.clone();
            if ops::damaged_at(&self.damaged, Some(&d.source)).is_none() {
                self.damaged.push(d);
            }
            self.say_damaged(&parts);
        }
    }

    /// What was opened from a recovery copy is not taken for the original: it has no path, and
    /// Save asks for a name. The parts of a docx that only the file holds (the styles, the
    /// pictures) are taken from the copy, which stays until the document is saved
    fn recovered(&mut self, copy: &std::path::Path, name: &str) {
        let ext = copy.extension().and_then(|e| e.to_str()).unwrap_or("");
        self.path = None;
        self.dirty = true;
        self.recovered_from = Some(copy.to_path_buf());
        self.new_md = is_md_ext(ext);
        if ext == "docx" {
            self.template_src = Some(copy.to_path_buf());
            // Save starts with the folder and the name of the original, and asks before it
            // writes over it
            self.doc_hint = Some(PathBuf::from(name)).filter(|p| p.is_absolute());
        }
        self.status = ui::tf!("opened_backup_original_check", name).into();
    }

    /// The part of `open_recover` after the content of the copy is in hand. With `pw` the
    /// document keeps the password, so that the next save is encrypted too.
    fn open_recover_plain(&mut self, p: &std::path::Path, plain: Vec<u8>, name: String, pw: Option<String>) {
        if p.extension().is_some_and(|e| e == "docx") {
            self.open_plain(p.to_path_buf(), plain);
        } else {
            let was = self.code.take();
            let opened = self.opened;
            self.open_adoc(p, &plain);
            self.after_open(opened, was);
        }
        if self.path.as_deref() != Some(p) {
            return; // not read; the status says why
        }
        self.recovered(p, &name);
        self.encrypt_pw = pw;
    }

    fn open_file(&mut self, p: PathBuf) {
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => {
                self.status = ui::tf!("cant_open", e).into();
                return;
            }
        };
        self.open_bytes(p, bytes);
    }

    /// Opens `bytes` as the content of the file `p`
    fn open_bytes(&mut self, p: PathBuf, bytes: Vec<u8>) {
        // **開いたファイルまでの道を木の中で開く**(IDE の auto-reveal)。
        // 根がまだ無ければ先に立てる — 後のパネルの同期が展開を捨てない
        // よう、パネルと同じ答え(選んだフォルダ、無ければ親)で立てる
        if self.fl_tree.root().as_os_str().is_empty() {
            if let Some(dir) = self
                .chosen_folder
                .clone()
                .or_else(|| p.parent().map(|x| x.to_path_buf()))
            {
                self.fl_tree.set_root(dir);
            }
        }
        self.fl_tree.reveal(&p);
        self.odt_source = false;
        self.new_md = false;
        self.doc_hint = None;
        self.shown_src = None;
        // HTML(JS なしの閲覧 — DESIGN「writer の HTML」)
        if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm")
        }) {
            // A page in UTF-8 is edited and saved as HTML; any other text code is read to view
            if !self.open_html_doc(&p, &bytes) {
                self.open_html(&p, &bytes);
            }
            return;
        }
        // **ネイティブ文書(.adoc)**(2026-08-16)。意味だけを持ち、
        // 見た目はテンプレート — 素の文字とは扱いが違うので先に見る
        // A text file in Shift_JIS is read as such and saved in it again (src/textcode.rs)
        let mut bytes = bytes;
        self.sjis = None;
        if p.extension().and_then(|e| e.to_str()).is_some_and(crate::textcode::is_text_ext) {
            let Some((text, sjis)) = crate::textcode::read(&bytes) else {
                self.status = ui::t!("unreadable_encoding_neither_utf").into();
                return;
            };
            if sjis.is_some() {
                bytes = text.into_bytes();
            }
            self.sjis = sjis;
        }
        if p.extension().and_then(|e| e.to_str()).is_some_and(is_native_ext) {
            self.open_adoc(&p, &bytes);
            self.say_sjis(&p);
            return;
        }
        // Markdown (.md) is a document: read into the model, saved back as Markdown
        if p.extension().and_then(|e| e.to_str()).is_some_and(is_md_ext) {
            self.open_md(&p, &bytes);
            self.say_sjis(&p);
            return;
        }
        // 素の文字(.py / .txt)。**マクロを書くのは writer の仕事**
        // (発注者 2026-08-14「pyedit は使うな、writer を使え」)。
        // 段落 = 行として読み、保存も素の文字で返す(書式は付けない)
        if p.extension().and_then(|e| e.to_str()).is_some_and(is_plain_ext) {
            self.open_text(&p, &bytes);
            self.say_sjis(&p);
            return;
        }
        // A workbook is shown as the pages it prints (src/code.rs)
        if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            ["xlsx", "xltx", "xlsm", "xls"].iter().any(|x| e.eq_ignore_ascii_case(x))
        }) {
            self.open_book_pages(&p, bytes);
            return;
        }
        // An odt is read into the document model; it is saved as a docx, under a name
        // asked for (the odt itself is never written over)
        if is_odt(&p) {
            self.open_odt(&p, bytes);
            return;
        }
        // A .doc (Word 97-2003) is read by its own reader into the same model and is never
        // written back
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("doc")) {
            self.open_doc97(p, bytes);
            return;
        }
        if ooxml::crypt::is_encrypted(&bytes) {
            // パネルでパスワードを聞き、Enter(pw_commit)が続きをやる
            self.pw_pending = Some(p);
            self.pw_open = true;
            self.pw_ed = Editor::new("");
            self.status =
                ui::t!("document_encrypted_type_password").into();
            return;
        }
        self.open_plain(p, bytes);
    }

    /// Open an odt (a text document of ODF). It is read into the document
    /// model like a docx, so the screen and the PDF take the same road; what
    /// the reader could not read is on the notes. Saving writes an odt to the
    /// same file (as Euro-Office saves in the format it opened).
    pub(crate) fn open_odt(&mut self, p: &std::path::Path, bytes: Vec<u8>) {
        self.target = Target::Body;
        self.native = false;
        self.hf_edit = None;
        self.track = false;
        self.track_base = None;
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.recover_written = None;
        self.code = None;
        match odt::read(std::io::Cursor::new(bytes)) {
            Ok((doc, rep)) => {
                self.notes = rep.notes.iter().map(|n| SharedString::from(n.clone())).collect();
                // Euro-Office shows no text about the file in its status bar
                self.status = SharedString::default();
                self.pg = doc.page.unwrap_or_default();
                self.opened += 1;
                self.view_only = false;
                self.set_doc(doc);
                // `text:tracked-changes text:track-changes` (ODF 1.3 part 3, 5.5.1): the file
                // says recording is on, so the Track changes switch is on
                if rep.record_changes {
                    self.track = true;
                    self.track_base = Some(track::TrackBase::of(&self.doc));
                }
                self.adopt_font();
                self.relayout_keep();
                self.odt_source = true;
                self.acquire_lock(p);
                if let Some(who) = self.locked_by.clone() {
                    self.status = ui::tf!("open_overwrite_save_blocked", p.file_name().unwrap_or_default().to_string_lossy(), who).into();
                }
                Self::note_recent(p);
                self.path = Some(p.to_path_buf());
                self.dirty = false;
            }
            Err(e) => self.status = ui::tf!("cant_open", e).into(),
        }
    }

    /// HTML を開く。文書モデルに写すので、画面・PDF・docx 保存はそのまま
    /// 効く(HTML 書き出しは作らない — 互換は書式の境界で守る)。
    /// JS は実行しない。理解しない要素は帳簿へ。文字コードは UTF-8 → CP932
    pub(crate) fn open_html(&mut self, p: &std::path::Path, bytes: &[u8]) {
        // A page fetched from a URL comes here without `open`
        self.code = None;
        self.opened += 1;
        self.view_only = false;
        self.native = false; // Back to the docx handling (see open_plain)
        let text = match std::str::from_utf8(bytes) {
            Ok(t) => t.to_string(),
            Err(_) => {
                let (t, _, bad) = encoding_rs::SHIFT_JIS.decode(bytes);
                if bad {
                    self.status =
                        ui::t!("unreadable_encoding_neither_utf").into();
                    return;
                }
                t.into_owned()
            }
        };
        let (doc, notes, forms, links) = typeset::html::parse_full(&text);
        self.html_forms = forms;
        self.html_links = links;
        self.fm_field = None;
        self.fm_open = !self.html_forms.is_empty();
        self.lk_open = !self.html_links.is_empty() && self.html_base.is_some();
        self.target = Target::Body;
        self.hf_edit = None;
        self.track = false;
        self.track_base = None;
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.recover_written = None;
        self.release_lock();
        self.locked_by = None;
        self.notes = notes.into_iter().map(SharedString::from).collect();
        self.pg = typeset::PageSetup::default();
        self.set_doc(doc);
        self.adopt_font();
        self.relayout_keep();
        // 保存は docx として名前を聞く(HTML には書き戻さない)
        self.path = None;
        self.dirty = true;
        self.status = ui::tf!("html_loaded_javascript_never", p.file_name().unwrap_or_default().to_string_lossy(), if self.fm_open { ui::t!("fill_panel_top_right") } else { "" })
        .into();
    }

    /// URL のパネルの Enter。GET して HTML として開く(いま繋いだ相手が起点)
    pub(crate) fn url_commit(&mut self, cx: &mut Context<Self>) {
        let url = self.url_ed.text().trim().to_string();
        if url.is_empty() {
            return;
        }
        self.url_open = false;
        let task = cx.background_executor().spawn(async move { http_fetch(&url, None) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok((bytes, final_url)) => this.adopt_fetched(&final_url, &bytes),
                    Err(e) => this.status = ui::tf!("cant_open", e).into(),
                }
                cx.notify();
            });
        })
        .detach();
        self.status = ui::tf!("fetching", self.url_ed.text()).into();
    }

    /// The names of the named fill-in fields of the document (no repeats, in order of appearance).
    pub(crate) fn sdt_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push = |sd: &typeset::Sdt| {
            if !sd.tag.is_empty() && sd.tag != sd.kind.as_tag() && !out.contains(&sd.tag)
            {
                out.push(sd.tag.clone());
            }
        };
        for p in self.doc.paragraphs() {
            for r in &p.runs {
                if let Some(sd) = r.fmt.sdt.as_deref() {
                    push(sd);
                }
            }
        }
        for t in self.doc.tables() {
            for row in &t.rows {
                for c in row {
                    for p in &c.paragraphs {
                        for r in &p.runs {
                            if let Some(sd) = r.fmt.sdt.as_deref() {
                                push(sd);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// Puts furigana from the reading dictionary on the selection (on the whole
    /// body when nothing is selected). Returns false when the dictionary is
    /// not available.
    ///
    /// Nothing leaves the machine and there is no wait. A word with several
    /// readings gets the first one, and the status line says how many such
    /// words there were, because the first reading is not always the right
    /// one (人気 can be にんき or ひとけ).
    pub(crate) fn furigana_by_dict(&mut self) -> bool {
        if !ui::dict::available() {
            return false;
        }
        let sel = self.ed.selection();
        let full_text = self.ed.text().to_string();
        let (start, target_of) = if sel.is_empty() {
            (0usize, full_text.as_str())
        } else {
            (sel.start, &full_text[sel.clone()])
        };
        let cands = ui::dict::ruby_targets(target_of);
        if cands.is_empty() {
            self.status = ui::t!("there_no_kanji_words").into();
            return true;
        }
        self.apply_furigana(start, &cands);
        true
    }

    /// Sets the first reading of each candidate (offsets are relative to `start`) as
    /// one undo step, and tells the count on the status line.
    pub(crate) fn apply_furigana(&mut self, start: usize, cands: &[ui::furigana::Suggestion]) {
        self.checkpoint(false);
        let mut n = 0usize;
        let mut split_into = 0usize;
        for s in cands {
            let Some(yomi) = s.readings.first() else { continue };
            // **読みが語と同じなら振りません**(ひらがなの語に振っても無駄)
            if yomi == &s.base {
                continue;
            }
            if s.readings.len() > 1 {
                split_into += 1;
            }
            let at = start + s.at;
            let r = at..at + s.base.len();
            let y = yomi.clone();
            self.doc.apply_char_format(r, move |f| f.ruby = Some(y.clone()));
            n += 1;
        }
        self.dirty = true;
        self.relayout_keep();
        self.status = if split_into > 0 {
            ui::tf!(
                "added_readings_places_them",
                n.to_string(),
                split_into.to_string()
            )
            .into()
        } else {
            ui::tf!("furigana_set_places_one", n.to_string())
                .into()
        };
    }

    /// 記入欄(コンテンツコントロール)を挿す。選択があればそれを欄にし、
    /// 無ければ空欄の字を置いて欄にする。**中は普通に打てる**(欄は保たれる)
    pub(crate) fn insert_sdt(&mut self, kind: typeset::SdtKind, items: Vec<String>) {
        use typeset::SdtKind as K;
        self.switch_target(Target::Body);
        let sel = self.ed.selection();
        // 欄の初期の中身(選択があればその字)
        let range = if sel.is_empty() {
            let init = match kind {
                K::Checkbox => "☐".to_string(),
                // A list and a date start blank too: with a first choice or today's date in it, a
                // field nobody filled in looks filled in
                K::Picture => ui::t!("image").to_string(),
                _ => ui::t!("four_spaces").to_string(),
            };
            let at = self.ed.cursor();
            self.ed.insert(&init);
            self.on_edited();
            at..at + init.len()
        } else {
            sel
        };
        let alias = kind.label().to_string();
        let tag = kind.as_tag().to_string();
        self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        let field = typeset::Sdt { kind, alias, tag, items };
        // One control for the whole selection, however many runs, links and marks it holds:
        // the runs share one `w:sdtPr`, as the runs of a control read from a file do. A check
        // box is one character and states its own state, so it is written from the run
        let shared = (!matches!(kind, K::Checkbox | K::Radio)).then(|| {
            let uid = self
                .doc
                .paragraphs()
                .flat_map(|p| p.runs.iter())
                .filter_map(|r| r.fmt.sdt_raw.as_ref().map(|x| x.uid))
                .max()
                .map_or(1, |n| n + 1);
            std::sync::Arc::new(typeset::SdtRaw {
                uid,
                pr: format!("<w:sdtPr>{}</w:sdtPr>", ooxml::sdt_pr_of_field(&field, false)),
                end_pr: None,
                snapshot: Some(field.clone()),
                outer: None,
                block: false,
                holds: 0,
            })
        });
        self.doc.apply_char_format(range.clone(), move |f| {
            f.sdt_raw = shared.clone();
            f.sdt = Some(Box::new(field.clone()));
        });
        self.dirty = true;
        self.relayout_keep();
        self.ed.move_to(range.end, false);
        self.status = ui::tf!("field_inserted_type_inside", kind.label())
        .into();
    }

    /// いる場所の記入欄(あれば)
    pub(crate) fn sdt_at(&self) -> Option<typeset::Sdt> {
        self.doc
            .char_format_at(self.ed.selection())
            .sdt
            .as_deref()
            .cloned()
    }

    /// 選択肢のパネルの Enter(コンボ・ドロップダウンを挿す。
    /// 名前を聞いていたときは付け替えへ)
    pub(crate) fn sd_commit(&mut self) {
        self.sd_open = false;
        if self.sd_naming {
            self.sd_naming = false;
            self.sd_name_commit();
            return;
        }
        let items: Vec<String> = self
            .sd_ed
            .text()
            .split(&[',', '、', '/'][..])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if items.is_empty() {
            self.status = ui::t!("no_choices_type_them").into();
            return;
        }
        self.insert_sdt(self.sd_kind, items);
    }

    /// 名前のパネルの Enter。カーソルの記入欄の alias / tag をまるごと打ち替える
    /// (run が割れていても sdt_range_at が一つに繋げる)
    pub(crate) fn sd_name_commit(&mut self) {
        let name = self.sd_ed.text().trim().to_string();
        if name.is_empty() {
            self.status = ui::t!("no_name_given_field").into();
            return;
        }
        let Some(range) = self.doc.sdt_range_at(self.ed.cursor()) else {
            self.status =
                ui::t!("no_form_field_found").into();
            return;
        };
        let name2 = name.clone();
        self.doc.apply_char_format(range, move |f| {
            if let Some(sd) = f.sdt.as_deref_mut() {
                sd.alias = name2.clone();
                sd.tag = name2.clone();
            }
        });
        self.dirty = true;
        self.relayout_keep();
        self.status = ui::tf!("field_named_docx_w", name, name)
        .into();
    }


    /// 入切のボタンが「いま入っているか」。押した結果が画面に残るものは、
    /// ボタンの側にも出す(押したのに何も変わらないように見えるのを防ぐ)
    pub(crate) fn toggled(&self, id: &str) -> bool {
        match id {
            "nav" => self.nav_open,
            "show-left" => !self.left_off,
            "show-toolbar" => self.show_toolbar,
            "show-statusbar" => self.show_statusbar,
            "multipage" => self.multipage,
            "code-view" => self.code.is_some(),
            "show-right" => self.rp_open,
            "ruler" => self.ruler,
            "copystyle" => self.painter.is_some(),
            "highlight" => self.pen.is_some(),
            "darkmode" => self.dark,
            "hidenchars" => self.show_marks,
            "direction" => self.doc.vertical,
            "borders" => self.border_pressed(),
            "track-changes" => self.track,
            "co-showcomment" => self.nav_open && self.nav_tab == 1 && !self.left_off,
            "prot-doc" => self.doc.protection.is_some(),
            // Pressed while that part is edited on the page; pressing it again closes the editing
            "edit-header" => self.hf_open() == Some(false),
            "edit-footer" => self.hf_open() == Some(true),
            "bold" | "italic" | "underline" | "strikeout" | "superscript" | "subscript" | "align-left" | "align-center"
            | "align-right" | "align-just" | "align-dist" | "markers" | "numbering" => self.look_pressed(id),
            _ => false,
        }
    }

    /// ページ幅・ページ全体に合わせる(見えている大きさから倍率を出す)。
    /// width=true なら幅だけ、false なら高さも見て小さい方に合わせる
    pub(crate) fn fit_zoom(&mut self, width: bool) {
        // 紙は左 28px に置き、右にも同じだけ余白を見る
        // The pane the pages are drawn in (what the left strip, the right panel and the rulers
        // leave), once it has been drawn; the window until then
        let (_, _, pw, ph) = self.pane_box.get();
        let (vw, vh) = if pw > 100.0 && ph > 100.0 { (pw, ph) } else { (self.view_w_px, self.view_h_px) };
        let zw = (vw - 56.0) / (self.pg.w_mm * PX_PER_MM);
        let z = if width {
            zw
        } else {
            zw.min((vh - 28.0) / (self.pg.h_mm * PX_PER_MM))
        };
        self.zoom = z.clamp(0.2, 5.0);
        self.status = ui::tf!("fit_zoom", if width { ui::t!("width_2") } else { ui::t!("page_2") }, (self.zoom * 100.0).round() as i32)
        .into();
    }

    /// 見出しの一覧(ナビゲーション用)。(深さ, 字, 本文のバイト位置)
    pub(crate) fn headings(&self) -> Vec<(u8, String, usize)> {
        let mut out = Vec::new();
        let mut at = 0usize;
        for p in self.doc.paragraphs() {
            let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            if let typeset::ParaStyle::Heading(n) = p.style {
                out.push((n, text.clone(), at));
            }
            at += text.len() + 1;
        }
        out
    }

    /// 取ってきた HTML を開き、起点と土台を控える(リンクと送信の解決に使う)
    pub(crate) fn adopt_fetched(&mut self, url: &str, bytes: &[u8]) {
        let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
        let host = url[scheme_end..].split('/').next().unwrap_or("");
        self.html_origin = Some(format!("{}{host}", &url[..scheme_end]));
        self.html_base = Some(url.to_string());
        self.open_html(std::path::Path::new(url), bytes);
    }

    /// リンクを辿る(GET して同じ道で開く)
    pub(crate) fn follow_link(&mut self, href: String, cx: &mut Context<Self>) {
        let base = self.html_base.clone().unwrap_or_default();
        let url = resolve_url(&base, &href);
        self.status = ui::tf!("fetching", url).into();
        let task = cx.background_executor().spawn(async move { http_fetch(&url, None) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok((bytes, final_url)) => this.adopt_fetched(&final_url, &bytes),
                    Err(e) => this.status = ui::tf!("cant_open", e).into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 記入の欄の Enter。パネルの欄へ書き戻す
    pub(crate) fn fm_commit(&mut self) {
        let Some(i) = self.fm_field.take() else { return };
        let text = self.fm_ed.text().to_string();
        if let Some(fm) = self.html_forms.first_mut() {
            if let Some(f) = fm.fields.get_mut(i) {
                f.value = text;
            }
        }
        self.status = ui::t!("filled_press_submit_send").into();
    }

    /// フォームを送る。POST は urlencoded、GET は ?query。
    /// 網の線引き: いま開いている起点(html_origin)へだけ
    pub(crate) fn fm_submit(&mut self, cx: &mut Context<Self>) {
        let Some(fm) = self.html_forms.first().cloned() else { return };
        let Some(origin) = self.html_origin.clone() else {
            self.status =
                ui::t!("cant_submit_local_html").into();
            return;
        };
        // An action is read from the address of the page, as a link is; without one the form
        // goes to the page itself
        let page = self.html_base.clone().unwrap_or_else(|| origin.clone());
        let url = if fm.action.is_empty() { page } else { resolve_url(&page, &fm.action) };
        if !crate::io::same_origin(&url, &origin) {
            self.status = ui::t!("target_differs_origin_not").into();
            return;
        }
        let q: String = fm
            .fields
            .iter()
            .map(|f| format!("{}={}", urlenc(&f.name), urlenc(&f.value)))
            .collect::<Vec<_>>()
            .join("&");
        let post = fm.method == "post";
        self.status = ui::t!("sending").into();
        let task = cx.background_executor().spawn(async move {
            if post {
                http_fetch(&url, Some(&q))
            } else {
                // The fields take the place of a query the action has, as in a browser
                http_fetch(&format!("{}?{q}", url.split(['?', '#']).next().unwrap_or("")), None)
            }
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok((bytes, final_url)) => this.adopt_fetched(&final_url, &bytes),
                    Err(e) => this.status = ui::tf!("cant_send", e).into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 平文(zip)の docx を読み込む。open と pw_commit の共通の続き
    /// 素の文字を開く(1行 = 1段落)。等幅の書体にして、字下げが読めるように
    pub(crate) fn open_text(&mut self, p: &std::path::Path, bytes: &[u8]) {
        self.native = false; // docx と同じ扱いに戻す(上の open_plain の註)
        // `open_file` hands over UTF-8 (src/textcode.rs)
        let text = String::from_utf8_lossy(bytes).into_owned();
        self.target = Target::Body;
        self.hf_edit = None;
        self.track = false;
        self.track_base = None;
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.recover_written = None;
        self.notes.clear();
        let mut doc = Document::plain(&text);
        // **コードは等幅で、折り返さずに読む。** 明朝の紙面で組むと
        // 字下げ(Python では構文)が読めず、長い行が紙の幅で折れる。
        // 書体は run に持たせる — 保存は素の文字なので、この書式は
        // 画面と PDF にだけ効き、ファイルには残らない
        for b in &mut doc.blocks {
            if let typeset::Block::Para(para) = b {
                for r in &mut para.runs {
                    r.font = Some(MONO.into());
                    r.size_pt = Some(10.0);
                }
            }
        }
        // 紙は横向き(A4 を寝かせる)。長い行が折り返しにくい。
        // 余白も詰める — コードは端まで使う
        self.pg = typeset::PageSetup {
            w_mm: 297.0, h_mm: 210.0,
            left_mm: 12.0, right_mm: 12.0, top_mm: 12.0, bottom_mm: 12.0,
            columns: 1, line_pitch_pt: 0.0, header_mm: 15.0, footer_mm: 17.5, char_grid: false, char_space_pt: 0.0, top_fixed: false, bottom_fixed: false, first_top_mm: None, first_bottom_mm: None, even_top_mm: None, even_bottom_mm: None, page_fmt: Default::default(), header_gap_mm: 0.0, footer_gap_mm: 0.0, gap_gives: [false; 2], borders: None, col_spec: typeset::ColumnSpec::NONE, line_num: typeset::LineNum::NONE };
        self.code = None;
        self.opened += 1;
        self.view_only = false;
        self.set_doc(doc);
        self.adopt_font();
        self.path = Some(p.to_path_buf());
        self.dirty = false;
        let line = text.lines().count();
        self.status = ui::tf!(
            "lines_opened_plain_text",
            p.file_name().unwrap_or_default().to_string_lossy(),
            line
        )
        .into();
    }

    /// **ネイティブ文書(.adoc)を開く。** 中身は意味だけで、見た目は
    /// テンプレートが持つ(DESIGN「本文とテンプレートを分ける」)。
    pub(crate) fn open_adoc(&mut self, p: &std::path::Path, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
        // The text is the document: edit it as it is, beside its pages
        // (src/code.rs)
        if self.code_open {
            self.notes.clear();
            self.enter_code(p, &text);
            // Saving gives the file back its own line ends and final newline
            if let Some(c) = self.code.as_mut() {
                c.crlf = bytes.windows(2).any(|w| w == b"\r\n");
                c.final_nl = bytes.is_empty() || bytes.ends_with(b"\n");
            }
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            self.status = ui::tf!("code_opened", name).into();
            return;
        }
        // **1つのファイルに文書が何枚も入っていることがあります**
        // (同時に送る請求書の原稿など。2026-08-19)。`= 題` で切れています
        let (mut docs_of, ledger) = match typeset::adoc::parse_many_full(&text) {
            Ok(d) => d,
            Err(e) => {
                // **読めない所は言う。** 黙って本文に化けさせない
                self.status = ui::tf!("cannot_read", p.display().to_string(), e).into();
                return;
            }
        };
        // Keep the text of each block, so that saving writes the blocks that were not
        // changed as they were (the file's own line ends and blank lines too)
        typeset::adoc::keep_sources(&mut docs_of, &String::from_utf8_lossy(bytes));
        let mut doc = docs_of.first().cloned().unwrap_or_default();
        let n_sheets = docs_of.len();
        self.target = Target::Body;
        self.hf_edit = None;
        self.track = false;
        self.track_base = None;
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.recover_written = None;
        // **うちが扱わない AsciiDoc の書き方は、帳簿に出します。**
        // 字は本文として残りますが意味は落ちています。黙って化けさせると、
        // 書いた人は出来上がりを見るまで気づけません(2026-08-18)
        self.notes = ledger.iter().map(|n| SharedString::from(n.clone())).collect();
        self.native = true;
        let (tmpl, tmpl_path, notes) = self.load_template(doc.format_name(), p);
        self.tmpl = tmpl;
        self.tmpl_path = tmpl_path;
        // 用紙はテンプレートが持つ(本文は持たない)
        self.pg = self.tmpl.page.unwrap_or_default();
        self.load_text_pictures(&mut doc, p);
        // The rows of the `table::` tables come from their Parquet files; what could not be
        // read goes to the notes, as a picture that could not be loaded does
        let mut table_notes = crate::exttable::fill(std::slice::from_mut(&mut doc), p);
        if n_sheets > 1 {
            table_notes.extend(crate::exttable::fill(&mut docs_of[1..], p));
            // (their rows count as they were read, as those of the first document do below)
            docs_of[1..].iter_mut().for_each(typeset::adoc::seal);
        }
        self.notes.extend(table_notes.into_iter().map(SharedString::from));
        self.set_doc(doc);
        // 2枚目からは控えへ。0 番は置き場(いま `doc` にあります)
        if n_sheets > 1 {
            docs_of[0] = typeset::Document::default();
            self.docs = std::mem::take(&mut docs_of);
        } else {
            self.docs.clear();
        }
        self.doc_at = 0;
        self.code = None;
        self.opened += 1;
        self.web_job_stamp();
        self.view_only = false;
        self.adopt_font();
        self.path = Some(p.to_path_buf());
        // **数式は開いたときに組みます。** 本文が持っているのは LaTeX の原文
        // だけなので、組まないと紙面には何も出ません(2026-08-18 に実機で
        // 見つけました — 白紙の段落になっていました)
        let cannot_typeset = self.render_formulas();
        // The pictures and formulas were filled in after reading: the blocks as they are now
        // count as unchanged
        typeset::adoc::seal(&mut self.doc);
        self.dirty = false;
        self.status = ui::tf!(
            "text_adoc_formatting_comes",
            p.file_name().unwrap_or_default().to_string_lossy(),
            notes
        )
        .into();
        if n_sheets > 1 {
            self.status =
                ui::tf!("documents", self.status.clone(), n_sheets.to_string()).into();
        }
        if cannot_typeset > 0 {
            self.status =
                ui::tf!("equations_not_typeset", self.status.clone(), cannot_typeset).into();
        }
        if !ledger.is_empty() {
            self.status = ui::tf!("uses_markup_not_handle",
                                  self.status.clone(), ledger.join("・")).into();
        }
        // **様式の食い違いは開いたときに言います。** 印刷してから気づくのでは
        // 遅いので、セルを組んだその場で出します
        if let Some(says) = self.form_status() {
            self.status = ui::tf!("form", self.status.clone(), says).into();
        }
        // **書き出し先ごとのテンプレートが壊れていれば、開いたときに言います**
        // (2026-09-02)。前は黙って `テンプレート.toml` に落ちていたので、
        // 置いた人には「効かない」としか分かりませんでした
        for purpose_of in ["印刷", "web"] {
            if let Some(e) = self.purpose_template_error(purpose_of) {
                self.notes.push(SharedString::from(e.clone()));
                self.status = format!("{}。{e}", self.status).into();
            }
        }
    }

    /// Loads the pictures a text file names, from where the setting `image_from` allows. What
    /// could not be loaded is added to the notes the status bar lists.
    ///
    /// With the setting "web" the pictures named by `http://` or `https://` addresses are left
    /// waiting and a job is noted in `web_job`; [`Writer::web_start`] fetches them in the
    /// background after the document is on the screen, so opening never waits for the network.
    fn load_text_pictures(&mut self, doc: &mut typeset::Document, p: &std::path::Path) {
        // Another window may have changed the setting since this one read it
        if !cfg!(test) {
            self.image_from = ui::image_from();
        }
        self.web_job = None;
        let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        let refused = std::cell::Cell::new(0usize);
        let svg = |b: &[u8]| ui::svg_to_png_counting(b, 3.0).map(|(png, n)| {
            refused.set(refused.get() + n);
            png
        });
        for n in typeset::adoc::load_images(doc, &dir, self.pg.measure_mm(), Some(&svg), self.image_from) {
            self.notes.push(SharedString::from(n));
        }
        if refused.get() > 0 {
            self.notes.push(ui::t!("svg_external_refused").into());
        }
        if self.image_from == typeset::adoc::ImageFrom::Web {
            let urls = typeset::adoc::pending_web_urls(doc);
            if !urls.is_empty() {
                // The number of the file is not known yet: the caller puts it in place
                // (`web_job_stamp`) when it counts the file as opened
                self.web_job = Some((0, urls));
            }
        }
    }

    /// Ties the job noted by `load_text_pictures` to the file that was just put in place
    fn web_job_stamp(&mut self) {
        if let Some(j) = self.web_job.as_mut() {
            j.0 = self.opened;
        }
    }

    /// **Fetches the web pictures of the document just opened, in the background.** Called from
    /// the drawing of the window, once the document is shown. The window is not blocked: the
    /// fetch runs on another thread (src/webget, at most 60 seconds for all pictures) and
    /// [`Writer::web_fill`] puts the answers in when it is done.
    pub(crate) fn web_start(&mut self, cx: &mut Context<Self>) {
        let Some((ticket, urls)) = self.web_job.take() else { return };
        // Another file was opened since: the job belongs to a document that is gone
        if ticket != self.opened {
            return;
        }
        let task = cx.background_executor().spawn(async move { webget::fetch_all(&urls, webget::TOTAL_TIMEOUT) });
        cx.spawn(async move |this, cx| {
            let got = task.await;
            let _ = this.update(cx, |this, cx| {
                this.web_fill(ticket, &got);
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts fetched pictures into the document of the file `ticket` (the value of `opened` when
    /// it was put in place). Nothing happens when another file has been opened since. Only
    /// pictures that are still waiting and still have the same address are filled, so what the
    /// user changed meanwhile is kept. The steps to undo are filled too, so that undoing does not
    /// bring back an empty picture. Failures become notes; the window is laid out again.
    pub(crate) fn web_fill(&mut self, ticket: u64, got: &std::collections::HashMap<String, Result<Vec<u8>, String>>) {
        if ticket != self.opened || self.doc_at != 0 {
            return;
        }
        let refused = std::cell::Cell::new(0usize);
        let svg = |b: &[u8]| ui::svg_to_png_counting(b, 3.0).map(|(png, n)| {
            refused.set(refused.get() + n);
            png
        });
        let measure = self.pg.measure_mm();
        // The text being edited goes into the document first, so the fill and the next layout
        // work on the same paragraphs
        self.flush_target();
        let notes = typeset::adoc::fill_web_images(&mut self.doc, got, measure, Some(&svg));
        for s in self.undo_stack.iter_mut().chain(self.redo_stack.iter_mut()) {
            typeset::adoc::fill_web_images(&mut s.doc, got, measure, Some(&svg));
        }
        for n in notes {
            self.notes.push(SharedString::from(n));
        }
        if refused.get() > 0 {
            self.notes.push(ui::t!("svg_external_refused").into());
        }
        self.lay();
    }

    /// Open a Markdown file (`.md`) as a document. The look is the format the front matter names
    /// (`書式: 通知文`), or the `標準` of the folder, as for an `.adoc`: Markdown has none of its
    /// own. Saving writes Markdown again (`save_md`).
    pub(crate) fn open_md(&mut self, p: &std::path::Path, bytes: &[u8]) {
        // The line ends stay as they are: the source is kept to be written back as it was
        let text = String::from_utf8_lossy(bytes);
        let mut doc = typeset::md::read(&text);
        self.target = Target::Body;
        self.hf_edit = None;
        self.track = false;
        self.track_base = None;
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.recover_written = None;
        self.notes.clear();
        self.native = true;
        // The front matter names the format (`書式: 通知文`); without a name the folder's `標準`
        let (tmpl, tmpl_path, _) = self.load_template(doc.format_name(), p);
        self.tmpl = tmpl;
        self.tmpl_path = tmpl_path;
        self.pg = self.tmpl.page.unwrap_or_default();
        self.load_text_pictures(&mut doc, p);
        // The pictures were filled in from their files: the blocks as they are now count as unchanged
        typeset::md::seal(&mut doc);
        // A picture whose SVG file holds the definition of a shape becomes that shape again
        let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        typeset::md_shape::adopt(&mut doc, &|rel| Self::read_shape_svg(&dir, rel));
        self.set_doc(doc);
        self.docs.clear();
        self.doc_at = 0;
        self.code = None;
        self.opened += 1;
        self.web_job_stamp();
        self.view_only = false;
        self.adopt_font();
        self.path = Some(p.to_path_buf());
        self.status = SharedString::default();
        self.acquire_lock(p);
        if let Some(who) = self.locked_by.clone() {
            self.status = ui::tf!("open_overwrite_save_blocked", p.file_name().unwrap_or_default().to_string_lossy(), who).into();
        }
        Self::note_recent(p);
        self.dirty = false;
    }

    /// Open an HTML page (`.html`, `.htm`, UTF-8) as a document that is edited and saved as HTML:
    /// the text of the page is kept, so what is not changed is written as it was
    /// (`typeset::html_doc`). A page in another text code is not opened here (false).
    pub(crate) fn open_html_doc(&mut self, p: &std::path::Path, bytes: &[u8]) -> bool {
        let Ok(text) = std::str::from_utf8(bytes) else { return false };
        let mut doc = typeset::html_doc::read(text);
        // The form fields and the links of the page stay on their panels
        let (_, _, forms, links) = typeset::html::parse_full(text);
        self.html_forms = forms;
        self.html_links = links;
        self.fm_field = None;
        self.fm_open = !self.html_forms.is_empty();
        self.lk_open = false;
        self.target = Target::Body;
        self.hf_edit = None;
        self.track = false;
        self.track_base = None;
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.recover_written = None;
        self.notes.clear();
        self.native = true;
        let (tmpl, tmpl_path, _) = self.load_template(None, p);
        self.tmpl = tmpl;
        self.tmpl_path = tmpl_path;
        self.pg = self.tmpl.page.unwrap_or_default();
        self.load_text_pictures(&mut doc, p);
        // The pictures were filled in from their files: the blocks as they are now count as unchanged
        typeset::html_doc::seal(&mut doc);
        self.set_doc(doc);
        self.docs.clear();
        self.doc_at = 0;
        self.code = None;
        self.opened += 1;
        self.web_job_stamp();
        self.view_only = false;
        self.adopt_font();
        self.path = Some(p.to_path_buf());
        self.status = SharedString::default();
        self.acquire_lock(p);
        if let Some(who) = self.locked_by.clone() {
            self.status = ui::tf!("open_overwrite_save_blocked", p.file_name().unwrap_or_default().to_string_lossy(), who).into();
        }
        Self::note_recent(p);
        self.dirty = false;
        true
    }

    /// Save an HTML page that was opened as a document (`open_html_doc`): the text of the page
    /// goes back as it was where nothing changed. What HTML cannot hold goes to the notes.
    pub(crate) fn save_html_doc(&mut self, p: PathBuf) {
        self.flush_target();
        let dir = p.parent().unwrap_or(std::path::Path::new("."));
        match self.ink_to_images(dir) {
            Ok(n) => self.ink_svg_count = n,
            Err(e) => {
                self.status = ui::tf!("cant_save", e).into();
                return;
            }
        }
        for (rel, bytes) in typeset::adoc::assign_image_paths(&mut self.doc) {
            let to = dir.join(&rel);
            let r = to
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|_| std::fs::write(&to, bytes.as_slice()));
            if let Err(e) = r {
                self.status = ui::tf!("cant_save", e.to_string()).into();
                return;
            }
        }
        let (text, lost) = typeset::html_doc::write(&self.doc);
        if p.exists() {
            self.keep_version(&p);
        }
        let saved = typeset::atomic::save(&p, |mut f| {
            use std::io::Write as _;
            f.write_all(text.as_bytes()).map_err(|e| e.to_string())
        });
        match saved {
            Ok(_) => {
                for n in &lost {
                    let n = SharedString::from(n.clone());
                    if !self.notes.contains(&n) {
                        self.notes.push(n);
                    }
                }
                let caveat = if lost.is_empty() { "" } else { ui::t!("html_not_written_listed") };
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.status = ui::tf!("saved", name, "", caveat).into();
                self.acquire_lock(&p);
                self.path = Some(p.clone());
                self.dirty = false;
                self.drop_recover();
                Self::note_recent(&p);
            }
            Err(e) => self.status = ui::tf!("cant_save", e).into(),
        }
    }

    /// The text of the SVG file at `rel` (relative to the folder of the Markdown file), when it may
    /// be read as the file of a shape: a path inside the folder, a file of reasonable size
    pub(crate) fn read_shape_svg(dir: &std::path::Path, rel: &str) -> Option<String> {
        let p = std::path::Path::new(rel);
        if rel.contains("://") || !p.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return None;
        }
        let at = dir.join(p);
        if std::fs::metadata(&at).ok()?.len() > typeset::md_shape::MAX_SVG_BYTES {
            return None;
        }
        std::fs::read_to_string(at).ok()
    }

    /// Before a Markdown file is written: every shape of the document gets a picture line and an
    /// SVG file next to the file (`images/<name>.svg`). A file that already holds the shape as it
    /// is now is not written again. Returns the error of a file that could not be written.
    fn md_shapes_to_files(&mut self, dir: &std::path::Path, stem: &str) -> Result<(), String> {
        if self.doc.shapes.is_empty() && !self.doc.hidden_sections.iter().any(|h| h.is_md_shape()) {
            return Ok(());
        }
        let para_blocks: Vec<usize> = self
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
            .map(|(i, _)| i)
            .collect();
        // Where a new line stands: after the paragraph the top of the shape is beside
        let at: Vec<usize> = self
            .doc
            .shapes
            .iter()
            .map(|sp| {
                let oy = self.page_top(sp.page);
                para_blocks.get(self.para_at_y(sp.y_mm + oy)).map_or(usize::MAX, |b| b + 1)
            })
            .collect();
        let files = typeset::md_shape::sync(&mut self.doc, stem, &|u| dir.join(u).exists(), &|i| at.get(i).copied().unwrap_or(usize::MAX));
        for f in files {
            let to = dir.join(&f.url);
            let same = std::fs::read_to_string(&to).ok().is_some_and(|old| typeset::md_shape::holds(&old, &self.doc.shapes[f.shape]));
            if same {
                continue;
            }
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::write(&to, f.svg.as_bytes()).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// 本文の中の数式(LaTeX の原文だけを持つ画像)を組みます。返りは組めなかった数。
    ///
    /// 組むのはエンジン(typst)です。**画面に出すためだけ**なので、
    /// 文書が汚れた印は立てません — 保存で本文に入るのは原文の側です。
    pub(crate) fn render_formulas(&mut self) -> usize {
        let size = self.doc.size_pt.unwrap_or(typeset::DEFAULT_PT);
        let mut cannot_typeset = 0usize;
        let mut laid_out = false;
        let font = self.doc.font.clone();
        for p in self.doc.paragraphs_mut() {
            for im in p.images_new.iter_mut().chain(p.images.iter_mut()) {
                let Some(tex) = im.tex.clone() else { continue };
                if !im.bytes.is_empty() {
                    continue;
                }
                match crate::py::set_formula_from(&tex, size, font.as_deref()) {
                    Ok((bytes, w_mm, h_mm)) => {
                        im.bytes = std::sync::Arc::new(bytes);
                        im.w_mm = w_mm;
                        im.h_mm = h_mm;
                        laid_out = true;
                    }
                    Err(_) => cannot_typeset += 1,
                }
            }
        }
        if laid_out {
            self.relayout_keep();
        }
        cannot_typeset
    }

    /// The file that holds the standard format of a folder, as the messages write it
    /// (`書式/標準.toml`). A document without `:書式:` uses it.
    pub(crate) const FOLDER_FORMAT: &'static str = "書式/標準.toml";

    /// **What lies under the format of the folder**, and its name.
    ///
    /// The standard of this machine (`~/.config/aiseed-office/書式/標準.toml`) if there is one,
    /// else the built-in default. The name is returned too: saying "the built-in default" in
    /// the status line while a standard the person chose is in effect would be a lie.
    fn std_template() -> (typeset::theme::Theme, String) {
        if typeset::theme::find_standard(&ui::settings::dir()).is_some() {
            (Self::user_theme(), ui::t!("computers_defaults").to_string())
        } else {
            (typeset::theme::default_theme(), ui::t!("built_default").to_string())
        }
    }

    /// The file of the format `name` (the standard of the folder without a name) that a document
    /// at `doc_path` sees: its own folder first, then (for an untitled document made from a
    /// template) the folder of the template, then the shared folder.
    pub(crate) fn find_format(&self, name: Option<&str>, doc_path: &std::path::Path) -> Option<PathBuf> {
        let dirs = self.format_dirs(doc_path);
        typeset::theme::find_format(&dirs_ref(&dirs), name, None, &ui::settings::dir())
    }

    /// The folders a document looks for its format in: its own folder, and (for an untitled
    /// document made from a template) the folder of the template (`書式/` of it)
    fn format_dirs(&self, doc_path: &std::path::Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = doc_path.parent().map(|d| d.to_path_buf()).into_iter().collect();
        let beside = self.shown_src.as_deref().filter(|_| self.path.is_none()).and_then(|p| p.parent());
        v.extend(beside.map(|d| d.to_path_buf()));
        v
    }

    /// Finds and reads the format of a document. Returns (the format, where it was read from,
    /// what to say). With no place, no format of a folder is in use.
    ///
    /// **A document sees only the formats of its own folder** (DESIGN, "テンプレートと書式を
    /// 分ける", 2026-12-14). The order of the search:
    ///
    /// 1. The head of the text says `:書式: 名前`: `書式/名前.toml` of the folder (the old
    ///    `名前.toml` beside the document too), then the shared folder
    ///    `~/.config/aiseed-office/書式/` (the old `templates/` too). What is found in the shared
    ///    folder is read from there; a copy is put into the folder when the document is saved
    ///    (`adopt_folder_template`).
    /// 2. No name: `書式/標準.toml` of the folder (the old `テンプレート.toml` too).
    /// 3. Nothing: the standard of this machine, then the built-in default.
    ///
    /// 1 comes before 2 because what is written is stronger than the rule. The standard of this
    /// machine is laid under what is found (2026-08-26): what the format does not say is filled
    /// in by the format the person always uses.
    pub(crate) fn load_template(
        &self,
        name: Option<&str>,
        doc_path: &std::path::Path,
    ) -> (typeset::theme::Theme, Option<PathBuf>, String) {
        let dir = doc_path.parent();
        let dirs = self.format_dirs(doc_path);
        match typeset::theme::lookup(&dirs_ref(&dirs), name, None, &ui::settings::dir()) {
            typeset::theme::Lookup::Found { theme, at } => {
                return (*theme, Some(at.clone()), at.display().to_string());
            }
            // **A broken format does not fall back to the default silently**: without
            // saying what is wrong there is no clue for fixing it
            typeset::theme::Lookup::Broken { at, error } => {
                let (th, std_name) = Self::std_template();
                return (
                    th,
                    None,
                    ui::tf!("not_read_used", at.display().to_string(), std_name, error).to_string(),
                );
            }
            typeset::theme::Lookup::Missing => {}
        }
        let (th, std_name) = Self::std_template();
        match name {
            Some(n) => (th, None, ui::tf!("template_not_found_used", n, std_name).to_string()),
            None => {
                // **Say it when there is a file that looks like a format under another name.**
                // Opening with the default silently leaves the person who put it there
                // knowing only that it does not work
                if let Some(other_of) = dir.and_then(other_pattern) {
                    return (
                        th,
                        None,
                        ui::tf!("use_folder_rename_write", std_name, other_of, Self::FOLDER_FORMAT)
                            .to_string(),
                    );
                }
                (th, None, std_name)
            }
        }
    }

    /// **書き出し先ごとのテンプレート。** 無ければいま着ている物。
    ///
    /// 発注者 2026-08-18「表示用、印刷用、Web用、アプリ用と複数のテンプレートを
    /// 持つのも悪くないのでは」。**混ぜないので複雑になりません** — 一度に効くのは
    /// 1枚のままで、どの1枚かが書き出し先で決まるだけです。
    ///
    /// 名前は `テンプレート-<用途>.toml`(フォルダの決まりと同じ形)。
    /// 用途は `web` と `印刷` の2つで、画面と保存は `テンプレート.toml` です。
    /// 返りは(テンプレート, 使った場所。None は今のまま)。
    /// **利用者の標準テンプレート**(2026-08-26 発注者
    /// 「ユーザーとしての標準設定は、HOME/~.config/ ディレクトリにおく」)。
    /// **いま効いている字の大きさの下敷き。**
    ///
    /// 文書が自分で言っていればそれ、言っていなければテンプレートの
    /// 大きさです。テンプレートの大きさは言語で変わるので(`[文書.ko]`)、
    /// ここを通さないと画面に 10.5pt と出たまま、紙は 10pt で組まれます。
    pub(crate) fn base_pt(&self) -> f32 {
        self.doc.size_pt.or(self.tmpl.size_pt).unwrap_or(crate::SIZE_PT)
    }

    /// カーソルの位置の字の大きさ(リボンの欄に出す物)。
    /// The font name the ribbon shows: the face the document asks for at the caret (the name the
    /// file has, also when this machine draws it in a stand-in), else the face the layout measures
    /// with
    pub(crate) fn font_now(&self) -> String {
        let named = |f: String| Some(typeset::font::plain_name(&f).to_string()).filter(|f| !f.is_empty());
        let sel = self.ed.selection();
        // The faces the selected runs ask for; when they differ the box is empty
        // The face is the run's own, else the style's or the document's. Which of the two faces
        // (Western or East Asian) of a style applies depends on the character, as in Word: for
        // the caret the one before it, or the one after it at the start of a paragraph
        let text = self.ed.text();
        let at = sel.start.min(text.len());
        let caret_char = text.get(..at).and_then(|t| t.chars().next_back()).filter(|c| *c != '\n')
            .or_else(|| text.get(at..).and_then(|t| t.chars().next()));
        let style_face = |style: Option<&str>, c: Option<char>| -> String {
            let face = if c.is_some_and(|c| !typeset::font::east_asian_slot(c, false)) {
                self.doc.style_font_latin(style).or_else(|| self.doc.font_latin.clone())
            } else {
                self.doc.style_font(style).or_else(|| self.doc.font.clone())
            };
            face.and_then(named).unwrap_or_else(|| self.font_name.to_string())
        };
        let mut faces: Vec<String> = Vec::new();
        self.fmt_visit_p(&mut |r, style, caret| {
            let f = match r.font.clone().and_then(named) {
                Some(f) => f,
                None => style_face(style, if caret { caret_char } else { r.text.chars().next() }),
            };
            if !faces.contains(&f) {
                faces.push(f);
            }
        });
        match faces.len() {
            0 => style_face(self.doc.para_at(sel).and_then(|p| p.style_id.as_deref()), caret_char),
            1 => faces.remove(0),
            _ => String::new(),
        }
    }

    /// The size the ribbon shows: the size the selected runs state (or the run at the caret),
    /// else the size of the paragraph's style (through the styles it is based on), else the
    /// document's default. `None` when the selected text has more than one size
    pub(crate) fn size_now_opt(&self) -> Option<f32> {
        let mut sizes: Vec<i64> = Vec::new();
        self.fmt_visit_p(&mut |r, style, _| {
            let from_style = match style {
                Some(id) => self.doc.style_pt(Some(id)).or_else(|| self.doc.style_chain(id).and_then(|(l, _)| l.size_pt)),
                None => self.doc.style_pt(None),
            };
            let v = (r.size_pt.or(from_style).unwrap_or_else(|| self.base_pt()) * 100.0).round() as i64;
            if !sizes.contains(&v) {
                sizes.push(v);
            }
        });
        if sizes.len() == 1 { Some(sizes[0] as f32 / 100.0) } else { None }
    }

    /// [`Self::size_now_opt`], and the size of the first run when the sizes differ
    pub(crate) fn size_now(&self) -> f32 {
        self.size_now_opt().unwrap_or_else(|| self.doc.size_at_with(self.ed.selection(), self.base_pt()))
    }

    pub(crate) fn user_theme() -> typeset::theme::Theme {
        typeset::theme::user_theme(&ui::settings::dir())
    }

    /// **Sets the standard font of this machine.**
    ///
    /// It is written to `~/.config/aiseed-office/書式/標準.toml`. It takes effect when the folder's
    /// format and the document say nothing about the font.
    ///
    /// The section written is **`[文書.<the current language>]`**, not `[文書]`: a font chosen
    /// on a Japanese screen must not be forced on an English screen, where Latin text would
    /// come out in a Japanese font (2026-08-26). Only the one line is changed in a file that
    /// exists, so the other settings and the notes a person wrote are kept. A machine standard
    /// that is still in the old place (`~/.config/aiseed-office/テンプレート.toml`) is read and
    /// moved to the new place by this write.
    pub(crate) fn set_user_font(&mut self, font_of: &str) {
        let store_dir = ui::settings::dir();
        let at = typeset::theme::standard_file(&store_dir);
        let from = typeset::theme::find_standard(&store_dir)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        let section = format!("文書.{}", ui::language());
        let fresh = typeset::theme::put(&from, &section, "書体", &format!("\"{font_of}\""));
        if let Err(e) = std::fs::create_dir_all(store_dir.join(typeset::theme::FORMAT_DIR))
            .and_then(|_| std::fs::write(&at, fresh))
        {
            self.status = ui::tf!("cant_write", e).into();
            return;
        }
        // **その場で効かせます。** 開き直さないと変わらないのでは、
        // 選んだ結果が見えません。
        //
        // A document not saved yet has no path, so it is looked for as if it were in the
        // folder that is open (`load_template` only looks at the parent folder, so the name
        // does not matter).
        let path = self
            .path
            .clone()
            .or_else(|| self.folder().map(|d| d.join("まだ保存していない.adoc")));
        if let Some(path) = path {
            let (th, tp, _) = self.load_template(self.doc.format_name(), &path);
            self.tmpl = th;
            self.tmpl_path = tp;
        } else {
            self.tmpl = Self::user_theme();
        }
        self.adopt_font();
        self.relayout();
        self.status = ui::tf!(
            "set_default_font_computer",
            ui::language(),
            font_of,
            at.display()
        )
        .into();
    }

    pub(crate) fn template_for(&self, purpose_of: &str) -> (typeset::theme::Theme, Option<String>) {
        let now = || (self.tmpl.clone(), None);
        if !self.native {
            // 互換の文書(docx)には型紙がない。既定で出す
            return (Self::user_theme(), None);
        }
        // **保存する前でも綴りの書式が効きます**(2026-08-26)。前は
        // 保存先の親からしか探さなかったので、書いている間はずっと
        // 別の見た目で、保存した瞬間に変わっていました
        let Some(dir) = self
            .path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .or_else(|| self.folder())
        else {
            return now();
        };
        // The purpose variant of the format the document names (`書式/名前-印刷.toml`; for a
        // document without a name `書式/標準-印刷.toml`, or the old `テンプレート-印刷.toml`),
        // in the folder, then in the shared folder. The standard of this machine is laid under
        // it, not the format itself
        match typeset::theme::lookup(&[dir.as_path()], self.doc.format_name(), Some(purpose_of), &ui::settings::dir()) {
            typeset::theme::Lookup::Found { theme, at } => (*theme, Some(at.display().to_string())),
            // **A broken one does not fall back silently.** The caller says which was used
            _ => now(),
        }
    }

    /// **紙の折り方で組んだ紙面。** 印刷用のテンプレートがあるときだけ返します
    /// (無ければ画面の紙面がそのまま紙の紙面です)。
    ///
    /// 発注者 2026-08-18「『画面と紙は同じ紙面』という約束はやめにしたら」。
    /// 約束は外しましたが、**数える所(ページ番号・目次)は紙で数えます** —
    /// 目次が「3ページ」と言うのに紙の3ページに無い、が起きないためです。
    ///
    /// 返りは(紙面, 用紙, 使ったファイル)。
    pub(crate) fn print_layout(&self) -> Option<(Page, typeset::PageSetup, String)> {
        // The purpose is part of the file name (`標準-印刷.toml`). It is a value of the
        // document's format, so it stays Japanese
        let (th, used) = self.template_for("印刷");
        let used = used?;
        let pg = th.page.unwrap_or(self.pg);
        let snapshot = Look {
            pg,
            vertical: self.doc.vertical,
            group: th.setting,
            view_w_px: self.view_w_px,
            sections: false,
        };
        // 画面と同じ共通ルーチン(合成 → 書体の解決 → 組み)
        let mut composed = paper::compose_doc(&self.doc, Some(&th));
        let run_fonts = paper::resolve_run_fonts(&mut composed);
        Some((snapshot.lay_once(&composed, &run_fonts).ok()?.sheet, pg, used))
    }

    /// Called after a save: puts the format of the document into the folder saved to, and
    /// wears what the folder has. Returns the file worn when the look is now the folder's.
    ///
    /// A document that names a format (`:書式: 名前`) and whose folder has none gets a copy in
    /// the folder's `書式/`: from the shared folder `~/.config/aiseed-office/書式/`, or from the
    /// folder it was in (Save As into another folder). The copy is written complete, and later
    /// changes of the shared file do not change it. Without a name, the folder's `書式/標準.toml`
    /// is worn if there is one, because the format of a folder works on the documents of that
    /// folder.
    fn adopt_folder_template(&mut self, doc_path: &std::path::Path) -> Option<String> {
        let dir = doc_path.parent()?;
        let name = self.doc.format_name().map(str::to_string);
        let mut copied = None;
        if let Some(n) = &name {
            // The folder the worn format came from (a file in `書式/` belongs to the folder
            // above it)
            let from = self.tmpl_path.as_deref().and_then(|p| p.parent()).map(|d| {
                if d.file_name().is_some_and(|f| f == typeset::theme::FORMAT_DIR) {
                    d.parent().unwrap_or(d)
                } else {
                    d
                }
            });
            match typeset::theme::put_copy(dir, n, &ui::settings::dir(), from) {
                Ok(made) => copied = made.into_iter().next(),
                Err(e) => {
                    self.notes.push(SharedString::from(ui::tf!("cant_write_template", e).to_string()));
                }
            }
        }
        let at = typeset::theme::find_in_folder(dir, name.as_deref(), None)?;
        if self.tmpl_path.as_deref() == Some(at.as_path()) {
            return None; // already worn
        }
        let th = typeset::theme::read_theme(&at)?;
        self.tmpl = typeset::theme::merge(th.for_current_language(), Self::user_theme());
        self.tmpl_path = Some(at.clone());
        self.pg = self.tmpl.page.unwrap_or(self.pg);
        self.relayout_keep();
        Some(copied.unwrap_or(at).display().to_string())
    }

    /// 開いているファイルの枚数。
    pub(crate) fn file_count(&self) -> usize {
        self.files.len().max(1)
    }

    /// 何枚目かのファイルの名前(上のタブに出します)。
    pub(crate) fn file_name(&self, i: usize) -> String {
        let path = if i == self.file_at {
            self.path.clone()
        } else {
            self.files.get(i).and_then(|f| f.path.clone())
        };
        match path {
            Some(p) => {
                let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                ui::folder::display_name(&n, ui::folder::kind_of(&n))
            }
            None => ui::t!("unnamed").to_string(),
        }
    }

    /// 何枚目かのファイルに書きかけがあるか(タブに印を出します)。
    pub(crate) fn file_dirty(&self, i: usize) -> bool {
        if i == self.file_at { self.dirty } else { self.files.get(i).is_some_and(|f| f.dirty) }
    }

    /// いま見ているファイルの持ち物を取り出す(入れ替えのため)。
    pub(crate) fn take_open(&mut self) -> OpenFile {
        // A copy shown by Final or Original is not the document to keep
        self.review_leave_view();
        self.review_reset();
        OpenFile {
            doc: std::mem::take(&mut self.doc),
            docs: std::mem::take(&mut self.docs),
            doc_at: self.doc_at,
            ed: std::mem::replace(&mut self.ed, Editor::new("")),
            path: self.path.take(),
            seen: self.seen.take(),
            dirty: self.dirty,
            undo_stack: std::mem::take(&mut self.undo_stack),
            redo_stack: std::mem::take(&mut self.redo_stack),
            scroll_mm: self.scroll_mm,
            native: self.native,
            odt_source: self.odt_source,
            tmpl: std::mem::replace(&mut self.tmpl, typeset::theme::default_theme()),
            tmpl_path: self.tmpl_path.take(),
            notes: std::mem::take(&mut self.notes),
            code: self.code.take(),
            pg: self.pg,
            view_only: std::mem::take(&mut self.view_only),
        }
    }

    /// 取り出した持ち物を据える。
    pub(crate) fn put_open(&mut self, f: OpenFile) {
        self.doc = f.doc;
        self.docs = f.docs;
        self.doc_at = f.doc_at;
        self.ed = f.ed;
        self.path = f.path;
        self.seen = f.seen;
        self.dirty = f.dirty;
        self.undo_stack = f.undo_stack;
        self.redo_stack = f.redo_stack;
        self.scroll_mm = f.scroll_mm;
        self.native = f.native;
        self.odt_source = f.odt_source;
        self.tmpl = f.tmpl;
        self.tmpl_path = f.tmpl_path;
        self.notes = f.notes;
        self.code = f.code;
        self.pg = f.pg;
        self.view_only = f.view_only;
    }

    /// 見るファイルを替える。
    pub(crate) fn show_file(&mut self, i: usize) {
        if i == self.file_at || i >= self.files.len() {
            return;
        }
        self.flush_target();
        self.target = Target::Body;
        self.hf_edit = None;
        let now = self.take_open();
        self.files[self.file_at] = now;
        self.file_at = i;
        let next = std::mem::take(&mut self.files[i]);
        self.put_open(next);
        self.adopt_font();
        self.lay();
        self.status = ui::tf!(
            "now_showing",
            self.path.as_ref().map(|p| p.file_name().unwrap_or_default().to_string_lossy().to_string())
                .unwrap_or_default()
        )
        .into();
    }

    /// **新しいタブでファイルを開く**(2026-08-19)。
    ///
    /// 既に開いているファイルなら、そのタブへ行くだけです — 同じファイルを
    /// 二重に開くと、どちらを保存したのか分からなくなります。
    pub(crate) fn open_in_tab(&mut self, p: PathBuf) {
        // もう開いているか
        if self.path.as_deref() == Some(p.as_path()) {
            return;
        }
        if let Some(i) = self.files.iter().position(|f| f.path.as_deref() == Some(p.as_path())) {
            self.show_file(i);
            return;
        }
        // 1枚目のときは、いまの場所を並びに登録してから足す
        if self.files.is_empty() {
            let now = self.take_open();
            self.files.push(now);
            self.file_at = 0;
        } else {
            let now = self.take_open();
            self.files[self.file_at] = now;
        }
        self.files.push(OpenFile::default());
        self.file_at = self.files.len() - 1;
        let fresh = std::mem::take(&mut self.files[self.file_at]);
        self.put_open(fresh);
        self.open(p);
    }

    /// タブを閉じる。**書きかけがあるときは閉じません**(黙って捨てない)。
    pub(crate) fn close_file(&mut self, i: usize) -> bool {
        if self.files.len() <= 1 || i >= self.files.len() {
            return false;
        }
        let draft = self.file_dirty(i);
        if draft {
            self.status = ui::t!("there_unsaved_changes_save_first").into();
            return false;
        }
        if i == self.file_at {
            // いま見ている物を閉じる — 隣へ移ってから外す
            let goes_to = if i + 1 < self.files.len() { i + 1 } else { i - 1 };
            self.show_file(goes_to);
        }
        self.files.remove(i);
        if self.file_at > i {
            self.file_at -= 1;
        }
        true
    }

    /// このファイルに入っている文書の枚数。
    pub(crate) fn doc_count(&self) -> usize {
        self.docs.len().max(1)
    }

    /// 何枚目かの文書の名前(下のタブに出します)。
    pub(crate) fn doc_name(&self, i: usize) -> String {
        let title = if i == self.doc_at {
            self.doc.props.title.clone()
        } else {
            self.docs.get(i).map(|d| d.props.title.clone()).unwrap_or_default()
        };
        if title.trim().is_empty() {
            ui::tf!("document_2", (i + 1).to_string()).to_string()
        } else {
            title
        }
    }

    /// 見る文書を替える。
    ///
    /// いま見ている物を控えへ戻し、行き先を取り出します。
    /// **編集中の字は先に本文へ戻します** — 戻さないと打ちかけが消えます。
    pub(crate) fn show_doc(&mut self, i: usize) {
        if i == self.doc_at || i >= self.docs.len() {
            return;
        }
        self.review_leave_view();
        self.flush_target();
        // いま見ている物を置き場へ戻し、行き先と入れ替える
        std::mem::swap(&mut self.doc, &mut self.docs[self.doc_at]);
        self.doc_at = i;
        std::mem::swap(&mut self.doc, &mut self.docs[i]);
        // The cell of the caret is one of the document left
        self.target = Target::Body;
        self.ed = Editor::new(&self.doc.body_text());
        self.lay();
    }

    /// 保存するときの並び(いま見ている物を戻した形)。
    pub(crate) fn docs_for_save(&self) -> Vec<Document> {
        if self.docs.len() <= 1 {
            return vec![self.doc.clone()];
        }
        let mut v = self.docs.clone();
        v[self.doc_at] = self.doc.clone();
        v
    }

    /// **いま開いているフォルダ。** 右パネルのファイル一覧が並べる場所です。
    ///
    /// 開いているファイルの親を使います。まだ何も開いていなければ、
    /// 前に使ったフォルダ(`settings.toml` の `folder`)です。
    /// 一覧に出すフォルダ。
    ///
    /// **人が選んだ物がいちばん強い**(2026-08-26)。前は開いている
    /// ファイルの親を先に返していたので、ファイルを開いたまま
    /// 「フォルダーを開く」で別の綴りを選んでも一覧が変わりませんでした。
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
        }
    }

    /// Moves the caret to a byte of the text (the place a search of a folder found) and
    /// scrolls there.
    pub fn goto_text_offset(&mut self, at: usize) {
        let n = self.ed.text().len();
        self.ed.move_to(at.min(n), false);
        self.relayout_keep();
    }

    /// **リボンのボタンの場所を書き出す**(実機の点検のためだけ)。
    ///
    /// 環境変数 `OFFICEWORK_UI_DUMP` が指すファイルへ JSON を1つ。
    /// **設定していなければ何もしない** — 網も socket も開けない。
    /// calc の rpc `{"cmd":"ribbon"}` に当たるものを、writer には受け口が
    /// 無いのでファイルで渡す(2026-08-16。座標を目分量で当てて3回外し、
    /// 外した拍子に発注者の打鍵まで拾った)。
    pub fn dump_ui(&self) {
        let Some(path) = std::env::var_os("OFFICEWORK_UI_DUMP") else { return };
        let boxes: Vec<String> = self
            .btn_box
            .borrow()
            .iter()
            .map(|(id, (x, y, w, h))| {
                format!("{{\"id\":\"{id}\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h}}}")
            })
            .collect();
        // The tree in the folder panel (how many rows are visible, and the selected path).
        // Even when the drawing is stale, this tells you whether reveal worked.
        let fl_sel = self
            .fl_tree
            .selected
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let body = format!(
            "{{\"tab\":{},\"native\":{},\"rp_open\":{},\"rp_tab\":{},\"rp_drawn\":{},\"file_view\":{},\"win_w\":{},\"win_h\":{},\"sel\":[{},{}],\"status\":{:?},\"boxes\":[{}],\"fl_rows\":{},\"fl_sel\":{fl_sel:?}}}",
            self.tab,
            self.native,
            self.rp_open,
            self.rp_tab,
            self.rp_drawn.get(),
            self.file_view,
            self.win_wh.get().0,
            self.win_wh.get().1,
            self.ed.selection().start,
            self.ed.selection().end,
            self.status.to_string(),
            boxes.join(","),
            self.fl_tree.rows().len()
        );
        // 同じ中身なら書かない(毎フレーム書くのは無駄)
        if *self.ui_dump_last.borrow() == body {
            return;
        }
        *self.ui_dump_last.borrow_mut() = body.clone();
        let _ = std::fs::write(path, body);
    }

    /// **Convert to adoc**: splits a docx into the text (`.adoc`) and the format
    /// (`書式/名前.toml` in the same folder; the text says `:書式: 名前`).
    ///
    /// The look is not lost. Places that look the same are gathered under a name and moved to
    /// the format file. It used to be called "keeping only the meaning", which reads as
    /// throwing the look away, so it was renamed (2026-08-17). DESIGN stage D (2026-08-16).
    ///
    /// **It cannot be undone, so it is an explicit step.** Until it is pressed the document
    /// is handled as a docx, which keeps the parts that stay as they were in the original
    /// (parts that could not be read, sections, tracked changes). After it the document is
    /// native and is saved as an `.adoc`.
    pub(crate) fn distill_now(&mut self) {
        if self.code.is_some() {
            self.status = ui::t!("code_view_not_here").into();
            return;
        }
        if self.native {
            self.status = ui::t!("document_already_adoc_form").into();
            return;
        }
        self.switch_target(Target::Body);
        self.flush_target();
        self.checkpoint(false);
        let (doc, th, rep) = typeset::distill::distill(&self.doc);
        self.tmpl = th;
        self.native = true;
        // The name of the format comes from the name of the document. A name the folder
        // already has for another format gets a number, so no other document changes its look.
        let base = self
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| ui::t!("documents_template").to_string());
        let folder = self.path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let name = match &folder {
            Some(d) => {
                let mut n = base.clone();
                let mut i = 2;
                while typeset::theme::format_file(d, &n, None).exists() {
                    n = format!("{base}-{i}");
                    i += 1;
                }
                n
            }
            None => base,
        };
        let mut doc = doc;
        doc.template = Some(name.clone());
        self.pg = self.tmpl.page.unwrap_or_default();
        self.set_doc(doc);
        self.adopt_font();
        self.dirty = true;
        // **落ちた物を数えて言う。** 「何も失っていない」と嘘をつかない
        let mut says = if rep.dropped == 0 {
            ui::tf!(
                "converted_adoc_formats_moved",
                rep.styles.to_string(),
                rep.paragraphs.to_string()
            )
        } else {
            ui::tf!(
                "converted_adoc_formats_moved_into",
                rep.styles.to_string(),
                rep.paragraphs.to_string(),
                rep.dropped.to_string()
            )
        }
        .to_string();
        // **The format and the text are written as two files, and the place to save moves to
        // the .adoc** (2026-09-02). It used to write neither and kept the docx as the place,
        // so Ctrl+S wrote over the original docx and reopening the .adoc said the format was
        // not found. The format is written complete (the standard of this machine is laid
        // under it), so it decides the look by itself.
        if let Some(docx_at) = self.path.clone() {
            let toml_at = typeset::theme::format_file(
                docx_at.parent().unwrap_or(std::path::Path::new(".")),
                &name,
                None,
            );
            let adoc_at = docx_at.with_extension("adoc");
            let complete = typeset::theme::complete(self.tmpl.clone(), &ui::settings::dir());
            match std::fs::create_dir_all(toml_at.parent().unwrap_or(std::path::Path::new(".")))
                .and_then(|_| std::fs::write(&toml_at, typeset::theme::write(&complete)))
            {
                Ok(()) => {
                    self.tmpl_path = Some(toml_at.clone());
                    // 元の docx の側のロックを外し、.adoc の側を取ります
                    self.release_lock();
                    self.acquire_lock(&adoc_at);
                    self.path = Some(adoc_at.clone());
                    let toml_name = format!(
                        "{}/{}",
                        typeset::theme::FORMAT_DIR,
                        toml_at.file_name().unwrap_or_default().to_string_lossy()
                    );
                    let adoc_name = adoc_at.file_name().unwrap_or_default().to_string_lossy().to_string();
                    if adoc_at.exists() {
                        // 既にある .adoc を黙って潰しません。保存で上書きになることを言います
                        says = format!(
                            "{says}。{}",
                            ui::tf!("template_written_adoc_exists", toml_name, adoc_name)
                        );
                    } else {
                        match self.save_adoc_to(&adoc_at) {
                            Ok(_) => {
                                self.dirty = false;
                                self.seen = ops::Seen::now(&adoc_at);
                                Self::note_recent(&adoc_at);
                                says = format!(
                                    "{says}。{}",
                                    ui::tf!("wrote_template_and_body", toml_name, adoc_name)
                                );
                            }
                            Err(e) => says = format!("{says}。{}", ui::tf!("cant_save", e)),
                        }
                    }
                }
                Err(e) => says = format!("{says}。{}", ui::tf!("cant_write_template", e)),
            }
        } else {
            says = format!("{says}。{}", ui::t!("not_file_yet_save_first"));
        }
        self.relayout();
        self.status = says.into();
    }

    /// **見た目を直に変える操作**(ネイティブでは封じる)。
    ///
    /// 意味の側(強調・上付き・下付き・見出し・引用・リスト)は封じない —
    /// AsciiDoc に落ちるので保存で残る。ここに並ぶのは**落ちる物**で、
    /// 直に掛けても保存で消える。だから掛けさせず、名前を付けさせる
    /// (発注者 2026-08-16「直接書式は原則封じる」)。
    pub(crate) const LOOK_IDS: &'static [&'static str] = &[
        "fontname",
        "fontsize",
        "incfont",
        "decfont",
        "fontcolor",
        "highlight",
        // 下線と取り消し線は太字・斜体と同じ「意味の書式」として通す
        // (2026-09-11 発注者)。adoc には本家の役割 `underline` /
        // `line-through` で書くので、docx との往復でも落ちない
    ];

    /// ネイティブ文書で見た目の操作が来たら遮り、スタイルの新設へ誘導する。
    /// 返りが true なら、呼んだ側は普通の処理をしない
    pub(crate) fn look_guard(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if !self.native || !Self::LOOK_IDS.contains(&id) {
            return false;
        }
        // **見た目のボタンは、スタイルの一覧へ案内します**(2026-08-17)。
        //
        // 前は押すたびに「名前を付けてください」と聞いていました。すると
        //
        // - 同じ見た目を使い回せず、押すたびにスタイルが増える
        // - 外す方法が無い
        //
        // という状態でした。外す道として「もう一度押したら脱ぐ」を足しかけ
        // ましたが、それも筋が通りません。色のボタンを押しただけで、色以外も
        // 持っているスタイルごと外れてしまうためです(発注者の指摘)。
        //
        // 意味だけの文書で「下線」を押す人が本当にしたいのは、その字に役割を
        // 与えることです。だから一覧を出して、選ぶか・外すか・新しく作るかを
        // その場で決められるようにします。太字と斜体は意味(強調)なので、
        // ここには来ません(そのまま効きます)。
        self.rp_open = true;
        self.rp_folded = false;
        self.rp_tab = 2;
        self.status = ui::t!(
            "adoc_form_format_given"
        )
        .into();
        cx.notify();
        true
    }

    /// The file name the format of the document is looked up from. A saved document looks from its
    /// own folder. **An untitled one has no folder of its own**, so it looks from the folder it
    /// will be saved into (the working folder, DESIGN "別のフォルダーへ保存したときの書式"); only
    /// the folder of the name counts, the file need not exist. None when there is no folder at all.
    pub(crate) fn format_lookup_path_opt(&self) -> Option<PathBuf> {
        self.path.clone().or_else(|| self.template_dir().map(|d| d.join("まだ保存していない.adoc")))
    }

    /// [`Self::format_lookup_path_opt`], or an empty path (the shared formats only) without a folder
    pub(crate) fn format_lookup_path(&self) -> PathBuf {
        self.format_lookup_path_opt().unwrap_or_default()
    }

    /// テンプレートを書く先のフォルダ。開いている文書の隣です。
    ///
    /// まだ保存していない文書には隣が無いので、開いている綴りを使います。
    pub(crate) fn template_dir(&self) -> Option<PathBuf> {
        self.path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .or_else(|| self.folder())
    }

    /// いま着ているテンプレートを、ファイルから読み直して着ます。
    ///
    /// テンプレートを書いた後に呼びます。書いた字がそのまま画面に効く
    /// ことを、読み直しで確かめる形です。
    pub(crate) fn reload_template(&mut self) {
        let path = self.format_lookup_path();
        let (th, tp, _) = self.load_template(self.doc.format_name(), &path);
        self.tmpl = th;
        self.tmpl_path = tp;
        self.pg = self.tmpl.page.unwrap_or(self.pg);
        self.adopt_font();
        self.relayout_keep();
    }

    /// **テンプレートを直す**(2026-09-02 発注者「書く処理を実装する」)。
    ///
    /// 書き先は手引き「配られたテンプレートは書き替わりません」の決めの
    /// とおりです。開いている文書の隣にあるテンプレートならその場で
    /// 書き替え、元が別の場所(この機械の標準・置き場・同梱の既定)なら
    /// 文書の隣に写しを作って、そちらに書きます。
    ///
    /// 返りは、写しを作ったときにその旨を言う字です。書けなかったときは
    /// Err で理由を返します。書けたときは読み直して画面に効かせます。
    pub(crate) fn edit_template(
        &mut self,
        f: impl FnOnce(&str) -> String,
    ) -> Result<(PathBuf, Option<String>), String> {
        if !self.native {
            return Err(ui::t!("adoc_form_format_given").to_string());
        }
        let Some(dir) = self.template_dir() else {
            return Err(ui::t!("not_file_yet_save_first").to_string());
        };
        let config = ui::settings::dir();
        let user_at = typeset::theme::find_standard(&config);
        let target = typeset::theme::write_target(
            &dir,
            self.doc.format_name(),
            self.tmpl_path.as_deref(),
            user_at.as_deref(),
        );
        typeset::theme::rewrite(&target, &config, f)?;
        let copied = match &target.origin {
            typeset::theme::Origin::InPlace => None,
            typeset::theme::Origin::CopyOf(p) => Some(
                ui::tf!("made_copy_for_document", target.at.display(), p.display()).to_string(),
            ),
            typeset::theme::Origin::CopyOfBuiltIn => Some(
                ui::tf!("made_copy_for_document", target.at.display(), ui::t!("built_default"))
                    .to_string(),
            ),
        };
        self.reload_template();
        Ok((target.at, copied))
    }

    /// いまの段落が着ているスタイルの名前。名指しが無ければ役割の名前です。
    pub(crate) fn wearing_style(&self) -> String {
        let (pi, _) = self.cursor_para();
        self.doc
            .paragraphs()
            .nth(pi)
            .and_then(|p| {
                p.style_id
                    .clone()
                    .or_else(|| typeset::theme::Theme::role_name(p.style).map(|s| s.to_string()))
            })
            .unwrap_or_else(|| "本文".to_string())
    }

    /// 選んだ字が着ている文字スタイル。選んでいなければ None です。
    ///
    /// 選択の頭の run の名前を見ます。選択の中で名前が混ざっていても、
    /// 頭の分を出します。
    pub(crate) fn selected_char_style(&self) -> Option<String> {
        let sel = self.ed.selection();
        if sel.start == sel.end {
            return None;
        }
        let mut at = 0usize;
        for p in self.doc.paragraphs() {
            for r in &p.runs {
                let end = at + r.text.len();
                if sel.start < end {
                    return r.fmt.style_id.clone();
                }
                at = end;
            }
            at += 1;
        }
        None
    }

    /// 役割で出る固定の名前か(本文・表題・見出し・引用)。
    ///
    /// これらは段落の役割そのものなので、名前を変えられません。
    pub(crate) fn is_role_style(name: &str) -> bool {
        matches!(
            name,
            "本文" | "表題" | "見出し1" | "見出し2" | "見出し3" | "見出し4" | "見出し5" | "引用"
        )
    }

    /// テンプレートが持っているスタイルの定義。無ければ名前だけの空の定義です。
    pub(crate) fn style_def_now(&self, name: &str) -> typeset::theme::StyleDef {
        self.tmpl
            .style(name)
            .cloned()
            .unwrap_or_else(|| typeset::theme::StyleDef { name: name.to_string(), ..Default::default() })
    }

    /// **Edits a style definition and writes it to the template** (right panel).
    ///
    /// What changes is the template, so every place using that style changes at once.
    /// When a copy is made, the status bar says so.
    pub(crate) fn edit_style(&mut self, name: &str, f: impl FnOnce(&mut typeset::theme::StyleDef)) {
        let mut def = self.style_def_now(name);
        f(&mut def);
        match self.edit_template(|src| typeset::theme::put_style(src, &def)) {
            Ok((at, copied)) => {
                let mut says = ui::tf!("style_written_to", name.to_string(), at.display()).to_string();
                if let Some(c) = copied {
                    says = format!("{says}。{c}");
                }
                self.status = says.into();
            }
            Err(e) => self.status = ui::tf!("cant_write_template", e).into(),
        }
    }

    /// **Layout > Colors for an `.adoc`**: the colour of the headings (`見出し1` to `見出し5`)
    /// and the colour of the page go into the format, because the text of an `.adoc` has no
    /// place for a colour painted on a heading. `head` is `RRGGBB`; the default text colour
    /// (`1B1B1B`) takes the colour away. Returns what to say.
    pub(crate) fn write_colour_scheme(&mut self, name: &str, head: &str, paper: Option<&str>) -> String {
        let heads: Vec<typeset::theme::StyleDef> = (1..=5)
            .map(|n| {
                let mut d = self.style_def_now(&format!("見出し{n}"));
                d.color = (head != "1B1B1B").then(|| head.to_string());
                d
            })
            .collect();
        let paper = paper.map(str::to_string);
        let r = self.edit_template(|src| {
            let mut s = src.to_string();
            for d in &heads {
                s = typeset::theme::put_style(&s, d);
            }
            match &paper {
                Some(c) => typeset::theme::put(&s, "ページ", "ページの色", &format!("{c:?}")),
                None => typeset::theme::drop_key(&s, "ページ", "ページの色"),
            }
        });
        match r {
            Ok((at, copied)) => {
                let mut says = ui::tf!("colour_scheme_written_format", name, at.display()).to_string();
                if let Some(c) = copied {
                    says = format!("{says}。{c}");
                }
                says
            }
            Err(e) => ui::tf!("cant_write_template", e).to_string(),
        }
    }

    /// **いま着ているスタイルの字の大きさを1段動かす**(右パネル)。
    ///
    /// 大きさを持っていないスタイルは、いま効いている大きさから数えます。
    pub(crate) fn tweak_style(&mut self, step: i32) {
        let name = self.wearing_style();
        let base = self.base_pt();
        self.edit_style(&name, |d| {
            let now = d.size_pt.unwrap_or(base);
            d.size_pt = Some((now + step as f32).clamp(4.0, 200.0));
        });
    }

    /// 太字・斜体・下線を切り替える(右パネル)。`which` は "bold" / "italic" / "underline"。
    pub(crate) fn toggle_style_flag(&mut self, which: &str) {
        let name = self.wearing_style();
        let which = which.to_string();
        self.edit_style(&name, |d| match which.as_str() {
            "bold" => d.bold = !d.bold,
            "italic" => d.italic = !d.italic,
            "underline" => d.underline = !d.underline,
            _ => {}
        });
    }

    /// 揃えを決める(右パネル)。
    pub(crate) fn set_style_align(&mut self, a: typeset::Align) {
        let name = self.wearing_style();
        self.edit_style(&name, |d| d.align = Some(a));
    }

    /// 行間を 0.25 ずつ動かす(右パネル)。1.0 より下には行きません。
    pub(crate) fn tweak_style_line_spacing(&mut self, step: i32) {
        let name = self.wearing_style();
        self.edit_style(&name, |d| {
            let now = d.line_spacing.unwrap_or(1.0);
            d.line_spacing = Some(((now + step as f32 * 0.25) * 100.0).round() / 100.0)
                .filter(|v| *v > 1.0);
        });
    }

    /// 段落の後の空きを 2pt ずつ動かす(右パネル)。0 より下には行きません。
    pub(crate) fn tweak_style_space_after(&mut self, step: i32) {
        let name = self.wearing_style();
        self.edit_style(&name, |d| {
            d.space_after_pt = (d.space_after_pt + step as f32 * 2.0).max(0.0);
        });
    }

    /// **新しく作る**の入り口(右パネル)。名前の欄を開きます。
    ///
    /// 中身はいま着ているスタイルの写しから始めます。名前を決めると
    /// テンプレートに入り、選んだ所がそのスタイルを着ます。
    pub(crate) fn style_new_start(&mut self) {
        let wearing = self.wearing_style();
        let mut def = self.style_def_now(&wearing);
        // 名前が空 = 新設。名前があれば「名前を変える」の途中です
        def.name = String::new();
        self.style_new = Some(def);
        self.style_ed = Editor::new("");
        self.find_open = false;
        self.status = ui::t!("new_style_give_look").into();
    }

    /// **Updates the style the paragraph wears from the look of the paragraph** (the "Update
    /// style" item of Euro-Office's context menu): the size, weight, slant, colour, alignment,
    /// spacing and line spacing of the paragraph at the caret go into the style's definition.
    pub(crate) fn style_update_from_selection(&mut self) {
        let name = self.wearing_style();
        let Some(p) = self.rp_para() else { return };
        let (before, after) = self.rp_space_eff(&p);
        let first = p.runs.first().cloned();
        let line = (p.line_pt.is_none()).then(|| self.rp_line_eff(&p).1);
        self.edit_style(&name, move |def| {
            if let Some(r) = &first {
                def.size_pt = r.size_pt.or(def.size_pt);
                def.bold = r.fmt.bold;
                def.italic = r.fmt.italic;
                def.underline = r.fmt.underline;
                def.color = r.fmt.color.clone().or(def.color.take());
                def.font = r.font.clone().or(def.font.take());
            }
            def.align = Some(p.align);
            def.space_before_pt = before;
            def.space_after_pt = after;
            def.line_spacing = line;
        });
    }

    /// **名前を変える**の入り口(右パネル)。いまの名前を欄に入れて開きます。
    ///
    /// 役割の名前(本文・見出し1 など)は段落の役割そのものなので変えられません。
    pub(crate) fn style_rename_start(&mut self) {
        let wearing = self.selected_char_style().unwrap_or_else(|| self.wearing_style());
        if Self::is_role_style(&wearing) {
            self.status = ui::tf!("role_style_cannot_rename", wearing).into();
            return;
        }
        self.style_new = Some(typeset::theme::StyleDef { name: wearing.clone(), ..Default::default() });
        self.style_ed = Editor::new(&wearing);
        self.find_open = false;
        self.status = ui::tf!("rename_style_give_new_name", wearing).into();
    }

    /// スタイルの名前を決める(名前の欄で Enter)。
    ///
    /// 名前の欄が「新しく作る」から開いていれば、その名前のスタイルを
    /// テンプレートに書き、選んでいる所に掛けます。「名前を変える」から
    /// 開いていれば、テンプレートの節と本文の名指しを新しい名前にします。
    pub(crate) fn style_commit(&mut self) {
        let Some(pending) = self.style_new.take() else { return };
        let name = self.style_ed.text().trim().to_string();
        if name.is_empty() {
            self.status = ui::t!("name_empty_cancelled").into();
            return;
        }
        if !pending.name.is_empty() {
            self.style_rename_commit(&pending.name, &name);
            return;
        }
        self.checkpoint(false);
        // **選んでいれば字に、選んでいなければ段落に**(2026-08-16)。
        // 語を1つ選んで見た目を変えようとしたのに段落ぜんぶが変わる、では
        // 直接書式の手軽さに勝てません。選択の有無が意図そのものです
        self.switch_target(Target::Body);
        self.flush_target();
        let sel = self.ed.selection();
        let text = sel.start != sel.end;
        let n = name.clone();
        if !text {
            self.doc.apply_para(sel, |p| p.style_id = Some(n.clone()));
        } else {
            self.doc.apply_char_format(sel, |f| f.style_id = Some(n.clone()));
        }
        self.dirty = true;
        // **同じ名前が既にあれば、そのまま着ます**(定義は書き替えません)。
        // 無ければ、開いたときの見た目を写した定義をテンプレートに書きます
        let notes = if self.tmpl.style(&name).is_some() {
            self.relayout_keep();
            ui::t!("format_template").to_string()
        } else {
            let def = typeset::theme::StyleDef { name: name.clone(), ..pending };
            match self.edit_template(|src| typeset::theme::put_style(src, &def)) {
                Ok((at, copied)) => {
                    let mut says = ui::tf!("style_written_to", name.clone(), at.display()).to_string();
                    if let Some(c) = copied {
                        says = format!("{says}。{c}");
                    }
                    says
                }
                Err(e) => {
                    self.relayout_keep();
                    ui::tf!("cant_write_template", e).to_string()
                }
            }
        };
        self.status = if text {
            ui::tf!("selected_text_now_uses", name, notes)
        } else {
            ui::tf!("paragraph_now_uses", name, notes)
        }
        .into();
    }

    /// 名前を変える。テンプレートの節と、本文の中でその名前を指している
    /// 段落と字の両方を、新しい名前にします。
    fn style_rename_commit(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        if Self::is_role_style(to) || self.tmpl.style(to).is_some() {
            self.status = ui::tf!("style_name_exists", to.to_string()).into();
            return;
        }
        let (old_section, new_section) =
            (typeset::theme::style_section(from), typeset::theme::style_section(to));
        let (f, t) = (from.to_string(), to.to_string());
        // テンプレートに節が無いときも本文の名指しだけは変えます
        let had_def = self.tmpl.style(from).is_some();
        let written = if had_def {
            self.edit_template(|src| typeset::theme::rename_section(src, &old_section, &new_section))
        } else {
            Ok((PathBuf::new(), None))
        };
        match written {
            Ok((_, copied)) => {
                self.checkpoint(false);
                self.switch_target(Target::Body);
                self.flush_target();
                for p in self.doc.paragraphs_mut() {
                    if p.style_id.as_deref() == Some(f.as_str()) {
                        p.style_id = Some(t.clone());
                    }
                    for r in &mut p.runs {
                        if r.fmt.style_id.as_deref() == Some(f.as_str()) {
                            r.fmt.style_id = Some(t.clone());
                        }
                    }
                }
                self.dirty = true;
                self.relayout_keep();
                let mut says = ui::tf!("renamed_2", f, t).to_string();
                if let Some(c) = copied {
                    says = format!("{says}。{c}");
                }
                self.status = says.into();
            }
            Err(e) => self.status = ui::tf!("cant_write_template", e).into(),
        }
    }

    /// **スタイルを着替える**(右パネル。2026-08-16)。役割の名前なら
    /// 段落の役割そのものを替え、そうでなければ `style_id` で名指す
    /// スタイルを外します(選んでいれば字から、選んでいなければ段落から)。
    /// 役割で出る見出しなどは「本文」に戻します。
    pub(crate) fn strip_style(&mut self) {
        self.switch_target(Target::Body);
        self.checkpoint(false);
        self.flush_target();
        let sel = self.ed.selection();
        if sel.start == sel.end {
            let id = self.doc.role_style(typeset::ParaStyle::Body);
            self.doc.apply_para(sel, |p| {
                p.style = typeset::ParaStyle::Body;
                p.style_id = id.clone();
            });
        } else {
            self.doc.apply_char_format(sel, |f| f.style_id = None);
        }
        self.dirty = true;
        self.relayout_keep();
        self.status = ui::t!("style_removed").into();
    }

    /// Gives the paragraph at the caret (or the selected paragraphs) the style `name`: a role's
    /// fixed name (normal, title, quote, headings) sets the role, any other name is the style id.
    /// Unlike [`Self::wear_style`] it never turns a selection into a character style.
    pub(crate) fn wear_para_style(&mut self, name: &str) {
        self.switch_target(Target::Body);
        self.checkpoint(false);
        self.flush_target();
        let sel = self.ed.selection();
        let role = match name {
            "本文" => Some(typeset::ParaStyle::Body),
            "表題" => Some(typeset::ParaStyle::Title),
            "引用" => Some(typeset::ParaStyle::Quote),
            _ => None,
        };
        if let (Some(r), true) = (role, self.styles_by_id()) {
            self.put_para_role(r);
            self.status = ui::tf!("now_using", name.to_string()).into();
            return;
        }
        // A docx drops the paragraph's own format when it takes a style (Euro-Office), except for
        // the list styles, which bring their own list
        let drop_format = self.styles_by_id() && !name.to_lowercase().starts_with("list");
        let n = name.to_string();
        let role_id = role.and_then(|r| self.doc.role_style(r));
        self.doc.apply_para(sel, |p| match role {
            Some(r) => {
                p.style = r;
                p.style_id = role_id.clone();
            }
            None => {
                p.style = typeset::ParaStyle::Body;
                p.style_id = Some(n.clone());
                if drop_format {
                    p.reset_direct_format();
                }
            }
        });
        self.dirty = true;
        self.relayout_keep();
        self.status = ui::tf!("now_using", name.to_string()).into();
    }

    /// スタイルを着る(右パネル)。
    ///
    /// 役割の名前(本文・見出し1 など)は段落の役割を替えます。それ以外の
    /// 名前は、**字を選んでいれば字に、選んでいなければ段落に**掛けます。
    /// 字に付いた名前は `[.名前]#字#` として保存されます。
    pub(crate) fn wear_style(&mut self, name: &str) {
        self.switch_target(Target::Body);
        self.checkpoint(false);
        self.flush_target();
        let sel = self.ed.selection();
        let role = match name {
            "本文" => Some(typeset::ParaStyle::Body),
            "表題" => Some(typeset::ParaStyle::Title),
            "見出し1" => Some(typeset::ParaStyle::Heading(1)),
            "見出し2" => Some(typeset::ParaStyle::Heading(2)),
            "見出し3" => Some(typeset::ParaStyle::Heading(3)),
            "見出し4" => Some(typeset::ParaStyle::Heading(4)),
            "見出し5" => Some(typeset::ParaStyle::Heading(5)),
            "見出し6" => Some(typeset::ParaStyle::Heading(6)),
            "引用" => Some(typeset::ParaStyle::Quote),
            _ => None,
        };
        let n = name.to_string();
        let text = sel.start != sel.end && role.is_none();
        if text {
            self.doc.apply_char_format(sel, |f| f.style_id = Some(n.clone()));
        } else {
            let role_id = role.and_then(|r| self.doc.role_style(r));
            self.doc.apply_para(sel, |p| match role {
                // A name that comes from the role is held by the role (an odt names its style)
                Some(r) => {
                    p.style = r;
                    p.style_id = role_id.clone();
                }
                None => p.style_id = Some(n.clone()),
            });
        }
        self.dirty = true;
        self.relayout_keep();
        self.status = if text {
            ui::tf!("selected_text_now_uses", name.to_string(), ui::t!("format_template"))
        } else {
            ui::tf!("now_using", name.to_string())
        }
        .into();
    }

    /// Returns the reason when the format for an export target
    /// (`書式/標準-印刷.toml` and the like) is broken. Returns None when it is
    /// missing or when it reads correctly.
    ///
    /// This is used to report it in the status bar when the file is opened. Falling
    /// back to the format without a purpose silently leaves the person who put the file
    /// there knowing only that it does not work.
    pub(crate) fn purpose_template_error(&self, purpose_of: &str) -> Option<String> {
        let dir = self.template_dir()?;
        let name = self.doc.format_name();
        let at = typeset::theme::find_in_folder(&dir, name, Some(purpose_of))?;
        let src = std::fs::read_to_string(&at).ok()?;
        let fallback = format!("{}.toml", name.unwrap_or(typeset::theme::STANDARD));
        typeset::theme::parse(&src)
            .err()
            .map(|e| ui::tf!("not_read_used", at.display(), fallback, e).to_string())
    }

    /// Saves as a native document (.adoc). **Only the meaning is written.**
    /// **Turns ink (hand-drawn strokes) into SVG pictures and puts them in the body**
    /// (2026-08-18).
    ///
    /// A native document (.adoc) cannot hold hand-drawn strokes. They used to disappear
    /// silently on save. Now the strokes on a page are collected into a single SVG and
    /// inserted as an `image::` paragraph after the first paragraph of that page.
    /// This adds no markup of our own, the picture rides along into HTML, PDF and docx,
    /// and it can be deleted later together with its paragraph.
    ///
    /// **The position on the paper is not kept.** The strokes become a picture in the
    /// flow of the body. The return value is the number of pictures made, which the
    /// caller says in the status bar.
    fn ink_to_images(&mut self, dir: &std::path::Path) -> Result<usize, String> {
        if self.doc.ink.is_empty() {
            return Ok(0);
        }
        let (_, para_block_idx) = self.page_head_paras(&self.doc.clone());
        // ページごとにまとめる。線の順は引いた順のまま
        let mut per_page: std::collections::BTreeMap<usize, Vec<typeset::Stroke>> =
            Default::default();
        for st in std::mem::take(&mut self.doc.ink) {
            per_page.entry(st.page).or_default().push(st);
        }
        // すでに使われている名前を避ける
        let mut used: Vec<String> = Vec::new();
        for b in &self.doc.blocks {
            if let typeset::Block::Para(p) = b {
                for im in p.images.iter().chain(p.images_new.iter()) {
                    if let Some(s) = &im.src {
                        used.push(s.clone());
                    }
                }
            }
        }
        // **後ろのページから入れます。** 前から入れるとブロックの番号がずれます
        let mut sheet = 0usize;
        for (page, strokes) in per_page.iter().rev() {
            let refs: Vec<&typeset::Stroke> = strokes.iter().collect();
            let Some((svg, w_mm, h_mm)) = typeset::strokes_to_svg(&refs) else { continue };
            // 画面に出すための写し(SVG のままでは gpui が描けません)
            let png = match ui::svg_to_png(svg.as_bytes(), 3.0) {
                Ok((png, _, _)) => png,
                Err(e) => return Err(e),
            };
            let mut n = page + 1;
            let rel = loop {
                let rel = format!("images/筆{n}.svg");
                if !used.contains(&rel) {
                    break rel;
                }
                n += 1;
            };
            used.push(rel.clone());
            let to = dir.join(&rel);
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::write(&to, svg.as_bytes()).map_err(|e| e.to_string())?;
            let im = typeset::InlineImage { shape: None,
                bytes: std::sync::Arc::new(png),
                w_mm,
                h_mm,
                tex: None,
                src: Some(rel), // 実体はもう置いたので、名前付けの対象にしない
                off: 0,
                fill: None,
                parts: Vec::new(), valign: Default::default(),
            };
            let para = typeset::Block::Para(typeset::Paragraph {
                images_new: vec![im],
                ..Default::default()
            });
            // **線を引いた高さの、すぐ上の段落に付けます。** ページの先頭に
            // 付けると、紙の下に引いた線が本文の頭へ跳びます
            // (2026-08-18 に実機で見つけました)
            let upper_edge = strokes
                .iter()
                .filter_map(|s| s.bbox().map(|b| b.1))
                .fold(f32::INFINITY, f32::min);
            let oy = self.page_top(*page);
            let pi = self.para_at_y(upper_edge + oy);
            match para_block_idx.get(pi).copied() {
                Some(bi) if bi < self.doc.blocks.len() => {
                    self.doc.insert_block(bi + 1, para)
                }
                _ => self.doc.insert_block(self.doc.blocks.len(), para),
            }
            sheet += 1;
        }
        Ok(sheet)
    }

    /// Writes the document as `.adoc`. Returns what the save should tell the person: the
    /// paragraphs that were written as text only and the long tables
    /// ([`typeset::adoc::WriteNotes`]).
    pub(crate) fn save_adoc_to(&mut self, p: &std::path::Path) -> Result<typeset::adoc::WriteNotes, String> {
        self.flush_target();
        // **筆は先に絵にします。** 画像の名前付けより前にやらないと、
        // 作った絵が名前の無い画像として二重に扱われます
        let dir0 = p.parent().unwrap_or(std::path::Path::new("."));
        self.ink_svg_count = self.ink_to_images(dir0)?;
        // **Give the images a path before writing.** adoc points at an image with
        // `image::径路[]`, so an image with no path (one that came from docx, or was
        // inserted from the screen) cannot be written. We name them and put them
        // next to the body.
        let image = typeset::adoc::assign_image_paths(&mut self.doc);
        let dir = p.parent().unwrap_or(std::path::Path::new("."));
        for (rel, bytes) in &image {
            let to = dir.join(rel);
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::write(&to, bytes.as_slice()).map_err(|e| e.to_string())?;
        }
        // **文書が何枚も入っていれば、全部書きます**(2026-08-19)。
        // いま見ている物を控えへ戻した並びを渡します
        let (text, notes) = if self.docs.len() > 1 {
            typeset::adoc::write_many_with_notes(&self.docs_for_save())
        } else {
            typeset::adoc::write_with_notes(&self.doc)
        };
        let bytes = self.text_bytes(p, &text)?;
        typeset::atomic::write(p, &bytes)?;
        Ok(notes)
    }

    /// The sentence the status bar adds after a save as `.adoc` that wrote a paragraph as text
    /// only or kept a long table as it is. Empty when there is nothing to say.
    pub(crate) fn adoc_save_notice(notes: &typeset::adoc::WriteNotes) -> String {
        let mut says: Vec<String> = Vec::new();
        if notes.text_only_paragraphs > 0 {
            says.push(
                ui::tf!(
                    "adoc_paragraphs_text_only",
                    notes.text_only_paragraphs,
                    typeset::adoc::MAX_FORMAT_CHANGES
                )
                .to_string(),
            );
        }
        if !notes.long_tables.is_empty() {
            let list: Vec<String> = notes
                .long_tables
                .iter()
                .map(|(t, n)| if t.is_empty() { n.to_string() } else { format!("{t}({n})") })
                .collect();
            says.push(ui::tf!("adoc_long_tables", typeset::adoc::WARN_TABLE_ROWS, list.join(", ")).to_string());
        }
        says.join(" ")
    }

    /// The bytes of an autorecover copy, wrapped with the document password in the container of a
    /// protected file (Agile) when there is one. When the wrapping fails nothing is written: the
    /// content is never written in the clear for a protected document.
    pub(crate) fn recover_bytes(plain: Vec<u8>, pw: Option<&str>) -> Option<Vec<u8>> {
        match pw {
            Some(pw) => ooxml::crypt::encrypt_agile(&plain, pw).ok(),
            None => Some(plain),
        }
    }

    /// The format of the recovery copy: the one the document is saved in. A docx or an odt kept as
    /// AsciiDoc would come back without its fonts, sizes, headers and shapes
    pub(crate) fn recover_ext(&self) -> &'static str {
        let ext = self.path.as_deref().and_then(|p| p.extension()).and_then(|e| e.to_str()).unwrap_or("");
        if self.code.is_some() || self.is_html_doc() || is_plain_ext(ext) {
            "adoc"
        } else if self.new_md || is_md_ext(ext) {
            "md"
        } else if self.native {
            "adoc"
        } else if self.odt_source || self.path.as_deref().is_some_and(is_odt) {
            "odt"
        } else {
            "docx"
        }
    }

    /// **自動復旧の控えを書く**(2026-08-21 の B-3)。
    ///
    /// 中身を写してから別スレッドで書きます — 長い文書で画面が止まらない
    /// ように。うまくいったことは言いません(数分ごとに出ては邪魔なので、
    /// しくじったときだけ言います)。
    ///
    /// **原本は触りません。** 落ちたときに失う分を減らすための別の控えです。
    pub(crate) fn write_recover(&mut self, cx: &mut Context<Self>) {
        self.flush_target();
        let ext = self.recover_ext();
        let dst = crate::io::backup_path(self.path.as_deref(), ext);
        self.recover_written = Some(dst.clone());
        // The document as a save gives it to the writer of its format; the writing itself is done
        // off the UI thread
        let text = match ext {
            // The file's text in the split view, else every document of the file
            "adoc" => self.adoc_text(),
            "md" => typeset::md::write(&self.doc).0,
            _ => String::new(),
        };
        let doc = matches!(ext, "docx" | "odt").then(|| {
            let d = self.doc_for_save(None);
            if d.shapes.is_empty() { d } else { paper::doc_with_shapes(&d) }
        });
        let parts = if ext == "docx" { self.original_plain() } else { None };
        let track = self.track;
        let orig = self.path.clone();
        // Read at each write: a password added or removed while editing changes the
        // next copy
        let pw = self.encrypt_pw.clone();
        let damaged = self.damaged_now().map(|d| ops::Damaged { original: None, ..d.clone() });
        let task = cx.background_executor().spawn(async move {
            // The key derivation (100,000 rounds) runs here, off the UI thread
            let plain = match &doc {
                None => text.into_bytes(),
                Some(d) => {
                    let mut v = Vec::new();
                    let at = std::io::Cursor::new(&mut v);
                    if ext == "odt" {
                        odt::write_with(d, at, &odt::WriteOptions { record_changes: track }).ok()?;
                    } else {
                        ooxml::write_with_report(d, parts.map(std::io::Cursor::new), None, at).ok()?;
                    }
                    v
                }
            };
            let bytes = Self::recover_bytes(plain, pw.as_deref())?;
            ops::write_private(&dst, &bytes).ok()?;
            ops::note_recover_damaged(&dst, damaged.as_ref());
            ops::note_recover_origin(&dst, orig.as_deref());
            Some(())
        });
        cx.spawn(async move |this, cx| {
            let ok = task.await.is_some();
            let _ = this.update(cx, |w: &mut Writer, _| {
                w.recover_at = std::time::Instant::now();
                // Saved while the copy was being written
                if !w.dirty {
                    w.drop_recover();
                }
                if !ok {
                    // **黙って諦めない。** 控えが取れていないことは言う
                    w.status =
                        ui::t!("cant_write_auto_recovery")
                            .into();
                }
            });
        })
        .detach();
    }

    /// 無事に保存できたら控えは要りません(消し忘れると次の起動で
    /// 「落ちた後です」と嘘を言います)
    pub(crate) fn drop_recover(&mut self) {
        // (a copy of another format is left from an earlier version of the app)
        if self.path.is_some() {
            for ext in ops::DOC_COPY_EXTS {
                ops::remove_recover(&crate::io::backup_path(self.path.as_deref(), ext));
            }
        }
        // The one written before the document had this name
        if let Some(p) = self.recover_written.take() {
            ops::remove_recover(&p);
        }
        // The copy it was recovered from is saved too now
        if let Some(p) = self.recovered_from.take() {
            ops::remove_recover(&p);
        }
    }

    /// 素の文字として保存する(.py / .txt / .md)。段落を改行でつなぐ
    pub(crate) fn save_text_to(&mut self, p: &std::path::Path) -> Result<(), String> {
        self.flush_target();
        let text = self.file_text();
        let bytes = self.text_bytes(p, &text)?;
        typeset::atomic::write(p, &bytes)
    }

    pub(crate) fn open_plain(&mut self, p: PathBuf, bytes: Vec<u8>) {
        // A docx with faulty parts opens with what can be read, and says so
        self.open_read(p, ooxml::read_damaged(std::io::Cursor::new(bytes)), false);
    }

    /// Open a `.doc` (Word 97-2003). The text of a file that is not a compound file is read
    /// as a docx (Word saves other formats under the name .doc too). **The document gets no
    /// path**: Save asks for a name and proposes the same name with `.docx`
    pub(crate) fn open_doc97(&mut self, p: PathBuf, bytes: Vec<u8>) {
        let read = if ooxml::word97::is_cfb(&bytes) {
            ooxml::word97::read(std::io::Cursor::new(bytes))
        } else {
            ooxml::read_damaged(std::io::Cursor::new(bytes))
        };
        self.open_read(p, read, true);
    }

    /// The folder and the name an export (PDF, HTML) starts with: those of the document with `ext`
    pub(crate) fn export_proposal(&self, ext: &str, unnamed: &str) -> (Option<PathBuf>, String) {
        let src = self.path.as_ref().or(self.doc_hint.as_ref());
        match src.and_then(|p| Some((p.parent()?.to_path_buf(), p.file_stem()?.to_string_lossy().to_string()))) {
            Some((dir, stem)) => (Some(dir), format!("{stem}.{ext}")),
            None => (None, unnamed.to_string()),
        }
    }

    /// The folder and the name Save As starts with: those of the document that is open. A document
    /// read from a .doc proposes the same name with `.docx`
    pub(crate) fn save_proposal(&self) -> Option<(PathBuf, String)> {
        if let Some(d) = self.damaged_now() {
            return Some((d.source.parent()?.to_path_buf(), ui::damaged::recovered_name(&d.source, "docx")));
        }
        // The file that is open: its folder and its name
        if let Some(p) = &self.path {
            return Some((p.parent()?.to_path_buf(), p.file_name()?.to_string_lossy().to_string()));
        }
        let src = self.doc_hint.as_ref()?;
        let stem = src.file_stem()?.to_string_lossy().to_string();
        Some((src.parent()?.to_path_buf(), format!("{stem}.docx")))
    }

    /// Whether the line breaking level (禁則処理) can be set: only a document that is saved as
    /// docx keeps it. AsciiDoc, Markdown and odt do not, so the setting is dimmed there
    pub(crate) fn kinsoku_level_editable(&self) -> bool {
        !self.native && !self.odt_source && !self.new_md && self.code.is_none()
    }

    /// A document that has no file yet and is handled as a docx (made by the Word document tile
    /// of the home page): Save proposes `.docx`
    pub(crate) fn is_new_docx(&self) -> bool {
        self.path.is_none() && !self.native && self.code.is_none() && !self.odt_source
    }

    /// A document that has no file yet and is a Markdown one (made by the Markdown tile of the
    /// home page, or from an `.md` template): Save proposes `.md`
    pub(crate) fn is_new_md(&self) -> bool {
        self.path.is_none() && self.new_md
    }

    /// Makes this untitled document a Markdown one, as the Markdown tile of the home page does:
    /// the same editor as for an `.adoc`, and the first Save proposes `.md`
    pub fn make_md(&mut self) {
        self.new_md = true;
        self.dirty = false;
    }

    /// Makes this untitled document a compatible (docx) one, as the Word document tile of the
    /// home page does: the same editor, not native, so the first Save proposes `.docx`
    pub fn make_docx(&mut self) {
        self.native = false;
        self.tmpl = typeset::theme::default_theme();
        self.dirty = false;
    }

    /// The tail of opening a docx or a .doc: put the document read on screen. `legacy` is a
    /// .doc, which keeps no path and no lock
    fn open_read(&mut self, p: PathBuf, read: Result<(typeset::Document, ooxml::Report), String>, legacy: bool) {
        self.target = Target::Body;
        // **docx を開いたら docx の扱いに戻します。** 新しい文書は adoc 形式で
        // 始まるので、ここで戻さないと docx を開いても adoc のままになり、
        // 保存で書式が本文から消えます(2026-08-17、adoc から始める形にして
        // 見つかった)
        self.native = false;
        // 前の文書のパネルが残っていると、打鍵が新しい文書のヘッダーを潰す
        self.hf_edit = None;
        self.track = false;
        self.track_base = None;
        // 前の文書のパスワードを引きずらない(暗号化して開いた時だけ
        // pw_commit が後から入れ直す)
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.recover_written = None;
        match read {
            Ok((doc, rep)) => {
                self.notes = rep
                    .unsupported
                    .iter()
                    .map(|(n, c)| SharedString::from(format!("{n} × {c}")))
                    .collect();
                self.status = SharedString::default();
                self.pg = doc.page.unwrap_or_default();
                // An encrypted docx arrives here from the password panel,
                // after `open` has left the split view in place
                self.code = None;
                self.opened += 1;
                self.view_only = self.docx_view_only();
                self.set_doc(doc);
                self.adopt_font();
                self.relayout_keep();
                // A file that asks for recording of changes (17.15.1.90), or is protected for
                // tracked changes only (17.15.1.29), is opened with Track changes on
                if self.doc.docx_settings.track_revisions || self.doc.protection.as_deref() == Some("trackedChanges") {
                    self.track = true;
                    self.track_base = Some(track::TrackBase::of(&self.doc));
                }
                // Lock the file (so a shared folder does not lose work to the last save; as calc does)
                if legacy {
                    self.release_lock();
                    self.locked_by = None;
                    self.status = ui::tf!(
                        "doc_opened_save_as",
                        p.file_name().unwrap_or_default().to_string_lossy()
                    )
                    .into();
                } else {
                    self.acquire_lock(&p);
                }
                if let Some(who) = self.locked_by.clone() {
                    self.status = ui::tf!("open_overwrite_save_blocked", p.file_name().unwrap_or_default().to_string_lossy(), who)
                    .into();
                }
                if self.view_only {
                    self.status = ui::tf!("docx_opened_view_only", self.status).into();
                } else if self.doc.protection.is_some() {
                    self.status = ui::tf!("protected_read_only_protection_tab", self.status)
                    .into();
                }
                Self::note_recent(&p);
                let (parts, repaired) = (rep.broken.clone(), rep.repaired.clone());
                if !parts.is_empty() {
                    // Only read: other people's work on the file need not wait
                    self.release_lock();
                }
                self.note_damaged(&p, parts, repaired);
                if legacy {
                    self.path = None;
                    self.shown_src = Some(p.clone());
                    self.doc_hint = Some(p);
                } else {
                    self.path = Some(p);
                }
                self.dirty = false;
            }
            Err(e) => self.status = ui::tf!("cant_open", e).into(),
        }
    }

    /// 保存。名前が無ければ選ばせる(**ダイアログは別のスレッド** — rfd は同期で、
    /// メインスレッドで開くと画面ごと固まる。calc と同じ作法)。
    /// `then_quit` なら保存が済んだときだけ終了する — 書きかけを黙って捨てない。
    pub(crate) fn save(&mut self, then_quit: bool, cx: &mut Context<Self>) {
        // **A damaged document is not written over its file**: Save asks for a name, as Save
        // As does
        let held = self.path.as_ref().is_some_and(|p| ops::guards(&self.damaged, p));
        if held {
            self.status = ui::t!("damaged_no_overwrite").into();
        }
        if let Some(p) = self.path.clone().filter(|_| !held) {
            if self.locked_by.is_none() {
                self.save_to(p);
                if then_quit && !self.dirty {
                    self.release_lock();
                    cx.quit();
                }
                return;
            }
            // 先客の作業を後勝ちで潰さない。別の名前でなら保存できる
            self.status = ui::tf!("open_no_overwrite_saving", self.locked_by.as_deref().unwrap_or(ui::t!("someone")))
            .into();
        }
        let proposal = self.save_proposal();
        let docx_first = self.is_new_docx();
        let md_first = self.is_new_md();
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new();
            if let Some((dir, name)) = proposal {
                d = d.set_directory(dir).set_file_name(&name);
            } else if docx_first {
                d = d.set_file_name(format!("{}.docx", ui::t!("untitled_document")));
            } else if md_first {
                d = d.set_file_name(format!("{}.md", ui::t!("untitled_document")));
            }
            // A new Word document proposes .docx and a new Markdown document .md: their filter
            // comes first
            if md_first {
                d = d.add_filter("Markdown", &["md"]).add_filter(ui::t!("officework_document"), &["adoc"])
                    .add_filter(ui::t!("word_document"), &["docx"]);
            } else if docx_first {
                d = d.add_filter(ui::t!("word_document"), &["docx"])
                    .add_filter(ui::t!("officework_document"), &["adoc"]);
            } else {
                d = d.add_filter(ui::t!("officework_document"), &["adoc"])
                    .add_filter(ui::t!("word_document"), &["docx"]);
            }
            d = d.add_filter(ui::t!("odt_document"), &["odt"])
                // The template types, labelled as Euro-Office labels them in its Save as list
                .add_filter("DOTX", &["dotx"])
                .add_filter("OTT", &["ott"]);
            if !md_first {
                d = d.add_filter("Markdown", &["md"]);
            }
            d.save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Some(p) => {
                        this.save_to(p);
                        if then_quit && !this.dirty {
                            this.release_lock();
                            cx.quit();
                        }
                    }
                    None => this.status = ui::t!("save_cancelled_no_name").into(),
                }
                cx.notify();
            });
        })
        .detach();
    }


    /// A page shape whose kind no file can hold is said in the notes before saving (it would
    /// come back as a rectangle). Every kind the app draws or reads is written as itself
    fn note_lost_shape_kinds(&mut self) {
        if self.doc.shapes.iter().any(|s| ooxml::doc_shape_kind_lost(&s.look)) {
            let n = SharedString::from("図形の形(書けない種類。保存で失われる)");
            if !self.notes.contains(&n) {
                self.notes.push(n);
            }
        }
    }

    /// Save as an odt. A document that was read from an odt is written as it
    /// stands; any other (a docx, an .adoc, a new one) goes through the layout's
    /// own resolving of styles first, so that a heading looks as it does here.
    /// What the odt cannot hold is put on the notes and said in the status line,
    /// as for a docx.
    pub(crate) fn save_odt(&mut self, p: PathBuf) {
        self.flush_target();
        let (tmpl, tmpl_at) = if self.native { self.template_for("docx") } else { (self.tmpl.clone(), None) };
        let mut doc_out = self.doc_for_save(if self.native { Some(&tmpl) } else { None });
        if !self.odt_source {
            doc_out = typeset::theme::compose(&doc_out, &tmpl);
        }
        // The shapes that stand on a page (drawn here, or read from a docx) are put on the first
        // paragraph of their page as anchors, the form the odt writer writes them from
        self.note_lost_shape_kinds();
        if !doc_out.shapes.is_empty() {
            doc_out = paper::doc_with_shapes(&doc_out);
        }
        if p.exists() {
            self.keep_version(&p);
        }
        let opts = odt::WriteOptions { record_changes: self.track };
        let mut report = None;
        // The target decides the type written: an `.ott` is the template type
        let target = book::macros::TargetGuard::new(&p);
        let saved = typeset::atomic::save(&p, |f| {
            report = Some(odt::write_with(&doc_out, std::io::BufWriter::new(f), &opts)?);
            Ok(())
        });
        drop(target);
        match saved {
            Ok(()) => {
                let report = report.unwrap_or_default();
                // Where the rest of the file was kept, what the reader skipped is still in it
                let lost = !report.notes.is_empty() || (!report.kept && !self.notes.is_empty());
                for n in report.notes {
                    let n = SharedString::from(n);
                    if !self.notes.contains(&n) {
                        self.notes.push(n);
                    }
                }
                let caveat = if lost { ui::t!("odt_not_written_listed") } else { "" };
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.status = if self.native {
                    let from = tmpl_at.unwrap_or_else(|| ui::t!("format_use").to_string());
                    ui::tf!("exported_turned_into_style", name, from).into()
                } else {
                    ui::tf!("saved", name, "", caveat).into()
                };
                // An .adoc written as an odt stays the .adoc (a docx is the same)
                if !self.native {
                    self.acquire_lock(&p);
                    self.path = Some(p.clone());
                    self.odt_source = true;
                    self.dirty = false;
                    self.drop_recover();
                }
                Self::note_recent(&p);
            }
            Err(e) => self.status = ui::tf!("cant_save", e).into(),
        }
    }

    /// Save as Markdown. What Markdown cannot hold goes to the notes and is said in the status line,
    /// as for a docx and an odt. A file that is a Markdown file stays so; a document that came from
    /// an `.adoc` (and has a place of its own) is exported and keeps its place.
    pub(crate) fn save_md(&mut self, p: PathBuf) {
        self.flush_target();
        let dir = p.parent().unwrap_or(std::path::Path::new("."));
        // Strokes become pictures, and a picture with no file name is given one (as for an .adoc)
        match self.ink_to_images(dir) {
            Ok(n) => self.ink_svg_count = n,
            Err(e) => {
                self.status = ui::tf!("cant_save", e).into();
                return;
            }
        }
        for (rel, bytes) in typeset::adoc::assign_image_paths(&mut self.doc) {
            let to = dir.join(&rel);
            let r = to
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|_| std::fs::write(&to, bytes.as_slice()));
            if let Err(e) = r {
                self.status = ui::tf!("cant_save", e.to_string()).into();
                return;
            }
        }
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "doc".to_string());
        if let Err(e) = self.md_shapes_to_files(dir, &stem) {
            self.status = ui::tf!("cant_save", e).into();
            return;
        }
        let (text, lost) = typeset::md::write(&self.doc);
        let bytes = match self.text_bytes(&p, &text) {
            Ok(b) => b,
            Err(e) => {
                self.status = ui::tf!("cant_save", e).into();
                return;
            }
        };
        // The format the document sees now, read before the path changes (the copy into the
        // folder saved to is made after the save, as for an `.adoc`)
        let fmt_source = self.format_source_now();
        if p.exists() {
            self.keep_version(&p);
        }
        let saved = typeset::atomic::save(&p, |mut f| {
            use std::io::Write as _;
            f.write_all(&bytes).map_err(|e| e.to_string())
        });
        match saved {
            Ok(_) => {
                for n in &lost {
                    let n = SharedString::from(n.clone());
                    if !self.notes.contains(&n) {
                        self.notes.push(n);
                    }
                }
                let caveat = if lost.is_empty() { "" } else { ui::t!("md_not_written_listed") };
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.status = ui::tf!("saved", name, "", caveat).into();
                let is_md_now = self.path.as_ref().and_then(|q| q.extension()).is_some_and(|e| is_md_ext(&e.to_string_lossy()));
                // An .adoc written as Markdown stays the .adoc (a docx is the same)
                if self.path.is_none() || !self.native || is_md_now {
                    self.acquire_lock(&p);
                    self.path = Some(p.clone());
                    self.dirty = false;
                    self.drop_recover();
                    // The folder saved to gets a copy of the format the document names, and the
                    // document wears the format of that folder
                    if self.native {
                        if let Some(at) = self.adopt_folder_template(&p) {
                            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                            self.status = ui::tf!("saved_uses_folders_format", name, at).into();
                        }
                    }
                } else {
                    self.copy_format_after_text_save(&p, fmt_source);
                }
                Self::note_recent(&p);
            }
            Err(e) => self.status = ui::tf!("cant_save", e).into(),
        }
    }

    pub(crate) fn save_to_now(&mut self, p: PathBuf) {
        self.write_to(p.clone());
        // What was written is what this view knows of the file
        if !self.dirty && self.path.as_deref() == Some(p.as_path()) {
            self.seen = ops::Seen::now(&p);
        }
    }

    fn write_to(&mut self, p: PathBuf) {
        // Every way of writing a document ends here (Save As, the socket, a program that
        // holds the view): the file a damaged document was read from stays as it is
        if self.refuses_overwrite(&p) {
            return;
        }
        // A docx or workbook shown only is not written back (Ctrl+S and the
        // socket come here without the ribbon's check)
        if self.view_only {
            self.status = self.protection_message().into();
            return;
        }
        // From the text of an .adoc, a docx is written from the document the
        // text makes; the file being edited stays the .adoc
        let ext = p.extension().and_then(|e| e.to_str()).map(str::to_string);
        if self.code.is_some() && !ext.as_deref().is_some_and(|e| is_native_ext(e) || is_plain_ext(e)) {
            // An .adoc of data that fills a Word or Excel template writes
            // the filled template
            if let Some(r) = self.fill_export(&p) {
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                self.status = match r {
                    Ok(()) => ui::tf!("fill_written", name).into(),
                    Err(e) => ui::tf!("cant_save", e).into(),
                };
                return;
            }
            if let Err(e) = self.as_parsed(|w| w.save_to(p)) {
                self.status = ui::tf!("cant_save", e).into();
            }
            return;
        }
        // The text of an .adoc goes back as it is (src/code.rs)
        if self.code.is_some() && p.extension().and_then(|e| e.to_str()).is_some_and(is_native_ext) {
            // The format the text sees now, read before the path changes
            let fmt_source = self.format_source_now();
            if p.exists() {
                self.keep_version(&p);
            }
            match self.save_text_to(&p) {
                Ok(()) => {
                    self.copy_format_after_text_save(&p, fmt_source);
                    self.path = Some(p.clone());
                    self.dirty = false;
                    self.drop_recover();
                    self.status = ui::tf!(
                        "saved_plain_text",
                        p.file_name().unwrap_or_default().to_string_lossy()
                    )
                    .into();
                }
                Err(e) => self.status = ui::tf!("cant_save", e).into(),
            }
            return;
        }
        // An HTML page opened as a document goes back as HTML
        if self.is_html_doc() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm")) {
            self.save_html_doc(p);
            return;
        }
        // Markdown: the headings, lists, tables and the rest that it can say, as text
        if p.extension().and_then(|e| e.to_str()).is_some_and(is_md_ext) {
            self.save_md(p);
            return;
        }
        // **ネイティブ文書(.adoc)は意味だけを返す**(2026-08-16)。
        // 見た目はテンプレートが持っているので、書くものは何も無い
        if p.extension().and_then(|e| e.to_str()).is_some_and(is_native_ext) {
            // **消える物を先に数えます。** 書いた後では、何が消えたか分かりません
            let dropping = typeset::adoc::dropped(&self.doc);
            if p.exists() {
                self.keep_version(&p);
            }
            match self.save_adoc_to(&p) {
                Ok(notes) => {
                    self.path = Some(p.clone());
                    self.native = true;
                    self.dirty = false;
                    // **保存した先のフォルダに書式のファイルがあれば、それを着ます。**
                    // フォルダの書式はそのフォルダの文書に効く、という決まりなので、
                    // 入れた文書だけ違う見た目のままだと辻褄が合いません
                    let restyled = self.adopt_folder_template(&p);
                    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                    // **筆を絵にしたら、画面を組み直します。** 模型では
                    // 段落が1つ増えているので、組み直さないと線も絵も
                    // 見えなくなります(2026-08-18 に実機で見つけました)
                    if self.ink_svg_count > 0 {
                        self.relayout();
                    }
                    // **必ず言います。** 紙の上の位置は残らず、本文の流れの
                    // 中の絵になるので、黙ると「消えた」に見えます
                    self.status = if self.ink_svg_count > 0 {
                        ui::tf!("saved_strokes_became_svg",
                                name, self.ink_svg_count).into()
                    } else if let Some(at) = restyled {
                        ui::tf!("saved_uses_folders_format", name, at).into()
                    } else if dropping.is_empty() {
                        ui::tf!("saved_text_only_formatting", name).into()
                    } else {
                        // **黙って捨てません。** adoc は意味だけを持つので、
                        // ページの飾りと直接書式はここで消えます
                        ui::tf!("saved_cannot_kept_format",
                                name, dropping.join("・")).into()
                    };
                    // A paragraph written as text only, or a long table, is said as well
                    let notice = Self::adoc_save_notice(&notes);
                    if !notice.is_empty() {
                        self.status = format!("{} {notice}", self.status).into();
                    }
                }
                Err(e) => self.status = ui::tf!("cant_save", e).into(),
            }
            return;
        }
        // 素の文字(.py / .txt)は素のまま返す — docx に化けさせない
        if p.extension().and_then(|e| e.to_str()).is_some_and(is_plain_ext) {
            // Like Euro-Office, a part warns only when the format itself loses
            // everything but the text, and not when the file was already in
            // that format. A part has no status line: the program is told.
            let same_format = self.path.as_ref().and_then(|q| q.extension()).is_some_and(|q| {
                p.extension().is_some_and(|e| e.eq_ignore_ascii_case(q))
            });
            if p.exists() {
                self.keep_version(&p);
            }
            match self.save_text_to(&p) {
                Ok(()) => {
                    if !same_format {
                        self.part_note_not_kept(vec![ui::t!("save_keeps_only_text").to_string()]);
                    }
                    self.path = Some(p.clone());
                    self.dirty = false;
                    self.drop_recover();
                    self.status = ui::tf!(
                        "saved_plain_text",
                        p.file_name().unwrap_or_default().to_string_lossy()
                    )
                    .into();
                }
                Err(e) => self.status = ui::tf!("cant_save", e).into(),
            }
            return;
        }
        if is_odt(&p) {
            self.save_odt(p);
            return;
        }
        self.flush_target();
        // 元のファイルの部品(画像・スタイル・ヘッダー等)を持ち越す。
        // 上書き保存では読み終えてから書く(同じファイルを同時に開かない)
        let original: Option<std::io::Cursor<Vec<u8>>> =
            self.original_plain().map(std::io::Cursor::new);
        // **ネイティブ文書(.adoc)を docx で書き出すときは、テンプレートを
        // 通します**(2026-08-18)。本文は意味だけ、見た目は styles.xml、と
        // いう分け方をそのまま docx に移す。`テンプレート-docx.toml` が
        // あればそちらを使う(書き出し先ごとの書式)。
        // 受け取った docx を保存し直すときは渡さない — 相手のスタイル定義を
        // こちらのテンプレートで上書きしないため
        let (docx_tmpl, tmpl_at) = if self.native {
            let (th, at) = self.template_for("docx");
            (Some(th), at)
        } else {
            (None, None)
        };
        let mut doc_out = self.doc_for_save(docx_tmpl.as_ref());
        // The shapes that stand on a page are put on the first paragraph of their page as
        // anchors, the form a docx holds them in. Without this they were not written at all
        self.note_lost_shape_kinds();
        if !doc_out.shapes.is_empty() {
            doc_out = paper::doc_with_shapes(&doc_out);
        }
        // バージョン履歴: 上書きの前に、いままでの中身を控えとして残す
        if p.exists() {
            self.keep_version(&p);
        }
        let mut report: Option<ooxml::WriteReport> = None;
        // A macro-enabled target (.docm, .dotm) keeps the VBA project of the file it came from
        let target = book::macros::TargetGuard::new(&p);
        let saved = if let Some(pw) = self.encrypt_pw.clone() {
            // The whole zip is the unit of the encryption: it is written into memory first
            let mut plain = Vec::new();
            ooxml::write_with_report(
                &doc_out, original, docx_tmpl.as_ref(), std::io::Cursor::new(&mut plain))
                .and_then(|r| {
                    report = Some(r);
                    ooxml::crypt::encrypt(&plain, &pw)
                })
                .and_then(|enc| {
                    typeset::atomic::save(&p, |mut f| {
                        use std::io::Write as _;
                        f.write_all(&enc).map_err(|e| e.to_string())
                    })
                })
        } else {
            typeset::atomic::save(&p, |f| {
                report = Some(ooxml::write_with_report(
                    &doc_out, original, docx_tmpl.as_ref(), std::io::BufWriter::new(f))?);
                Ok(())
            })
        };
        drop(target);
        match saved {
            Ok(_) => {
                // What the docx could not hold goes to the notes, and the status line says so
                // (Python's `unsupported` and the program's `get_warnings` read the notes)
                let mut written_lost = false;
                for n in report.map(|r| r.notes).unwrap_or_default() {
                    written_lost = true;
                    let n = SharedString::from(n);
                    if !self.notes.contains(&n) {
                        self.notes.push(n);
                    }
                }
                let caveat = if written_lost {
                    ui::t!("docx_not_written_listed")
                } else if !self.notes.iter().any(|n| n.contains(" × ")) {
                    // Notes about a font or the like are no loss of the file. Only the
                    // elements the reader dropped ("name × count") are said here
                    ""
                } else {
                    // 読めなかった要素は本文から消えている。黙って保存しない
                    ui::t!("elements_not_read_not")
                };
                let enc_note =
                    if self.encrypt_pw.is_some() { ui::t!("encrypted") } else { "" };
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                // **ネイティブ文書から作った docx は、渡すための形です。**
                // 見た目はスタイル定義の側に入っているので、この writer で
                // 開き直しても直接書式は付いていません。そこを黙らない
                self.status = if docx_tmpl.is_some() {
                    let from = tmpl_at.unwrap_or_else(|| ui::t!("format_use").to_string());
                    ui::tf!("exported_turned_into_style",
                            name, from).into()
                } else {
                    ui::tf!("saved", name, enc_note, caveat).into()
                };
                // **ネイティブ文書からの docx は「書き出し」です。**
                // 原稿は adoc の側にあるので、保存先を docx へ移しません —
                // 移すと、次の Ctrl+S が adoc ではなく docx を上書きします
                if docx_tmpl.is_none() {
                    // 保存先のロックを取り直す(別の名前で保存したときは
                    // 新しいファイルの側を守る。同じ名前なら実質そのまま)
                    self.acquire_lock(&p);
                    self.path = Some(p.clone());
                    self.dirty = false;
                    self.drop_recover();
                }
                Self::note_recent(&p);
            }
            Err(e) => self.status = ui::tf!("cant_save", e).into(),
        }
    }

}

/// Returns the one `.toml` file lying beside the documents (a format-like file).
///
/// Used only to find a format-like file that is not where the lookup reads it.
/// With two or more it cannot tell which, so it returns None.
fn other_pattern(dir: &std::path::Path) -> Option<String> {
    let mut hit = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("toml") {
            continue;
        }
        let name = p.file_name()?.to_string_lossy().to_string();
        if hit.is_some() {
            return None; // 2つ以上ある — 選べない
        }
        hit = Some(name);
    }
    hit
}

/// The words of a header or footer label (Euro-Office's `DrawHeaderEdit` and `DrawFooterEdit`):
/// `first` is the first page of a section that gives it a header of its own, `even` is
/// `Some(true)` on an even page and `Some(false)` on an odd one when the document keeps different
/// odd and even headers, and `section` is the number of the section (from 1) when there are
/// several. The first page wins over the odd and even wording
pub(crate) fn hf_label_text(footer: bool, first: bool, even: Option<bool>, section: Option<usize>) -> String {
    let base = match (footer, first, even) {
        (false, true, _) => ui::t!("hf_first_header"),
        (true, true, _) => ui::t!("hf_first_footer"),
        (false, false, Some(true)) => ui::t!("hf_even_header"),
        (true, false, Some(true)) => ui::t!("hf_even_footer"),
        (false, false, Some(false)) => ui::t!("hf_odd_header"),
        (true, false, Some(false)) => ui::t!("hf_odd_footer"),
        (false, false, None) => ui::t!("hf_header"),
        (true, false, None) => ui::t!("hf_footer"),
    };
    match section {
        Some(n) => ui::tf!("hf_section", base, n),
        None => base.to_string(),
    }
}

/// "top,left,bottom,right" in mm, as `last_margins` is kept in the settings file
pub(crate) fn parse_margins(t: &str) -> Option<[f32; 4]> {
    let v: Vec<f32> = t.split(',').filter_map(|p| p.trim().parse().ok()).collect();
    <[f32; 4]>::try_from(v).ok().filter(|m| m.iter().all(|x| x.is_finite() && *x >= 0.0))
}

/// Borrows a list of folders as the slices the engine's lookup takes
fn dirs_ref(v: &[PathBuf]) -> Vec<&std::path::Path> {
    v.iter().map(|p| p.as_path()).collect()
}

/// A View tab setting that is kept between runs (`settings.toml`, `view_<name>` = `on` or `off`),
/// as Euro-Office keeps the toolbar, status bar, ruler and panels. `default` when there is none;
/// tests never read the settings of the developer
pub(crate) fn view_setting(name: &str, default: bool) -> bool {
    if cfg!(test) {
        return default;
    }
    match ui::settings::get(&format!("view_{name}")).as_deref() {
        Some("off") => false,
        Some("on") => true,
        _ => default,
    }
}

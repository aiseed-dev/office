//! main.rs からの純移動(2026-08-06 の分割)。挙動は変えない。

use crate::*;

/// Python の真偽(True / False)
fn py_bool(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

/// セル1つを Python の値として書く(記録の `value = [[…]]` の材料)。
/// **式は "=…" の字で書く** — 値を焼き付けず、入れ直せば式のまま入る
fn py_cell(c: Option<&book::Cell>) -> String {
    let Some(c) = c else { return "None".into() };
    if let Some(f) = &c.formula {
        return format!("{:?}", format!("={f}"));
    }
    match &c.value {
        book::Value::Empty => "None".into(),
        book::Value::Number(n) => {
            if (n - n.round()).abs() < f64::EPSILON && n.abs() < 1e15 {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            }
        }
        book::Value::Bool(b) => py_bool(*b).into(),
        // 誤りの値は**字として**入れる(=DIV/0! を書き戻すと式になってしまう)
        book::Value::Error(e) => format!("{e:?}"),
        book::Value::Text(s) => format!("{s:?}"),
        // Only formulas make moments with a zone, so this is not reached; the
        // shown text is the safe fallback
        v @ book::Value::Zoned { .. } => format!("{:?}", v.display()),
    }
}


/// 共通の命令(`ui::appcmd`)が触る面。**欄はここから増やさない** —
/// 命令を1つ移すたびに、あちらの trait と一緒に1つずつ増やす
/// ファイルのページの共通の腕が触る面(統合の段8 の3)。
impl ui::filemenu::FileScreen for Calc {
    fn tab_to_prev(&mut self) {
        self.tab = self.prev_tab;
    }
    fn set_file_view(&mut self, v: u8) {
        self.file_view = v;
    }
    fn protect_page(&mut self) -> bool {
        self.file_view = 5;
        true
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
        self.dirty || self.shape_text_unsettled()
    }
    fn new_file(&mut self) -> bool {
        self.new_book()
    }
    /// **フォルダを開き直す。** 文章の画面と同じ物
    /// (手引き `docs/ja/commands/ファイル/フォルダーを開く.adoc`)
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

impl ui::appcmd::Screen for Calc {
    fn zoom_mut(&mut self) -> &mut f32 {
        &mut self.zoom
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

impl Calc {
    /// run_cmd が処理できる id。**リボンの ready はこの表の中に限る**
    /// (試験で突き合わせる。合っていないボタンは「押せるのに何もしない」嘘になる)
    #[allow(dead_code)] // wiring_tests(cfg(test))が使う
    pub(crate) const HANDLED: &'static [&'static str] = &[
        "open", "save", "undo", "redo", "selectall", "pdf",
        "copy", "cut", "paste",
        "bold", "italic", "underline", "borders", "fillparag", "fontcolor", "copystyle",
        "fontcolor-now", "fillparag-now", "remove-arrows-now", "merge-now", "borders-now", "currency-now", "subscript-now",
        "align-left", "align-center", "align-right",
        "comma", "currency", "percents", "digit-inc", "digit-dec", "clear",
        "strikeout", "top", "middle", "bottom", "wrap", "incfont", "decfont",
        "cell-ins", "cell-del", "insrow", "inscol", "format-menu", "paste-menu", "sum-menu",
        "fill-menu", "dir-menu", "fill-up", "fill-left", "fill-series",
        "margins-menu", "orient-menu", "size-menu", "area-menu", "chart-menu", "zoom-menu", "names-menu",
        "merge", "custom-sort", "sort-asc", "sort-desc",
        "rem-duplicates", "setfilter", "clear-filter",
        "fill-num", "freeze", "show-formulas", "show-gridlines",
        "fn-math", "fn-text", "fn-logical", "fn-recent",
        "sum", "average", "count", "max", "min",
        "data-validation", "dv-mark", "condformat", "defname", "split", "scenario",
        "final-mark", "forecast", "pivot-chart",
        "pageorient", "pagesize", "pagemargins", "printarea",
        "inschart", "insimage", "inshyperlink", "replace",
        "changecase", "format", "cell-format", "fontname", "fontsize",
        "phonetic-show", "phonetic-edit", "phonetic-menu", "phonetic-dlg",
        "fn-datetime", "fn-lookup", "fn-financial", "fn-more",
        "scale", "pagebreak", "fit-pages", "printarea-add", "show-breaks", "printtitles", "print-gridlines", "print-headings",
        "data-from-text", "text-column", "goal-seek", "data-external-links",
        "insshape", "instext", "inssparkline", "python", "co-addcomment",
        "trace-prec", "trace-dep", "remove-arrows", "insrecommend",
        "instable", "large-table", "table-tpl", "inssymbol", "pivot-insert", "pivot-fields",
        "pivot-refresh", "pivot-refresh-all", "pivot-source", "pivot-select", "pivot-chart",
        "pivot-totals", "pivot-subtotals", "pivot-blank", "pivot-layout", "pivot-style",
        "pivot-showas", "datatable", "track-changes",
        "td-header", "td-total", "td-band-row", "td-band-col",
        "td-first", "td-last", "td-filter",
        "group", "ungroup", "hide-details", "show-details", "subtotal",
        "insequation", "insslicer", "inscheckbox",
        // 図形の並べ替え・整列・結合(2026-08-29。腕は前からあり、
        // 右クリックのメニューからしか届いていませんでした)
        "img-movefrwd", "img-movebkwd", "img-align", "shapes-merge", "img-group",
        "coauth-mode", "co-delcomment", "co-showcomment", "co-chat",
        "co-history",
        // View tab: Macros and recording
        "macros", "macros-record", "macros-pause",
        "prot-doc", "prot-book", "prot-range", "prot-encrypt", "prot-sign",
        "view-normal", "view-pagebreak",
        "zoom-in", "zoom-out", "zoom100", "ui-bigger", "ui-smaller", "formula-bar", "show-toolbar", "show-headings", "show-zeros",
        // 左右のパネル(2026-08-15)
        "show-left", "show-right", "terminal",
        "subscript", "align-just", "align-dist", "text-orient", "calc-mode",
        "td-torange", "td-resize", "rtl-sheet", "direction",
        "colorschemas", "darkmode",
        "insert-function", "cell-styles", "sheet-view", "watch", "edit-header", "calc-mode-toggle",
        "cell-lock", "cell-hide-formula", "prot-allow", "recover", "recover-every", "csv-kind",
        "autofit-col", "autofit-row", "paste-name", "flash-fill",
        "read-only-rec",
        "pen", "highlighter", "eraser", "draw-select",
    ];

    /// 範囲の呼び名(1セルなら G4、広ければ G4:H8)。埋めの報せは
    /// **数ではなく場所を言う** — 「4 セル」だけでは、5つ選んだ人が
    /// 1つ漏れたと読む(発注者 2026-08-14。元のセルは数えないため)
    pub(crate) fn range_label(a: Pos, b: Pos) -> String {
        if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) }
    }

    /// フィルハンドルの実体 — 元の選択 (a,b) を to まで写す(下か右)。
    /// 元の塊を繰り返し写し、式は写した距離ぶんずれる(本家と同じ)。
    /// `invert` = Ctrl を押しながら引いた(裏返し): 連続データ ↔ 写し。
    /// **既定は連続データ**(1 を引けば 2,3,4 — 発注者確定 2026-08-14)
    pub(crate) fn fill_handle_apply(&mut self, a: Pos, b: Pos, to: Pos, invert: bool) {
        self.commit();
        // The cells that are filled: any locked one refuses all (Euro-Office, a protected sheet),
        // and the fill must not cut an array formula in two (CannotChangeFormulaArray)
        let (d0, d1) = if to.row > b.row {
            (Pos::new(b.row + 1, a.col), Pos::new(to.row, b.col))
        } else {
            (Pos::new(a.row, b.col + 1), Pos::new(b.row, to.col))
        };
        if (self.sheet().protected || self.part_ro()) && (d0.row..=d1.row).any(|r| (d0.col..=d1.col).any(|c| self.cell_locked(Pos::new(r, c)))) {
            self.refuse_locked();
            return;
        }
        if self.range_cuts_array(d0, d1) {
            self.status = ui::t!("cant_change_array").into();
            return;
        }
        // On a large table the cells are collected and put together, or refused together
        let large = self.is_large();
        let sh = &self.book.sheets[self.active];
        let mut put: Vec<(Pos, Cell)> = Vec::new();
        let mut ph: Vec<(Pos, Option<Pos>)> = Vec::new();
        let mut n = 0usize;
        // **連続データ(オートフィル)**: 元が全部数で2つ以上あり、間隔が
        // 一定なら、写すのではなく**続きを作る**(1,2 → 3,4,5…。本家と同じ)。
        // 1つだけ・式・文字は写す(本家の既定と同じ)
        // 数のドラッグは**連続データが既定**(発注者確定 2026-08-14 —
        // 1 を引けば 2,3,4)。写したいときは Ctrl(裏返し)。
        // 判定はリボンの「フィル」と同じ [`number_series`]
        let series_of = |vals: &[Option<book::Cell>]| -> Option<(f64, f64)> {
            if invert {
                return None;
            }
            number_series(vals)
        };
        if to.row > b.row {
            let h = b.row - a.row + 1;
            for c in a.col..=b.col {
                let srcs: Vec<Option<book::Cell>> =
                    (a.row..=b.row).map(|r| crate::util::shown(sh, Pos::new(r, c)).map(|x| x.into_owned())).collect();
                let series = series_of(&srcs);
                for r in b.row + 1..=to.row {
                    let src_r = a.row + (r - a.row) % h;
                    let src = srcs[(src_r - a.row) as usize].clone();
                    let p = Pos::new(r, c);
                    let mut cell = match &src {
                        Some(s) => s.clone(),
                        None => {
                            let fmt = crate::util::shown(sh, p).map(|c| c.fmt.clone()).unwrap_or_default();
                            Cell { formula: None, value: Value::Empty, fmt }
                        }
                    };
                    if let Some((last, step)) = series {
                        cell.value = Value::Number(last + step * (r - b.row) as f64);
                        cell.formula = None;
                    } else if let Some(f) = src.as_ref().and_then(|s| s.formula.as_ref()) {
                        cell.formula =
                            Some(book::offset_refs(f, (r - src_r) as i64, 0));
                    }
                    put.push((p, cell));
                    ph.push((p, if series.is_some() { None } else { Some(Pos::new(src_r, c)) }));
                    n += 1;
                }
            }
        } else if to.col > b.col {
            let w = b.col - a.col + 1;
            for r in a.row..=b.row {
                let srcs: Vec<Option<book::Cell>> =
                    (a.col..=b.col).map(|c| crate::util::shown(sh, Pos::new(r, c)).map(|x| x.into_owned())).collect();
                let series = series_of(&srcs);
                for c in b.col + 1..=to.col {
                    let src_c = a.col + (c - a.col) % w;
                    let src = srcs[(src_c - a.col) as usize].clone();
                    let p = Pos::new(r, c);
                    let mut cell = match &src {
                        Some(s) => s.clone(),
                        None => {
                            let fmt = crate::util::shown(sh, p).map(|c| c.fmt.clone()).unwrap_or_default();
                            Cell { formula: None, value: Value::Empty, fmt }
                        }
                    };
                    if let Some((last, step)) = series {
                        cell.value = Value::Number(last + step * (c - b.col) as f64);
                        cell.formula = None;
                    } else if let Some(f) = src.as_ref().and_then(|s| s.formula.as_ref()) {
                        cell.formula =
                            Some(book::offset_refs(f, 0, (c - src_c) as i64));
                    }
                    put.push((p, cell));
                    ph.push((p, if series.is_some() { None } else { Some(Pos::new(r, src_c)) }));
                    n += 1;
                }
            }
        }
        if large {
            if let Err(why) = self.large_apply(put) {
                self.status = why.into();
                return;
            }
        } else {
            self.checkpoint();
            for (p, cell) in put {
                self.book.sheets[self.active].set(p, cell);
            }
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        // 埋めた所までが選択になる(本家と同じ — 続けてもう一度引ける)
        self.anchor = Some(to);
        self.cursor = a;
        self.sync_input();
        let _ = n;
        let dst = if to.row > b.row {
            (Pos::new(b.row + 1, a.col), Pos::new(to.row, b.col))
        } else {
            (Pos::new(a.row, b.col + 1), Pos::new(b.row, to.col))
        };
        self.status = ui::tf!(
            "copied_3",
            Self::range_label(a, b),
            Self::range_label(dst.0, dst.1)
        )
        .into();
    }

    /// フィルハンドルのダブルクリック — 隣の列の長さに合わせて下へ写す。
    /// 左隣(空なら右隣)の途切れる手前まで(本家と同じ)
    pub(crate) fn fill_handle_auto(&mut self) {
        let (a, b) = self.sel_rect();
        let sh = &self.book.sheets[self.active];
        let has = |r: u32, c: u32| {
            crate::util::shown(sh, Pos::new(r, c))
                .map(|x| x.formula.is_some() || !matches!(x.value, Value::Empty))
                .unwrap_or(false)
        };
        let probe = |col: u32| -> Option<u32> {
            if !has(a.row, col) {
                return None;
            }
            let mut r = a.row;
            while has(r + 1, col) {
                r += 1;
            }
            (r > b.row).then_some(r)
        };
        let target = if a.col > 0 { probe(a.col - 1) } else { None };
        let target = target.or_else(|| probe(b.col + 1));
        match target {
            Some(last) => self.fill_handle_apply(a, b, Pos::new(last, b.col), false),
            None => {
                self.status =
                    ui::t!("no_neighbouring_column_take").into();
            }
        }
    }

    /// 見た目だけを変える操作(保護の「セルの書式設定」を許すと通る)
    pub(crate) const FORMAT_CMDS: &'static [&'static str] = &[
        "bold", "italic", "underline", "strikeout", "subscript", "subscript-now",
        "fontname", "fontsize", "incfont", "decfont", "fontcolor", "fillparag",
        "fontcolor-now", "fillparag-now", "borders", "borders-now", "currency-now", "align-left", "align-center", "align-right", "align-just", "align-dist",
        "top", "middle", "bottom", "wrap", "text-orient",
        "comma", "currency", "percents", "digit-inc", "digit-dec",
        "numfmt", "format", "cell-format", "cell-styles", "copystyle",
    ];

    /// **一覧・パレットが開くボタン。** リボンは ▾ を添え、押すと
    /// [`Calc::pop_anchor`] の場所(押したボタンの真下)に開く。試験もこの
    /// 一覧を使って「どのボタンから開いても押した所に出るか」を確かめる
    /// (位置の直書きが6箇所残っていた。2026-08-08 実機の一巡点検で発見)。
    ///
    /// 腕の目印: `self.pick =` / `menu_at` / `border_pal` を立てる物だけ。
    /// 何も開かない即時動作に ▾ を出さない(嘘の ▾ が16個あった。
    /// 2026-08-14 の数え直しで除去)。小窓が開く物は [`Self::DIALOG_IDS`]。
    pub(crate) const MENU_IDS: &'static [&'static str] = &[
        "fontname", "fontsize", "changecase", "format", "fontcolor",
        "fillparag", "freeze", "condformat", "colorschemas", "insshape",
        "table-tpl", "inssymbol", "pagebreak", "fit-pages",
        "recover", "recover-every", "text-orient", "sheet-view", "cell-styles",
        // コメントは「表示のしかた」も「どこまで消すか」も一覧で選ぶ
        "co-showcomment", "co-delcomment",
        "pivot-style", "pivot-fields",
        // 格子パレット(border_pal)。真下に落ちるので ▾ の側
        "borders",
        "merge", "prot-allow", "co-history",
        "insslicer", "edit-header", "paste-name", "csv-kind", "defname",
        "currency", "scenario",
        // 消去(すべて/書式/数式と値/コメント)とセルの挿入・削除
        // (右へ/下へ/行全体/列全体)は一覧から選ぶ
        "clear", "cell-ins", "cell-del",
        // 推奨グラフは種類の一覧が真下に開く
        "insrecommend",
        // Layout tab: lists of margins, orientation, size and print area
        "pagemargins", "pageorient", "pagesize", "printarea",
        // Insert tab: the Chart button lists the kinds
        "inschart",
        // Formula tab: the Remove Arrows and Calculation lists
        "remove-arrows", "calc-mode",
        // Formula tab: each function category lists its functions
        "fn-recent", "fn-financial", "fn-logical", "fn-text", "fn-datetime", "fn-lookup",
        "fn-math", "fn-more",
    ];

    /// **小窓が開くボタン。** リボンは … を添える(メニュー項目末尾の
    /// 「…」=「続きの画面がある」の古い約束と同じ)。押すと入力や複数項目の
    /// 画面が開き、続きの操作が要る。
    ///
    /// 腕の目印: `self.prompt =` / `fn_dlg` / `dv_dlg` / `fmt_panel`
    /// を立てる物だけ。この旗の総和が [`Self::dialog_open`] —
    /// 印と「小窓中はリボン無効」が同じ一覧を見る(ずれると嘘になる)。
    pub(crate) const DIALOG_IDS: &'static [&'static str] = &[
        "insert-function", "cell-format", "data-validation", "custom-sort",
        "python", "prot-encrypt", "co-chat", "instext", "insequation",
        "td-resize", "subtotal", "datatable", "forecast",
        "co-addcomment", "text-column", "goal-seek", "inshyperlink", "large-table", "phonetic-edit",
    ];

    /// シートの保護中でも通す操作(見るだけ・保存・保護の操作そのもの)
    pub(crate) const PROTECTED_OK: &'static [&'static str] = &[
        "open", "save", "pdf", "selectall", "undo", "redo", "macros", "macros-pause",
        "freeze", "show-formulas", "show-gridlines",
        "setfilter", "clear-filter",
        "trace-prec", "trace-dep", "remove-arrows", "pivot-select",
        "coauth-mode", "co-showcomment", "co-chat", "co-history",
        "prot-doc", "prot-book", "prot-range", "prot-encrypt", "prot-sign",
        "view-normal", "view-pagebreak",
        "recover", "recover-every", "csv-kind", "autofit-col", "autofit-row",
        "read-only-rec",
        // 「許可する操作」は保護中にこそ触る。**鍵を掛けていないので
        // 隠す意味も無い** — 保護は事故止めであって錠前ではない(DESIGN)
        "prot-allow",
    ];

    /// ピボットの上では締める操作(本家 Toolbar.js の editPivot ロックと同じ顔ぶれ:
    /// オートフィルタ・結合・ハイパーリンク・テーブル・入力規則・重複削除)。
    /// ピボットは polars が置いた「その時の値」— この上で表を組み替えると壊れる
    pub(crate) const PIVOT_LOCKED: &'static [&'static str] = &[
        "setfilter", "merge", "inshyperlink", "instable", "data-validation", "rem-duplicates",
    ];

    /// What a large-table sheet refuses (it has no per-cell format, merge, comment or link).
    /// The ribbon dims these buttons there, and `run_cmd` and `fmt` refuse them with one
    /// reason. The conditional formatting dialog is locked too: the rules measure their
    /// whole range at every redraw, which is too slow over a million rows.
    pub(crate) const LARGE_LOCKED: &'static [&'static str] = &[
        "merge", "copystyle", "instable", "table-tpl", "inshyperlink", "ins-link",
        "co-addcomment", "addcomment", "condformat", "cell-lock", "cell-hide-formula",
        "direction",
        // These put a formula, or read the cells of the selection (a large table has none)
        "sum", "autosum", "average", "count", "max", "min", "insert-function",
        "fn-math", "fn-text", "fn-logical", "fn-recent", "fn-datetime", "fn-lookup",
        "fn-financial", "fn-more", "flash-fill", "scenario", "subtotal", "text-column",
        "rem-duplicates", "goal-seek", "forecast", "datatable", "pivot-insert", "py-line",
        // No cell colours to sort by, and slicers are not built for a large table
        "sort-fill-top", "sort-font-top", "insslicer",
    ];

    /// Does a large-table sheet refuse this command? True for [`Self::LARGE_LOCKED`] and for
    /// every command that sets the format of cells ([`Self::FORMAT_CMDS`]).
    pub(crate) fn large_locked(id: &str) -> bool {
        Self::LARGE_LOCKED.contains(&id)
            || id.starts_with("td-")
            || (Self::FORMAT_CMDS.contains(&id) && !Self::LARGE_NUMBER_FORMAT.contains(&id))
    }

    /// The commands that set the number format. A large table has one number format for each
    /// column, and these set it for the columns of the selection.
    pub(crate) const LARGE_NUMBER_FORMAT: &'static [&'static str] =
        &["numfmt", "comma", "currency", "percents", "digit-inc", "digit-dec", "format"];

    /// With a single cell selected, selects the block of filled cells around it
    /// (what Excel and Euro-Office take for the table's range). Nothing happens
    /// when a range is already selected or the cell is empty.
    pub(crate) fn select_current_region(&mut self) {
        if self.anchor.is_some() {
            return;
        }
        let filled = |sh: &book::Sheet, r: u32, c: u32| {
            crate::util::shown(sh, Pos::new(r, c)).is_some_and(|x| !x.editable().trim().is_empty())
        };
        let at = self.cursor;
        let sh = self.sheet();
        if !filled(sh, at.row, at.col) {
            return;
        }
        let (mut r0, mut r1, mut c0, mut c1) = (at.row, at.row, at.col, at.col);
        loop {
            let mut grew = false;
            let (lo_r, hi_r, lo_c, hi_c) = (r0.saturating_sub(1), r1 + 1, c0.saturating_sub(1), c1 + 1);
            if r0 > 0 && (lo_c..=hi_c).any(|c| filled(sh, r0 - 1, c)) { r0 -= 1; grew = true; }
            if (lo_c..=hi_c).any(|c| filled(sh, hi_r, c)) { r1 += 1; grew = true; }
            if c0 > 0 && (lo_r..=hi_r).any(|r| filled(sh, r, c0 - 1)) { c0 -= 1; grew = true; }
            if (lo_r..=hi_r).any(|r| filled(sh, r, hi_c)) { c1 += 1; grew = true; }
            if !grew || r1 > 1_048_575 || c1 > 16_383 {
                break;
            }
        }
        if (r0, c0) != (r1, c1) {
            self.anchor = Some(Pos::new(r1, c1));
            self.cursor = Pos::new(r0, c0);
            self.sync_input();
        }
    }

    /// 記録に残す書式の操作(id → Python の1行を作る型)。
    /// **Python の口にある物だけ**を記録する — 記録した台本が走らないと
    /// 意味が無いので、口の無い操作は残さない(下の rec_cmd が None を返す)
    /// 表の飾りの**次の姿**(入っていれば切る)。カーソルの居る表の旗を見る
    /// — 表が無ければ「掛ける」から始める(押して何も起きないより素直)
    pub(crate) fn td_next(&self, what: typeset::tabledesign::Deco) -> bool {
        use typeset::tabledesign::Deco;
        let p = self.cursor;
        let Some(t) = self.sheet().tables.iter().find(|t| t.contains(p)) else {
            return true;
        };
        !match what {
            Deco::Header => t.header,
            Deco::BandRow => t.banded_rows,
            Deco::BandCol => t.banded_cols,
            Deco::FirstCol => t.first_col,
            Deco::LastCol => t.last_col,
        }
    }

    fn rec_cmd(&self, id: &str) -> Option<String> {
        // A button that formats the text of a selected shape is not a change of the cells
        if self.text_shape().is_some() && Self::FORMAT_CMDS.contains(&id) {
            return None;
        }
        let (a, b) = self.sel_rect();
        let r = if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) };
        let sheet = self.book.sheets[self.active].name.clone();
        let v = crate::state::sheet_var(&sheet);
        Some(match id {
            // **書式は書かない。** 掛けた後の姿を [`Self::rec_fmt_diff`] が
            // 差分から起こす(2026-08-16)。1つずつ手で書いていたころは
            // 6つしか無く、しかも align の3行は `.api.align` という
            // **Python に無い口**を書いていた — 記録は残るのに走らなかった
            // 表のデザイン。**掛けた後の姿を書く**(入切なので)
            "td-header" | "td-band-row" | "td-band-col" | "td-first" | "td-last" => {
                use typeset::tabledesign::Deco;
                let what = match id {
                    "td-header" => Deco::Header,
                    "td-band-row" => Deco::BandRow,
                    "td-band-col" => Deco::BandCol,
                    "td-first" => Deco::FirstCol,
                    _ => Deco::LastCol,
                };
                format!(
                    "s{v}[{r:?}].table_style({:?}, {})",
                    what.name(),
                    py_bool(self.td_next(what))
                )
            }
            "td-total" => format!("s{v}[{r:?}].add_total_row()"),
            "td-torange" => format!("s{v}[{:?}].unlist()", self.cursor.a1()),
            "read-only-rec" => {
                format!("b.read_only_recommended = {}", py_bool(!self.book.read_only_rec))
            }
            // **利用者がリボンに足したマクロ**も記録する(発注者 2026-08-16
            // 「ユーザー定義のものを含めてすべて記録できないといけない」)
            other if other.starts_with(ribbon::USER_PREFIX) => {
                format!("xw.run_macro({:?})", &other[ribbon::USER_PREFIX.len()..])
            }
            _ => return None,
        })
    }

    /// **書式の差分から記録の行を起こす。** 掛ける前の姿と後の姿を比べ、
    /// 変わった項目だけを Python の1行にする。
    ///
    /// 手で「この命令はこう書く」と並べていくと、必ず抜ける・必ず古くなる。
    /// 差分なら**命令を増やしても記録は勝手に付いてくる** — 太字も
    /// 表示形式も配色の変更も、書式を変えた限りは同じ道を通る。
    ///
    /// 見るのはカーソルのセル1つ(範囲は同じ書式になる前提。範囲の中で
    /// 元がばらばらなら、揃えた結果が記録される — それが掛けた操作の意味)。
    ///
    /// 返りは(行, **全部を言い表せたか**)。表せない項目 — 罫線・字下げ・
    /// 文字の向き・下付き・ロック — が変わっていたら `false` を返す。
    /// **半分書けたものを「書けた」と数えない**(黙って半分だけ走るマクロは、
    /// 走らないマクロより悪い)。判定は field を数えず、**表せた分を写した
    /// 姿と本物を突き合わせる** — 項目が増えても勝手に追いつく
    pub(crate) fn rec_fmt_diff(&self, before: &book::CellFormat) -> (Vec<String>, bool) {
        let after = self.sheet().get(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
        if after == *before {
            return (Vec::new(), true);
        }
        let (a, b) = self.sel_rect();
        let r = if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) };
        let sheet = self.book.sheets[self.active].name.clone();
        let v = crate::state::sheet_var(&sheet);
        let cell = format!("s{v}[{r:?}]");
        let mut out = Vec::new();
        let mut boolean = |name: &str, was: bool, now: bool, font: bool| {
            if was != now {
                let dot = if font { ".font" } else { "" };
                out.push(format!("{cell}{dot}.{name} = {}", py_bool(now)));
            }
        };
        boolean("bold", before.bold, after.bold, true);
        boolean("italic", before.italic, after.italic, true);
        boolean("underline", before.underline, after.underline, true);
        boolean("strike", before.strike, after.strike, true);
        boolean("wrap_text", before.wrap, after.wrap, false);
        boolean("shrink", before.shrink, after.shrink, false);
        boolean("subscript", before.subscript, after.subscript, true);
        boolean("superscript", before.superscript, after.superscript, true);
        boolean("rtl_text", before.rtl_text, after.rtl_text, false);
        boolean("formula_hidden", before.formula_hidden, after.formula_hidden, false);
        // ロックは**裏返して**持っている(既定が「掛かっている」)
        if before.unlocked != after.unlocked {
            out.push(format!("{cell}.locked = {}", py_bool(!after.unlocked)));
        }
        if before.indent != after.indent {
            out.push(format!("{cell}.indent = {}", after.indent));
        }
        if before.rotation != after.rotation {
            match after.rotation {
                Some(d) => out.push(format!("{cell}.rotation = {d}")),
                None => out.push(format!("{cell}.rotation = None")),
            }
        }
        if before.font != after.font {
            match &after.font {
                Some(f) => out.push(format!("{cell}.font.name = {f:?}")),
                None => out.push(format!("{cell}.font.name = None")),
            }
        }
        if before.size_c != after.size_c {
            match after.size_c {
                Some(c) => {
                    let pt = c as f32 / 100.0;
                    let s = if (pt - pt.round()).abs() < 0.005 {
                        format!("{}", pt.round() as i64)
                    } else {
                        format!("{pt}")
                    };
                    out.push(format!("{cell}.font.size = {s}"));
                }
                None => out.push(format!("{cell}.font.size = None")),
            }
        }
        if before.color != after.color {
            match &after.color {
                Some(c) => out.push(format!("{cell}.font.color = {c:?}")),
                None => out.push(format!("{cell}.font.color = None")),
            }
        }
        if before.fill != after.fill {
            match &after.fill {
                Some(c) => out.push(format!("{cell}.color = {c:?}")),
                None => out.push(format!("{cell}.color = None")),
            }
        }
        if before.number_format != after.number_format {
            match &after.number_format {
                Some(f) => out.push(format!("{cell}.number_format = {f:?}")),
                None => out.push(format!("{cell}.number_format = \"General\"")),
            }
        }
        if before.align != after.align {
            match after.align.as_xlsx() {
                Some(x) => out.push(format!("{cell}.align = {x:?}")),
                None => out.push(format!("{cell}.align = None")),
            }
        }
        if before.valign != after.valign {
            match after.valign.as_xlsx() {
                Some(x) => out.push(format!("{cell}.valign = {x:?}")),
                None => out.push(format!("{cell}.valign = None")),
            }
        }
        // **言い表せたかを機械で確かめる。** 書ける項目だけを before に写し、
        // それで after と同じになるなら全部言えている。ならなければ、
        // 言えない項目(罫線・字下げ・回転・下付き・ロック…)が動いている
        let mut wrote = before.clone();
        wrote.bold = after.bold;
        wrote.italic = after.italic;
        wrote.underline = after.underline;
        wrote.strike = after.strike;
        wrote.wrap = after.wrap;
        wrote.shrink = after.shrink;
        wrote.font = after.font.clone();
        wrote.size_c = after.size_c;
        wrote.color = after.color.clone();
        wrote.fill = after.fill.clone();
        wrote.number_format = after.number_format.clone();
        wrote.align = after.align;
        wrote.valign = after.valign;
        wrote.subscript = after.subscript;
        wrote.superscript = after.superscript;
        wrote.rtl_text = after.rtl_text;
        wrote.formula_hidden = after.formula_hidden;
        wrote.unlocked = after.unlocked;
        wrote.indent = after.indent;
        wrote.rotation = after.rotation;
        // 色の由来は set_fmt が色そのものに落とすので、比べる前に揃える
        wrote.color_theme = after.color_theme;
        wrote.fill_theme = after.fill_theme;
        let said_all = wrote == after;
        (out, said_all)
    }

    /// **値の差分から記録の行を起こす。** 掛ける前のセルと後のセルを比べ、
    /// 変わった所を1つの `value =` にまとめる。
    ///
    /// 書式の差分([`Self::rec_fmt_diff`])で拾えない操作 — 消去・並べ替え・
    /// フィル・置き換え・貼り付け — は、**何をしたか**を Python の言葉で
    /// 言い直せない。言い直せないなら**結果を書く**。並べ替えを
    /// `sort()` と書けないのは残念だが、書けないふりをして黙って落とすより、
    /// 走って同じ結果になる方がいい(発注者 2026-08-16
    /// 「マクロはそのとおり動作する必要がある」)。
    ///
    /// 広がりすぎたら諦めて `None` を返す(註が残る)。1つの操作が
    /// 数千の欄を書き替えたなら、それは記録ではなくブックの複製になる。
    pub(crate) fn rec_value_diff(&self, before: &book::Sheet) -> Option<String> {
        let after = self.sheet();
        let mut lo: Option<(u32, u32, u32, u32)> = None;
        let keys: std::collections::BTreeSet<Pos> =
            before.cells.keys().chain(after.cells.keys()).copied().collect();
        for p in keys {
            // A cell that is not there and an empty one (a format only) hold the same
            let of = |c: Option<&book::Cell>| {
                c.map(|c| (c.value.clone(), c.formula.clone())).unwrap_or((book::Value::Empty, None))
            };
            let (x, y) = (of(before.cells.get(&p)), of(after.cells.get(&p)));
            if x == y {
                continue;
            }
            lo = Some(match lo {
                None => (p.row, p.col, p.row, p.col),
                Some((r0, c0, r1, c1)) => {
                    (r0.min(p.row), c0.min(p.col), r1.max(p.row), c1.max(p.col))
                }
            });
        }
        let (r0, c0, r1, c1) = lo?;
        // **広すぎる差分は書かない。** 2000 欄を超えたら、記録ではなく複製
        if (r1 - r0 + 1) as u64 * (c1 - c0 + 1) as u64 > 2000 {
            return None;
        }
        let mut rows = Vec::new();
        for r in r0..=r1 {
            let mut row = Vec::new();
            for c in c0..=c1 {
                row.push(py_cell(after.cells.get(&Pos::new(r, c))));
            }
            rows.push(format!("[{}]", row.join(", ")));
        }
        let sheet = self.book.sheets[self.active].name.clone();
        let v = crate::state::sheet_var(&sheet);
        let a1 = if r0 == r1 && c0 == c1 {
            Pos::new(r0, c0).a1()
        } else {
            format!("{}:{}", Pos::new(r0, c0).a1(), Pos::new(r1, c1).a1())
        };
        Some(format!("s{v}[{a1:?}].value = [{}]", rows.join(", ")))
    }

    /// **本当に変わったか。** 記録が見る所だけを比べる — セルの中身と書式、
    /// 表の性質、印刷の設定。
    ///
    /// `edits` の増分では足りない。あれは `checkpoint()`(戻せるように控えを
    /// 取る)で増えるので、**押しても何も変わらなかった命令まで「変わった」に
    /// 数えていた** — 下揃えのセルにもう一度下揃えを掛ける、空の切り取り板を
    /// 貼る、1セルだけ選んで並べ替える。穴の数え上げで 8 件中 5 件がこれだった
    /// (2026-08-16)。**嘘の宿題は、宿題の一覧を読む気を失わせる。**
    pub(crate) fn sheet_changed(&self, before: &book::Sheet) -> bool {
        let a = self.sheet();
        if a.cells.len() != before.cells.len() {
            return true;
        }
        for (p, c) in &a.cells {
            match before.cells.get(p) {
                None => return true,
                Some(d) => {
                    if c.value != d.value || c.formula != d.formula || c.fmt != d.fmt {
                        return true;
                    }
                }
            }
        }
        if a.tables.len() != before.tables.len() {
            return true;
        }
        for (t, u) in a.tables.iter().zip(&before.tables) {
            let key = |x: &book::TableDef| {
                (
                    x.name.clone(),
                    x.a,
                    x.b,
                    x.header,
                    x.totals,
                    x.banded_rows,
                    x.banded_cols,
                    x.first_col,
                    x.last_col,
                )
            };
            if key(t) != key(u) {
                return true;
            }
        }
        // 図形・画像・コメントは**数だけ**見る。中身までは比べない —
        // 記録はまだそれらを書けないので、有無が分かれば註は出せる
        // The text and its format of a shape (a button of the Home tab on a selected shape)
        if a.shapes_new.iter().zip(&before.shapes_new).any(|(x, y)| x.text != y.text || x.text_fmt != y.text_fmt) {
            return true;
        }
        if (a.shapes_new.len(), a.images.len(), a.images_new.len(), a.comments.len())
            != (
                before.shapes_new.len(),
                before.images.len(),
                before.images_new.len(),
                before.comments.len(),
            )
        {
            return true;
        }
        (
            a.paper_size,
            a.landscape,
            a.print_scale,
            a.fit_to_w,
            a.fit_to_h,
            a.print_gridlines,
            a.print_headings,
            a.margins_mm,
            a.rtl,
            a.protected,
        ) != (
            before.paper_size,
            before.landscape,
            before.print_scale,
            before.fit_to_w,
            before.fit_to_h,
            before.print_gridlines,
            before.print_headings,
            before.margins_mm,
            before.rtl,
            before.protected,
        )
    }

    /// **印刷の設定の差分から記録の行を起こす。** 余白・向き・紙・倍率・
    /// 枠線と見出しの印刷 — レイアウトタブのボタンは巡回するので、
    /// 「押した回数」ではなく**行き着いた姿**を書く
    pub(crate) fn rec_page_diff(&self, before: &book::Sheet) -> Option<String> {
        let a = self.sheet();
        let mut kw: Vec<String> = Vec::new();
        if before.paper_size != a.paper_size {
            match a.paper_size {
                Some(c) => kw.push(format!("paper={c}")),
                None => kw.push("paper=None".into()),
            }
        }
        if before.landscape != a.landscape {
            kw.push(format!("landscape={}", py_bool(a.landscape)));
        }
        if before.print_scale != a.print_scale {
            match a.print_scale {
                Some(s) => kw.push(format!("scale={s}")),
                None => kw.push("scale=None".into()),
            }
        }
        if before.fit_to_w != a.fit_to_w {
            kw.push(match a.fit_to_w {
                Some(v) => format!("fit_to_w={v}"),
                None => "fit_to_w=None".into(),
            });
        }
        if before.fit_to_h != a.fit_to_h {
            kw.push(match a.fit_to_h {
                Some(v) => format!("fit_to_h={v}"),
                None => "fit_to_h=None".into(),
            });
        }
        if before.print_gridlines != a.print_gridlines {
            kw.push(format!("print_gridlines={}", py_bool(a.print_gridlines)));
        }
        if before.print_headings != a.print_headings {
            kw.push(format!("print_headings={}", py_bool(a.print_headings)));
        }
        if before.margins_mm != a.margins_mm {
            kw.push(match a.margins_mm {
                Some((l, r, t, b)) => format!("margins_mm=({l}, {r}, {t}, {b})"),
                None => "margins_mm=None".into(),
            });
        }
        if kw.is_empty() {
            return None;
        }
        let v = crate::state::sheet_var(&self.book.sheets[self.active].name);
        Some(format!("s{v}.set_page_setup({})", kw.join(", ")))
    }

    /// リボンの表からこの命令の名札を引く(記録の註に人の言葉で残すため)。
    /// 見つからなければ id をそのまま返す
    pub(crate) fn cmd_label(id: &str) -> &str {
        ribbon::calc_tabs()
            .iter()
            .flat_map(|t| t.cmds.iter())
            .find(|c| c.id == id)
            .map(|c| c.label)
            .unwrap_or(id)
    }

    /// **操作の記録の入口。** 中身は [`Self::run_cmd_inner`]。
    ///
    /// ここが薄い包みになっているのは「**書けなかった操作を黙って落とさない**」
    /// ため(発注者 2026-08-15 の設計「記録の正直さ」)。前は
    /// `rec_cmd` が `None` を返したら何も残らず、記録した .py は
    /// **やった操作より短いのに、そうとは分からない**台本になっていた。
    ///
    /// 判定は手で分類しない。**走らせて測る** — 中身が変わった
    /// (`edits` が増えた)のに記録が伸びていなければ、それが穴。
    /// この形なら Python の口が増えたとき註が自然に消え、**一覧を手で
    /// 保つ必要がない**(手で保つ表は必ず遅れて嘘になる)。
    /// Whether the look of a part of a cell's text is held as runs (rich text). It is in every
    /// workbook (xlsx, ods, `.sheet.adoc`, a workbook without a name) except a large table, which
    /// has no look inside cells.
    pub(crate) fn keeps_rich_runs(&self) -> bool {
        self.sheet().data.is_none()
    }

    pub fn run_cmd(&mut self, id: &str, cx: &mut Context<Self>) {
        // 操作の記録(始めていれば)。**押す前に取る** — 掛けた後の姿を
        // 書くので、いまの状態から次の姿を組み立てる
        let rec_len = self.rec.as_ref().map(|v| v.len());
        // **意図が書けるならそちらが勝つ。** 書けたら差分は取らない —
        // `table_style(…)` の下に `.font.bold = True` が並ぶと、読む人は
        // どちらが本体か分からなくなるし、掛け直しにもなる
        let mut has_intent = false;
        if self.rec.is_some() {
            if let Some(line) = self.rec_cmd(id) {
                self.rec_line(line);
                has_intent = true;
            }
        }
        // 掛ける前の姿を控える(**掛けた後との差分**が記録の行になる)。
        // 記録していない間は控えない — シートの複製は安くない
        let before = (self.rec.is_some() && !has_intent).then(|| {
            (
                self.sheet().get(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default(),
                self.sheet().clone(),
            )
        });
        let edits_before = self.edits;
        // **本当に変わったか**を控えの姿と突き合わせる。`edits` は
        // `checkpoint()`(戻せるように控えを取る)で増えるので、**押しても
        // 何も変わらなかった命令まで「変わった」に数えていた** — 下揃えの
        // セルにもう一度下揃えを掛ける、空の切り取り板を貼る、1セルだけ
        // 選んで並べ替える。穴の数え上げで 8 件中 5 件がこれだった
        // (2026-08-16。残る本物は図形だけ)
        let snapshot0 = self.rec.is_some().then(|| self.sheet().clone());
        self.run_cmd_inner(id, cx);
        // A command that wrote cells while the box held their old text (Scenario, Flash Fill, …)
        self.refresh_stale_input();
        let changed = match &snapshot0 {
            Some(s) => self.sheet_changed(s),
            None => self.edits > edits_before,
        };
        if let Some((f0, s0)) = before {
            let (lines, said_all) = self.rec_fmt_diff(&f0);
            for line in lines {
                self.rec_line(line);
            }
            // 値が変わっていれば、書式の行があっても**値も**書く。
            // 消去のように両方変える操作があるため
            if let Some(line) = self.rec_value_diff(&s0) {
                self.rec_line(line);
            }
            // 印刷の設定(余白・向き・紙・倍率・枠線と見出し)も同じ控えから
            if let Some(line) = self.rec_page_diff(&s0) {
                self.rec_line(line);
            }
            // 書式に言い表せない動きがあれば、下の穴の註へ落とす
            self.rec_fmt_partial = !said_all;
        }
        if let Some(n) = rec_len {
            let written 
                = self.rec.as_ref().is_some_and(|v| v.len() > n) && !self.rec_fmt_partial;
            self.rec_fmt_partial = false;
            if changed && !written {
                // **穴の印。** この行がそのまま Python の口の宿題になる
                let line = format!(
                    "# この操作はまだ Python で書けません: {}({id})",
                    Self::cmd_label(id)
                );
                self.rec_line(line);
            }
        }
    }

    fn run_cmd_inner(&mut self, id: &str, cx: &mut Context<Self>) {
        // 前に開いていた一覧の注記を落とす。**注記を出す一覧を鍵で閉じると
        // 残り、次に開いた一覧の見出しに前の説明が出ていた**(書体の一覧に
        // 「ピボット 1/4 …」が出た。2026-08-08 実機で見つけた)
        self.pick_note = None;
        // **共通の命令は1本の捌き手へ**(2026-08-19)。同じ id の腕を
        // ここに残すと死ぬので、移したら消す
        if ui::appcmd::run(self, id) {
            return;
        }
        if (self.sheet().protected || self.part_ro()) && !Self::PROTECTED_OK.contains(&id) {
            // **一律に断らない。** 保護のときに何を許すかはシートごとに
            // 決められる(Excel の「許可する操作」)。許した分は通す
            let a = self.sheet().protect_allow.clone();
            let allowed = match id {
                // A read-only part allows nothing that changes the cells
                _ if self.part_ro() => false,
                // ロックの掛け外しは**保護を解いてから**。保護中に許すと
                // 「保護されたシートで自分のロックを外して書く」ができる
                "cell-lock" | "cell-hide-formula" => false,
                _ if Self::FORMAT_CMDS.contains(&id) => a.format_cells,
                "colw" | "hide-col" | "show-col" | "autofit-col" => a.format_cols,
                "rowh" | "hide-row" | "show-row" | "autofit-row" => a.format_rows,
                "inscol" => a.insert_cols,
                "insrow" => a.insert_rows,
                "inshyperlink" | "ins-link" => a.insert_links,
                "delcol" => a.delete_cols,
                "delrow" => a.delete_rows,
                "custom-sort" | "sort-asc" | "sort-desc" => a.sort,
                "setfilter" | "clear-filter" => a.autofilter,
                _ if id.starts_with("pivot-") => a.pivot,
                // 中身を書き換えるものは、選んだ範囲のロックを見る
                _ => !self.sel_locked(),
            };
            if !allowed {
                self.refuse_locked();
                cx.notify();
                return;
            }
        }
        if self.sheet().data.is_some() && Self::large_locked(id) {
            self.status = ui::t!("not_available_large_table").into();
            cx.notify();
            return;
        }
        if Self::PIVOT_LOCKED.contains(&id) && self.pivot_at(self.cursor).is_some() {
            self.status =
                ui::t!("not_available_pivot_table").into();
            cx.notify();
            return;
        }
        match id {
            "open" => self.open_dialog(cx),
            // The sheet that is shown becomes a large table, or (when it is one) gets
            // another file name
            "phonetic-show" => self.phonetic_show_cmd(),
            "phonetic-edit" => self.phonetic_edit_cmd(),
            "phonetic-dlg" => self.open_phonetic_dlg(),
            "large-table" => {
                let i = self.active;
                self.open_large_dialog(i);
            }
            "save" => self.save(false, cx),
            // The same path as Ctrl+Z / Ctrl+Y (also while the Python editor is open)
            "undo" => self.undo_now(),
            "redo" => self.redo_now(),
            "selectall" => self.select_all_now(),
            "copy" => self.copy_now(cx),
            "cut" => self.cut_now(cx),
            "paste" => self.paste_now(cx),
            // 罫線 — **日本の帳票の本体**。一覧から辺とペン(線種・色)を選ぶ
            "borders" => {
                self.commit();
                let at = self.pop_anchor();
                // アイコンの格子パレット(発注者 2026-08-08)。掛けても閉じない
                self.border_pal = Some(at);
                self.border_sub = None;
                self.border_style_only = false;
            }
            // 書式のコピー(刷毛)。いまのセルの書式を持ち、次に押した先へ塗る
            "copystyle" => self.cmd_copystyle(),
            // With a part of the text selected in the cell being edited, these buttons format that
            // part: runs of rich text (see `fmt`), as in every workbook. Otherwise the whole cell
            "bold" => self.fmt_toggle(|f| f.bold, |f, on| f.bold = on),
            "italic" => self.fmt_toggle(|f| f.italic, |f, on| f.italic = on),
            "underline" => self.fmt_toggle(|f| f.underline, |f, on| f.underline = on),
            "strikeout" => self.fmt_toggle(|f| f.strike, |f, on| f.strike = on),
            // 縦の揃えと折り返し
            "top" => self.fmt_toggle(|f| f.valign == book::VAlign::Top, |f, on| f.valign = if on { book::VAlign::Top } else { book::VAlign::Bottom }),
            "middle" => self.fmt_toggle(|f| f.valign == book::VAlign::Middle, |f, on| f.valign = if on { book::VAlign::Middle } else { book::VAlign::Bottom }),
            "bottom" => self.fmt(|f| f.valign = book::VAlign::Bottom),
            "wrap" => self.fmt_toggle(|f| f.wrap, |f, on| f.wrap = on),
            // 文字の大きさの +/−。**一覧の17個を1段ずつ辿る**(±1pt ではない —
            // 本家もそう動く)。半端な値は動く向きの隣の一覧値へ寄り、端では止まる
            "incfont" | "decfont" => self.cmd_incfont(id),
            "align-left" => self.fmt_toggle(|f| f.align == HAlign::Left, |f, on| f.align = if on { HAlign::Left } else { HAlign::General }),
            "align-center" => self.fmt_toggle(|f| f.align == HAlign::Center, |f, on| f.align = if on { HAlign::Center } else { HAlign::General }),
            "align-right" => self.fmt_toggle(|f| f.align == HAlign::Right, |f, on| f.align = if on { HAlign::Right } else { HAlign::General }),
            // 均等割付(字をセルの幅いっぱいに散らす)。両端揃えと違って
            // 折り返しは要らない — 1行の中で字の間を開ける
            "align-dist" => self.fmt(|f| f.align = HAlign::Distribute),
            // 表示形式
            // Euro-Office: the main button of Comma Style gives two decimals (25 shows as 25.00)
            "comma" => self.fmt(|f| f.number_format = Some("#,##0.00".into())),
            // セルの挿入・削除。何をずらすかを一覧から選ぶ(Excel と同じ4択)。
            // 選んだ範囲の大きさぶん動く
            "cell-ins" | "cell-del" => self.cmd_cell_ins(id),
            // 一覧と右クリックから来る実体。run_cmd を通すので操作の記録に残る
            "inscell-right" | "inscell-down" | "delcell-left" | "delcell-up" => {
                self.shift_cells(id)
            }
            "insrows" => self.whole_lines(true, true),
            "delrows" => self.whole_lines(false, true),
            "inscols" => self.whole_lines(true, false),
            "delcols" => self.whole_lines(false, false),
            "clear-all" | "clear-formats" | "clear-formulas_and_values" | "clear-comment"
            | "clear-link" => self.clear_kind(&id["clear-".len()..]),
            "insrow" if !self.large_line_cmd(true, true) => self.whole_lines(true, true),
            "inscol" if !self.large_line_cmd(true, false) => self.whole_lines(true, false),
            "insrow" | "inscol" => {}
            // 小数点以下の桁
            "digit-inc" => self.decimals(1),
            "digit-dec" => self.decimals(-1),
            // 消去。何を消すかを一覧から選ぶ(すべて/書式/数式と値/コメント)
            "clear" => self.cmd_clear(),
            // フィル(下方向)。式は相対参照がずれ、$ は止まる。
            // 書式も一緒に写す(帳票の列は書式ごと揃える)。
            // `fill-num`(リボンのフィル)は、上に並ぶ数が連続していれば
            // 続きの数を埋める。`fill-down`(Ctrl+D)はいつも写す
            "fill-num" | "fill-down" => self.cmd_fill_num(id),
            // Fill Up and Fill Left (the Fill menu of the Home tab, as in Euro-Office). With
            // several rows (columns) selected the last row (column) is copied to the ones
            // above (to the left); with one the row below (column to the right) is copied.
            // Relative references move by the distance and `$` ones stay, as in Fill Down.
            "fill-series" => self.open_series(),
            "fill-up" | "fill-left" => self.cmd_fill_up(id),
            // 右へコピー(Ctrl+R)。リボンには無い — 鍵盤の道だけ。
            // fill-num(下へ)の姉妹で、先頭列を右へ写す。式は相対参照が
            // 列方向にずれ、$ は止まる(offset_refs が同じ規則で見る)
            "fill-right" => self.cmd_fill_right(),
            // 塗りつぶし。黄 → 水色 → 解除(色を選ぶ小窓がまだ無い)
            // 結合は本家の4択(結合して中央/横方向/結合だけ/解除)
            "merge" => self.cmd_merge(),
            // 表示。**値は変えない** — 見え方だけの話
            "show-formulas" => self.show_formulas = !self.show_formulas,
            // 帳票を PDF に。画面に見えているもの(値・書式・罫線)を写す
            "pdf" => self.save_pdf(cx),
            "show-gridlines" => {
                self.checkpoint();
                self.gridlines = !self.gridlines;
                self.store_sheet_view();
            }
            // ウィンドウ枠の固定。カーソルの上と左を留める。もう一度で解く
            // オートフィルタ。範囲に▼を張る/外す(トグル)。**中身は変えない**
            "setfilter" => self.cmd_setfilter(),
            "clear-filter" => self.cmd_clear_filter(),
            // 印刷の設定。モデルに置き、保存で原文へ織り込み、PDF が従う。
            // どれもシートの控えで1手戻せる
            "pageorient" => self.cmd_pageorient(),
            "pagesize" => self.cmd_pagesize(),
            "pagemargins" => self.open_page_setup(),
            // The Layout tab's lists (Euro-Office: Margins, Orientation, Size and Print
            // area open a list under the button). The commands above stay the direct
            // actions that Python and the keyboard use.
            // The View tab's Zoom combo box: the usual percentages under it
            "zoom-menu" => self.cmd_zoom_menu(),
            "chart-menu" => {
                self.commit();
                self.chart_menu();
            }
            // Named ranges: Name manager, Define name, Paste name (Euro-Office's list)
            "names-menu" => self.cmd_names_menu(),
            "margins-menu" | "orient-menu" | "size-menu" | "area-menu" => self.cmd_margins_menu(id),
            "printarea" => self.cmd_printarea(),
            // 大文字小文字。選択の英字に小文字があれば大文字へ、無ければ小文字へ
            // 大文字小文字の変更。本家は5択のサブメニュー —
            // **図形の並べ替えと整列。** 中身は右クリックの図形メニューと
            // 同じ物です(2026-08-29)。腕はあったのに、リボンの札だけが
            // 灰色で届きませんでした
            "img-movefrwd" | "img-movebkwd" => self.cmd_img_movefrwd(id),
            // 束ねる / 束を解く(同じ札で入切。本家と同じ)
            "img-group" => {
                self.commit();
                self.shape_group();
            }
            "img-align" | "shapes-merge" => self.cmd_img_align(id),
            // 大小のトグルだけの仮実装をやめ、一覧から選ぶ
            "changecase" => {
                self.commit();
                let at = self.pop_anchor();
                self.pick_kind = "changecase";
                self.pick = Some((menu(&case_modes()), at));
            }
            // 数値の書式・セルのスタイル: 書式の小窓(道具箱)を開く
            // 数値の書式。本家のドロップダウン相当の一覧(その他=コード直打ち)
            "format" => self.cmd_format(),
            // セルの書式設定のパネル。開いているときにもう一度押すと閉じます
            "cell-format" => self.cmd_cell_format(),
            // 書体: 打つほど絞られるコンボ(照合は日本語名と英語名の両方)。
            // 一覧に無い書体名も打てる。一覧は各項をその書体で描く(view.rs)
            "fontname" => self.cmd_fontname(),
            // 大きさ: 一覧は共通の表(sizes_with)。ブックの標準は見た目の元
            // (booktmpl)が繋がったら差し込む — いまは指定なしで Excel の並び。
            // 自由入力(打った数)は 4〜409pt・0.5 刻みに黙って丸める。
            // 丸めは画面の入力だけ(apply_pick)
            "fontsize" => self.cmd_fontsize(),
            // データタブ: Python 裏方と道具
            "data-from-text" => {
                self.commit();
                self.import_text_dialog(cx);
            }
            "python" => {
                self.commit();
                self.prompt = Some(("py", Editor::new("")));
            }
            // 参照のトレース。矢印の代わりに**セルを光らせる**(見え方だけ)
            "trace-prec" => self.cmd_trace_prec(),
            "trace-dep" => self.cmd_trace_dep(),
            // The main part of the split button: all arrows go at once
            "remove-arrows-now" => {
                if self.trace.is_empty() {
                    self.status = ui::t!("no_trace_arrows_showing").into();
                } else {
                    self.trace.clear();
                    self.status = ui::t!("trace_cleared").into();
                }
            }
            "remove-arrows" => self.cmd_remove_arrows(),
            // 推奨チャート = 範囲の形に合う種類を一覧に並べる(py.rs)
            "insrecommend" => {
                self.commit();
                self.recommend_chart();
            }
            // ピボットテーブル = polars が裏方。結果は「その時の値」で右に置く
            // (元が変わったら選び直してもう一度 — 開く=再計算の仕掛けは持たない)
            "pivot-insert" => self.cmd_pivot_insert(),
            // シートの保護。パスワードは掛けない(掛けた振りもしない)—
            // Excel でも「保護されたシート」に見え、解除も同じ1手でできる
            // **ブックの構造を守る**(2026-08-30 発注者「ブックを保護」)。
            // シートの追加・削除・並べ替え・名前の変更を禁じます。
            // **鍵ではありません** — password は書かず、掛けた振りをしません
            // **範囲の編集を許可**(2026-08-30 発注者「範囲を保護」、意味は
            // 2026-09-02 に Excel と同じ「保護中でも編集できる範囲」に確定)。
            // 選んだ範囲を許す一覧に入れます。既に入っている範囲を選んで
            // 押すと外します(シートの保護と同じ入切の作り)。
            //
            // **鍵は持ちません** — password を書かず、掛けた振りをしません
            "prot-range" => self.cmd_prot_range(cx),
            "prot-book" => self.protect_book_button(),
            "prot-doc" => {
                let i = self.active;
                self.protect_sheet_button(i);
            }
            // セルのロック。**保護の効き目はここで決まる** — 保護中は
            // ロックの掛かったセルだけが堰き止められる。帳票は
            // 「記入欄のロックを外して、シートを保護する」が定石
            "cell-lock" => self.cmd_cell_lock(),
            // **式を隠す。** ロックと同じ組(xlsx の <protection>)で、
            // こちらは「保護中、このセルの式を数式バーに出さない」。
            // 値は見える — 単価表の掛け率を伏せる、といった使い方
            "cell-hide-formula" => self.cmd_cell_hide_formula(),
            // 保護中に何を許すか(本家の「このシートのすべてのユーザーに
            // 許可する操作」)。✓ の一覧を押して入切する
            "prot-allow" => self.cmd_prot_allow(cx),
            // 暗号化。パスワードを決めると、保存で ECMA-376 Standard
            // (AES-128)の複合ファイルに包む。空 Enter で解除
            "prot-encrypt" => self.cmd_prot_encrypt(),
            // Digital signature: a `.sig` file beside the file (Ed25519). It does not
            // appear in Excel's signature line, and it says so. It detects that the
            // content changed after this PC signed it; it does not prove who signed
            // (decided 2026-12-17). Checking never writes. A signature that is not
            // this PC's valid one is replaced only after the warning window is
            // answered with Yes (`MsgYes::SignOver`).
            "prot-sign" => self.cmd_prot_sign(),
            // 共同編集モード。実体はファイルの錠(.~lock)による早い者勝ちの
            // 編集権。押すと錠の今を確かめ、先客が去っていれば取り直す
            "coauth-mode" => match self.path.clone() {
                None => {
                    self.status =
                        ui::t!("not_file_yet_saving").into();
                }
                Some(p) => {
                    if self.my_lock.is_some() {
                        self.status = ui::tf!(
                            "hold_write_lock_whoever",
                            lock_identity()
                        )
                        .into();
                    } else {
                        self.acquire_lock(&p);
                        self.status = match &self.locked_by {
                            Some(who) => format!(
                                "{who} が編集中です(読めますが上書き保存はできません。相手が閉じたら、またこのボタンで確かめてください)"
                            )
                            .into(),
                            None => ui::t!("previous_editor_left_editing").into(),
                        };
                    }
                }
            },
            // 「コメントの表示」は2択の小窓に(2026-08-13、台帳「並べ替え」)。
            // 一覧の板と、セルに出る付記は別の物 — 前は付記の入切だけだった
            "co-showcomment" => self.cmd_co_showcomment(),
            // 削除は範囲を選ばせる(本家の「現在/自分/すべて」)。
            // **押した瞬間に消さない** — すべてはブック全体に効く
            "co-delcomment" => self.cmd_co_delcomment(),
            // バージョン履歴。上書き保存のたびに .jo-history へ残る控えの一覧
            "co-history" => self.cmd_co_history(),
            // チャット。ブックの隣の申し送り帳(.chat.txt)へ名乗り付きで追記。
            // サーバーは無いので生放送ではない — ファイル越しの言伝
            "co-chat" => match self.chat_path() {
                None => {
                    self.status =
                        ui::t!("not_file_yet_save_get").into();
                }
                Some(cp) => {
                    let tail = std::fs::read_to_string(&cp)
                        .map(|t| {
                            t.lines()
                                .rev()
                                .take(3)
                                .map(|l| l.to_string())
                                .collect::<Vec<_>>()
                                .into_iter()
                                .rev()
                                .collect::<Vec<_>>()
                                .join(" / ")
                        })
                        .unwrap_or_default();
                    self.status = if tail.is_empty() {
                        ui::t!("no_messages_yet_type").into()
                    } else {
                        format!("言伝: {tail}").into()
                    };
                    self.prompt = Some(("chat", Editor::new("")));
                }
            },
            // マクロ = Python in Calc と同じ実体(サンドボックスの中で .py を回す)
            // **操作の記録**(発注者 2026-08-15)。主従が逆転した今、
            // 「何を書けばいいか」を教える唯一の道具 — 手でやった操作が
            // そのまま走る Python の台本になる。押すたびに 始める/止める
            // View > Macros: the dialog of the macros and custom functions
            "macros" => self.open_macros(None, cx),
            // View > Record macro: start; while recording the same button stops
            // (its caption and icon change). The recording becomes a new macro of
            // the binder and the dialog opens on it
            "macros-record" => self.cmd_macros_record(cx),
            // View > Pause recording / Resume recording
            "macros-pause" => self.cmd_macros_pause(),
            "py-line" => {
                self.prompt = Some(("py", Editor::new("")));
            }
            "py-calc" => {
                self.run_py_calc(cx);
            }
            // チェックボックス(セルの部品)。空のセルに FALSE を置くと
            // ☑/☐ で見え、空白キーで切り替わる(Excel では TRUE/FALSE の値)
            "inscheckbox" => self.cmd_inscheckbox(),
            // スライサー。カーソルの列の一意な値をボタンで並べ、押して絞る。
            // 絞り込みと同じく**見え方だけ**(保存される中身は変わらない)
            "insslicer" => self.cmd_insslicer(),
            // 方程式(数式エディタ)。式をパネルに打つと mathtext が清書して画像で置く
            "insequation" => {
                self.commit();
                self.prompt = Some(("equation", Editor::new("")));
                self.status =
                    ui::t!("equation_tex_notation_e").into();
            }
            // The arrow of the Superscript/Subscript button lists the two, the one in effect
            // checked (Euro-Office, Toolbar.js btnSubscript); the main part applies the last one
            "subscript" => {
                let f = self.cur_fmt();
                self.pick_kind = "vert-pick";
                self.pick_checked = if f.superscript { vec!["super".into()] } else if f.subscript { vec!["sub".into()] } else { vec![] };
                let at = self.pop_anchor();
                self.pick = Some((vec![("super".into(), ui::t!("superscript").to_string()), ("sub".into(), ui::t!("subscript").to_string())], at));
            }
            "subscript-now" => {
                let w = self.last_vert;
                self.set_vert(w);
            }
            // 両端揃え(セルの横揃え。折り返した行を左右に伸ばす)
            "align-just" => self.cmd_align_just(),
            // 文字の回転(縦書きのセル。90度ずつ回る)
            // 文字の向き: 本家のプリセット+任意の角度(第2便3段)
            "text-orient" => self.cmd_text_orient(),
            // 計算方法(自動 ⇔ 手動)。手動のときは F9 で計算する
            // Euro-Office's Calculation button lists "Calculate workbook" and "Calculate
            // current sheet"; the switch between automatic and manual is this program's own
            "calc-mode" => self.cmd_calc_mode(),
            "calc-mode-toggle" => self.cmd_calc_mode_toggle(),
            // 参照の形式(A1 ⇔ R1C1)。式の中身は A1 のまま、見せ方と打ち方が変わる
            "ref-style" => self.cmd_ref_style(),
            // 反復計算(循環参照の反復解決)。入ならパネルで回数と変化量を聞く
            "calc-iter" => {
                let cur = self
                    .book
                    .calc_iter
                    .map(|(n, d)| format!("{n} {d}"))
                    .unwrap_or_else(|| "100 0.001".into());
                self.prompt = Some(("calc-iter", Editor::new(&cur)));
            }
            // 関数の挿入 = 本家と同じ小窓(検索・分類・一覧・説明)。
            // 数式バーの fx と同じ実体
            "insert-function" => self.cmd_insert_function(),
            // セルのスタイル(既定の書式の組。押すと一覧から選ぶ)
            "cell-styles" => {
                let at = self.pop_anchor();
                self.pick_kind = "cell-style";
                self.pick = Some((
                    self.style_entries().iter().map(|e| (e.key.clone(), e.label.clone())).collect(),
                    at,
                ));
                self.status = ui::t!("cell_styles_pick_one").into();
            }
            // Sheet View: the list of the hidden sheets, to show one again. This program has no
            // named sheet views (Euro-Office's list); hiding a sheet is in the sheet tab's menu
            // and never happens from this button
            "sheet-view" => self.cmd_sheet_view(),
            // ウォッチウィンドウ(見張りの窓)。選んだセルを控えて下に見せる
            "watch" => self.cmd_watch(),
            // 昇順/降順(ホーム・データ)。右クリックの並べ替え▸と同じ道
            "sort-asc" | "sort-desc" => self.sort_active(id == "sort-asc"),
            // 描画の「選択」= 道具を措いてセルの操作に戻る(本家の並びの先頭)
            "draw-select" => {
                self.tool = None;
                self.ink_cur = None;
                self.status = ui::t!("back_cell_operations").into();
            }
            // 描画(ペン・蛍光ペン・消しゴム)。writer と同じ形の道具の入切
            "pen" | "highlighter" | "eraser" => self.cmd_pen(id),
            // 配色の変更(テーマ色の組を入れ替える)。テーマ由来の色を
            // 使っているセルは、色がそのまま追従する
            "colorschemas" => self.cmd_colorschemas(),
            // インターフェイステーマ(画面の明暗)。**セルは白のまま**
            // 範囲に変換する(表オブジェクトを外す。**書式と式は残る**)
            "td-torange" => self.cmd_td_torange(),
            // テーブルのサイズ変更(範囲を変える)。パネルで新しい範囲を聞く
            "td-resize" => self.cmd_td_resize(),
            // シートの方向(右から左へ)。**日本語も右から書くことがある**
            "rtl-sheet" => self.cmd_rtl_sheet(),
            // 文字の向き(セルの中を右横書きに)。1字ずつ右から並べる
            "direction" => {
                self.fmt(|f| f.rtl_text = !f.rtl_text);
                self.status =
                    ui::t!("right_left_text_cell").into();
            }
            // View tab (matches Excel's desktop build). Everything here changes the look only.
            // The UI font size (the ribbon, the formula bar, the menus and the status bar, all
            // of it). It is separate from the grid zoom. It is saved in the settings, so the
            // app opens at the same size next time.
            "formula-bar" => {
                self.show_formula_bar = !self.show_formula_bar;
                self.status = if self.show_formula_bar {
                    ui::t!("formula_bar_shown").into()
                } else {
                    ui::t!("formula_bar_hidden_view").into()
                };
            }
            "show-toolbar" => {
                self.show_toolbar = !self.show_toolbar;
                self.tb_peek = false;
                self.status = if self.show_toolbar {
                    ui::t!("toolbar_always_shown").into()
                } else {
                    ui::t!("toolbar_collapsed_click_tab").into()
                };
            }
            "show-headings" => self.cmd_show_headings(),
            "show-zeros" => self.cmd_show_zeros(),
            // 小計(Excel の集計)。本家のデータタブに無いボタンだが、グループ化を
            // 「畳むと合計が残る」形で使うために要る(発注者指摘 2026-08-04)
            "subtotal" => self.cmd_subtotal(),
            // グループ化(アウトライン)。行か列かは選択の形で決める:
            // 見出しから列をまるごと選んでいれば列、それ以外は選択の行。
            // 深さは xlsx の outlineLevel と往復し、畳みも保存に残る
            "group" | "ungroup" => self.group_cmd(id == "ungroup"),
            // 詳細の非表示=グループ化した行(列)を畳む / 詳細の表示=開く。
            // 対象は選択、無ければカーソルの行が属するグループのひとつながり
            "hide-details" | "show-details" => self.cmd_hide_details(id),
            // ピボットの手入れ: どれも「指図を直して置き直す」だけ。
            // 対象はカーソルの下のピボット(指図はブックに控えてある)
            // **ピボットの元の表を差し替える**(2026-08-21 の D群)。
            //
            // カーソルをピボットに置いて押すと、いまの範囲が入った欄が出ます。
            // 直して Enter で差し替え、そのまま作り直します。
            // *Excel の「データソースの変更」と同じ入り口です。*
            "pivot-source" => self.cmd_pivot_source(),
            "pivot-refresh" => self.cmd_pivot_refresh(cx),
            "pivot-refresh-all" => self.cmd_pivot_refresh_all(cx),
            // フィールドリスト: いまの指図を ✓ 入りで4段に読み込み、
            // 集計まで選んだら同じ場所に置き直す(作り直しではなく組み替え)
            "pivot-fields" => self.cmd_pivot_fields(),
            // スタイルギャラリー(見出し行の色の組)。一覧から選んで掛け直す
            // 計算の種類(そのまま / 総計に対する比率 / 累計 / 前との差)
            // 変更履歴(校閲の記録)。記録中なら止めて差分を刻み、
            // そうでなければ記録を始める(刻んだ分の一覧は止めた後にもう一度)
            "track-changes" => {
                self.commit();
                if self.track_from.is_some() || self.book.changes.is_empty() {
                    self.track_changes();
                } else {
                    self.show_changes();
                }
            }
            // データテーブル(感度表)。入力セルを2段で聞く
            "datatable" => {
                self.commit();
                self.prompt = Some(("dt-col", Editor::new("")));
            }
            "pivot-showas" => self.cmd_pivot_showas(),
            "pivot-style" => self.cmd_pivot_style(),
            // 印刷のヘッダー/フッター(&P=頁 &N=総頁。紙と PDF に出る)
            "edit-header" | "editheader" => self.open_header_footer(None),
            "pivot-select" => self.cmd_pivot_select(),
            "pivot-totals" | "pivot-subtotals" | "pivot-blank" | "pivot-layout" => self.cmd_pivot_totals(id, cx),
            // 表のデザイン: 表オブジェクトは持たない。選択に**1手ずつ掛ける道具**
            // (掛けた書式・式が帳面に残るだけ。切り替え式に見せない。
            // まとめて掛けるなら挿入タブの「表の挿入」)
            "td-header" | "td-band-row" | "td-band-col" | "td-first" | "td-last" => self.cmd_td_header(id),
            // 合計行 = 選択の下に =SUM(…) の行を足す(式なので元が変われば追従)
            "td-total" => self.cmd_td_total(),
            // フィルタのボタン = 表の filter を入切する(objects.rs)
            "td-filter" => self.table_filter_toggle(),
            // 表の挿入 = 選択に表の書式(見出し行の色+縞模様+外枠)を掛ける
            // 表にする。`instable` は既定の色ですぐ、`table-tpl` は
            // **色を選んでから**(2026-08-12、台帳「テンプレート選択ギャラリー」)
            "instable" => {
                // Euro-Office's Insert > Table asks for the range with its default style
                self.commit();
                self.open_create_table(crate::tblfmt::DEFAULT_STYLE);
            }
            // Home > Format as Table: the gallery of the styles (tblfmt.rs)
            "table-tpl" => {
                self.commit();
                self.open_table_gallery();
            }
            // Insert symbol: Euro-Office's menu of the 25 quick symbols and "More symbols"
            // (the window), which insert into the cell editor. See symboldlg.rs
            "inssymbol" => self.open_symbol_menu(),
            // 文章と同じ id。表は挿入タブと共同編集タブの両方から呼びます
            "co-addcomment" | "addcomment" => self.cmd_co_addcomment(),
            "text-column" => self.open_text_columns(),
            "goal-seek" => self.cmd_goal_seek(),
            "data-external-links" => self.cmd_data_external_links(cx),
            // 拡大縮小印刷: 100→90→80→70→50→100
            "scale" => self.cmd_scale(),
            // 改ページ: いまの行から新しい紙を始める(もう一度で解除)
            // 改ページ。本家は「挿入 / 解除 / すべてリセット」の3択なので
            // 一覧で選ばせる。**縦(列の区切り)も入れられる**
            "pagebreak" => self.cmd_pagebreak(),
            // 印刷範囲を**足す**(本家の「印刷範囲に追加」)。
            // 域はそれぞれ別の紙に刷る
            "printarea-add" => self.cmd_printarea_add(),
            // 読み取り専用を勧める / 最終版の札。**どちらも鍵ではない** —
            // 掛けた振りをしないのがこちらの作法(DESIGN)
            "read-only-rec" => self.cmd_read_only_rec(),
            // フラッシュフィル(本家 Ctrl+E)。**見本から作り方を推し量って
            // 下を埋める。** 推し量りを外したら黙って埋めず、そう言う
            "flash-fill" => self.cmd_flash_fill(cx),
            // 名前の貼り付け(本家の「数式で使用」)。**式を書いている途中に
            // 名前を差し込む** — 覚えていなくても使える
            "paste-name" => self.open_name_paste(),
            // **中身に合わせる**(本家の「列の幅の自動調整」「行の高さの
            // 自動調整」)。見出しの境界を両押しでも同じことが起きる
            "autofit-col" | "autofit-row" => self.cmd_autofit_col(id),
            // CSV の形(文字コードと区切り)。**日本の会計ソフトは
            // まだ CP932 のものがある** — UTF-8 固定では渡せない
            // **左右のパネル**(2026-08-15)。writer と同じ id・同じ札。
            // 開け閉めは「すぐ効く」ので印は無印(▾ も … も付けない)
            // 端末のパネル(2026-09-08 発注者「ターミナルをつくって」)
            "terminal" => self.toggle_terminal(cx),
            "show-left" => self.toggle_search_panel(),
            "show-right" => {
                self.right_open = !self.right_open;
                self.status = if self.right_open {
                    ui::t!("right_panel_cell_settings").into()
                } else {
                    ui::t!("right_panel_closed").into()
                };
            }
            "csv-kind" => self.cmd_csv_kind(),
            // 自動復旧: 残っている控えの一覧。選ぶとその中身を開く
            "recover" => self.cmd_recover(),
            // 自動復旧の間隔
            "recover-every" => self.cmd_recover_every(),
            // 紙の切れ目を画面に見せる(本家の改ページプレビューの破線)
            // **表示の切り替え**(2026-08-30 発注者「改ページプレビュー」)。
            // 改ページプレビューは、紙の切れ目を出して少し縮めた表示です。
            // 標準に戻すと切れ目を消して倍率を戻します。
            //
            // 本家は「紙に載る所だけを大きく見せる」造りですが、こちらは
            // **同じ表を別の見え方にする**だけにしました。表の外を隠すと、
            // 隠れた所を触れなくなり、戻し方も覚えることになります
            "view-normal" | "view-pagebreak" => self.cmd_view_normal(id),
            "show-breaks" => self.cmd_show_breaks(),
            // 紙 N 枚に収める。本家の「拡大縮小印刷」の選択肢と同じ顔ぶれ
            "fit-pages" => self.cmd_fit_pages(),
            // タイトルを印刷: 選んだ行を各ページの頭で繰り返す。選択なしで解除
            "printtitles" => self.cmd_printtitles(),
            "print-gridlines" => self.cmd_print_gridlines(),
            "print-headings" => self.cmd_print_headings(),
            // 検索と置換(ホーム > 置き換え)。パネルを2枚続けて使う
            "replace" => {
                self.commit();
                self.sp_show(true);
            }
            // グラフ(matplotlib)と画像。挿入タブ
            "inschart" => self.cmd_inschart(cx),
            "insimage" => {
                self.commit();
                self.insert_image_dialog(cx);
            }
            "instext" => {
                // The user draws the box on the sheet; the caret is in it when it is drawn
                self.commit();
                self.shape_pending = Some(("rect", Vec::new(), "__textbox"));
                self.status = ui::t!("shape_draw_hint").into();
            }
            "inssparkline" => self.cmd_inssparkline(),
            // 図形は**分類の段が先**(本家と同じ2段)。1段に 30 以上並べると
            // 探せない — 分類は本家の並びに合わせた
            // One panel with every category, as Euro-Office draws it
            "insshape" => self.open_shape_gallery(),
            "inshyperlink" => self.open_link_dlg(),
            // データの入力規則。選んだ範囲に候補を付ける(パネルで受ける)
            // データの入力規則。本家は 設定/入力メッセージ/エラーアラートの
            // 3タブのダイアログ — calc は種類の一覧 → 聞き取りのパネルの2段
            // **入力規則に合っていない値を洗い出す**(2026-08-21 の D群)。
            //
            // 規則は*これから打つ字*を堰き止めますが、**先に入っていた値**や
            // 貼り付けで入った値は素通りします。押すと今の値を全部見て、
            // 合っていないセルを丸で囲みます。もう一度押すと消えます。
            //
            // *判定は `Validation::passes` の1本*(打つときと同じ物)。
            // ここで別の判定を書くと、「打てるのに印が付く」が起きます。
            "dv-mark" => self.cmd_dv_mark(cx),
            "data-validation" => {
                self.commit();
                // 本家の3タブのダイアログと同じ形のパネル(発注者 2026-08-07)
                self.dv_open();
            }
            // The Home tab's large Format button (Euro-Office: rows, columns and sheet
            // options). It opens under the button; "cell-format" is the dialog's own command
            "format-menu" | "paste-menu" | "sum-menu" | "fill-menu" | "dir-menu" | "phonetic-menu" | "condformat" => self.cmd_format_menu(id),
            // 名前の管理。右クリックの「名前の定義」と同じパネル
            // 名前マネージャー(本家の一覧+新規/編集/削除に相当)
            "defname" => self.open_name_manager(),
            // ピボットグラフ。**ピボットに連動する図** — ピボットを作り直す
            // たびに描き直します。図だけが古いまま残ることがありません
            "pivot-chart" => self.cmd_pivot_chart(cx),
            // 予測シート。指数平滑で先を出し、新しいシートに置く
            "forecast" => {
                self.commit();
                self.prompt = Some(("forecast-h", Editor::new("6")));
                self.status =
                    ui::t!("how_many_periods_ahead").into();
            }
            // 最終版の札。**鍵ではありません** — 読み取り専用の勧めと同じ扱いで、
            // 開いた人に「もう直さないでください」と伝えるだけです
            "final-mark" => {
                self.commit();
                self.toggle_final_mark();
            }
            // シナリオ(入力セルの組に名前を付けて、切り替えて比べる)。
            // **値を書き戻すだけ**で、式も書式も触りません。1手で戻せます
            "scenario" => self.cmd_scenario(),
            // ウィンドウの分割。固定と似ていますが、**上と左の帯も動きます** —
            // 離れた2か所を並べて見比べるための操作です。カーソルの左上で
            // 分かれるのは Excel と同じ。もう一度押すと元に戻ります
            "split" => self.cmd_split(),
            // ウィンドウ枠の固定。本家はドロップダウンで「最上行」「最初の列」を
            // 個別に選べる — トグルだけの形をやめ、一覧から選ぶ
            "freeze" => self.cmd_freeze(),
            // 塗りつぶしの色。本家はパレット — 一覧から選ぶ
            // (順繰りの2色は仮実装だった。発注者指摘 2026-08-06)
            "fillparag" => self.cmd_fillparag(),
            // The main parts of Merge, Borders and Currency act at once (Euro-Office); only the
            // arrow opens the list
            "merge-now" => {
                self.commit();
                let (a, b) = self.sel_rect();
                let merged = self.merge_of(a).is_some_and(|m| m == (a, b) || a == b);
                self.pick_kind = "merge-pick";
                self.apply_pick(if merged { "unmerge" } else { "merge_centre" }, cx);
                self.close_pick();
            }
            "borders-now" => {
                self.commit();
                let which = self.last_border.clone();
                self.apply_borders(&which);
            }
            "currency-now" => {
                self.pick_kind = "currency";
                // The accounting format of the language's own currency
                self.apply_pick(if ui::language() == "ja" { "yen" } else { "dollar" }, cx);
            }
            // The main part of the font colour button: the colour last chosen (Euro-Office
            // starts with red)
            "fontcolor-now" => {
                let c = self.last_font_color.clone();
                self.status = match &c {
                    Some(h) => ui::tf!("font_colour_set", format!("#{h}")).into(),
                    None => ui::t!("font_colour_reset_automatic").into(),
                };
                self.fmt(move |f| f.color = c.clone());
            }
            // The main part of the fill colour button: the last colour as a solid fill
            "fillparag-now" => self.cmd_fillparag_now(),
            // フォントの色。同じくパレット
            "fontcolor" => {
                let at = self.pop_anchor();
                self.pick_kind = "font-color";
                let mut items: Vec<(String, String)> =
                    font_colors().iter().map(|(k, l, _)| (k.to_string(), l.to_string())).collect();
                items.extend(menu(&[ui::item!("other_type_rrggbb")]));
                self.pick = Some((items, at));
            }
            // 並べ替えは**見出しを据え置き、行はまるごと動かす**
            // ユーザー設定の並べ替え。本家は複数基準のダイアログ —
            // calc は小計・ピボットと同じ聞き取りのパネルで複数基準を受ける
            "custom-sort" => {
                self.commit();
                self.open_sort_dlg();
            }
            "rem-duplicates" => self.open_dedup_dlg(),
            // **通貨は選ばせる。** 言語から決めない(お金は帳票のもの)。
            // 二段の一覧 — 押すと通貨が並び、選ぶと書式が掛かる
            "currency" => self.cmd_currency(),
            // **日付も選ばせる。** 見出しはその書式で描いた見本そのものなので、
            // 何語で開いても嘘にならない
            "datefmt" => self.cmd_datefmt(),
            "percents" => self.fmt(|f| f.number_format = Some("0%".into())),
            // A function category button opens the list of its functions (Euro-Office); a
            // pick opens the Function Arguments window for it. Only functions this program
            // can calculate are listed
            f @ ("fn-math" | "fn-text" | "fn-logical" | "fn-recent" | "fn-datetime"
            | "fn-lookup" | "fn-financial" | "fn-more") => self.cmd_fn_math(f),
            f @ ("sum" | "average" | "count" | "max" | "min") => self.auto_sum(&f.to_uppercase()),
            // **A macro the user added to the ribbon** (an `officework.ribbon` entry
            // of the binder). An id that is not in the static table comes only
            // through here: one entry, one button (2026-08-16)
            other if other.starts_with(ribbon::USER_PREFIX) => {
                let m = other[ribbon::USER_PREFIX.len()..].to_string();
                self.run_macro_named(Some(pyrun::entry::RIBBON), &m, cx);
            }
            other => {
                // ここに来たら結線漏れ。黙らず画面に出す
                self.status = ui::tf!("unwired_command_bug", other).into();
            }
        }
    }
}

impl Calc {
    /// 行・列の非表示と再表示(見出しの右クリック)。土台は行と列の
    /// `hidden`(xlsx と往復する = 隠したまま次の人に渡る)で、
    /// データタブの「グループ化」と同じ器を使う。
    /// **全部は隠さない** — 隠したものを戻す道が見えなくなるため
    pub(crate) fn hide_lines(&mut self, id: &str) {
        let cols = id.ends_with("cols");
        let hide = id.starts_with("hide");
        let (a, b) = self.sel_rect();
        let (lo, hi) = if cols { (a.col, b.col) } else { (a.row, b.row) };
        // 「列」「行」を文の中へ差し込むのはやめた。差し込まれた語は語形を
        // 変えられないので、独・西・伊・露は5つの文のどれかが必ず崩れる。
        // **列の文と行の文を丸ごと持つ** — 訳す側は文として訳せる
        // 使っている分を全部隠すと、戻す道(見出しを跨いで選ぶ)が消える
        if hide {
            let (rows, colsn) = self.sheet().extent();
            let total = if cols { colsn } else { rows };
            let already =
                if cols { &self.sheet().col_hidden } else { &self.sheet().row_hidden };
            let left = (0..total)
                .filter(|i| !already.contains(i) && !(lo..=hi).contains(i))
                .count();
            if total > 0 && left == 0 {
                self.status = if cols {
                    ui::t!("cant_hide_every_column").into()
                } else {
                    ui::t!("cant_hide_every_row").into()
                };
                return;
            }
        }
        self.checkpoint();
        let sh = self.sheet_mut();
        let set = if cols { &mut sh.col_hidden } else { &mut sh.row_hidden };
        let mut n = 0usize;
        if hide {
            for i in lo..=hi {
                n += set.insert(i) as usize;
            }
        } else {
            // 選んだ範囲の中で隠れているものを戻す(Excel の作法 —
            // 隠れた行を挟む形で選んでから「再表示」)
            let back: Vec<u32> = (lo..=hi).filter(|i| set.contains(i)).collect();
            n = back.len();
            for i in back {
                set.remove(&i);
            }
        }
        if n == 0 {
            self.undo_stack.pop(); // 何も変わっていないので控えも戻す
            self.status = match (hide, cols) {
                (true, true) => ui::t!("columns_already_hidden").into(),
                (true, false) => ui::t!("rows_already_hidden").into(),
                (false, true) => {
                    ui::t!("no_hidden_columns_selection").into()
                }
                (false, false) => {
                    ui::t!("no_hidden_rows_selection").into()
                }
            };
            return;
        }
        self.dirty = true;
        self.status = match (hide, cols) {
            (true, true) => {
                ui::tf!("hid_columns_select_across", n).into()
            }
            (true, false) => {
                ui::tf!("hid_rows_select_across", n).into()
            }
            (false, true) => ui::tf!("brought_back_columns", n).into(),
            (false, false) => ui::tf!("brought_back_rows", n).into(),
        };
    }
}

impl Calc {
    /// 変更履歴(校閲の記録)の入切。**writer と同じ型** — 操作を1つずつ
    /// 拾うのではなく、**記録開始時点の写しと突き合わせて差分を刻む**。
    /// 編集中は普通に打てて(モデルに手を入れない)、止めたときに1度だけ数える。
    /// 記録は xl/joChanges.xml で往復する — Excel は読まない(正直な劣化)
    pub(crate) fn track_changes(&mut self) {
        match self.track_from.take() {
            None => {
                // 開始: いまの「打った姿」を写す(式は式のまま)
                let snap = self
                    .book
                    .sheets
                    .iter()
                    .map(|s| {
                        let cells = s
                            .cells
                            .iter()
                            .map(|(p, c)| (*p, c.editable().to_string()))
                            .collect();
                        (s.name.clone(), cells)
                    })
                    .collect();
                self.track_from = Some(snap);
                self.status = ui::t!(
                    "recording_changes_press_again"
                )
                .into();
            }
            Some(snap) => {
                let (who, when) = (crate::io::lock_identity(), crate::util::now_stamp());
                let mut add: Vec<book::ChangeRec> = Vec::new();
                for s in &self.book.sheets {
                    let before: &std::collections::BTreeMap<Pos, String> = snap
                        .iter()
                        .find(|(n, _)| *n == s.name)
                        .map(|(_, m)| m)
                        .unwrap_or(&EMPTY_SNAP);
                    // いま在るセル: 変わった / 増えた
                    for (p, c) in &s.cells {
                        let now = c.editable().to_string();
                        let was = before.get(p).cloned().unwrap_or_default();
                        if was != now {
                            add.push(book::ChangeRec {
                                who: who.clone(),
                                when: when.clone(),
                                sheet: s.name.clone(),
                                at: *p,
                                before: was,
                                after: now,
                            });
                        }
                    }
                    // 消えたセル
                    for (p, was) in before {
                        if !s.cells.contains_key(p) && !was.is_empty() {
                            add.push(book::ChangeRec {
                                who: who.clone(),
                                when: when.clone(),
                                sheet: s.name.clone(),
                                at: *p,
                                before: was.clone(),
                                after: String::new(),
                            });
                        }
                    }
                }
                let n = add.len();
                if n > 0 {
                    self.checkpoint();
                    self.book.changes.extend(add);
                    self.dirty = true;
                }
                self.status = if n == 0 {
                    ui::t!("stopped_recording_nothing_changed").into()
                } else {
                    ui::tf!("stopped_recording_entries_press", n)
                        .into()
                };
                if n == 0 {
                    self.show_changes();
                }
            }
        }
    }

    /// 刻んだ変更履歴の一覧(新しい順)。記録していないときはこちらが出る
    pub(crate) fn show_changes(&mut self) {
        if self.book.changes.is_empty() {
            self.status =
                ui::t!("no_change_history_yet").into();
            return;
        }
        let at = self.pop_anchor();
        // 先頭は「記録を始める」。記録が残っているブックでも、ここから
        // 新しい記録を始められます(2026-09-02。前は一覧が開くだけで、
        // 始め直す道がありませんでした)。キーは `track-start` の1語
        let mut items: Vec<(String, String)> = Vec::new();
        if self.track_from.is_none() {
            items.push(("track-start".into(), ui::t!("start_recording_changes").to_string()));
        }
        // 日時・シート!番地・値・名乗りは**中身**。訳すのは「(空)」「(消した)」の
        // 2語だけ。鍵は前のまま — picks.rs は3語目の「シート!A1」で跳ぶ
        items.extend(self
            .book
            .changes
            .iter()
            .rev()
            .take(200)
            .map(|c| {
                let (arrow_key, arrow) = match (c.before.is_empty(), c.after.is_empty()) {
                    (true, _) => (
                        format!("(空) → {}", c.after),
                        ui::tf!("empty", c.after),
                    ),
                    (_, true) => (
                        format!("{} → (消した)", c.before),
                        ui::tf!("deleted_2", c.before),
                    ),
                    _ => (
                        format!("{} → {}", c.before, c.after),
                        format!("{} → {}", c.before, c.after),
                    ),
                };
                let head = format!("{} {}!{}", c.when, c.sheet, c.at.a1());
                (
                    format!("{head} {arrow_key} [{}]", c.who),
                    format!("{head} {arrow} [{}]", c.who),
                )
            }));
        self.pick_note = Some(
            ui::tf!(
                "change_history_entries_newest",
                self.book.changes.len()
            )
            .into(),
        );
        self.pick_kind = "changes-pick";
        self.pick = Some((items, at));
    }

    /// **中身に合わせて列幅・行高を決める。**(リボンの「自動調整」と
    /// 橋(Python の autofit)の共有 — 文字の測りはアプリが持っているので
    /// ここに置く。2026-08-13 に rpc と分け合うため run_cmd から切り出した)
    ///
    /// 返りは合わせた本数。undo の節目は**呼ぶ側**が置く
    /// (リボンは1手、手続きの中はまとめて1手)。
    pub(crate) fn autofit_at(&mut self, a: Pos, b: Pos, col: bool) -> usize {

            let (rows, cols) = self.sheet().extent();
            // A large table ends where its data ends (a whole-column selection reaches the last row)
            let b = if self.is_large() {
                Pos::new(b.row.min(rows.saturating_sub(1)), b.col.min(cols.saturating_sub(1)))
            } else {
                b
            };
            self.checkpoint();
            let mut n = 0;
            if col {
                for c in a.col..=b.col {
                    let mut need: f32 = 0.0;
                    for r in 0..rows {
                        let Some(cell) = self.shown_cell(Pos::new(r, c)) else { continue };
                        if cell.fmt.wrap {
                            continue; // 折り返すセルは幅を決める根拠にしない
                        }
                        let t = cell.value.display();
                        if t.is_empty() {
                            continue;
                        }
                        // 幅を測るのも画面と同じ換算で(cell_font_px の1本)。
                        // ここだけ古い係数だと、列幅の自動調整が字より狭くなる
                        let size = crate::util::cell_font_px(cell.fmt.size_c, 1.0);
                        need = need.max(text_px(&t, size));
                    }
                    if need <= 0.0 {
                        continue;
                    }
                    // Pixels to millimetres, **with a ceiling** of 255
                    // digits, as Excel has, so one long cell does not make a
                    // column as wide as the screen
                    let basis = self.book.col_basis;
                    let mm = (need / PX_PER_MM).clamp(basis.chars_to_mm(1.0), basis.chars_to_mm(255.0));
                    self.sheet_mut().col_mm.insert(c, mm);
                    n += 1;
                }
            } else {
                // A line of the default size takes the sheet's default height,
                // the height `row_px` gives a row without one
                let base = self.sheet().default_row_height.unwrap_or(book::DEFAULT_ROW_PT);
                for r in a.row..=b.row {
                    let mut want: f32 = base;
                    for c in 0..cols.max(1) {
                        let p = Pos::new(r, c);
                        let Some(cell) = self.shown_cell(p) else { continue };
                        let t = cell.value.display();
                        if t.is_empty() {
                            continue;
                        }
                        let scale = 1.0f32;
                        let lines = if cell.fmt.wrap {
                            let size = crate::util::cell_font_px(cell.fmt.size_c, 1.0);
                            let w = self.col_px(c).max(8.0);
                            (text_px(&t, size) / w).ceil().max(1.0)
                        } else {
                            1.0
                        };
                        want = want.max(base * scale * lines);
                    }
                    self.sheet_mut().row_height.insert(r, want);
                    n += 1;
                }
            }
        n
    }

}

/// 記録開始時点の写しが無いシート用の空(borrow のため const で置く)
static EMPTY_SNAP: std::sync::LazyLock<std::collections::BTreeMap<Pos, String>> =
    std::sync::LazyLock::new(Default::default);

impl Calc {
    /// **ファイルのページに並ぶ物**(統合の段8 の1)。
    ///
    /// 17 個は writer と同じ id・同じ意味で、`CSV に書き出す`・`マクロ` が
    /// 表の画面だけの物です。**次の段で aiseed-office がこの表を読んで描きます。**
    pub fn file_menu(&self) -> Vec<ui::filemenu::Item> {
        use ui::filemenu::Item as I;
        let mut items = vec![
            I::new("f-back", ui::t!("back")),
            I::new("f-new", ui::t!("new")).gap(),
            I::new("f-tpl", ui::t!("new_template")).on(self.file_view == 8),
            I::new("f-open", ui::t!("open")),
            // **フォルダを開き直す**(2026-08-25 発注者)。文章の画面と同じ物
            I::new("f-folder", ui::t!("open_folder")),
            // Opens the large dialog of the app, right below "Open folder"
            I::new("f-find", ui::t!("search_folder")),
            I::new("f-download", ui::t!("download_from_server")),
            I::new("f-upload", ui::t!("upload_to_server")),
            I::new("f-recent", ui::t!("recent")).on(self.file_view == 1),
            I::new("f-save", ui::t!("save")).gap(),
            I::new("f-saveas", ui::t!("save_2")),
            I::new("f-print", ui::t!("print")).on(self.file_view == 6),
            I::new("f-csv", ui::t!("export_csv")),
            I::new("f-html", ui::t!("export_web")),
            // **形を選んで書き出す1つの入り口**
            // (手引き `docs/ja/commands/ファイル/名前を付けてダウンロード.adoc`)
            I::new("f-export", ui::t!("export")),
            I::new("f-protect", ui::t!("protect")).on(self.file_view == 5),
            I::new("f-info", ui::t!("info")).gap().on(self.file_view == 0),
            I::new("f-place", ui::t!("open_file_location")),
            I::new("f-quit", ui::t!("quit")).gap(),
            I::new("f-opts", ui::t!("advanced_settings")).tail().on(self.file_view == 2),
            I::new("f-about", ui::t!("about")).tail().on(self.file_view == 9),
            I::new("f-help", ui::t!("help")).grey().tail(),
            I::new("f-req", ui::t!("feature_request")).grey().tail(),
        ];
        // The format of a `.sheet.adoc` workbook (the other kinds keep their look inside the file)
        if self.fmt_is_text_book() {
            let at = items.iter().position(|i| i.id == "f-info").map_or(items.len(), |i| i + 1);
            items.insert(at, I::new("f-format", ui::t!("fmt_page_title")).on(self.file_view == 10));
        }
        items
    }

    /// **ファイルのページの項目を捌く**(統合の段8 の1)。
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
            "f-print" => self.print_open(),
            "f-csv" => self.export_csv_dialog(cx),
            "f-export" => {
                self.tab = self.prev_tab;
                let at = self.pop_anchor();
                self.pick_kind = "f-export";
                self.pick_note = Some(ui::t!("export_format").into());
                // **表の節から出せるのは4つ**(手引きの表)。
                // `.adoc` はここに出しません — 保存の側だからです
                self.pick = Some((
                    vec![
                        ("xlsx".into(), ui::t!("excel_workbook_xlsx").to_string()),
                        // Euro-Office's Download as lists the template types by their names
                        ("xltx".into(), "XLTX".to_string()),
                        ("ots".into(), "OTS".to_string()),
                        ("csv".into(), ui::t!("csv_csv").to_string()),
                        ("html".into(), ui::t!("web_page_html").to_string()),
                        ("pdf".into(), ui::t!("pdf_pdf").to_string()),
                    ],
                    at,
                ));
            }
            "f-html" => self.export_html_dialog(cx),
            "f-tpl" => self.file_view = 8,
            "f-format" => self.file_view = 10,
            _ => {}
        }
    }
}

impl Calc {
    /// **端末のパネルを出す・閉じる。** 最初に開く時にシェルを起こす(開いている
    /// ブックのフォルダで)。閉じてもシェルは生かしておく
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

impl Calc {
    /// Table Design > Header Row, as `changeTableStyleInfo` / `rowHeader` of Euro-Office does it
    /// (sdkjs `autofilters.js`). Off: the header cells are emptied, the top of the table moves
    /// down by one row, the filter buttons go and the rows the filter hid are shown; the names
    /// of the columns stay in the table (`Tbl1[qty]` keeps working, ECMA-376 18.5.1.3
    /// `tableColumn@name`). On: when the row above is empty and in no other table the table
    /// grows up by one row; otherwise the cells of the table's columns are shifted down by one
    /// row. The names are written into the header row and the filter comes back. Returns false
    /// when nothing was changed.
    pub(crate) fn table_header_switch(&mut self, i: usize, on: bool) -> bool {
        let si = self.active;
        let t = self.book.sheets[si].tables[i].clone();
        if on == t.header {
            return true;
        }
        let cols = t.a.col..=t.b.col;
        if !on {
            // A table of the header row only has no data to keep
            if t.a.row >= t.b.row {
                self.status = ui::t!("select_table_range").into();
                return false;
            }
            let kept: Vec<String> = {
                let sh = &self.book.sheets[si];
                cols.clone().map(|c| sh.get(Pos::new(t.a.row, c)).map(|x| x.value.display()).unwrap_or_default()).collect()
            };
            // The filter goes first (it is drawn on the old header row), with the rows it hid
            self.book.sheets[si].tables[i].filter = false;
            self.apply_table_filter(i);
            let sh = &mut self.book.sheets[si];
            sh.table_filters.remove(&t.name);
            for c in cols {
                let p = Pos::new(t.a.row, c);
                if let Some(x) = sh.cells.get_mut(&p) {
                    x.value = Value::Empty;
                    x.formula = None;
                }
                sh.rich_runs.remove(&p);
            }
            let tt = &mut sh.tables[i];
            tt.col_names = kept;
            tt.header = false;
            tt.a.row += 1;
            if self.cursor.row < t.a.row + 1 && t.contains(self.cursor) {
                self.cursor.row = t.a.row + 1;
            }
            self.anchor = None;
        } else {
            let free = t.a.row > 0 && {
                let sh = &self.book.sheets[si];
                let up = t.a.row - 1;
                cols.clone().all(|c| {
                    let p = Pos::new(up, c);
                    sh.get(p).is_none_or(|x| x.formula.is_none() && x.value == Value::Empty)
                        && !sh.tables.iter().enumerate().any(|(k, o)| k != i && o.contains(p))
                        && !sh.merges.iter().any(|(m1, m2)| (m1.row..=m2.row).contains(&up) && m1.col <= c && c <= m2.col)
                })
            };
            if free {
                self.book.sheets[si].tables[i].a.row -= 1;
            } else {
                let band_b = Pos::new(t.a.row, t.b.col);
                if let Err(e) = self.book.insert_cells_at(si, t.a, band_b, false) {
                    self.status = e.into();
                    return false;
                }
                self.book.sheets[si].tables[i].b.row += 1;
            }
            let sh = &mut self.book.sheets[si];
            let top = sh.tables[i].a.row;
            let names = t.col_names.clone();
            for (n, c) in cols.clone().enumerate() {
                let name = names.get(n).filter(|v| !v.is_empty()).cloned().unwrap_or_else(|| ui::tf!("column", n + 1).to_string());
                let x = sh.cells.entry(Pos::new(top, c)).or_default();
                x.formula = None;
                x.value = Value::Text(name);
            }
            let tt = &mut sh.tables[i];
            tt.header = true;
            tt.col_names.clear();
            tt.filter = true;
            self.apply_table_filter(i);
        }
        recalc_book(&mut self.book, si);
        true
    }
}

impl Calc {
    /// Superscript or Subscript for the cells (the whole cell; letters while editing are in
    /// richedit): the choice that is already on is switched off, and the two never go together
    pub(crate) fn set_vert(&mut self, which: &str) {
        let sup = which == "super";
        // The state of the active cell (or of the first selected letter) decides, as for Bold
        self.fmt_toggle(
            move |f| if sup { f.superscript } else { f.subscript },
            move |f, on| {
                if sup {
                    f.superscript = on;
                    f.subscript = f.subscript && !on;
                } else {
                    f.subscript = on;
                    f.superscript = f.superscript && !on;
                }
            },
        );
        self.status = if sup { ui::t!("superscript_toggled") } else { ui::t!("subscript_toggled") }.into();
    }
}

impl Calc {
    /// The format of the cell the cursor is in
    pub(crate) fn cur_fmt(&self) -> CellFormat {
        self.shown_cell(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default()
    }
}

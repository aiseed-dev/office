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
        self.dirty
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
        "fontcolor-now", "fillparag-now", "remove-arrows-now", "merge-now", "borders-now", "currency-now",
        "align-left", "align-center", "align-right",
        "comma", "currency", "percents", "digit-inc", "digit-dec", "clear",
        "strikeout", "top", "middle", "bottom", "wrap", "incfont", "decfont",
        "cell-ins", "cell-del", "insrow", "inscol", "format-menu", "paste-menu", "sum-menu",
        "fill-menu", "dir-menu", "fill-up", "fill-left",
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
        "bold", "italic", "underline", "strikeout", "subscript",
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

    /// Turns the selected range into a table. **The look is applied as formatting**, so it
    /// stays even after the table is removed (the "the table itself" section of DESIGN).
    /// `style` is the set of colors, and `label` is the name of the style shown in the status
    /// bar (nothing is shown when the table was made with the default style).
    ///
    /// Called both from `instable` (make it right away) and from `table-tpl` (pick the colors
    /// first). **The same setup is not written in two places**, so a fix cannot land in only
    /// one of them.
    pub(crate) fn make_table(&mut self, style: crate::util::TableStyle, label: Option<&str>) {
        if self.anchor.is_none() {
            self.status = ui::t!("select_range_turn_into").into();
            return;
        }
        self.checkpoint();
        let (a, b) = self.sel_rect();
        // A named style draws the table itself; only a colour without one lays formats on cells
        for r in (a.row..=b.row).filter(|_| style.name.is_none()) {
            for c in a.col..=b.col {
                let p = Pos::new(r, c);
                let mut cell = self.sheet().cell_or_line(p);
                if r == a.row {
                    cell.fmt.bold = true;
                    cell.fmt.fill = style.header.map(|h| h.into());
                    cell.fmt.borders.top = book::Edge::THIN;
                } else if (r - a.row) % 2 == 0 {
                    cell.fmt.fill = style.band.map(|h| h.into());
                }
                if r == b.row {
                    cell.fmt.borders.bottom = book::Edge::THIN;
                }
                if c == a.col {
                    cell.fmt.borders.left = book::Edge::THIN;
                }
                if c == b.col {
                    cell.fmt.borders.right = book::Edge::THIN;
                }
                self.book.sheets[self.active].set(p, cell);
            }
        }
        let n = self.book.sheets.iter().map(|s| s.tables.len()).sum::<usize>() + 1;
        self.book.sheets[self.active].tables.push(book::TableDef {
            name: format!("テーブル{n}"),
            // No style name is "drawn with no style" (the cells carry the colours)
            style: Some(style.name.unwrap_or("").to_string()),
            a,
            b,
            ..Default::default()
        });
        // 表の filter は既定で true です。filter を true にするだけで ▼ を
        // 張らないと、表のデザインの「フィルタのボタン」を1回押したときに
        // 「消しました」になります(2026-09-02)。張る処理は入切と同じ関数を通します
        let i = self.book.sheets[self.active].tables.len() - 1;
        self.apply_table_filter(i);
        self.dirty = true;
        self.status = match label {
            Some(l) => ui::tf!(
                "turned_into_table_can",
                a.a1(),
                b.a1(),
                l
            ),
            None => ui::tf!(
                "turned_into_table_header",
                a.a1(),
                b.a1()
            ),
        }
        .into();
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
            "copystyle" => {
                self.commit();
                // The whole selected range is picked up, and keeps its pattern when it is painted
                let (a, b) = self.sel_rect();
                let grid: Vec<Vec<CellFormat>> = (a.row..=b.row)
                    .map(|r| {
                        (a.col..=b.col)
                            .map(|c| self.sheet().get(Pos::new(r, c)).map(|x| x.fmt.clone()).unwrap_or_default())
                            .collect()
                    })
                    .collect();
                self.brush = Some(grid);
                self.status = ui::t!("format_picked_up_painted").into();
            }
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
            "incfont" | "decfont" => {
                // The size of a cell that names none is the book's default font (10 in a book
                // whose default is 10)
                let std = self.default_pt();
                let up = id == "incfont";
                self.fmt(|f| {
                    let pt = f.size_c.map(|c| c as f32 / 100.0).unwrap_or(std);
                    let pt = ui::combo::step_size_with(Some(std), pt, up);
                    f.size_c = Some((pt * 100.0) as u32);
                })
            }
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
            "cell-ins" | "cell-del" => {
                self.commit();
                let at = self.pop_anchor();
                let ins = id == "cell-ins";
                let shift = if ins {
                    [ui::item!("shift_cells_right"), ui::item!("shift_cells_down")]
                } else {
                    [ui::item!("shift_cells_left"), ui::item!("shift_cells_up")]
                };
                self.pick_kind = if ins { "cell-ins-pick" } else { "cell-del-pick" };
                self.pick = Some((
                    menu(&[shift[0], shift[1], ui::item!("entire_row"), ui::item!("entire_column")]),
                    at,
                ));
            }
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
            "clear" => {
                self.commit();
                let at = self.pop_anchor();
                self.pick_kind = "clear-pick";
                self.pick = Some((
                    menu(&[
                        ui::item!("all"),
                        ui::item!("formats"),
                        ui::item!("formulas_and_values"),
                        ui::item!("comment"),
                        ui::item!("hyperlink_menu"),
                    ]),
                    at,
                ));
            }
            // フィル(下方向)。式は相対参照がずれ、$ は止まる。
            // 書式も一緒に写す(帳票の列は書式ごと揃える)。
            // `fill-num`(リボンのフィル)は、上に並ぶ数が連続していれば
            // 続きの数を埋める。`fill-down`(Ctrl+D)はいつも写す
            "fill-num" | "fill-down" => {
                let series_ok = id == "fill-num";
                let (a, b) = self.sel_rect();
                if a.row == b.row {
                    // 高さ1の選択は**上の行を写す**(本家の Ctrl+D と同じ)。
                    // 端まで選択は空の手前で止まる決めなので、空の最終セルを
                    // 埋める一手はこちらが受け持つ(発注者 2026-08-14)
                    if a.row == 0 {
                        self.status = ui::t!("row_1_no_row").into();
                    } else {
                        self.commit();
                        if !self.is_large() {
                            self.checkpoint();
                        }
                        let sh = &self.book.sheets[self.active];
                        let mut put: Vec<(Pos, Cell)> = Vec::new();
                        let mut ph: Vec<(Pos, Option<Pos>)> = Vec::new();
                        let mut n = 0usize;
                        for c in a.col..=b.col {
                            let Some(src) = crate::util::shown(sh, Pos::new(a.row - 1, c)).map(|x| x.into_owned()) else {
                                continue;
                            };
                            let mut cell = src.clone();
                            if let Some(f) = &src.formula {
                                cell.formula = Some(book::offset_refs(f, 1, 0));
                            }
                            put.push((Pos::new(a.row, c), cell));
                            ph.push((Pos::new(a.row, c), Some(Pos::new(a.row - 1, c))));
                            n += 1;
                        }
                        if !self.fill_write(put) {
                            return;
                        }
                        self.fill_readings(ph);
                        recalc_book(&mut self.book, self.active);
                        self.dirty = true;
                    // カーソルのセルは打ちかけの欄を映す — 同期しないと
                    // **書けたのに空に見える**(発注者 2026-08-14。選択の
                    // 最後のセル=カーソルの居場所なので、いつも最後だけ
                    // 空に見えた)
                    self.sync_input();
                        let _ = n;
                        self.status = ui::tf!(
                            "copied_3",
                            Self::range_label(Pos::new(a.row - 1, a.col), Pos::new(a.row - 1, b.col)),
                            Self::range_label(a, b)
                        )
                        .into();
                    }
                } else {
                    self.commit();
                    if !self.is_large() {
                        self.checkpoint();
                    }
                    let sh = &self.book.sheets[self.active];
                    let mut put: Vec<(Pos, Cell)> = Vec::new();
                    let mut ph: Vec<(Pos, Option<Pos>)> = Vec::new();
                    let mut n = 0usize;
                    let mut series_cols = 0usize;
                    for c in a.col..=b.col {
                        // 選択の上端から続く数(式でない)を読む。最後の1行は
                        // 埋める側に残す。連続した数なら続きを作る(1つだけ
                        // なら 1 ずつ増やす — フィルハンドルと同じ決め)
                        let series = if series_ok {
                            let mut top: Vec<Option<Cell>> = Vec::new();
                            for r in a.row..b.row {
                                match crate::util::shown(sh, Pos::new(r, c)) {
                                    Some(x) if x.formula.is_none()
                                        && matches!(x.value, Value::Number(_)) =>
                                    {
                                        top.push(Some(x.into_owned()))
                                    }
                                    _ => break,
                                }
                            }
                            number_series(&top).map(|(last, step)| (last, step, top.len() as u32))
                        } else {
                            None
                        };
                        if let Some((last, step, len)) = series {
                            series_cols += 1;
                            for r in a.row + len..=b.row {
                                let p = Pos::new(r, c);
                                let fmt = crate::util::shown(sh, Pos::new(a.row + len - 1, c)).map(|c| c.fmt.clone())
                                    .unwrap_or_default();
                                let k = (r - (a.row + len - 1)) as f64;
                                put.push((
                                    p,
                                    Cell { formula: None, value: Value::Number(last + step * k), fmt },
                                ));
                                ph.push((p, None));
                                n += 1;
                            }
                            continue;
                        }
                        // 一番上が空でも黙って飛ばさない — 空を配る
                        // (中身を消す。書式は残す — 帳票の枠を壊さない)
                        let src = crate::util::shown(sh, Pos::new(a.row, c)).map(|x| x.into_owned());
                        for r in a.row + 1..=b.row {
                            let p = Pos::new(r, c);
                            let mut cell = match &src {
                                Some(s) => s.clone(),
                                None => {
                                    let fmt = crate::util::shown(sh, p).map(|c| c.fmt.clone()).unwrap_or_default();
                                    Cell { formula: None, value: Value::Empty, fmt }
                                }
                            };
                            if let Some(f) = src.as_ref().and_then(|s| s.formula.as_ref()) {
                                cell.formula =
                                    Some(book::offset_refs(f, (r - a.row) as i64, 0));
                            }
                            put.push((p, cell));
                            ph.push((p, Some(Pos::new(a.row, c))));
                            n += 1;
                        }
                    }
                    if !self.fill_write(put) {
                        return;
                    }
                    self.fill_readings(ph);
                    recalc_book(&mut self.book, self.active);
                    self.dirty = true;
                    // カーソルのセルは打ちかけの欄を映す — 同期しないと
                    // **書けたのに空に見える**(発注者 2026-08-14。選択の
                    // 最後のセル=カーソルの居場所なので、いつも最後だけ
                    // 空に見えた)
                    self.sync_input();
                    let _ = n;
                    self.status = if series_cols > 0 {
                        ui::tf!("filled_series", Self::range_label(a, b)).into()
                    } else {
                        ui::tf!(
                            "copied_3",
                            Self::range_label(Pos::new(a.row, a.col), Pos::new(a.row, b.col)),
                            Self::range_label(Pos::new(a.row + 1, a.col), b)
                        )
                        .into()
                    };
                }
            }
            // Fill Up and Fill Left (the Fill menu of the Home tab, as in Euro-Office). With
            // several rows (columns) selected the last row (column) is copied to the ones
            // above (to the left); with one the row below (column to the right) is copied.
            // Relative references move by the distance and `$` ones stay, as in Fill Down.
            "fill-up" | "fill-left" => {
                let up = id == "fill-up";
                let (a, b) = self.sel_rect();
                let span = if up { b.row - a.row } else { b.col - a.col };
                self.commit();
                if !self.is_large() {
                    self.checkpoint();
                }
                let sh = &self.book.sheets[self.active];
                let mut put: Vec<(Pos, Cell)> = Vec::new();
                let mut ph: Vec<(Pos, Option<Pos>)> = Vec::new();
                // (source line, first target line, last target line)
                let (src_line, first, last) = if span == 0 {
                    let from = if up { a.row + 1 } else { a.col + 1 };
                    (from, if up { a.row } else { a.col }, if up { a.row } else { a.col })
                } else if up {
                    (b.row, a.row, b.row - 1)
                } else {
                    (b.col, a.col, b.col - 1)
                };
                let (c0, c1) = if up { (a.col, b.col) } else { (a.row, b.row) };
                for cross in c0..=c1 {
                    let at = |line: u32| {
                        if up { Pos::new(line, cross) } else { Pos::new(cross, line) }
                    };
                    let src = crate::util::shown(sh, at(src_line)).map(|x| x.into_owned());
                    for line in first..=last {
                        let p = at(line);
                        let mut cell = match &src {
                            Some(s) => s.clone(),
                            None => {
                                let fmt = crate::util::shown(sh, p).map(|c| c.fmt.clone()).unwrap_or_default();
                                Cell { formula: None, value: Value::Empty, fmt }
                            }
                        };
                        if let Some(f) = src.as_ref().and_then(|s| s.formula.as_ref()) {
                            let d = line as i64 - src_line as i64;
                            cell.formula = Some(if up {
                                book::offset_refs(f, d, 0)
                            } else {
                                book::offset_refs(f, 0, d)
                            });
                        }
                        put.push((p, cell));
                        ph.push((p, Some(at(src_line))));
                    }
                }
                if !self.fill_write(put) {
                    return;
                }
                self.fill_readings(ph);
                recalc_book(&mut self.book, self.active);
                self.dirty = true;
                self.sync_input();
                self.status = ui::tf!(
                    "copied_3",
                    Self::range_label(
                        if up { Pos::new(src_line, a.col) } else { Pos::new(a.row, src_line) },
                        if up { Pos::new(src_line, b.col) } else { Pos::new(b.row, src_line) }
                    ),
                    Self::range_label(a, b)
                )
                .into();
            }
            // 右へコピー(Ctrl+R)。リボンには無い — 鍵盤の道だけ。
            // fill-num(下へ)の姉妹で、先頭列を右へ写す。式は相対参照が
            // 列方向にずれ、$ は止まる(offset_refs が同じ規則で見る)
            "fill-right" => {
                let (a, b) = self.sel_rect();
                if a.col == b.col {
                    // 幅1の選択は**左の列を写す**(本家の Ctrl+R と同じ)
                    if a.col == 0 {
                        self.status = ui::t!("column_no_column_left").into();
                    } else {
                        self.commit();
                        if !self.is_large() {
                            self.checkpoint();
                        }
                        let sh = &self.book.sheets[self.active];
                        let mut put: Vec<(Pos, Cell)> = Vec::new();
                        let mut ph: Vec<(Pos, Option<Pos>)> = Vec::new();
                        let mut n = 0usize;
                        for r in a.row..=b.row {
                            let Some(src) = crate::util::shown(sh, Pos::new(r, a.col - 1)).map(|x| x.into_owned()) else {
                                continue;
                            };
                            let mut cell = src.clone();
                            if let Some(f) = &src.formula {
                                cell.formula = Some(book::offset_refs(f, 0, 1));
                            }
                            put.push((Pos::new(r, a.col), cell));
                            ph.push((Pos::new(r, a.col), Some(Pos::new(r, a.col - 1))));
                            n += 1;
                        }
                        if !self.fill_write(put) {
                            return;
                        }
                        self.fill_readings(ph);
                        recalc_book(&mut self.book, self.active);
                        self.dirty = true;
                    // カーソルのセルは打ちかけの欄を映す — 同期しないと
                    // **書けたのに空に見える**(発注者 2026-08-14。選択の
                    // 最後のセル=カーソルの居場所なので、いつも最後だけ
                    // 空に見えた)
                    self.sync_input();
                        let _ = n;
                        self.status = ui::tf!(
                            "copied_3",
                            Self::range_label(Pos::new(a.row, a.col - 1), Pos::new(b.row, a.col - 1)),
                            Self::range_label(a, b)
                        )
                        .into();
                    }
                } else {
                    self.commit();
                    if !self.is_large() {
                        self.checkpoint();
                    }
                    let sh = &self.book.sheets[self.active];
                    let mut put: Vec<(Pos, Cell)> = Vec::new();
                    let mut ph: Vec<(Pos, Option<Pos>)> = Vec::new();
                    let mut n = 0usize;
                    for r in a.row..=b.row {
                        // 左端が空でも黙って飛ばさない(下へコピーと同じ決め)
                        let src = crate::util::shown(sh, Pos::new(r, a.col)).map(|x| x.into_owned());
                        for c in a.col + 1..=b.col {
                            let p = Pos::new(r, c);
                            let mut cell = match &src {
                                Some(s) => s.clone(),
                                None => {
                                    let fmt = crate::util::shown(sh, p).map(|c| c.fmt.clone()).unwrap_or_default();
                                    Cell { formula: None, value: Value::Empty, fmt }
                                }
                            };
                            if let Some(f) = src.as_ref().and_then(|s| s.formula.as_ref()) {
                                cell.formula =
                                    Some(book::offset_refs(f, 0, (c - a.col) as i64));
                            }
                            put.push((p, cell));
                            ph.push((p, Some(Pos::new(r, a.col))));
                            n += 1;
                        }
                    }
                    if !self.fill_write(put) {
                        return;
                    }
                    self.fill_readings(ph);
                    recalc_book(&mut self.book, self.active);
                    self.dirty = true;
                    // カーソルのセルは打ちかけの欄を映す — 同期しないと
                    // **書けたのに空に見える**(発注者 2026-08-14。選択の
                    // 最後のセル=カーソルの居場所なので、いつも最後だけ
                    // 空に見えた)
                    self.sync_input();
                    let _ = n;
                    self.status = ui::tf!(
                        "copied_3",
                        Self::range_label(a, Pos::new(b.row, a.col)),
                        Self::range_label(Pos::new(a.row, a.col + 1), b)
                    )
                    .into();
                }
            }
            // 塗りつぶし。黄 → 水色 → 解除(色を選ぶ小窓がまだ無い)
            // 結合は本家の4択(結合して中央/横方向/結合だけ/解除)
            "merge" => {
                self.commit();
                {
                    // Euro-Office opens the list for a single cell too (Unmerge acts on a merged cell)
                    let at = self.pop_anchor();
                    self.pick_kind = "merge-pick";
                    self.pick = Some((
                        menu(&[
                            ui::item!("merge_centre"),
                            ui::item!("merge_across_row_row"),
                            ui::item!("merge_cells_leave_alignment"),
                            ui::item!("unmerge"),
                        ]),
                        at,
                    ));
                }
            }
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
            "setfilter" => {
                // One Undo step brings the filter (and the rows it hid) back
                self.commit();
                self.store_filter();
                if self.auto_filter.is_some() {
                    self.checkpoint();
                    self.auto_filter = None;
                    self.filter_panel = None;
                    self.status = ui::t!("filter_range_removed").into();
                } else {
                    // The filter of a large table covers the whole table, whatever is selected
                    let (a, b) = if self.anchor.is_some() && !self.is_large() && self.sel_rect().0 != self.sel_rect().1 {
                        self.sel_rect()
                    } else if self.is_large() {
                        let (rows, cols) = self.sheet().extent();
                        if rows < 2 || cols == 0 {
                            self.status = ui::t!("no_table_filter_needs").into();
                            return;
                        }
                        (Pos::new(0, 0), Pos::new(rows - 1, cols - 1))
                    } else {
                        // One cell: the table that is connected to it (Euro-Office), not the
                        // whole used range
                        self.sheet().current_region(self.cursor, self.cursor)
                    };
                    if a.row == b.row {
                        self.status = ui::t!("no_table_filter_needs").into();
                        return;
                    }
                    self.checkpoint();
                    self.auto_filter = Some(AutoFilter { range: (a, b), hide: Default::default(), conds: Default::default() });
                    self.status = ui::tf!(
                        "filter_range_set_use",
                        a.a1(), b.a1()
                    )
                    .into();
                }
                self.sync_filter_hidden();
            }
            "clear-filter" => {
                // **掛かっていないのに「解きました」と言わない**
                // (2026-08-21 の B-5)。灰色にするからには、押したときの
                // 返事も本当のことを言います
                if self.auto_filter.is_none() {
                    self.status = ui::t!("no_filter_applied").into();
                    return;
                }
                self.commit();
                self.store_filter();
                self.checkpoint();
                // The conditions go and the filter stays, with its arrows (Euro-Office)
                if let Some(f) = self.auto_filter.as_mut() {
                    f.hide.clear();
                    f.conds.clear();
                }
                self.filter_panel = None;
                self.sync_filter_hidden();
                self.status = ui::t!("filter_cleared").into();
            }
            // 印刷の設定。モデルに置き、保存で原文へ織り込み、PDF が従う。
            // どれもシートの控えで1手戻せる
            "pageorient" => {
                self.commit();
                self.checkpoint();
                let sh = self.sheet_mut();
                sh.landscape = !sh.landscape;
                let landscape = sh.landscape;
                self.dirty = true;
                self.status = ui::tf!(
                    "page_orientation_applies_pdf",
                    if landscape { ui::t!("landscape_2") } else { ui::t!("portrait") }
                )
                .into();
            }
            "pagesize" => {
                self.commit();
                self.checkpoint();
                // A4 → A3 → B4 → B5 → A5 → A4 の順で回す
                const CYCLE: [u32; 5] = [9, 8, 12, 13, 11];
                let sh = self.sheet_mut();
                let now = sh.paper_size.unwrap_or(9);
                let i = CYCLE.iter().position(|c| *c == now).unwrap_or(0);
                let next = CYCLE[(i + 1) % CYCLE.len()];
                sh.paper_size = Some(next);
                self.dirty = true;
                let name = paper_mm(next).map(|(_, _, n)| n).unwrap_or("A4");
                self.status = ui::tf!("paper_b_sizes_jis", name).into();
            }
            "pagemargins" => self.open_page_setup(),
            // The Layout tab's lists (Euro-Office: Margins, Orientation, Size and Print
            // area open a list under the button). The commands above stay the direct
            // actions that Python and the keyboard use.
            // The View tab's Zoom combo box: the usual percentages under it
            "zoom-menu" => {
                self.commit();
                let at = self.pop_anchor();
                let now = (self.zoom * 100.0).round() as u32;
                let items = ui::zoom::STEPS
                    .iter()
                    .map(|p| (p.to_string(), format!("{}{p}%", if *p == now { "✓ " } else { "" })))
                    .collect();
                self.pick_note = None;
                self.pick_kind = "zoom-pick";
                self.pick = Some((items, at));
            }
            "chart-menu" => {
                self.commit();
                self.chart_menu();
            }
            // Named ranges: Name manager, Define name, Paste name (Euro-Office's list)
            "names-menu" => {
                self.commit();
                let at = self.pop_anchor();
                self.pick_note = None;
                self.pick_kind = "names-pick";
                self.pick = Some((vec![
                    ("manager".into(), ui::t!("nb_manager").to_string()),
                    ("define".into(), ui::t!("define_name").to_string()),
                    ("paste".into(), ui::t!("nm_menu_paste").to_string()),
                ], at));
            }
            "margins-menu" | "orient-menu" | "size-menu" | "area-menu" => {
                self.commit();
                let at = self.pop_anchor();
                let sh = self.sheet();
                let mark = |on: bool, l: &str| if on { format!("✓ {l}") } else { l.to_string() };
                let mut items: Vec<(String, String)> = Vec::new();
                let mut checked: Vec<String> = Vec::new();
                match id {
                    "margins-menu" => {
                        let now = sh.margins_mm.unwrap_or((20.0, 20.0, 20.0, 20.0));
                        let same = |a: (f32, f32, f32, f32)| {
                            (a.0 - now.0).abs() < 0.2 && (a.1 - now.1).abs() < 0.2
                                && (a.2 - now.2).abs() < 0.2 && (a.3 - now.3).abs() < 0.2
                        };
                        let names = [ui::t!("cp_margins_normal"), ui::t!("cp_margins_narrow"), ui::t!("cp_margins_wide")];
                        // Name, then the four margins as Euro-Office's rows show them
                        let (cm, u) = (ui::papers::cm, ui::t!("rp_cm"));
                        for (i, m) in Self::MARGIN_SETS.iter().enumerate() {
                            items.push((format!("m:{i}"), format!(
                                "{}\n{}: {} {u}   {}: {} {u}\n{}: {} {u}   {}: {} {u}", names[i],
                                ui::t!("rp_top"), cm(m.2), ui::t!("rp_left"), cm(m.0),
                                ui::t!("rp_bottom"), cm(m.3), ui::t!("rp_right"), cm(m.1))));
                            if same(*m) {
                                checked.push(format!("m:{i}"));
                            }
                        }
                        items.push(("custom".into(), ui::t!("pg_custom_margins").to_string()));
                        self.pick_kind = "lay-margins";
                    }
                    "orient-menu" => {
                        items.push(("o:0".into(), mark(!sh.landscape, ui::t!("cp_portrait"))));
                        items.push(("o:1".into(), mark(sh.landscape, ui::t!("cp_landscape"))));
                        self.pick_kind = "lay-orient";
                    }
                    "size-menu" => {
                        let now = sh.paper_size.unwrap_or(9);
                        for (c, t) in crate::util::paper_rows() {
                            // "A4 (21 x 29.7 cm)" becomes the name and, under it, the size
                            let t = match t.rfind(" (") {
                                Some(i) => format!("{}\n{}", &t[..i], t[i + 2..].trim_end_matches(')')),
                                None => t,
                            };
                            items.push((format!("s:{c}"), t));
                            if c == now {
                                checked.push(format!("s:{c}"));
                            }
                        }
                        items.push(("custom".into(), ui::t!("pg_custom_size").to_string()));
                        self.pick_kind = "lay-size";
                    }
                    _ => {
                        items.push(("set".into(), ui::t!("lay_set_print_area").to_string()));
                        items.push(("clear".into(), ui::t!("lay_clear_print_area").to_string()));
                        items.push(("add".into(), ui::t!("lay_add_print_area").to_string()));
                        self.pick_kind = "lay-area";
                    }
                }
                self.pick_checked = checked;
                self.pick = Some((items, at));
            }
            "printarea" => {
                self.commit();
                if self.anchor.is_some() {
                    self.checkpoint();
                    let range = self.sel_rect();
                    let had = self.sheet().print_areas.clone();
                    self.sheet_mut().print_areas = vec![range];
                    self.dirty = true;
                    self.status = if had.is_empty() {
                        format!(
                            "印刷範囲: {}:{}(もう一度押すと解除。足すなら「範囲を足す」)",
                            range.0.a1(),
                            range.1.a1()
                        )
                    } else {
                        format!(
                            "印刷範囲を {}:{} に置き換えました(前の {} 域は外しました)",
                            range.0.a1(),
                            range.1.a1(),
                            had.len()
                        )
                    }
                    .into();
                } else if !self.sheet().print_areas.is_empty() {
                    self.checkpoint();
                    self.sheet_mut().print_areas.clear();
                    self.dirty = true;
                    self.status = ui::t!("print_area_cleared_everything").into();
                } else {
                    self.status =
                        ui::t!("select_print_area_shift").into();
                }
            }
            // 大文字小文字。選択の英字に小文字があれば大文字へ、無ければ小文字へ
            // 大文字小文字の変更。本家は5択のサブメニュー —
            // **図形の並べ替えと整列。** 中身は右クリックの図形メニューと
            // 同じ物です(2026-08-29)。腕はあったのに、リボンの札だけが
            // 灰色で届きませんでした
            "img-movefrwd" | "img-movebkwd" => {
                if self.shape_sel.is_none() {
                    self.status = ui::tf!("select_more_shapes_first", 1).into();
                } else {
                    self.shape_menu_action(if id == "img-movefrwd" {
                        "sh-forward"
                    } else {
                        "sh-backward"
                    });
                }
            }
            // 束ねる / 束を解く(同じ札で入切。本家と同じ)
            "img-group" => {
                self.commit();
                self.shape_group();
            }
            "img-align" | "shapes-merge" => {
                self.commit();
                let sub = if id == "img-align" { "sh-align" } else { "sh-bool" };
                // **押せない物は一覧に出しません。** 整列は2つ以上、
                // 分布は3つ以上、結合は2つ以上の図形が要ります
                let items: Vec<(String, String)> = self
                    .menu_sub_entries(sub)
                    .into_iter()
                    .filter(|(_, _, ok)| *ok)
                    .map(|(i, l, _)| (i.to_string(), l.to_string()))
                    .collect();
                if items.is_empty() {
                    self.status = ui::t!("select_two_shapes_ctrl").into();
                } else {
                    let at = self.pop_anchor();
                    self.pick_kind = sub;
                    self.pick = Some((items, at));
                }
            }
            // 大小のトグルだけの仮実装をやめ、一覧から選ぶ
            "changecase" => {
                self.commit();
                let at = self.pop_anchor();
                self.pick_kind = "changecase";
                self.pick = Some((menu(&case_modes()), at));
            }
            // 数値の書式・セルのスタイル: 書式の小窓(道具箱)を開く
            // 数値の書式。本家のドロップダウン相当の一覧(その他=コード直打ち)
            "format" => {
                self.commit();
                let at = self.pop_anchor();
                // Mark the current format with ✓ and say it in the status bar too (in Excel
                // the combo box follows the selected cell's format; this stands in for that)
                let cur = self
                    .shown_cell(self.cursor)
                    .and_then(|c| c.fmt.number_format.clone());
                // Euro-Office's list: names only (the sample on the right is drawn from the
                // key, see `numfmt_pick_panel`)
                let fmts = Calc::eo_numfmts();
                let cur_row = fmts
                    .iter()
                    .find(|(_, _, code)| *code == cur)
                    .map(|(k, l, _)| (*k, l.clone()));
                let mut items: Vec<(String, String)> =
                    fmts.iter().map(|(k, l, _)| (k.to_string(), l.clone())).collect();
                items.push(("other_more".to_string(), ui::t!("nfl_more").to_string()));
                self.status = match (&cur_row, &cur) {
                    (Some((_, l)), _) => ui::tf!("current_format", l).into(),
                    (None, Some(code)) => ui::tf!("current_format_custom_code", code).into(),
                    (None, None) => ui::t!("current_format_general").into(),
                };
                self.pick_kind = "numfmt-pick";
                self.pick = Some((items, at));
            }
            // セルの書式設定のパネル。開いているときにもう一度押すと閉じます
            "cell-format" => {
                if self.fmt_panel.is_some() {
                    self.fmt_panel = None;
                    return;
                }
                let at = self
                    .cell_origin_px(self.cursor)
                    .map(|(x, y)| (x + 16.0, y + 16.0))
                    .unwrap_or((self.head_w_full() + 24.0, ROW_H + 24.0));
                self.fmt_panel = Some(at);
            }
            // 書体: 打つほど絞られるコンボ(照合は日本語名と英語名の両方)。
            // 一覧に無い書体名も打てる。一覧は各項をその書体で描く(view.rs)
            "fontname" => {
                // (鍵=画面に出す名前, 副名=英語名)。絞り込みは両方を見る。
                // 副名が同じでも鍵は画面の文言ではない — 訳したら別の書体を指す
                let all = typeset::font::list();
                let mut vals: Vec<(String, String)> = Vec::new();
                // 頭に「最近使った書体」— recent_symbols と同じ運び。案内の行を挟む
                let recent: Vec<String> = self
                    .recent_fonts
                    .iter()
                    .filter(|n| all.iter().any(|f| &f.name == *n))
                    .cloned()
                    .collect();
                if !recent.is_empty() {
                    for n in &recent {
                        vals.push((n.clone(), n.clone()));
                    }
                }
                // Every font on the machine, as Euro-Office lists them (a Latin-only font
                // such as Calibri's stand-in is there too, and the current font is found in it)
                for f in all.iter() {
                    vals.push((f.name.clone(), f.name.clone()));
                }
                if vals.is_empty() {
                    self.status = ui::t!("no_font_found_can").into();
                } else {
                    let at = self.pop_anchor();
                    let cur = self.cur_font_name();
                    self.open_combo("font", vals, at, &cur);
                }
            }
            // 大きさ: 一覧は共通の表(sizes_with)。ブックの標準は見た目の元
            // (booktmpl)が繋がったら差し込む — いまは指定なしで Excel の並び。
            // 自由入力(打った数)は 4〜409pt・0.5 刻みに黙って丸める。
            // 丸めは画面の入力だけ(apply_pick)
            "fontsize" => {
                let at = self.pop_anchor();
                let cur = ui::combo::size_label(self.cur_size_pt());
                // Euro-Office's list (Toolbar.js cmbFontSize): 8 to 96
                const EO_SIZES: [f32; 17] = [
                    8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0, 72.0, 96.0,
                ];
                let vals: Vec<(String, String)> = plain(EO_SIZES.into_iter().map(ui::combo::size_label));
                self.open_combo("size", vals, at, &cur);
            }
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
            "trace-prec" => {
                self.commit();
                let deps = self
                    .sheet()
                    .get(self.cursor)
                    .and_then(|c| c.formula.as_ref())
                    // 列全体の参照は、中身のある所まで(100 万行を光らせない)
                    .map(|f| book::calc::deps_within(f, self.sheet().extent()))
                    .unwrap_or_default();
                if deps.is_empty() {
                    self.status = ui::t!("cells_formula_references_no").into();
                } else {
                    self.status = ui::tf!(
                        "highlighted_precedent_cells_clear",
                        self.cursor.a1(),
                        deps.len()
                    )
                    .into();
                    // 起点(いまのセル)も入れる。矢印は true(参照元)から
                    // false(参照先)へ引く — view.rs の矢印がこの向きを読む
                    self.trace = deps.into_iter().map(|p| (p, true)).collect();
                    self.trace.push((self.cursor, false));
                    self.trace_prec = true;
                }
            }
            "trace-dep" => {
                self.commit();
                let me = self.cursor;
                let ext = self.sheet().extent();
                let dependents: Vec<Pos> = self
                    .sheet()
                    .cells
                    .iter()
                    .filter(|(_, c)| {
                        c.formula
                            .as_ref()
                            .is_some_and(|f| book::calc::deps_within(f, ext).contains(&me))
                    })
                    .map(|(p, _)| *p)
                    .collect();
                if dependents.is_empty() {
                    self.status = ui::tf!("no_formula_refers", me.a1()).into();
                } else {
                    self.status = ui::tf!(
                        "highlighted_dependent_cells_clear",
                        me.a1(),
                        dependents.len()
                    )
                    .into();
                    self.trace = dependents.into_iter().map(|p| (p, false)).collect();
                    self.trace.push((me, true));
                    self.trace_prec = false;
                }
            }
            // The main part of the split button: all arrows go at once
            "remove-arrows-now" => {
                if self.trace.is_empty() {
                    self.status = ui::t!("no_trace_arrows_showing").into();
                } else {
                    self.trace.clear();
                    self.status = ui::t!("trace_cleared").into();
                }
            }
            "remove-arrows" => {
                if self.trace.is_empty() {
                    self.status = ui::t!("no_trace_arrows_showing").into();
                    return;
                }
                // Euro-Office's list: all arrows, those of the precedents, those of the dependents
                self.commit();
                let at = self.pop_anchor();
                self.pick_note = None;
                self.pick_kind = "arrows-pick";
                self.pick = Some((vec![
                    ("all".into(), ui::t!("cap_remove_arrows").to_string()),
                    ("prec".into(), ui::t!("rem_prec_arrows").to_string()),
                    ("dep".into(), ui::t!("rem_dep_arrows").to_string()),
                ], at));
            }
            // 推奨チャート = 範囲の形に合う種類を一覧に並べる(py.rs)
            "insrecommend" => {
                self.commit();
                self.recommend_chart();
            }
            // ピボットテーブル = polars が裏方。結果は「その時の値」で右に置く
            // (元が変わったら選び直してもう一度 — 開く=再計算の仕掛けは持たない)
            "pivot-insert" => {
                self.commit();
                // 範囲を選んでいなければ表全体を自動検出(オートフィルタと同じ)。
                // カーソルを表に置くだけで挿入できる — 範囲選択は絞りたいときだけ
                let picked = if self.anchor.is_some() {
                    Some(self.sel_rect())
                } else {
                    let (rows, cols) = self.sheet().extent();
                    (rows >= 2 && cols > 0)
                        .then(|| (Pos::new(0, 0), Pos::new(rows - 1, cols - 1)))
                };
                if let Some((a, b)) = picked {
                    if b.row <= a.row {
                        self.status = ui::t!("data_rows_needed_below").into();
                    } else {
                        let headers: Vec<String> = (a.col..=b.col)
                            .map(|c| {
                                let v = self
                                    .sheet()
                                    .get(Pos::new(a.row, c))
                                    .map(|x| x.value.display())
                                    .unwrap_or_default();
                                if v.is_empty() { col_name(c) } else { v }
                            })
                            .collect();
                        self.pivot_pend = Some(PivotPend {
                            a,
                            b,
                            headers,
                            rows_sel: Vec::new(),
                            cols_sel: Vec::new(),
                            val_sel: String::new(),
                            replace: None,
                        });
                        // **おすすめを先に並べます**(2026-08-09 発注者確定の
                        // 方針: 先回りして作らず、候補を出して人が選ぶ)。
                        // 候補が1つも無ければ、これまでどおり行の選択から
                        if self.pivot_suggest_pick() {
                            self.status = ui::t!("choose_suggested_layout_can").into();
                        } else {
                            self.status = ui::t!("click_headers_lay_out").into();
                            self.pivot_pick("pivot-rows-pick");
                        }
                    }
                } else {
                    // **理由を言う。** clippy の指摘を直したとき、ここを丸ごと
                    // 消していた(2026-08-11)。押しても何も起きないボタンに
                    // なっていて、家訓に真正面から反していた —
                    // 見つけたのは `lang` の文言の門番で、「もう使っていない訳が
                    // 1句あります」と鳴った。**別の crate の検査が拾った**
                    self.status =
                        ui::t!("no_source_table_row").into();
                }
            }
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
            "prot-range" => {
                self.commit();
                if self.password_holds_protection() {
                    cx.notify();
                    return;
                }
                if self.anchor.is_none() {
                    self.status = ui::t!("select_range_first").into();
                    return;
                }
                let (a, b) = self.sel_rect();
                let sq = format!("{}:{}", a.a1(), b.a1());
                self.checkpoint();
                let ima = self.sheet().protect_ranges.iter().position(|(_, r)| *r == sq);
                match ima {
                    Some(i) => {
                        let (gone, _) = self.sheet_mut().protect_ranges.remove(i);
                        self.sheet_mut().protect_range_keys.remove(&gone);
                        self.status = ui::tf!("range_protection_removed", sq).into();
                    }
                    None => {
                        let n = self.sheet().protect_ranges.len() + 1;
                        let na = ui::tf!("protected_range_name", n).to_string();
                        self.sheet_mut().protect_ranges.push((na, sq.clone()));
                        // **シートの保護が無いと効きません。** 黙って効かない
                        // ままにせず、まとめて掛けます
                        if !self.sheet().protected {
                            self.sheet_mut().protected = true;
                        }
                        self.status = ui::tf!("range_protected", sq).into();
                    }
                }
                self.dirty = true;
            }
            "prot-book" => self.protect_book_button(),
            "prot-doc" => {
                let i = self.active;
                self.protect_sheet_button(i);
            }
            // セルのロック。**保護の効き目はここで決まる** — 保護中は
            // ロックの掛かったセルだけが堰き止められる。帳票は
            // 「記入欄のロックを外して、シートを保護する」が定石
            "cell-lock" => {
                // いま選んでいる所が全部ロック済みなら外す、でなければ掛ける
                let (a, b) = self.sel_rect();
                let all_locked = (a.row..=b.row).all(|r| {
                    (a.col..=b.col).all(|c| {
                        !self.sheet().get(Pos::new(r, c)).map(|x| x.fmt.unlocked).unwrap_or(false)
                    })
                });
                self.fmt(|f| f.unlocked = all_locked);
                self.status = if all_locked {
                    ui::t!("unlocked_cell_stays_writable").into()
                } else {
                    ui::t!("locked_not_writable_while").into()
                };
            }
            // **式を隠す。** ロックと同じ組(xlsx の <protection>)で、
            // こちらは「保護中、このセルの式を数式バーに出さない」。
            // 値は見える — 単価表の掛け率を伏せる、といった使い方
            "cell-hide-formula" => {
                let (a, b) = self.sel_rect();
                let all_shown = (a.row..=b.row).all(|r| {
                    (a.col..=b.col).all(|c| {
                        !self
                            .sheet()
                            .get(Pos::new(r, c))
                            .map(|x| x.fmt.formula_hidden)
                            .unwrap_or(false)
                    })
                });
                self.fmt(|f| f.formula_hidden = all_shown);
                self.status = if all_shown {
                    // **保護していないと効かないことを、その場で言う** —
                    // 押して何も起きないように見えるのが一番悪い
                    if self.sheet().protected {
                        ui::t!("formula_hidden_not_show").into()
                    } else {
                        ui::t!("marked_hide_formula_takes").into()
                    }
                } else {
                    ui::t!("formula_no_longer_hidden").into()
                };
            }
            // 保護中に何を許すか(本家の「このシートのすべてのユーザーに
            // 許可する操作」)。✓ の一覧を押して入切する
            "prot-allow" => {
                if self.password_holds_protection() {
                    cx.notify();
                    return;
                }
                let at = self.pop_anchor();
                let a = self.sheet().protect_allow.clone();
                // ☑/☐ は**見出しだけ**に付ける(鍵は名前そのもの — 入切の照合が走る)。
                // 名前は sheet の表、訳は calc の表 — 引き当ては鍵で
                let items: Vec<(String, String)> = a
                    .items()
                    .iter()
                    .map(|(n, on)| {
                        let l = crate::util::protect_allow_label(n);
                        (n.to_string(), format!("{} {}", if *on { "☑" } else { "☐" }, l))
                    })
                    .collect();
                self.pick_kind = "prot-allow";
                self.pick_note = Some(
                    ui::t!("allowed_while_protected_click").into(),
                );
                self.pick = Some((items, at));
            }
            // 暗号化。パスワードを決めると、保存で ECMA-376 Standard
            // (AES-128)の複合ファイルに包む。空 Enter で解除
            "prot-encrypt" => {
                self.pw_pending = None;
                self.pw_show = false;
                self.prompt = Some(("pw-set", Editor::new("")));
                self.status = if self.encrypt_pw.is_some() {
                    ui::t!("encryption_type_new_password").into()
                } else {
                    ui::t!("encrypt_type_password_press").into()
                };
            }
            // Digital signature: a `.sig` file beside the file (Ed25519). It does not
            // appear in Excel's signature line, and it says so. It detects that the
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
            "co-showcomment" => {
                let items = vec![
                    (
                        "list".to_string(),
                        if self.comment_list.is_some() {
                            ui::t!("close_comment_list").to_string()
                        } else {
                            ui::t!("show_comment_list").to_string()
                        },
                    ),
                    (
                        "tips".to_string(),
                        // **Keep the label short.** Anything wider than the popup is cut
                        // off and cannot be read (seen by actually running the app). That
                        // the notes stay attached is said by the status bar after the
                        // item is chosen.
                        if self.show_comments {
                            ui::t!("hide_notes_cells").to_string()
                        } else {
                            ui::t!("show_notes_cells").to_string()
                        },
                    ),
                ];
                let at = self.pop_anchor();
                self.pick_kind = "comment-show";
                self.pick = Some((items, at));
            }
            // 削除は範囲を選ばせる(本家の「現在/自分/すべて」)。
            // **押した瞬間に消さない** — すべてはブック全体に効く
            "co-delcomment" => {
                let n_all: usize =
                    self.book.sheets.iter().map(|s| s.comments.len()).sum();
                let items = vec![
                    (
                        "here".to_string(),
                        ui::tf!("comment_cell", self.cursor.a1()),
                    ),
                    ("mine".to_string(), ui::t!("my_comments").to_string()),
                    (
                        "all".to_string(),
                        ui::tf!("all_comments_whole_workbook", n_all),
                    ),
                ];
                let at = self.pop_anchor();
                self.pick_note =
                    Some(ui::t!("pick_how_far_delete").into());
                self.pick_kind = "comment-del";
                self.pick = Some((items, at));
            }
            // バージョン履歴。上書き保存のたびに .jo-history へ残る控えの一覧
            "co-history" => {
                if self.path.is_none() {
                    self.status =
                        ui::t!("not_file_yet_once").into();
                } else {
                    let v = self.versions();
                    if v.is_empty() {
                        self.status =
                            ui::t!("no_copies_yet_every").into();
                    } else {
                        let names: Vec<String> = v.iter().map(|(n, _)| n.clone()).collect();
                        self.pick_paths = v;
                        self.pick_kind = "history";
                        let at = self.pop_anchor();
                        // 控えの名前はファイル名 — 訳さない
                        self.pick = Some((plain(names), at));
                        self.status =
                            ui::t!("version_history_pick_one").into();
                    }
                }
            }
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
            "macros-record" => {
                if self.rec.is_none() {
                    self.rec_start();
                    return;
                }
                let Some(script) = self.rec_stop() else { return };
                // The binder is the document's folder; the screen asks to save first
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
                match pyrun::entry::add_entry(
                    &b,
                    pyrun::entry::PLUGINS,
                    &name,
                    Some(&script),
                ) {
                    Ok(_) => {
                        self.open_macros(Some(&name), cx);
                        self.status = ui::tf!("wrote_recording_lines", name, script.lines().count()).into();
                    }
                    Err(e) => self.status = ui::tf!("cannot_write_recording", e).into(),
                }
            }
            // View > Pause recording / Resume recording
            "macros-pause" => {
                if self.rec.is_some() {
                    self.rec_paused = !self.rec_paused;
                    self.status = if self.rec_paused {
                        ui::t!("macro_view_pause").into()
                    } else {
                        ui::t!("macro_view_resume").into()
                    };
                }
            }
            "py-line" => {
                self.prompt = Some(("py", Editor::new("")));
            }
            "py-calc" => {
                self.run_py_calc(cx);
            }
            // チェックボックス(セルの部品)。空のセルに FALSE を置くと
            // ☑/☐ で見え、空白キーで切り替わる(Excel では TRUE/FALSE の値)
            "inscheckbox" => {
                self.commit();
                // On a large table the selection ends at the table; a column of logical values
                // takes the checkbox, another column refuses it with the reason
                let large = self.is_large();
                let (a, b) = if large {
                    match self.large_sel() {
                        Ok(r) => r,
                        Err(why) => {
                            self.status = why.into();
                            return;
                        }
                    }
                } else {
                    self.sel_rect()
                };
                let mut empties = Vec::new();
                let mut bools = 0usize;
                let mut skipped = 0usize;
                for r in a.row..=b.row {
                    for c in a.col..=b.col {
                        let p = Pos::new(r, c);
                        match self.shown_cell(p).map(|x| x.value.clone()) {
                            None | Some(Value::Empty) => empties.push(p),
                            Some(Value::Bool(_)) => bools += 1,
                            _ => skipped += 1,
                        }
                    }
                }
                if empties.is_empty() && bools == 0 {
                    self.status =
                        ui::t!("pick_empty_cell_occupied").into();
                } else {
                    if !empties.is_empty() {
                        if !large {
                            self.checkpoint();
                        }
                        let mut put: Vec<(Pos, Cell)> = Vec::new();
                        for p in &empties {
                            let mut cell =
                                self.shown_cell(*p).map(|x| x.into_owned()).unwrap_or_default();
                            cell.formula = None;
                            cell.value = Value::Bool(false);
                            put.push((*p, cell));
                        }
                        if !self.fill_write(put) {
                            return;
                        }
                        recalc_book(&mut self.book, self.active);
                        self.dirty = true;
                        self.sync_input();
                    }
                    let skip_note = if skipped > 0 {
                        format!("。中身のある {skipped} セルは触っていません")
                    } else {
                        String::new()
                    };
                    self.status = ui::tf!(
                        "placed_checkboxes_toggle_space",
                        empties.len(),
                        skip_note
                    )
                    .into();
                }
            }
            // スライサー。カーソルの列の一意な値をボタンで並べ、押して絞る。
            // 絞り込みと同じく**見え方だけ**(保存される中身は変わらない)
            "insslicer" => {
                {
                    self.commit();
                    // **どの列にするかを選ばせる。** 前はカーソルの列を
                    // 黙って使っていたので、押した人は自分がどの列を
                    // スライサーにしたのか分からなかった(2026-08-13、
                    // 台帳「スライサー挿入時の列チェック」)。
                    // **開いている列には ☑ を付け、押すとその板を閉じる** —
                    // 何枚でも開ける造りになったので、開ける口と閉じる口を
                    // 同じ一覧にした(2026-08-13、台帳「複数列」)
                    let (rows, cols) = self.sheet().extent();
                    if rows < 2 {
                        self.status =
                            ui::t!("pick_column_slicer_data").into();
                    } else {
                        let items: Vec<(String, String)> = (0..cols)
                            .map(|c| {
                                let head = self
                                    .sheet()
                                    .get(Pos::new(0, c))
                                    .map(|x| x.value.display())
                                    .unwrap_or_default();
                                let name = col_name(c);
                                // 鍵は列の名前(A, B…)— 見出しは訳さないが、
                                // **空の見出しでも列を選べる**ようにする
                                let label = if head.trim().is_empty() {
                                    name.clone()
                                } else {
                                    format!("{name}: {head}")
                                };
                                // ☑/☐ は apply_pick が剥がしてから照合する
                                let on = self.slicers.iter().any(|s| s.col == c);
                                (name, format!("{} {label}", if on { "☑" } else { "☐" }))
                            })
                            .collect();
                        let at = self.pop_anchor();
                        self.pick_note =
                            Some(ui::t!("pick_columns_slicers_many").into());
                        self.pick_kind = "slicer-col";
                        self.pick = Some((items, at));
                    }
                }
            }
            // 方程式(数式エディタ)。式をパネルに打つと mathtext が清書して画像で置く
            "insequation" => {
                self.commit();
                self.prompt = Some(("equation", Editor::new("")));
                self.status =
                    ui::t!("equation_tex_notation_e").into();
            }
            // 下付き(vertAlign subscript)。上付きは本家 calc にも無い
            "subscript" => {
                self.fmt(|f| f.subscript = !f.subscript);
                self.status = ui::t!("subscript_toggled").into();
            }
            // 両端揃え(セルの横揃え。折り返した行を左右に伸ばす)
            "align-just" => {
                self.fmt(|f| {
                    f.align = if f.align == book::HAlign::Justify {
                        book::HAlign::General
                    } else {
                        book::HAlign::Justify
                    };
                    f.wrap = true; // 揃えるには折り返しが要る
                });
                self.status = ui::t!("justified_wrap_enabled_too").into();
            }
            // 文字の回転(縦書きのセル。90度ずつ回る)
            // 文字の向き: 本家のプリセット+任意の角度(第2便3段)
            "text-orient" => {
                let at = self.pop_anchor();
                // Euro-Office's list: no heading and no check marks, the last row opens the
                // alignment settings (here the right panel, which has the angle)
                let items: Vec<(String, String)> = [
                    ui::item!("no_rotation"),
                    ui::item!("rotate_up_45"),
                    ui::item!("rotate_down_45"),
                    ui::item!("vertical_stack_one_character"),
                    ui::item!("rotate_up_90"),
                    ui::item!("rotate_down_90"),
                ]
                .iter()
                .map(|(k, l)| (k.to_string(), l.to_string()))
                .chain([("cell_align_format".to_string(), ui::t!("cell_align_format").to_string())])
                .collect();
                self.pick_note = None;
                self.pick_kind = "orient-pick";
                self.pick = Some((items, at));
            }
            // 計算方法(自動 ⇔ 手動)。手動のときは F9 で計算する
            // Euro-Office's Calculation button lists "Calculate workbook" and "Calculate
            // current sheet"; the switch between automatic and manual is this program's own
            "calc-mode" => {
                self.commit();
                let at = self.pop_anchor();
                self.pick_note = None;
                self.pick_kind = "calc-pick";
                let mark = if self.auto_calc { "✓ " } else { "" };
                self.pick = Some((vec![
                    ("book".into(), ui::t!("calc_workbook").to_string()),
                    ("sheet".into(), ui::t!("calc_sheet").to_string()),
                    ("mode".into(), format!("{mark}{}", ui::t!("calc_auto"))),
                ], at));
            }
            "calc-mode-toggle" => {
                self.auto_calc = !self.auto_calc;
                // ファイルにも残す(calcPr)。開き直して勝手に自動へ戻さない
                self.book.calc_manual = !self.auto_calc;
                self.dirty = true;
                self.status = if self.auto_calc {
                    ui::t!("calculation_automatic_always_immediate").into()
                } else {
                    ui::t!("calculation_manual_f9_recalculates").into()
                };
            }
            // 参照の形式(A1 ⇔ R1C1)。式の中身は A1 のまま、見せ方と打ち方が変わる
            "ref-style" => {
                self.commit();
                self.book.r1c1 = !self.book.r1c1;
                self.dirty = true;
                self.sync_input(); // 数式バーの見せ方も切り替える
                self.status = if self.book.r1c1 {
                    ui::t!("reference_style_r1c1_r").into()
                } else {
                    ui::t!("reference_style_a1_usual").into()
                };
            }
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
            "insert-function" => {
                self.fn_dlg = Some(FnDlg {
                    search: Editor::new(""),
                    group: FN_RECENT,
                    sel: 0,
                    open: false,
                });
                self.status =
                    ui::t!("insert_function_type_filter").into();
            }
            // セルのスタイル(既定の書式の組。押すと一覧から選ぶ)
            "cell-styles" => {
                let at = self.pop_anchor();
                self.pick_kind = "cell-style";
                self.pick = Some((
                    cell_styles().iter().map(|(k, l, _)| (k.to_string(), l.to_string())).collect(),
                    at,
                ));
                self.status = ui::t!("cell_styles_pick_one").into();
            }
            // Sheet View: the list of the hidden sheets, to show one again. This program has no
            // named sheet views (Euro-Office's list); hiding a sheet is in the sheet tab's menu
            // and never happens from this button
            "sheet-view" => {
                let hidden: Vec<(usize, String)> = self
                    .book
                    .sheets
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.hidden)
                    .map(|(i, s)| (i, s.name.clone()))
                    .collect();
                if hidden.is_empty() {
                    self.status = ui::t!("no_hidden_sheets").into();
                } else {
                    self.pick_kind = "unhide";
                    self.pick_paths = hidden
                        .iter()
                        .map(|(i, n)| (n.clone(), PathBuf::from(i.to_string())))
                        .collect();
                    let at = self.pop_anchor();
                    // シート名は中身 — 訳さない
                    self.pick = Some((plain(hidden.into_iter().map(|(_, n)| n)), at));
                    self.status = ui::t!("hidden_sheets_pick_one").into();
                }
            }
            // ウォッチウィンドウ(見張りの窓)。選んだセルを控えて下に見せる
            "watch" => {
                let (a, b) = self.sel_rect();
                let mut n = 0usize;
                for r in a.row..=b.row {
                    for c in a.col..=b.col {
                        let p = Pos::new(r, c);
                        if (self.sheet().get(p).and_then(|x| x.formula.as_ref()).is_some()
                            || self.anchor.is_none())
                            && !self.watch.contains(&(self.active, p)) {
                                self.watch.push((self.active, p));
                                n += 1;
                            }
                    }
                }
                if n == 0 && !self.watch.is_empty() {
                    self.watch.clear();
                    self.status = ui::t!("watch_list_cleared").into();
                } else {
                    self.status = ui::tf!(
                        "watching_cells_values_show",
                        n
                    )
                    .into();
                }
            }
            // 昇順/降順(ホーム・データ)。右クリックの並べ替え▸と同じ道
            "sort-asc" | "sort-desc" => self.sort_active(id == "sort-asc"),
            // 描画の「選択」= 道具を措いてセルの操作に戻る(本家の並びの先頭)
            "draw-select" => {
                self.tool = None;
                self.ink_cur = None;
                self.status = ui::t!("back_cell_operations").into();
            }
            // 描画(ペン・蛍光ペン・消しゴム)。writer と同じ形の道具の入切
            "pen" | "highlighter" | "eraser" => {
                let t = match id {
                    "pen" => 0u8,
                    "highlighter" => 1,
                    _ => 2,
                };
                self.tool = if self.tool == Some(t) { None } else { Some(t) };
                self.ink_cur = None;
                self.status = match self.tool {
                    Some(0) => ui::t!("pen_drag_over_grid").into(),
                    Some(1) => ui::t!("highlighter_drag_mark_light_band").into(),
                    Some(2) => ui::t!("eraser_trace_line_remove").into(),
                    _ => ui::t!("back_cell_operations").into(),
                };
            }
            // 配色の変更(テーマ色の組を入れ替える)。テーマ由来の色を
            // 使っているセルは、色がそのまま追従する
            "colorschemas" => {
                let at = self.pop_anchor();
                self.pick_kind = "scheme";
                // 名前は sheet の表(theme.rs)が持つ = 鍵。訳は calc の表で当てる
                let items: Vec<(String, String)> = book::theme::SCHEMES
                    .iter()
                    .map(|(n, _)| (n.to_string(), crate::util::color_scheme_label(n)))
                    .collect();
                self.pick = Some((items, at));
                self.status = ui::t!("colour_scheme_pick_one").into();
            }
            // インターフェイステーマ(画面の明暗)。**セルは白のまま**
            // 範囲に変換する(表オブジェクトを外す。**書式と式は残る**)
            "td-torange" => {
                self.commit();
                let p = self.cursor;
                self.checkpoint();
                let theme = self.book.theme.clone();
                match typeset::tabledesign::to_range_keeping_look(&mut self.book.sheets[self.active], p, &theme) {
                    None => {
                        self.status =
                            ui::t!("put_cursor_inside_table").into();
                    }
                    Some(name) => {
                        self.dirty = true;
                        self.status = ui::tf!(
                            "table_plain_range_again",
                            name
                        )
                        .into();
                    }
                }
            }
            // テーブルのサイズ変更(範囲を変える)。パネルで新しい範囲を聞く
            "td-resize" => {
                self.commit();
                let p = self.cursor;
                match self.sheet().tables.iter().position(|t| t.contains(p)) {
                    None => self.status = ui::t!("put_cursor_inside_table_2").into(),
                    Some(i) => {
                        let t = &self.sheet().tables[i];
                        let init = format!("{}:{}", t.a.a1(), t.b.a1());
                        self.status = ui::tf!("new_range_table", t.name).into();
                        self.prompt = Some(("table-resize", Editor::new(&init)));
                    }
                }
            }
            // シートの方向(右から左へ)。**日本語も右から書くことがある**
            "rtl-sheet" => {
                self.commit();
                self.checkpoint();
                let on = !self.sheet().rtl;
                self.sheet_mut().rtl = on;
                self.dirty = true;
                self.status = if on {
                    ui::t!("right_left_layout_columns").into()
                } else {
                    ui::t!("back_left_right").into()
                };
            }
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
            "show-headings" => {
                self.checkpoint();
                self.show_headers = !self.show_headers;
                self.store_sheet_view();
                self.status = if self.show_headers {
                    ui::t!("headings_shown").into()
                } else {
                    ui::t!("headings_hidden_column_width").into()
                };
            }
            "show-zeros" => {
                self.checkpoint();
                self.show_zeros = !self.show_zeros;
                self.store_sheet_view();
                self.status = if self.show_zeros {
                    ui::t!("zeros_shown").into()
                } else {
                    ui::t!("zeros_hidden_display_only").into()
                };
            }
            // 小計(Excel の集計)。本家のデータタブに無いボタンだが、グループ化を
            // 「畳むと合計が残る」形で使うために要る(発注者指摘 2026-08-04)
            "subtotal" => {
                self.commit();
                if self.anchor.is_none() {
                    self.status = ui::t!("select_table_range_row").into();
                } else {
                    let (a, b) = self.sel_rect();
                    if b.row <= a.row {
                        self.status = ui::t!("data_rows_needed_below").into();
                    } else {
                        let headers: Vec<String> = (a.col..=b.col)
                            .map(|c| {
                                let v = self
                                    .sheet()
                                    .get(Pos::new(a.row, c))
                                    .map(|x| x.value.display())
                                    .unwrap_or_default();
                                if v.is_empty() { col_name(c) } else { v }
                            })
                            .collect();
                        self.status = ui::tf!(
                            "group_which_column_pick",
                            headers.join(" / ")
                        )
                        .into();
                        self.sub_pend = Some(PivotPend {
                            val_sel: String::new(),
                            replace: None,
                            a,
                            b,
                            headers,
                            rows_sel: Vec::new(),
                            cols_sel: Vec::new(),
                        });
                        self.prompt = Some(("subtotal-by", Editor::new("")));
                    }
                }
            }
            // グループ化(アウトライン)。行か列かは選択の形で決める:
            // 見出しから列をまるごと選んでいれば列、それ以外は選択の行。
            // 深さは xlsx の outlineLevel と往復し、畳みも保存に残る
            "group" | "ungroup" => {
                self.commit();
                if self.anchor.is_none() {
                    self.status =
                        ui::t!("select_rows_columns_group").into();
                } else {
                    let (a, b) = self.sel_rect();
                    let (rows_ext, cols_ext) = self.sheet().extent();
                    let whole_rows = a.row == 0 && b.row + 1 >= rows_ext.max(1);
                    let on_cols = whole_rows && !(a.col == 0 && b.col + 1 >= cols_ext.max(1));
                    self.checkpoint();
                    let add = id == "group";
                    let sh = self.sheet_mut();
                    if on_cols {
                        for c in a.col..=b.col {
                            let l = sh.col_outline.get(&c).copied().unwrap_or(0);
                            let nl = if add { (l + 1).min(7) } else { l.saturating_sub(1) };
                            if nl == 0 {
                                sh.col_outline.remove(&c);
                                sh.col_hidden.remove(&c);
                            } else {
                                sh.col_outline.insert(c, nl);
                            }
                        }
                    } else {
                        for r in a.row..=b.row {
                            let l = sh.row_outline.get(&r).copied().unwrap_or(0);
                            let nl = if add { (l + 1).min(7) } else { l.saturating_sub(1) };
                            if nl == 0 {
                                sh.row_outline.remove(&r);
                                sh.row_hidden.remove(&r);
                            } else {
                                sh.row_outline.insert(r, nl);
                            }
                        }
                    }
                    self.dirty = true;
                    let what = if on_cols {
                        format!("{}〜{}列", col_name(a.col), col_name(b.col))
                    } else {
                        format!("{}〜{}行", a.row + 1, b.row + 1)
                    };
                    self.status = if add {
                        format!(
                            "{what}をグループ化しました(深さ+1。「詳細の非表示」で畳めます。Ctrl+Z で戻せます)"
                        )
                        .into()
                    } else {
                        format!("{what}のグループ化を1段解きました(Ctrl+Z で戻せます)").into()
                    };
                }
            }
            // 詳細の非表示=グループ化した行(列)を畳む / 詳細の表示=開く。
            // 対象は選択、無ければカーソルの行が属するグループのひとつながり
            "hide-details" | "show-details" => {
                self.commit();
                let hide = id == "hide-details";
                let (a, b) = self.sel_rect();
                let (rows_ext, cols_ext) = self.sheet().extent();
                let whole_rows =
                    self.anchor.is_some() && a.row == 0 && b.row + 1 >= rows_ext.max(1);
                let on_cols = whole_rows && !(a.col == 0 && b.col + 1 >= cols_ext.max(1));
                if on_cols {
                    let sh = self.sheet();
                    let targets: Vec<u32> = (a.col..=b.col)
                        .filter(|c| sh.col_outline.contains_key(c))
                        .collect();
                    if targets.is_empty() {
                        self.status =
                            ui::t!("no_grouped_columns_selection").into();
                    } else {
                        self.checkpoint();
                        let sh = self.sheet_mut();
                        for c in &targets {
                            if hide {
                                sh.col_hidden.insert(*c);
                            } else {
                                sh.col_hidden.remove(c);
                            }
                        }
                        self.dirty = true;
                        self.status = ui::tf!(
                            "columns_ctrl_z_undoes",
                            targets.len(),
                            if hide { ui::t!("collapsed") } else { ui::t!("expanded") }
                        )
                        .into();
                    }
                } else {
                    // 行: 選択、または カーソルの行が属するグループのひとつながり
                    let (r0, r1) = if self.anchor.is_some() {
                        (a.row, b.row)
                    } else {
                        let sh = self.sheet();
                        let at = self.cursor.row;
                        if !sh.row_outline.contains_key(&at) {
                            self.status = ui::t!("press_grouped_row_data").into();
                            cx.notify();
                            return;
                        }
                        let mut lo = at;
                        while lo > 0 && sh.row_outline.contains_key(&(lo - 1)) {
                            lo -= 1;
                        }
                        let mut hi = at;
                        while sh.row_outline.contains_key(&(hi + 1)) {
                            hi += 1;
                        }
                        (lo, hi)
                    };
                    let sh = self.sheet();
                    let targets: Vec<u32> =
                        (r0..=r1).filter(|r| sh.row_outline.contains_key(r)).collect();
                    if targets.is_empty() {
                        self.status =
                            ui::t!("no_grouped_rows_selection").into();
                    } else {
                        self.checkpoint();
                        let sh = self.sheet_mut();
                        for r in &targets {
                            if hide {
                                sh.row_hidden.insert(*r);
                            } else {
                                sh.row_hidden.remove(r);
                            }
                        }
                        self.dirty = true;
                        self.status = ui::tf!(
                            "rows_ctrl_z_undoes",
                            targets.len(),
                            if hide { ui::t!("collapsed") } else { ui::t!("expanded") }
                        )
                        .into();
                    }
                }
            }
            // ピボットの手入れ: どれも「指図を直して置き直す」だけ。
            // 対象はカーソルの下のピボット(指図はブックに控えてある)
            // **ピボットの元の表を差し替える**(2026-08-21 の D群)。
            //
            // カーソルをピボットに置いて押すと、いまの範囲が入った欄が出ます。
            // 直して Enter で差し替え、そのまま作り直します。
            // *Excel の「データソースの変更」と同じ入り口です。*
            "pivot-source" => {
                self.commit();
                match self.pivot_at(self.cursor) {
                    Some(i) => {
                        let d = &self.book.pivots[i];
                        // シートの名前も添える(別のシートの表も指せます)
                        let now = format!("{}!{}:{}", d.sheet, d.src.0.a1(), d.src.1.a1());
                        self.prompt = Some(("pivot-src", Editor::new(&now)));
                        self.status = ui::t!(
                            "type_source_range_press"
                        )
                        .into();
                    }
                    None => {
                        self.status =
                            ui::t!("put_cursor_pivot_want").into();
                    }
                }
            }
            "pivot-refresh" => {
                self.commit();
                match self.pivot_at(self.cursor) {
                    Some(i) => {
                        let d = self.book.pivots[i].clone();
                        self.spawn_pivot(d, Some(i), cx);
                    }
                    None => {
                        self.status =
                            ui::t!("put_cursor_pivot_refresh").into();
                    }
                }
            }
            "pivot-refresh-all" => {
                self.commit();
                let n = self.book.pivots.len();
                if n == 0 {
                    self.status = ui::t!("workbook_no_pivots").into();
                } else {
                    for i in 0..n {
                        let d = self.book.pivots[i].clone();
                        self.spawn_pivot(d, Some(i), cx);
                    }
                    self.status = ui::tf!("refreshing_pivot_tables", n).into();
                }
            }
            // フィールドリスト: いまの指図を ✓ 入りで4段に読み込み、
            // 集計まで選んだら同じ場所に置き直す(作り直しではなく組み替え)
            "pivot-fields" => {
                self.commit();
                match self.pivot_at(self.cursor) {
                    None => {
                        self.status = ui::t!("put_cursor_pivot").into();
                    }
                    Some(i) => {
                        let d = self.book.pivots[i].clone();
                        let (a, b) = d.src;
                        let headers: Vec<String> = (a.col..=b.col)
                            .map(|c| {
                                let v = self
                                    .sheet()
                                    .get(Pos::new(a.row, c))
                                    .map(|x| x.value.display())
                                    .unwrap_or_default();
                                if v.is_empty() { col_name(c) } else { v }
                            })
                            .collect();
                        self.pivot_pend = Some(PivotPend {
                            a,
                            b,
                            headers,
                            rows_sel: d.rows_sel.clone(),
                            cols_sel: d.cols_sel.clone(),
                            val_sel: d.value.clone(),
                            replace: Some(i),
                        });
                        self.pivot_pick("pivot-rows-pick");
                    }
                }
            }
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
            "pivot-showas" => {
                self.commit();
                match self.pivot_at(self.cursor) {
                    None => {
                        self.status = ui::t!("put_cursor_pivot").into();
                    }
                    Some(i) => {
                        let cur = self.book.pivots[i].show_as.clone();
                        let at = self.pop_anchor();
                        let items: Vec<(String, String)> = [
                            ui::item!("no_calculation"),
                            ui::item!("total"),
                            ui::item!("running_total"),
                            ui::item!("difference"),
                        ]
                        .iter()
                        .map(|(k, l)| {
                            let key = if *k == "no_calculation" { "" } else { *k };
                            // ✓ は見出しにだけ(鍵はそのまま照合に使う)
                            (
                                k.to_string(),
                                if key == cur { format!("✓ {l}") } else { l.to_string() },
                            )
                        })
                        .collect();
                        self.pick_note = Some(
                            ui::t!("show_values_ratio_grand")
                                .into(),
                        );
                        self.pick_kind = "pivot-showas-pick";
                        self.pick = Some((items, at));
                    }
                }
            }
            "pivot-style" => {
                self.commit();
                match self.pivot_at(self.cursor) {
                    None => {
                        self.status = ui::t!("put_cursor_pivot").into();
                    }
                    Some(i) => {
                        let cur = self.book.pivots[i].style.clone();
                        let at = self.pop_anchor();
                        let items: Vec<(String, String)> = [
                            ui::item!("blue_default"),
                            ui::item!("green"),
                            ui::item!("orange"),
                            ui::item!("grey"),
                        ]
                        .iter()
                        .map(|(k, l)| {
                            let key = if *k == "blue_default" { "" } else { *k };
                            (
                                k.to_string(),
                                if key == cur { format!("✓ {l}") } else { l.to_string() },
                            )
                        })
                        .collect();
                        self.pick_note =
                            Some(ui::t!("pivot_style_choosing_reapplies").into());
                        self.pick_kind = "pivot-style-pick";
                        self.pick = Some((items, at));
                    }
                }
            }
            // 印刷のヘッダー/フッター(&P=頁 &N=総頁。紙と PDF に出る)
            "edit-header" | "editheader" => self.open_header_footer(None),
            "pivot-select" => {
                match self.pivot_at(self.cursor) {
                    Some(i) => {
                        let d = &self.book.pivots[i];
                        self.cursor = d.dest;
                        self.anchor = Some(Pos::new(
                            d.dest.row + d.size.0.saturating_sub(1),
                            d.dest.col + d.size.1.saturating_sub(1),
                        ));
                        self.sync_input();
                        self.status = ui::t!("whole_pivot_selected").into();
                    }
                    None => {
                        self.status = ui::t!("put_cursor_pivot").into();
                    }
                }
            }
            "pivot-totals" | "pivot-subtotals" | "pivot-blank" | "pivot-layout" => {
                self.commit();
                match self.pivot_at(self.cursor) {
                    None => {
                        self.status = ui::t!("put_cursor_pivot").into();
                    }
                    Some(i) => {
                        // レイアウト(コンパクト⇔表形式)も行の見出しが1つだと
                        // 見た目が変わらない — 黙って置き直さず、正直に言う
                        let need_two =
                            matches!(id, "pivot-subtotals" | "pivot-blank" | "pivot-layout");
                        if need_two && self.book.pivots[i].rows_sel.len() < 2 {
                            self.status =
                                ui::t!("works_pivots_2_row").into();
                        } else {
                            let d = &mut self.book.pivots[i];
                            let (name, on) = match id {
                                "pivot-totals" => {
                                    d.totals = !d.totals;
                                    (ui::t!("grand_totals"), d.totals)
                                }
                                "pivot-subtotals" => {
                                    d.subtotals = !d.subtotals;
                                    (ui::t!("subtotals"), d.subtotals)
                                }
                                "pivot-blank" => {
                                    d.blank_rows = !d.blank_rows;
                                    (ui::t!("blank_rows"), d.blank_rows)
                                }
                                _ => {
                                    d.compact = !d.compact;
                                    (ui::t!("compact_form"), d.compact)
                                }
                            };
                            let d = self.book.pivots[i].clone();
                            self.dirty = true;
                            self.status = ui::tf!(
                                "rebuilding",
                                name,
                                if on { ui::t!("on") } else { ui::t!("none") }
                            )
                            .into();
                            self.spawn_pivot(d, Some(i), cx);
                        }
                    }
                }
            }
            // 表のデザイン: 表オブジェクトは持たない。選択に**1手ずつ掛ける道具**
            // (掛けた書式・式が帳面に残るだけ。切り替え式に見せない。
            // まとめて掛けるなら挿入タブの「表の挿入」)
            "td-header" | "td-band-row" | "td-band-col" | "td-first" | "td-last" => {
                // **実装は typeset::tabledesign**(2026-08-16 に移した)。画面と
                // Python の口が同じ所を呼ぶので、記録した行はそのまま走る
                let what = match id {
                    "td-header" => typeset::tabledesign::Deco::Header,
                    "td-band-row" => typeset::tabledesign::Deco::BandRow,
                    "td-band-col" => typeset::tabledesign::Deco::BandCol,
                    "td-first" => typeset::tabledesign::Deco::FirstCol,
                    _ => typeset::tabledesign::Deco::LastCol,
                };
                self.commit();
                let in_table = self.anchor.is_none().then(|| self.sheet().tables.iter().position(|t| t.contains(self.cursor))).flatten();
                if let Some(i) = in_table {
                    // The cursor is in a table and nothing else is selected: the table's own
                    // flag is turned (the table style draws the look from it), as the table
                    // panel and the Table design tab of Euro-Office do
                    let on = self.td_next(what);
                    if matches!(what, typeset::tabledesign::Deco::Header) {
                        self.checkpoint_book();
                    } else {
                        self.checkpoint();
                    }
                    // Switching the header row off: the names of the columns stay what the
                    // header cells said, since formulas refer to them (`Tbl1[qty]`); the cells
                    // become data rows. Without this the file named the columns "Column N"
                    // and every such formula broke (18.5.1.3 tableColumn@name).
                    if matches!(what, typeset::tabledesign::Deco::Header) {
                        if !self.table_header_switch(i, on) {
                            self.undo_stack.pop();
                            return;
                        }
                    }
                    let t = &mut self.book.sheets[self.active].tables[i];
                    match what {
                        typeset::tabledesign::Deco::Header => {}
                        typeset::tabledesign::Deco::BandRow => t.banded_rows = on,
                        typeset::tabledesign::Deco::BandCol => t.banded_cols = on,
                        typeset::tabledesign::Deco::FirstCol => t.first_col = on,
                        typeset::tabledesign::Deco::LastCol => t.last_col = on,
                    }
                    let name = t.name.clone();
                    self.dirty = true;
                    let what_ja = crate::panels::ribbon_label(id);
                    self.status = if on {
                        ui::tf!("table_flag_on", name, what_ja)
                    } else {
                        ui::tf!("table_flag_off", name, what_ja)
                    }
                    .into();
                } else if self.anchor.is_none() {
                    self.status = ui::t!("select_table_range").into();
                } else {
                    self.checkpoint();
                    let (a, b) = self.sel_rect();
                    let on = self.td_next(what);
                    typeset::tabledesign::deco(&mut self.book.sheets[self.active], a, b, what, on);
                    self.dirty = true;
                    // 文に差し込む字も画面の文言 — 訳さないと日本語だけ混じる
                    let what_ja = match id {
                        "td-header" => ui::t!("header_row"),
                        "td-band-row" => ui::t!("banded_rows"),
                        "td-band-col" => ui::t!("make_columns_banded"),
                        "td-first" => ui::t!("bold_first_column"),
                        _ => ui::t!("bold_last_column"),
                    };
                    self.status = if on {
                        ui::tf!("ctrl_z_undoes", a.a1(), b.a1(), what_ja)
                    } else {
                        // 塗りは剥がさない(掛ける前の姿を覚えていない)。
                        // **できないことを、できるように見せない**
                        ui::tf!("turned_off_table_colours", what_ja)
                    }
                    .into();
                }
            }
            // 合計行 = 選択の下に =SUM(…) の行を足す(式なので元が変われば追従)
            "td-total" => {
                self.commit();
                let in_table = self.anchor.is_none().then(|| self.sheet().tables.iter().position(|t| t.contains(self.cursor))).flatten();
                if let Some(i) = in_table {
                    let t = self.sheet().tables[i].clone();
                    if t.totals {
                        // Turning the total row off takes the row away, as Excel does; the
                        // contents it held are one Ctrl+Z away
                        self.checkpoint();
                        let sh = self.sheet_mut();
                        // What the row holds is kept in the table, so that showing the row
                        // again puts it back
                        let keep = typeset::tabledesign::total_row_contents(sh, &t);
                        for c in t.a.col..=t.b.col {
                            sh.cells.remove(&Pos::new(t.b.row, c));
                        }
                        sh.tables[i].total_keep = keep;
                        sh.tables[i].totals = false;
                        sh.tables[i].b.row = t.b.row.saturating_sub(1).max(t.a.row);
                        recalc_book(&mut self.book, self.active);
                        self.dirty = true;
                        let label = crate::panels::ribbon_label("td-total");
                        self.status = ui::tf!("table_flag_off", t.name, label).into();
                    } else {
                        let from = if t.header { Pos::new(t.a.row, t.a.col) } else { t.a };
                        // Euro-Office shifts what is below the table down by one row when the
                        // row under it is not empty (sdkjs autofilters.js `totalsRow`)
                        let shift = typeset::tabledesign::below_used(self.sheet(), from, t.b);
                        let shifted = if shift {
                            self.checkpoint_book();
                            let (u, v) = (Pos::new(t.b.row + 1, t.a.col), Pos::new(t.b.row + 1, t.b.col));
                            match self.book.insert_cells_at(self.active, u, v, false) {
                                Ok(_) => true,
                                Err(e) => {
                                    self.undo_stack.pop();
                                    self.status = e.into();
                                    false
                                }
                            }
                        } else {
                            self.checkpoint();
                            true
                        };
                        if shifted {
                            typeset::tabledesign::add_total_row_with(
                                &mut self.book.sheets[self.active], t.a, t.b, ui::t!("table_total_label"), &t.total_keep);
                            recalc_book(&mut self.book, self.active);
                            self.dirty = true;
                            let label = crate::panels::ribbon_label("td-total");
                            self.status = ui::tf!("table_flag_on", t.name, label).into();
                        }
                    }
                } else if self.anchor.is_none() {
                    self.status = ui::t!("select_table_range_total").into();
                } else {
                    let (a, b) = self.sel_rect();
                    if typeset::tabledesign::below_used(self.sheet(), a, b) {
                        self.status =
                            ui::t!("row_just_below_occupied").into();
                    } else {
                        self.checkpoint();
                        typeset::tabledesign::add_total_row_with(
                            &mut self.book.sheets[self.active], a, b, ui::t!("table_total_label"), &[]);
                        recalc_book(&mut self.book, self.active);
                        self.dirty = true;
                        self.status = ui::tf!(
                            "added_total_sum_row",
                            (b.row + 2).to_string()
                        )
                        .into();
                    }
                }
            }
            // フィルタのボタン = 表の filter を入切する(objects.rs)
            "td-filter" => self.table_filter_toggle(),
            // 表の挿入 = 選択に表の書式(見出し行の色+縞模様+外枠)を掛ける
            // 表にする。`instable` は既定の色ですぐ、`table-tpl` は
            // **色を選んでから**(2026-08-12、台帳「テンプレート選択ギャラリー」)
            "instable" => {
                self.commit();
                self.select_current_region();
                // Euro-Office's Format as Table gives a new table Medium 2 (blue)
                let st = crate::util::table_styles()[1].2;
                self.make_table(st, None);
            }
            "table-tpl" => {
                self.commit();
                self.select_current_region();
                if self.anchor.is_none() {
                    self.status = ui::t!("select_range_turn_into").into();
                } else {
                    let at = self.pop_anchor();
                    self.pick_kind = "table-style";
                    self.pick = Some((
                        crate::util::table_styles()
                            .iter()
                            .map(|(k, l, _)| (k.to_string(), l.to_string()))
                            .collect(),
                        at,
                    ));
                    self.status = ui::t!("table_style_pick_one").into();
                }
            }
            // Insert symbol: Euro-Office's menu of the 25 quick symbols and "More symbols"
            // (the window), which insert into the cell editor. See symboldlg.rs
            "inssymbol" => self.open_symbol_menu(),
            // 文章と同じ id。表は挿入タブと共同編集タブの両方から呼びます
            "co-addcomment" | "addcomment" => {
                self.commit();
                let cur = self
                    .sheet()
                    .comments
                    .get(&self.cursor)
                    .map(|t| t.text().to_string())
                    .unwrap_or_default();
                self.prompt = Some(("comment", Editor::new(&cur)));
            }
            "text-column" => {
                self.commit();
                if self.anchor.is_none() {
                    self.status =
                        ui::t!("select_cells_split_text").into();
                } else {
                    self.prompt = Some(("split-delim", Editor::new("")));
                }
            }
            "goal-seek" => {
                self.commit();
                // 目標セルの初期値はいまのセル(式のセルの上で押すのが自然)
                let init = if self.sheet().get(self.cursor).and_then(|c| c.formula.as_ref()).is_some()
                {
                    format!("{}=", self.cursor.a1())
                } else {
                    String::new()
                };
                self.goal = None;
                self.prompt = Some(("goal-target", Editor::new(&init)));
            }
            "data-external-links" => {
                // 他のブックを**値として**取り込む(リンクは張らない —
                // リンク切れの帳票を作らない。DESIGN の分業どおり)
                self.commit();
                let ask = cx.background_executor().spawn(async {
                    let p = rfd::FileDialog::new()
                        .add_filter("Excelブック", &["xlsx", "xls"])
                        .pick_file()?;
                    let is_xls = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xls"));
                    Some(
                        std::fs::File::open(&p)
                            .map_err(|e| e.to_string())
                            .and_then(|f| if is_xls { sheet::xls::read(f) } else { sheet::xlsx::read(f) })
                            .map(|(b, _)| (p, b)),
                    )
                });
                cx.spawn(async move |this, cx| {
                    let r = ask.await;
                    let _ = this.update(cx, |this, cx| {
                        match r {
                            None => {}
                            Some(Ok((p, mut other))) => {
                                this.checkpoint();
                                crate::recalc_all(&mut other);
                                let mut n = 0usize;
                                for mut sh in other.sheets.drain(..) {
                                    // 式は計算結果の値に(他所の参照を持ち込まない)
                                    for c in sh.cells.values_mut() {
                                        c.formula = None;
                                    }
                                    sh.name = format!(
                                        "{}({})",
                                        sh.name,
                                        p.file_stem().unwrap_or_default().to_string_lossy()
                                    );
                                    while this.book.sheets.iter().any(|x| x.name == sh.name) {
                                        sh.name.push('+');
                                    }
                                    this.book.sheets.push(sh);
                                    n += 1;
                                }
                                this.dirty = true;
                                this.status = ui::tf!(
                                    "imported_sheets_values_no",
                                    n
                                )
                                .into();
                            }
                            Some(Err(e)) => this.status = ui::tf!("cant_import", e).into(),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            // 拡大縮小印刷: 100→90→80→70→50→100
            "scale" => {
                self.commit();
                self.checkpoint();
                let sh = self.sheet_mut();
                let next = match sh.print_scale.unwrap_or(100) {
                    100 => 90,
                    90 => 80,
                    80 => 70,
                    70 => 50,
                    _ => 100,
                };
                sh.print_scale = if next == 100 { None } else { Some(next) };
                self.dirty = true;
                self.status = ui::tf!("print_scaling_applies_pdf", next).into();
            }
            // 改ページ: いまの行から新しい紙を始める(もう一度で解除)
            // 改ページ。本家は「挿入 / 解除 / すべてリセット」の3択なので
            // 一覧で選ばせる。**縦(列の区切り)も入れられる**
            "pagebreak" => {
                let at = self.pop_anchor();
                let sh = self.sheet();
                let (r, c) = (self.cursor.row, self.cursor.col);
                let has_row = sh.row_breaks.contains(&r);
                let has_col = sh.col_breaks.contains(&c);
                // **できないことは並べない。** 1行目・A列の「前」には紙の
                // 切れ目を置けない(そこが既に紙の頭)ので項目ごと出さない
                // **鍵は短い合図**(文ではない)。picks.rs はこの合図で引き当てる —
                // 同じ日本語の文を鍵と見出しに二度書けば、いつかずれる
                let mut items: Vec<(String, String)> = Vec::new();
                if has_row {
                    items.push((
                        "pagebreak:row".into(),
                        ui::tf!("remove_page_break_row", r + 1),
                    ));
                } else if r > 0 {
                    items.push((
                        "pagebreak:row".into(),
                        ui::tf!("start_new_sheet_row", r + 1),
                    ));
                }
                if has_col {
                    items.push((
                        "pagebreak:col".into(),
                        ui::tf!("remove_page_break_column", col_name(c)),
                    ));
                } else if c > 0 {
                    items.push((
                        "pagebreak:col".into(),
                        ui::tf!("start_new_sheet_column", col_name(c)),
                    ));
                }
                let n = sh.row_breaks.len() + sh.col_breaks.len();
                if n > 0 {
                    items.push((
                        "pagebreak:all".into(),
                        ui::tf!("remove_all_page_breaks", n),
                    ));
                }
                if items.is_empty() {
                    // A1 の上で、まだ1つも改ページが無いとき
                    self.status = ui::t!(
                        "page_break_where_paper"
                    )
                    .into();
                } else {
                    self.pick_kind = "pagebreak";
                    self.pick_note = Some(ui::t!("page_break_where_paper_ends").into());
                    self.pick = Some((items, at));
                }
            }
            // 印刷範囲を**足す**(本家の「印刷範囲に追加」)。
            // 域はそれぞれ別の紙に刷る
            "printarea-add" => {
                self.commit();
                if self.anchor.is_none() {
                    self.status =
                        ui::t!("select_range_add_shift").into();
                } else {
                    self.checkpoint();
                    let range = self.sel_rect();
                    let sh = self.sheet_mut();
                    if sh.print_areas.contains(&range) {
                        self.undo_stack.pop();
                        self.status = ui::t!("range_already_print_area").into();
                    } else {
                        sh.print_areas.push(range);
                        let n = sh.print_areas.len();
                        self.dirty = true;
                        self.status = ui::tf!(
                            "added_print_area_areas",
                            range.0.a1(),
                            range.1.a1(),
                            n
                        )
                        .into();
                    }
                }
            }
            // 読み取り専用を勧める / 最終版の札。**どちらも鍵ではない** —
            // 掛けた振りをしないのがこちらの作法(DESIGN)
            "read-only-rec" => {
                self.commit();
                // The flag belongs to the book, so the step holds it as well as the sheet
                let before = self.book.sheets[self.active].clone();
                self.push_undo_sheet(self.active, before);
                let flag = crate::Hikae::ReadOnlyRec(self.active, self.book.read_only_rec);
                if let Some(step) = self.undo_stack.last_mut() {
                    step.push(flag);
                }
                self.book.read_only_rec = !self.book.read_only_rec;
                self.dirty = true;
                self.status = if self.book.read_only_rec {
                    ui::t!("suggests_view_only_whoever").into()
                } else {
                    ui::t!("no_longer_suggesting_read").into()
                };
            }
            // フラッシュフィル(本家 Ctrl+E)。**見本から作り方を推し量って
            // 下を埋める。** 推し量りを外したら黙って埋めず、そう言う
            "flash-fill" => {
                self.commit();
                let (a, b) = self.sel_rect();
                let col = a.col;
                if col == 0 {
                    self.status =
                        ui::t!("source_column_left_nothing").into();
                    cx.notify();
                    return;
                }
                let (rows, _) = self.sheet().extent();
                let last = if b.row > a.row { b.row } else { rows.saturating_sub(1) };
                // 見本 = この列に既に入っている行。元 = その左ぜんぶ
                let src_of = |this: &Self, r: u32| -> Vec<String> {
                    (0..col)
                        .map(|c| {
                            this.sheet().get(Pos::new(r, c)).map(|x| x.value.display())
                                .unwrap_or_default()
                        })
                        .collect()
                };
                // **見本はカーソルの行から続いている分だけ。** 下の方に
                // 関係のない値が入っていても、それを見本と取り違えない
                let mut examples: Vec<(Vec<String>, String)> = Vec::new();
                for r in a.row..=last {
                    let v = self.sheet().get(Pos::new(r, col)).map(|x| x.value.display())
                        .unwrap_or_default();
                    if v.is_empty() {
                        break;
                    }
                    examples.push((src_of(self, r), v));
                }
                if examples.is_empty() {
                    self.status = ui::t!(
                        "write_one_first_read"
                    )
                    .into();
                    cx.notify();
                    return;
                }
                let Some(recipe) = flash_recipe(&examples) else {
                    // **当てずっぽうで埋めない**
                    self.status = ui::t!(
                        "couldnt_work_out_pattern"
                    )
                    .into();
                    cx.notify();
                    return;
                };
                self.checkpoint();
                let mut n = 0usize;
                for r in a.row..=last {
                    let p = Pos::new(r, col);
                    let now = self.sheet().get(p).map(|x| x.value.display()).unwrap_or_default();
                    if !now.is_empty() {
                        continue; // 既に書いてある所は触らない
                    }
                    let src = src_of(self, r);
                    if src.iter().all(|s| s.is_empty()) {
                        continue;
                    }
                    let Some(v) = flash_apply(&recipe, &src) else { continue };
                    self.book.sheets[self.active].set(p, book::Cell::input(&v));
                    n += 1;
                }
                if n == 0 {
                    self.undo_stack.pop();
                    self.status = ui::t!("there_nothing_fill").into();
                } else {
                    self.dirty = true;
                    recalc_book(&mut self.book, self.active);
                    self.status = ui::tf!(
                        "filled_cells_match_example",
                        n
                    )
                    .into();
                }
            }
            // 名前の貼り付け(本家の「数式で使用」)。**式を書いている途中に
            // 名前を差し込む** — 覚えていなくても使える
            "paste-name" => self.open_name_paste(),
            // **中身に合わせる**(本家の「列の幅の自動調整」「行の高さの
            // 自動調整」)。見出しの境界を両押しでも同じことが起きる
            "autofit-col" | "autofit-row" => {
                self.commit();
                let col = id == "autofit-col";
                let (a, b) = self.sel_rect();
                self.checkpoint();
                let n = self.autofit_at(a, b, col);
                self.dirty = true;
                self.status = if n == 0 {
                    ui::t!("nothing_there_theres_nothing").into()
                } else if col {
                    ui::tf!("fitted_columns_contents_ctrl", n).into()
                } else {
                    ui::tf!("fitted_rows_contents_ctrl", n).into()
                };
            }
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
            "csv-kind" => {
                let at = self.pop_anchor();
                self.pick_kind = "csv-kind";
                self.pick_note =
                    Some(ui::t!("character_encoding_separator_writing").into());
                // 引き当ては鍵、画面は見出し(io.rs の表)。✓ は見出しだけに
                self.pick = Some((
                    Self::csv_kinds()
                        .iter()
                        .map(|(k, l, _)| {
                            (
                                (*k).to_string(),
                                if *k == self.csv_kind {
                                    format!("✓ {l}")
                                } else {
                                    (*l).to_string()
                                },
                            )
                        })
                        .collect(),
                    at,
                ));
            }
            // 自動復旧: 残っている控えの一覧。選ぶとその中身を開く
            "recover" => {
                let at = self.pop_anchor();
                let list = Self::stale_recovers();
                if list.is_empty() {
                    self.status = ui::tf!(
                        "no_backup_recover_keeping",
                        self.recover_secs
                    )
                    .into();
                } else {
                    self.pick_paths = list.clone();
                    self.pick_kind = "recover";
                    self.pick_note = Some(
                        ui::t!("backups_books_ended_without").into(),
                    );
                    // 控えのファイル名 — 訳さない
                    self.pick = Some((plain(list.into_iter().map(|(n, _)| n)), at));
                }
            }
            // 自動復旧の間隔
            "recover-every" => {
                let at = self.pop_anchor();
                self.pick_kind = "recover-every";
                self.pick_note =
                    Some(ui::t!("how_often_keep_auto").into());
                self.pick = Some((
                    menu(&[
                        ui::item!("off"),
                        ui::item!("every_minute"),
                        ui::item!("every_5_minutes"),
                        ui::item!("every_10_minutes"),
                    ]),
                    at,
                ));
            }
            // 紙の切れ目を画面に見せる(本家の改ページプレビューの破線)
            // **表示の切り替え**(2026-08-30 発注者「改ページプレビュー」)。
            // 改ページプレビューは、紙の切れ目を出して少し縮めた表示です。
            // 標準に戻すと切れ目を消して倍率を戻します。
            //
            // 本家は「紙に載る所だけを大きく見せる」造りですが、こちらは
            // **同じ表を別の見え方にする**だけにしました。表の外を隠すと、
            // 隠れた所を触れなくなり、戻し方も覚えることになります
            "view-normal" | "view-pagebreak" => {
                let preview = id == "view-pagebreak";
                if self.page_preview == preview {
                    return;
                }
                self.page_preview = preview;
                self.show_breaks = preview;
                self.zoom = if preview { 0.6 } else { 1.0 };
                self.status = if preview {
                    let (r, c) = self.page_breaks_now();
                    ui::tf!("page_break_preview_on", r.len() + c.len()).into()
                } else {
                    ui::t!("normal_view_on").into()
                };
            }
            "show-breaks" => {
                self.show_breaks = !self.show_breaks;
                let (r, c) = self.page_breaks_now();
                self.status = if self.show_breaks {
                    if r.is_empty() && c.is_empty() {
                        ui::t!("showing_where_paper_ends").into()
                    } else {
                        format!(
                            "紙の切れ目を出します(横 {} 本・縦 {} 本。手で入れた区切りは濃い線)",
                            r.len(),
                            c.len()
                        )
                        .into()
                    }
                } else {
                    ui::t!("page_break_lines_off").into()
                };
            }
            // 紙 N 枚に収める。本家の「拡大縮小印刷」の選択肢と同じ顔ぶれ
            "fit-pages" => {
                let at = self.pop_anchor();
                self.pick_kind = "fit-pages";
                self.pick_note = Some(
                    ui::t!("fit_paper_wins_over").into(),
                );
                self.pick = Some((
                    menu(&[
                        ui::item!("no_scaling"),
                        ui::item!("fit_all_columns_one"),
                        ui::item!("fit_all_rows_one"),
                        ui::item!("fit_sheet_one_page"),
                        ui::item!("2_pages_wide_1"),
                    ]),
                    at,
                ));
            }
            // タイトルを印刷: 選んだ行を各ページの頭で繰り返す。選択なしで解除
            "printtitles" => {
                self.commit();
                if self.anchor.is_some() {
                    self.checkpoint();
                    let (a, b) = self.sel_rect();
                    // Whole columns selected: they are the title columns, not the rows 1 to
                    // 10000 (Euro-Office takes the columns of such a selection)
                    if a.row == 0 && b.row >= crate::util::LAST_ROW && !(a.col == 0 && b.col >= crate::util::LAST_COL) {
                        self.sheet_mut().print_title_cols = Some((a.col, b.col));
                        self.dirty = true;
                        self.status = format!(
                            "{}: {}–{}",
                            ui::t!("cp_repeat_cols"),
                            crate::util::col_name(a.col),
                            crate::util::col_name(b.col)
                        )
                        .into();
                        return;
                    }
                    self.sheet_mut().print_title_rows = Some((a.row, b.row));
                    self.dirty = true;
                    self.status = ui::tf!(
                        "rows_repeat_top_every",
                        a.row + 1,
                        b.row + 1
                    )
                    .into();
                } else if self.sheet().print_title_rows.is_some() {
                    self.checkpoint();
                    self.sheet_mut().print_title_rows = None;
                    self.dirty = true;
                    self.status = ui::t!("title_rows_cleared").into();
                } else {
                    self.status =
                        ui::t!("select_rows_repeat_first").into();
                }
            }
            "print-gridlines" => {
                self.commit();
                self.checkpoint();
                let sh = self.sheet_mut();
                sh.print_gridlines = !sh.print_gridlines;
                let on = sh.print_gridlines;
                self.dirty = true;
                self.status = ui::tf!(
                    "print_gridlines",
                    if on {
                        ui::t!("yes_faint_grid_lines")
                    } else {
                        ui::t!("not")
                    }
                )
                .into();
            }
            "print-headings" => {
                self.commit();
                self.checkpoint();
                let sh = self.sheet_mut();
                sh.print_headings = !sh.print_headings;
                let on = sh.print_headings;
                self.dirty = true;
                self.status = ui::tf!(
                    "print_headings",
                    if on {
                        ui::t!("yes_row_numbers_column")
                    } else {
                        ui::t!("not")
                    }
                )
                .into();
            }
            // 検索と置換(ホーム > 置き換え)。パネルを2枚続けて使う
            "replace" => {
                self.commit();
                self.sp_show(true);
            }
            // グラフ(matplotlib)と画像。挿入タブ
            "inschart" => {
                self.commit();
                if self.anchor.is_none() {
                    self.status =
                        ui::t!("select_range_chart_first").into();
                } else {
                    let (a, b) = self.sel_rect();
                    self.insert_chart(a, b, cx);
                }
            }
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
            "inssparkline" => {
                self.commit();
                if self.anchor.is_none() {
                    self.status =
                        ui::t!("select_range_numbers_sparkline").into();
                } else {
                    // 本家と同じ3種から選ぶ(折れ線・縦棒・勝ち負け)
                    let at = self.pop_anchor();
                    self.pick_note = Some(ui::t!("sparkline_type").into());
                    self.pick_kind = "spark-kind-pick";
                    self.pick = Some((
                        menu(&[
                            ui::item!("line"),
                            ui::item!("column_2"),
                            ui::item!("win_loss"),
                        ]),
                        at,
                    ));
                }
            }
            // 図形は**分類の段が先**(本家と同じ2段)。1段に 30 以上並べると
            // 探せない — 分類は本家の並びに合わせた
            "insshape" => {
                let at = self.pop_anchor();
                self.pick_kind = "shape-cat";
                self.pick_note = Some(ui::t!("shape_category").into());
                self.pick = Some((
                    menu(&[
                        ui::item!("basic_shapes"),
                        ui::item!("block_arrows"),
                        ui::item!("equation_shapes"),
                        ui::item!("flowchart"),
                        ui::item!("stars_ribbons"),
                        ui::item!("callouts"),
                        ui::item!("line_border"),
                    ]),
                    at,
                ));
            }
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
            "dv-mark" => {
                self.commit();
                if !self.dv_marks.is_empty() {
                    self.dv_marks.clear();
                    self.status = ui::t!("marks_cleared").into();
                    cx.notify();
                    return;
                }
                let si = self.active;
                let sh = &self.book.sheets[si];
                if sh.validations.is_empty() {
                    self.status =
                        ui::t!("sheet_no_validation_rules")
                            .into();
                    cx.notify();
                    return;
                }
                let mut found: Vec<(usize, Pos)> = Vec::new();
                for v in &sh.validations {
                    let (a, b) = v.range;
                    for r in a.row..=b.row {
                        for c in a.col..=b.col {
                            let p = Pos::new(r, c);
                            // **式の結果にも印を付けます**(2026-08-26 発注者
                            // 「印はつけないといけないです。要するに
                            // ワーニングが基本」)。堰き止めはしませんが、
                            // 見えるようにはします — 再計算で範囲を外れた
                            // ことに気づく道がここしかありません
                            let text = sh.get(p).map(|x| x.value.display()).unwrap_or_default();
                            // 空欄は規則の `allow_blank` に従う(打つときと同じ)
                            if text.is_empty() {
                                if !v.allow_blank {
                                    found.push((si, p));
                                }
                                continue;
                            }
                            if !v.passes_in(&self.book, si, &text) {
                                found.push((si, p));
                            }
                        }
                    }
                }
                let n = found.len();
                self.dv_marks = found;
                self.status = if n == 0 {
                    ui::t!("no_values_break_validation").into()
                } else {
                    ui::tf!("marked_cells_press_again", n).into()
                };
            }
            "data-validation" => {
                self.commit();
                // 本家の3タブのダイアログと同じ形のパネル(発注者 2026-08-07)
                self.dv_open();
            }
            // The Home tab's large Format button (Euro-Office: rows, columns and sheet
            // options). It opens under the button; "cell-format" is the dialog's own command
            "format-menu" | "paste-menu" | "sum-menu" | "fill-menu" | "dir-menu" | "phonetic-menu" | "condformat" => {
                self.commit();
                // Under the button, in the window's coordinates
                self.menu_rib_at = self
                    .btn_box
                    .borrow()
                    .get(match id {
                        "paste-menu" => "paste",
                        "sum-menu" => "sum",
                        "phonetic-menu" => "phonetic-show",
                        _ => id,
                    })
                    .map(|b| (b.0, b.1 + b.3))
                    .unwrap_or((0.0, 0.0));
                let (ox, oy) = self.root_origin.get();
                self.menu_rib_at = (self.menu_rib_at.0 - ox, self.menu_rib_at.1 - oy);
                self.menu_sub = None;
                self.menu_rib = Some(match id {
                    "paste-menu" => "paste-menu",
                    "sum-menu" => "sum-menu",
                    "fill-menu" => "fill-menu",
                    "dir-menu" => "dir-menu",
                    "phonetic-menu" => "phonetic-menu",
                    "condformat" => "cond-menu",
                    _ => "format-menu",
                });
            }
            // 名前の管理。右クリックの「名前の定義」と同じパネル
            // 名前マネージャー(本家の一覧+新規/編集/削除に相当)
            "defname" => self.open_name_manager(),
            // ピボットグラフ。**ピボットに連動する図** — ピボットを作り直す
            // たびに描き直します。図だけが古いまま残ることがありません
            "pivot-chart" => {
                self.commit();
                let Some(pi) = self.pivot_at(self.cursor) else {
                    self.status =
                        ui::t!("put_cursor_pivot").into();
                    return;
                };
                let d = self.book.pivots[pi].clone();
                if let Some(at) = d.chart_at {
                    // もう1枚増やさない。**同じピボットの図は1枚**です
                    let si = self.active;
                    self.book.sheets[si].images_new.retain(|im| im.at != at);
                    self.book.pivots[pi].chart_at = None;
                    self.dirty = true;
                    self.status = ui::t!("pivotchart_removed").into();
                    return;
                }
                // 置き場はピボットの下(表と重ならない所)
                let at = Pos::new(d.dest.row + d.size.0 + 1, d.dest.col);
                self.book.pivots[pi].chart_at = Some(at);
                self.dirty = true;
                self.pivot_chart_redraw(pi, cx);
                self.status = ui::tf!(
                    "pivotchart_placed_refreshing_pivottable",
                    at.a1()
                )
                .into();
            }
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
            "scenario" => {
                self.commit();
                let at = self.pop_anchor();
                let mut items: Vec<(String, String)> = self
                    .sheet()
                    .scenarios
                    .iter()
                    .map(|s| {
                        let n = s.cells.len();
                        (s.name.clone(), ui::tf!("cells", s.name.clone(), n).to_string())
                    })
                    .collect();
                items.extend(menu(&[ui::item!("new_scenario_current_values")]));
                if !self.sheet().scenarios.is_empty() {
                    items.extend(menu(&[ui::item!("delete_scenario")]));
                }
                self.pick_note = Some(if self.sheet().scenarios.is_empty() {
                    ui::t!("there_none_yet_select").into()
                } else {
                    ui::t!("pressing_one_writes_values").into()
                });
                self.pick_kind = "scenario";
                self.pick = Some((items, at));
            }
            // ウィンドウの分割。固定と似ていますが、**上と左の帯も動きます** —
            // 離れた2か所を並べて見比べるための操作です。カーソルの左上で
            // 分かれるのは Excel と同じ。もう一度押すと元に戻ります
            "split" => {
                if self.split.is_some() {
                    self.split = None;
                    self.status = ui::t!("split_removed").into();
                } else {
                    let r = self.cursor.row.saturating_sub(self.view.row);
                    let c = self.cursor.col.saturating_sub(self.view.col);
                    if r == 0 && c == 0 {
                        // 画面の左上そのものでは、分ける場所がありません
                        self.status = ui::t!(
                            "put_cursor_where_want"
                        )
                        .into();
                    } else {
                        // 固定と分割は同時に立てません(帯が二重になります)
                        self.frozen = None;
                        self.split = Some(Pos::new(r, c));
                        self.split_view = self.view;
                        self.view = self.cursor;
                        self.status = ui::t!(
                            "split_wheel_scrolls_part"
                        )
                        .into();
                    }
                }
            }
            // ウィンドウ枠の固定。本家はドロップダウンで「最上行」「最初の列」を
            // 個別に選べる — トグルだけの形をやめ、一覧から選ぶ
            "freeze" => {
                let at = self.pop_anchor();
                let mut items: Vec<(String, String)> = Vec::new();
                if self.frozen.is_some() {
                    items.extend(menu(&[ui::item!("unfreeze")]));
                }
                items.extend(menu(&[
                    ui::item!("freeze_cursor_rows_above"),
                    ui::item!("freeze_top_row"),
                    ui::item!("freeze_first_column"),
                ]));
                // 本家の「固定された枠に影を付ける」(viewtab:freezeshadow)。
                // **✓ は見出しだけ** — 鍵は素のまま(picks.rs がこの字で引き当てる)
                let (k, l) = ui::item!("shadow_frozen_edge");
                items.push((
                    k.to_string(),
                    if self.freeze_shadow { format!("✓ {l}") } else { l.to_string() },
                ));
                self.pick_kind = "freeze";
                self.pick = Some((items, at));
            }
            // 塗りつぶしの色。本家はパレット — 一覧から選ぶ
            // (順繰りの2色は仮実装だった。発注者指摘 2026-08-06)
            "fillparag" => {
                let at = self.pop_anchor();
                self.pick_kind = "fill-color";
                let mut items: Vec<(String, String)> =
                    fill_colors().iter().map(|(k, l, _)| (k.to_string(), l.to_string())).collect();
                items.extend(menu(&[
                    ui::item!("other_type_rrggbb"),
                    // 単色以外(台帳 第2便の [中])。**色を選ぶとべた塗りに戻る** —
                    // 柄と虹はここから掛け直す
                    ui::item!("apply_pattern"),
                    ui::item!("gradient"),
                    ui::item!("pattern_background_colour"),
                ]));
                self.pick = Some((items, at));
            }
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
            "fillparag-now" => {
                let c = self.last_fill_color.clone();
                self.status = match &c {
                    Some(h) => ui::tf!("fill_set", format!("#{h}")).into(),
                    None => ui::t!("fill_removed").into(),
                };
                self.fmt(move |f| {
                    f.fill = c.clone();
                    f.fill_pattern = None;
                    f.fill_bg = None;
                    f.fill_grad = None;
                });
            }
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
            "currency" => {
                let at = self.pop_anchor();
                self.pick_kind = "currency";
                self.pick_note = None;
                // Euro-Office's list: the symbol and the name, the five currencies it has first,
                // then ours, and More formats at the end
                let eo = [
                    ("dollar", ui::t!("cl_dollar")),
                    ("euro", ui::t!("cl_euro")),
                    ("pound", ui::t!("cl_pound")),
                    ("rouble", ui::t!("cl_rouble")),
                    ("yen", ui::t!("cl_yen")),
                ];
                let mut items: Vec<(String, String)> =
                    eo.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect();
                items.extend(
                    currencies()
                        .iter()
                        .filter(|(k, _, _, _)| !eo.iter().any(|(e, _)| e == k))
                        .map(|(k, l, _, _)| (k.to_string(), l.to_string())),
                );
                items.push(("currency_more".to_string(), ui::t!("nfl_more").to_string()));
                self.pick = Some((items, at));
            }
            // **日付も選ばせる。** 見出しはその書式で描いた見本そのものなので、
            // 何語で開いても嘘にならない
            "datefmt" => {
                let at = self.pop_anchor();
                self.pick_kind = "datefmt";
                self.pick_note = Some(
                    ui::t!("date_style_choosing_one").into(),
                );
                let items: Vec<(String, String)> = date_formats()
                    .into_iter()
                    .map(|(k, label, _)| (k.to_string(), label))
                    .collect();
                self.pick = Some((items, at));
            }
            "percents" => self.fmt(|f| f.number_format = Some("0%".into())),
            // A function category button opens the list of its functions (Euro-Office); a
            // pick opens the Function Arguments window for it. Only functions this program
            // can calculate are listed
            f @ ("fn-math" | "fn-text" | "fn-logical" | "fn-recent" | "fn-datetime"
            | "fn-lookup" | "fn-financial" | "fn-more") => {
                self.commit();
                let at = self.pop_anchor();
                let groups: &[&str] = match f {
                    "fn-math" => &["math_trig"],
                    "fn-text" => &["text_functions"],
                    "fn-logical" => &["logical"],
                    "fn-datetime" => &["date_time"],
                    "fn-lookup" => &["lookup_reference"],
                    "fn-financial" => &["financial"],
                    "fn-more" => &["statistics", "engineering", "information", "database"],
                    _ => &[],
                };
                let items: Vec<(String, String)> = if f == "fn-recent" {
                    util::fn_filtered("", util::FN_RECENT)
                } else {
                    funcs::FUNCS.iter().filter(|x| groups.contains(&x.group)).collect()
                }
                .into_iter()
                .map(|x| (x.name.to_string(), x.name.to_string()))
                .collect();
                self.pick_note = None;
                self.pick_kind = "fn-cat-pick";
                self.pick = Some((items, at));
            }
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

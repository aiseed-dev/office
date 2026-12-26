//! The tabs and the buttons of the ribbon, as the window of the sheet draws them
use crate::view::*;
use crate::*;

impl Calc {
    /// The top of the window: the title row, the tabs and the buttons of the open tab. Also answers
    /// whether a part (a sheet inside another program) shows a ribbon
    pub(crate) fn view_ribbon(&mut self, part: bool, top: gpui::Stateful<gpui::Div>, chrome: ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> (gpui::Div, bool) {
        let (th_band, th_fg, th_gray) = (chrome.toolbar, chrome.text, chrome.text3);
        // ピボットテーブル・表のデザインは**文脈タブ**(本家 Toolbar.js の
        // _state.inpivot / intabledesign と同じ) — カーソルがピボット/
        // テーブルの上にあるときだけタブ行に現れる。常設にしない
        let on_pivot = self.pivot_at(self.cursor).is_some();
        let in_table = self.sheet().tables.iter().any(|t| t.contains(self.cursor));
        // タブは名前でなく中身の id で見分ける(名前は言語で変わる)。
        // 見分けは `ctx_tab_hidden_with` に1本 — キーヒントの札も同じ物を
        // 使う(別々に書くと、隠れた段に札が配られてずれる)
        // 押せるボタンが1つも無い段(文章だけの段)も、文脈タブと同じく隠す
        // (リボンは1つ。2026-09-04)
        // A tab that holds only the user's Python buttons (a tab made by the
        // ribbon settings file) stays shown
        let ctx_hidden = |i: usize| {
            let tb = &ribbon::calc_tabs()[i];
            Calc::ctx_tab_hidden_with(tb, on_pivot, in_table)
                || (!tb.cmds.iter().any(|c| c.ready && Calc::HANDLED.contains(&c.id))
                    && ribbon::user_cmds_for(ribbon::App::Calc, i).is_empty())
        };
        // A part with a ribbon has no File tab
        let part_ribbon = part && self.part_ribbon();
        self.part_leave_file_tab();
        // When the context of the open tab is gone, go back to the tab before it (as Euro-Office does)
        if ctx_hidden(self.tab) {
            self.tab = if ctx_hidden(self.prev_tab) {
                1 // ホーム
            } else {
                self.prev_tab
            };
        }
        // ---- Alt のキーヒントの札(2026-08-13、台帳の残件⑤) ----
        // **札はタブとボタンの中に描く。** 座標を控えて上に重ねる手もあるが、
        // `btn_box` は描き始めに空にする(前の段の場所が残らないように)ので、
        // 描いている最中は読めない。中に入れれば座標の計算も要らない
        let (mut hint_tab, mut hint_cmd) = (
            std::collections::HashMap::<usize, String>::new(),
            std::collections::HashMap::<&'static str, String>::new(),
        );
        for (h, to) in self.hint_targets() {
            match to {
                HintTo::Tab(i) => hint_tab.insert(i, h),
                HintTo::Cmd(id) => hint_cmd.insert(id, h),
            };
        }
        // 札の見た目(黒地に白。名札と同じ)
        let badge = move |h: &str, us: f32| {
            // 右肩に。**上へはみ出さない**(段の札が上のタブの行に掛かって読めない)
            div().absolute().top(px(0.0)).right(px(-2.0))
                .px_0p5().rounded_sm()
                .bg(rgb(0x2B2F33)).text_color(rgb(0xF2F5F7))
                .text_size(px(us * 9.5))
                .child(SharedString::from(h.to_string()))
        };
        // 小窓(…)が開いている間はリボン全体 — タブの切替も — を無効にする。
        // 一覧(▾)は外を押せば閉じる作りなので対象外
        let dlg_open = self.dialog_open();
        // ---- リボンのタブの行(実装は ui::tabrow に1本。統合の段6の後半)----
        let tabs = ui::tabrow::build(
            cx,
            ui::tabrow::Side::Sheet,
            self.tab,
            us,
            dlg_open,
            ui::tabrow::Look {
                row_bg: chrome.header_bg,
                tab_on_bg: chrome.tab_on,
                grey: th_gray,
                on_fg: chrome.text,
                idle_fg: th_fg,
                hover_fg: chrome.text,
                find_fg: chrome.text2,
                // Euro-Office draws the Table Design label like the other tabs
                ctx_fg: th_fg,
                ctx_bg: chrome.header_bg,
            },
            self.btn_box.clone(),
            // The File tab is left out of a part's tab row
            |i| ctx_hidden(i) || (part_ribbon && i == 0),
            |i| {
                // 文脈タブ(ピボット・表のデザイン)は色を付けて目に留める —
                // 出たり消えたりする物は、出た瞬間に分からないと意味がない
                ribbon::calc_tabs()[i]
                    .cmds
                    .iter()
                    .any(|c| c.id == "pivot-layout" || c.id == "td-header")
            },
            |i| hint_tab.get(&i).cloned(),
            |this: &mut Calc, i, cx| {
                // タブ切替でも開いている一覧は畳む(他を押したら閉じる)
                this.close_menus();
                if this.tab != 0 {
                    this.prev_tab = this.tab;
                }
                // A collapsed ribbon opens when its tab is pressed
                let reopen = !this.show_toolbar && i != 0 && !(this.tab == i && this.tb_peek);
                this.tab = i;
                this.tb_peek = reopen;
                cx.notify()
            },
            |this: &mut Calc, cx| {
                this.close_menus();
                this.run_cmd("replace", cx);
                cx.notify()
            },
        );

        // リボンのボタン: 本家のデスクトップ版の一段の絵ボタン(writer の写し)。
        // 主要なボタンは名札つきの大ボタン、他は絵だけ(乗ると名前が下のステータス
        // バーへ)。絵の無いボタンは小さな文字のボタン。ホームだけ2段(ボタンが多い)
        const LARGE: &[&str] = &[
            "instable", "insimage-c", "insshape",
            "inschart",
            "autosum", "recent", "cell-format",
            "pagemargins", "pageorient", "pagesize",
            "printarea", "macros",
            "data-from-text", "custom-sort",
            "setfilter", "python",
            "subtotal", "group",
            "pivot-insert",
            "td-header", "td-total",
            "coauth-mode", "co-addcomment",
            "co-chat", "co-history",
            "prot-encrypt", "prot-sign", "prot-doc",
            "freeze", "pen", "highlighter",
            "eraser",
            // The large buttons of Euro-Office's other tabs (2026-11-25)
            "add-pivot", "inscheckbox",
            "insrecommend", "inssparkline",
            "ins-comment", "inshyperlink",
            "insslicer", "instext",
            "editheader",
            "insequation", "inssymbol",
            "pagebreak", "printtitles",
            "rtl-sheet", "img-movefrwd",
            "img-movebkwd", "img-align",
            "img-group", "shapes-merge",
            "colorschemas", "additional-formula",
            "recent", "btn-finance", "btn-logic",
            "text", "datetime", "lookup",
            "math", "more",
            "named-range-huge", "watch-window",
            "calculate", "data-external-links",
            "text-column", "rem-duplicates",
            "data-validation", "goal-seek",
            "ungroup", "sheet-view",
            "view-normal", "view-pagebreak",
            "theme", "darkmode", "insertimage", "select-tool",
            "protect-workbook", "protect-sheet",
            "protect-range", "scale",
        ];
        // The tabs after Home, laid out as Euro-Office's spreadsheet editor lays them
        // out (its Toolbar.template and tab views). "‖" is a separator, "[" and "]"
        // hold the small buttons that stand over each other, "+id" is a small button
        // with its caption, and any other id is a large button when it has a caption
        // in BIG above. Buttons of the tab that the table does not name come last
        const TAB_ROWS: &[(&str, &[&str])] = &[
            ("Insert", &[
                "pivot-insert", "instable", "large-table", "‖", "insimage", "insshape",
                "inscheckbox", "‖", "insrecommend", "inschart", "inssparkline",
                "‖", "co-addcomment", "inshyperlink", "‖", "insslicer",
                "‖", "instext", "edit-header", "‖", "insequation", "inssymbol",
            ]),
            ("Draw", &["draw-select", "‖", "pen", "highlighter", "eraser"]),
            ("Layout", &[
                "pagemargins", "pageorient", "pagesize", "printarea", "pagebreak",
                "edit-header", "scale", "printtitles",
                "‖", "rtl-sheet", "‖", "[", "+print-gridlines", "+print-headings", "]",
                "‖", "img-movefrwd", "img-movebkwd", "img-align", "img-group",
                "shapes-merge", "‖", "colorschemas",
                // Buttons of this program that Euro-Office does not have
                "§", "[", "+fit-pages", "+printarea-add", "]", "[", "+show-breaks", "]",
            ]),
            ("Formula", &[
                "insert-function", "‖", "sum", "fn-recent", "fn-financial", "fn-logical",
                "fn-text", "fn-datetime", "fn-lookup", "fn-math", "fn-more",
                "‖", "defname",
                "‖", "[", "+trace-prec", "+trace-dep", "]",
                "[", "+remove-arrows", "+show-formulas", "]",
                "watch", "‖", "calc-mode",
            ]),
            ("Data", &[
                "data-from-text", "‖", "data-external-links", "‖",
                "[", "setfilter", "clear-filter", "]", "[", "sort-asc", "sort-desc", "]",
                "‖", "custom-sort", "‖", "text-column", "rem-duplicates", "data-validation",
                "‖", "goal-seek", "‖", "group", "ungroup",
                // Buttons of this program that Euro-Office does not have
                "§", "[", "+dv-mark", "]", "[", "+show-details", "+hide-details", "]", "subtotal",
            ]),
            ("Collaboration", &[
                "coauth-mode", "‖", "co-addcomment", "[", "co-delcomment", "co-showcomment", "]",
                "‖", "co-chat", "‖", "co-history",
                // Buttons of this program that Euro-Office does not have
                "§", "+track-changes",
            ]),
            ("Protection", &[
                "prot-encrypt", "prot-sign", "‖", "prot-book", "prot-doc", "prot-range",
                "‖", "[", "+cell-lock", "+cell-hide-formula", "]",
                // Buttons of this program that Euro-Office does not have
                "§", "[", "+prot-allow", "+read-only-rec", "]", "[", "+recover", "+recover-every", "]",
            ]),
            ("View", &[
                "sheet-view", "‖", "view-normal", "view-pagebreak", "‖",
                "zoom-in",
                "‖", "darkmode", "‖", "freeze",
                "‖", "[", "+formula-bar", "+show-headings", "]",
                "[", "+show-gridlines", "+show-zeros", "]",
                "‖", "[", "+show-toolbar", "]", "[", "+show-left", "+show-right", "]",
                // Buttons of this program that Euro-Office does not have
                "‖", "macros", "[", "+macros-record", "+macros-pause", "]",
                "§", "[", "+split", "]", "[", "ui-bigger", "ui-smaller", "]", "terminal",
            ]),
        ];
        let mut cmds = div().flex().flex_col().gap_0p5()
            .px_3().py_1().bg(th_band);
        // 静的な表のボタン + **利用者が置いたマクロ**(~/.config/aiseed-office/ribbon)。
        // 段は ja の名前で照合する(表の内部の照合が ja なのと同じ)
        let items: Vec<&ribbon::Cmd> = ribbon::calc_tabs()[self.tab]
            .cmds
            .iter()
            .chain(ribbon::user_cmds_for(ribbon::App::Calc, self.tab))
            .collect();
        let items = &items[..];
        // 今のセルの書体と大きさ(ホームの欄に出す — 本家はコンボボックスで
        // **今の値が見える**。slot-field-fontname/fontsize)
        let on_large = self.sheet().data.is_some();
        // With a shape selected the buttons and boxes show the look of its text
        let cur_fmt = self
            .shape_look_peek()
            .or_else(|| self.shown_cell(self.cursor).map(|c| c.fmt.clone()))
            .unwrap_or_default();
        let cur_font: SharedString = self.eff_font(&cur_fmt)
            .unwrap_or_else(|| "Noto Sans JP".into()).into();
        let cur_numfmt: SharedString = self.numfmt_label().into();
        // While the font or size list is open, the field shows what is typed into it
        // (Euro-Office's list has no filter box: the field itself is the edit box)
        let typed = |kind: &str| -> Option<SharedString> {
            (self.pick.is_some() && self.pick_kind == kind)
                .then(|| self.pick_filter.as_ref().map(|e| e.text().to_string()))
                .flatten()
                .filter(|t| !t.is_empty())
                .map(Into::into)
        };
        let cur_font = typed("font").unwrap_or(cur_font);
        let cur_size: SharedString = {
            let pt = cur_fmt.size_c.map(|c| c as f32 / 100.0).unwrap_or(self.default_pt());
            if (pt - pt.round()).abs() < 0.05 {
                format!("{}", pt.round() as u32).into()
            } else {
                format!("{pt:.1}").into()
            }
        };
        let cur_size = typed("size").unwrap_or(cur_size);
        // Builds one button (a large button with a label / icon only / a small text button).
        // Used both by the paired layout on Home and by the single row on the other tabs.
        // ボタンの印は3値: ▾=一覧が真下に開く / …=小窓が開く / 無印=すぐ効く。
        // id からの導出(リボンの表は触らない)— 開かない物に開く印を出さない
        let marker_of = |id: &'static str| -> Option<&'static str> {
            // The buttons that open an existing menu through `cid` below carry the arrow too
            if Calc::MENU_IDS.contains(&id)
                || matches!(id, "fill-num" | "direction" | "cell-format" | "defname"
                    | "pagemargins" | "pageorient" | "pagesize" | "printarea" | "inschart")
            {
                Some("▾")
            } else if Calc::DIALOG_IDS.contains(&id) {
                Some("…")
            } else {
                None
            }
        };
        // 押せるボタンは、描くときに**自分の場所を控える**。一覧をその
        // ボタンの真下に出すのに要る(pop_under)。リボンの一巡点検
        // (tools/ribbon_sweep.py)もここを rpc 経由で読む
        let boxes = self.btn_box.clone();
        let mark = move |id: &'static str| {
            let rec = boxes.clone();
            gpui::canvas(move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                rec.borrow_mut().insert(id, (
                    f32::from(b.origin.x), f32::from(b.origin.y),
                    f32::from(b.size.width), f32::from(b.size.height),
                ));
            }, |_, _: (), _, _| {}).absolute().top(px(0.0)).left(px(0.0)).size_full()
        };
        let rec_on = self.rec.is_some();
        let rec_paused = self.rec_paused;
        // The Insert tab calls the comment button "Comment"; the Collaboration tab "Add comment"
        let on_insert_tab = ribbon::skeleton()[self.tab].name == "Insert";
        // Euro-Office locks these buttons while a cell is being edited (Common.enumLock.editCell
        // in the lock lists of spreadsheeteditor Toolbar.js)
        let cell_editing = self.editing() || self.edit_armed;
        const EDIT_LOCKED: &[&str] = &[
            "copystyle", "fillparag", "borders", "top", "middle", "bottom", "wrap", "text-orient",
            "phonetic-show", "phonetic-edit", "align-left", "align-center", "align-right", "align-just", "merge", "direction",
            "sort-desc", "sort-asc", "setfilter", "clear-filter", "format", "currency", "percents",
            "comma", "digit-dec", "digit-inc", "cell-ins", "cell-del", "cell-format", "condformat",
            "table-tpl", "cell-styles", "instable", "large-table", "insimage", "insshape", "inscheckbox",
            "insrecommend", "inschart", "inssparkline", "co-addcomment", "inshyperlink", "insslicer",
            "instext", "insequation", "colorschemas", "pageorient", "pagemargins", "pagesize",
            "printarea", "pagebreak", "scale", "printtitles", "rtl-sheet",
        ];
        // Whether the button that mk_btn_ex built last is a large one
        let last_large = std::cell::Cell::new(false);
        let mk_btn_ex = |cmd: &ribbon::Cmd, cap: bool, small: bool, cx: &mut Context<Self>| -> (gpui::AnyElement, f32) {
            last_large.set(false);
            // The record button becomes Stop while recording, and the pause
            // button becomes Resume while paused (Euro-Office: updateMacroState)
            let (label, icon) = match cmd.id {
                // The main part of the button applies the kind used last and shows its picture
                "subscript" if self.last_vert == "super" => (ui::t!("superscript"), "superscript"),
                "macros-record" if rec_on => (ui::t!("macro_view_stop"), "macros-stop"),
                "macros-record" => (ui::t!("macro_view_record"), cmd.icon),
                "macros-pause" if rec_paused => (ui::t!("macro_view_resume"), cmd.icon),
                _ => (cmd.label, cmd.icon),
            };
            // The large Format button opens its menu; "cell-format" itself is the dialog
            let cid = match cmd.id {
                "cell-format" => "format-menu",
                // Euro-Office's Fill and text direction buttons open a menu
                "fill-num" => "fill-menu",
                "direction" => "dir-menu",
                "pagemargins" => "margins-menu",
                "pageorient" => "orient-menu",
                "pagesize" => "size-menu",
                "printarea" => "area-menu",
                "inschart" => "chart-menu",
                // Euro-Office's Named ranges button opens a list of three entries
                "defname" => "names-menu",
                other => other,
            };
            // The element key must be unique in the row, not the icon name: two buttons
            // with the same icon would lose the press of the later one
            let key = SharedString::from(format!(
                "h-{}",
                if cmd.id.is_empty() { cmd.label } else { cmd.id }
            ));
            // The button whose list is open shows its caret turned up (the split button's
            // arrow opens `am`, the colour buttons' main part applies the last colour)
            let opens = |a: &str| self.open_btn == Some(a);
            let open_here = self.list_open()
                && (opens(cid)
                    || match cmd.id {
                        "paste" => opens("paste-menu"),
                        "sum" => opens("sum-menu"),
                        "phonetic-show" => opens("phonetic-menu"),
                        _ => false,
                    });
            ui::ribbonw::set_open_menu(open_here.then(|| key.to_string()));
            let hoverable = cx.listener(move |this: &mut Calc, on: &bool, _, cx| {
                if *on {
                    this.hover_hint = Some(label);
                } else if this.hover_hint == Some(label) {
                    this.hover_hint = None;
                }
                cx.notify()
            });
            // Font name, font size and number format are combo boxes that show the value
            // of the current cell (Euro-Office: slot-field-fontname, -fontsize, slot-btn-format)
            if matches!(cmd.id, "fontname" | "fontsize" | "format") {
                let (w, val) = match cmd.id {
                    "fontname" => (ui::ribbonw::FONT_NAME_W, cur_font.clone()),
                    "fontsize" => (ui::ribbonw::FONT_SIZE_W, cur_size.clone()),
                    _ => (ui::ribbonw::NUMBER_FORMAT_W, cur_numfmt.clone()),
                };
                let el = div().id(gpui::ElementId::Name(key.clone()))
                    .relative().w(px(us * w)).flex_none()
                    .child(ui::controls::combo(
                        SharedString::from(format!("{key}-combo")), val,
                        // The number format box has the focus border while its list is open
                        // (Euro-Office); the font boxes get theirs from the combo itself
                        open_here && cmd.id == "format",
                        !(cell_editing && cmd.id == "format"), &chrome, us, cx,
                        move |this: &mut Calc, cx| this.run_from_ribbon(cid, 0.0, cx),
                    ))
                    .child(mark(cid))
                    .children(hint_cmd.get(cid).map(|h| badge(h, us)))
                    .on_hover(hoverable)
                    .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), us)).into())
                    .tooltip_show_delay(std::time::Duration::from_millis(150));
                return (el.into_any_element(), us * w);
            }
            // The View tab's switches are check boxes (Euro-Office: Formula bar, Headings,
            // Gridlines, Zeros, Toolbar, Status bar, Left and Right panel)
            if cap && matches!(cmd.id, "formula-bar" | "show-toolbar" | "print-gridlines" | "print-headings" | "cell-lock" | "cell-hide-formula" | "show-headings" | "show-gridlines" | "show-zeros"
                | "show-left" | "show-right")
            {
                let on = self.is_on(cmd.id);
                let usable = cmd.ready && Calc::HANDLED.contains(&cmd.id);
                let label = eo_caption(cmd.id).unwrap_or(label);
                let el = ui::ribbonw::check_box(key, label, on, !usable, &chrome, us, cx,
                    move |this: &mut Calc, _on, cx| this.run_from_ribbon(cid, 0.0, cx))
                    .relative()
                    .child(mark(cid))
                    .children(hint_cmd.get(cid).map(|h| badge(h, us)));
                // The box, its gap and the caption
                let w = us * (16.0 + 10.0) + ui::ribbonw::text_width(label, ui::ribbonw::TEXT) * us;
                return (div().flex_none().w(px(w)).child(el).into_any_element(), w);
            }
            let has_icon = ui::icons::find(icon).is_some();
            let large = !small && !cap && has_icon && LARGE.contains(&icon);
            last_large.set(large);
            // A button the situation gives no meaning stays dimmed but presses (the command
            // explains why it refuses); one the screen cannot run is dead
            // Euro-Office dims Merge and Table while the selection is inside a table
            // (Toolbar.js: ruleMerge, formatTableInfo !== null)
            let in_table = matches!(cmd.id, "merge" | "instable") && {
                let c = self.cursor;
                self.sheet().tables.iter().any(|t| (t.a.row..=t.b.row).contains(&c.row) && (t.a.col..=t.b.col).contains(&c.col))
            };
            let locked = (on_pivot && Calc::PIVOT_LOCKED.contains(&cmd.id))
                || (on_large && Calc::large_locked(cmd.id))
                || in_table
                || !self.can_press(cmd.id)
                // Pause is for a recording that is going on
                || (cmd.id == "macros-pause" && !rec_on);
            let usable = cmd.ready && Calc::HANDLED.contains(&cmd.id)
                && !(cell_editing && EDIT_LOCKED.contains(&cmd.id));
            // A toggle stays pressed while it is on; the record button too while recording
            let on_of = (cmd.kind == ribbon::Kind::Toggle && self.is_on(cmd.id))
                || (cmd.id == "macros-record" && rec_on)
                // The View tab's Normal and Page Break Preview buttons: the one in effect is pressed
                || (cmd.id == "view-normal" && !self.page_preview)
                || (cmd.id == "view-pagebreak" && self.page_preview)
                // Merge stays pressed while the cursor is in a merged range (Euro-Office)
                || (cmd.id == "merge" && self.merge_of(self.cursor).is_some())
                || Calc::fmt_is_on(cmd.id, &cur_fmt);
            let menu = marker_of(cmd.id) == Some("▾");
            let st = ui::ribbonw::State { on: on_of, disabled: !usable };
            // Paste and AutoSum are split buttons: the icon acts, the arrow opens the list
            let split_menu = match cmd.id {
                "paste" => Some("paste-menu"),
                "sum" => Some("sum-menu"),
                // The phonetic guide button shows or hides; the arrow lists show/hide, edit and
                // the settings window (Excel)
                "phonetic-show" => Some("phonetic-menu"),
                // The font colour and fill colour buttons apply the last colour; the arrow
                // opens the palette. They carry a bar of that colour (Euro-Office)
                "fontcolor" | "fillparag" => Some(cid),
                // Merge, Borders and Currency act at once; the arrow opens the list
                "merge" | "borders" | "currency" | "subscript" => Some(cid),
                _ => None,
            };
            let bar = match cmd.id {
                "fontcolor" => Some(self.last_font_color.as_deref()),
                "fillparag" => Some(self.last_fill_color.as_deref()),
                _ => None,
            }
            .map(|h| h.and_then(|h| u32::from_str_radix(h, 16).ok()).map(gpui::rgb).unwrap_or(gpui::rgba(0)));
            let main_id = match cmd.id {
                "fontcolor" => "fontcolor-now",
                "fillparag" => "fillparag-now",
                "merge" => "merge-now",
                "borders" => "borders-now",
                "currency" => "currency-now",
                "subscript" => "subscript-now",
                _ => cid,
            };
            let press = move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon(main_id, 0.0, cx);
            let (b, w) = if cmd.id == "remove-arrows" && cap && has_icon {
                // Euro-Office's captioned split button: the main part removes all arrows, the
                // arrow part opens the list of the three kinds
                let arrow = move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon("remove-arrows", 0.0, cx);
                let lab = eo_caption(cmd.id).unwrap_or(label);
                (
                    ui::ribbonw::split_button_caption(key, icon, lab, st, &chrome, us, cx,
                        move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon("remove-arrows-now", 0.0, cx), arrow),
                    ui::ribbonw::split_caption_width(lab, us),
                )
            } else if let (Some(am), true) = (split_menu, has_icon && !large) {
                let arrow = move |this: &mut Calc, cx: &mut Context<Calc>| this.run_from_ribbon(am, 0.0, cx);
                (
                    ui::ribbonw::split_button_bar(key, icon, bar, st, &chrome, us, cx, press, arrow),
                    ui::ribbonw::small_width(true, None, true, us),
                )
            } else if large {
                // Euro-Office captions the Format button "Format", not "Format cells"
                let label = if cmd.id == "cell-format" {
                    ui::t!("ctx_clear_format")
                } else if cmd.id == "co-addcomment" && on_insert_tab {
                    ui::t!("cap_comment")
                } else {
                    eo_caption(cmd.id).unwrap_or(label)
                };
                // Euro-Office breaks a caption with a space in it (Watch Window) over two lines
                // The Page Break Preview caption breaks at its last space (改ページ / プレビュー)
                let shown: SharedString = if cmd.id == "watch" {
                    label.replace(' ', "\n").into()
                } else if cmd.id == "view-pagebreak" {
                    match label.rsplit_once(' ') {
                        Some((a, b)) => format!("{a}\n{b}").into(),
                        None => label.into(),
                    }
                } else {
                    label.into()
                };
                let widest = shown.split('\n').max_by_key(|l| l.chars().count()).unwrap_or("");
                let w = ui::ribbonw::large_width(widest, us);
                (ui::ribbonw::large_button(key, icon, &shown, menu, st, w, &chrome, us, cx, press), w)
            } else {
                // A caption goes beside the icon when asked for, and a button with no icon
                // in the set is its caption
                let lab = (cap || !has_icon).then(|| eo_caption(cmd.id).unwrap_or(label));
                (
                    ui::ribbonw::small_button(key, has_icon.then_some(icon), lab, menu, st, &chrome, us, cx, press),
                    ui::ribbonw::small_width(has_icon, lab, menu, us),
                )
            };
            let b = b
                .relative()
                .child(mark(cid))
                .children(hint_cmd.get(cid).map(|h| badge(h, us)))
                .when(usable && locked, |d| d.opacity(chrome.disabled_opacity))
                .on_hover(hoverable)
                .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), us)).into())
                .tooltip_show_delay(std::time::Duration::from_millis(150));
            (b.into_any_element(), w)
        };
        let mk_btn_cap = |cmd: &ribbon::Cmd, cap: bool, cx: &mut Context<Self>| mk_btn_ex(cmd, cap, false, cx);
        let mk_btn = |cmd: &ribbon::Cmd, cx: &mut Context<Self>| mk_btn_cap(cmd, false, cx);
        // Euro-Office's static panel: Copy and Cut over Paste and Format painter stand at the
        // left of every tab but Home (which has the same group in its own table)
        let clip_group = |cx: &mut Context<Self>| -> Option<ui::ribbonw::Group> {
            let find = |id: &str| ribbon::calc_tabs().iter().flat_map(|t| t.cmds.iter()).find(|c| c.id == id);
            let rows: Vec<Vec<(gpui::AnyElement, f32)>> = [["copy", "cut"], ["paste", "copystyle"]]
                .iter()
                .map(|ids| ids.iter().filter_map(|id| find(id)).map(|c| mk_btn_ex(c, false, true, cx)).collect())
                .collect();
            if rows.iter().any(|r| r.len() != 2) {
                return None;
            }
            let col_w: Vec<f32> = (0..2).map(|i| rows.iter().map(|r| r[i].1).fold(0.0, f32::max)).collect();
            let mut col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP));
            let cw = col_w.iter().sum::<f32>() + us * 10.0;
            for r in rows {
                let mut row = div().flex().flex_row().items_center().gap(px(us * 10.0)).h(px(us * ui::ribbonw::SMALL_H));
                for (i, (el, _)) in r.into_iter().enumerate() {
                    row = row.child(div().w(px(col_w[i])).flex_none().flex().justify_start().child(el));
                }
                col = col.child(row);
            }
            let line_w = us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD);
            let el = div().flex().flex_row().items_center().child(col).child(ui::ribbonw::group_gap(&chrome, us));
            Some(ui::ribbonw::Group { el: el.into_any_element(), width: cw + line_w })
        };
        if ribbon::skeleton()[self.tab].name == "Home" {
            // Euro-Office's Home tab (Toolbar.template, data-tab="home"): every group is two
            // rows of small buttons, the Format button is large, and the cell styles
            // gallery stands before Replace and Select all. The groups go to the shared
            // card, and those that do not fit move into its "more" panel
            enum HG {
                Pair(&'static [&'static str], &'static [&'static str]),
                Large(&'static str),
                Styles,
            }
            const HOME_GROUPS: &[HG] = &[
                HG::Pair(&["copy", "cut"], &["paste", "copystyle"]),
                HG::Pair(
                    &["fontname", "fontsize", "incfont", "decfont", "changecase", "phonetic-show"],
                    &["bold", "italic", "underline", "strikeout", "subscript", "fontcolor",
                      "fillparag", "borders"],
                ),
                HG::Pair(
                    &["top", "middle", "bottom", "wrap", "text-orient"],
                    &["align-left", "align-center", "align-right", "align-just", "align-dist",
                      "merge", "direction"],
                ),
                HG::Pair(&["sum", "fill-num"], &["defname", "clear"]),
                HG::Pair(&["sort-asc", "sort-desc"], &["setfilter", "clear-filter"]),
                HG::Pair(&["format"], &["currency", "percents", "comma", "digit-dec", "digit-inc"]),
                HG::Pair(&["cell-ins"], &["cell-del"]),
                HG::Large("cell-format"),
                HG::Pair(&["condformat"], &["table-tpl"]),
                HG::Styles,
                HG::Pair(&["replace"], &["selectall"]),
            ];
            // Buttons the Home table has and Euro-Office's Home tab does not
            const NOT_ON_HOME: &[&str] = &["cell-styles"];
            // Large buttons lose their captions from the right before groups go to the more
            // panel (Euro-Office's narrow steps); the closure only builds, it changes nothing
            let avail = self.ribbon_room_w() - us * 32.0 + us * ui::ribbonw::TRAIL_W;
            let groups = ui::ribbonw::build_fitting(avail, || {
            let mut used: std::collections::HashSet<&str> = NOT_ON_HOME.iter().copied().collect();
            let mut groups: Vec<ui::ribbonw::Group> = Vec::new();
            let line_w = us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD);
            let btn_gap = us * ui::ribbonw::BTN_GAP;
            for g in HOME_GROUPS {
                match g {
                    HG::Pair(topr, botr) => {
                        let mut col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP));
                        let mut any = false;
                        // Build the two rows first: Euro-Office lines the Clipboard group up
                        // in columns (Copy above Paste, Cut above Format painter), each
                        // centred in the wider of the two
                        let mut rows: Vec<Vec<(gpui::AnyElement, f32)>> = Vec::new();
                        for ids in [*topr, *botr] {
                            let mut r = Vec::new();
                            for id in ids {
                                if let Some(cmd) = items.iter().find(|c| c.id == *id) {
                                    used.insert(cmd.id);
                                    r.push(mk_btn_ex(cmd, false, true, cx));
                                    any = true;
                                }
                            }
                            rows.push(r);
                        }
                        let by_column = topr.first() == Some(&"copy") && rows.iter().all(|r| r.len() == 2);
                        // Euro-Office's slot widths (toolbar.less `.btn-slot`): a plain button
                        // 24 px, a split button 40, `split-small` 30, `split-large` 41; slots
                        // stand side by side with no gap. The font group keeps the margin
                        // that `.font-attr` gives (4 px, 2 px after a split button)
                        let slot_rows = topr.first() == Some(&"top")
                            || topr.first() == Some(&"format")
                            || by_column;
                        let slot_w = |id: &str, w: f32| -> f32 {
                            us * match id {
                                "top" | "middle" | "bottom" | "wrap" | "align-left" | "align-center"
                                | "align-right" | "align-just" | "align-dist" | "percents" | "comma" | "digit-dec" => 30.0,
                                "currency" => 41.0,
                                _ => return w,
                            }
                        };
                        let col_w: Vec<f32> = if by_column {
                            (0..2).map(|i| rows.iter().map(|r| r[i].1).fold(0.0, f32::max)).collect()
                        } else {
                            Vec::new()
                        };
                        let mut cw = 0.0f32;
                        for (ri, r) in rows.into_iter().enumerate() {
                            let ids = if ri == 0 { *topr } else { *botr };
                            let gap = if by_column { us * 10.0 } else if slot_rows { 0.0 } else { btn_gap };
                            let mut row = div().flex().flex_row().items_center().gap(px(gap))
                                .h(px(us * ui::ribbonw::SMALL_H));
                            let (mut rw, mut n) = (0.0f32, 0usize);
                            // The ids that were found stand in the order of the row
                            let found: Vec<&str> = ids.iter().copied()
                                .filter(|id| items.iter().any(|c| c.id == *id)).collect();
                            for (i, (el, w)) in r.into_iter().enumerate() {
                                let sw = if by_column { col_w[i] } else if slot_rows {
                                    slot_w(found.get(i).copied().unwrap_or(""), w)
                                } else { w };
                                if by_column || slot_rows {
                                    // The button stands at the left of its slot
                                    row = row.child(div().w(px(sw)).flex_none().flex().justify_start().child(el));
                                } else {
                                    row = row.child(el);
                                }
                                rw += sw + if n > 0 { gap } else { 0.0 };
                                n += 1;
                            }
                            cw = cw.max(rw);
                            col = col.child(row);
                        }
                        if any {
                            let el = div().flex().flex_row().items_center().child(col)
                                .child(ui::ribbonw::group_gap(&chrome, us));
                            groups.push(ui::ribbonw::Group { el: el.into_any_element(), width: cw + line_w });
                        }
                    }
                    HG::Large(id) => {
                        if let Some(cmd) = items.iter().find(|c| c.id == *id) {
                            used.insert(cmd.id);
                            let (el, w) = mk_btn_ex(cmd, false, false, cx);
                            let el = div().flex().flex_row().items_center().child(el)
                                .child(ui::ribbonw::group_gap_pad(&chrome, us, ui::ribbonw::GROUP_PAD_LARGE));
                            groups.push(ui::ribbonw::Group {
                                el: el.into_any_element(),
                                width: w + us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD_LARGE),
                            });
                        }
                    }
                    HG::Styles => {
                        let (el, w) = self.cell_styles_gallery(&chrome, us, cx);
                        let el = div().flex().flex_row().items_center().child(el)
                            .child(ui::ribbonw::group_gap(&chrome, us));
                        groups.push(ui::ribbonw::Group { el: el.into_any_element(), width: w + line_w });
                    }
                }
            }
            // Buttons that the groups above do not name (the user's own buttons too) are
            // never dropped silently: they stand last
            let rest: Vec<&ribbon::Cmd> = items.iter().copied()
                .filter(|c| !used.contains(c.id))
                .filter(|c| c.id.starts_with(ribbon::USER_PREFIX) || Calc::HANDLED.contains(&c.id))
                .collect();
            if !rest.is_empty() {
                let half = rest.len().div_ceil(2);
                let mut col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP));
                let mut cw = 0.0f32;
                for chunk in rest.chunks(half.max(1)) {
                    let mut r = div().flex().flex_row().items_center().gap(px(btn_gap))
                        .h(px(us * ui::ribbonw::SMALL_H));
                    let mut rw = 0.0f32;
                    for (n, cmd) in chunk.iter().enumerate() {
                        let (el, w) = mk_btn_ex(cmd, false, true, cx);
                        r = r.child(el);
                        rw += w + if n > 0 { btn_gap } else { 0.0 };
                    }
                    cw = cw.max(rw);
                    col = col.child(r);
                }
                groups.push(ui::ribbonw::Group { el: col.into_any_element(), width: cw + line_w });
            }
            groups
            });
            cmds = cmds.child(ui::ribbonw::card("ribbon", groups, avail, self.more_open, &chrome, us, cx,
                |this: &mut Calc, open, _cx| this.more_open = open));
        } else if let Some((_, toks)) =
            TAB_ROWS.iter().find(|(n, _)| *n == ribbon::skeleton()[self.tab].name)
        {
            // Groups end at each separator; they go to the shared card, and those that do
            // not fit move into its "more" panel. A group's width is the sum of its buttons'
            let avail = self.ribbon_room_w() - us * 32.0 + us * ui::ribbonw::TRAIL_W;
            // "§" in a table row ends the buttons Euro-Office has: the buttons after it are
            // this program's own and give way first (they go to the more panel before any
            // Euro-Office group loses its caption)
            let (main_toks, extra_toks): (&[&'static str], &[&'static str]) =
                match toks.iter().position(|t| *t == "§") {
                    Some(i) => (&toks[..i], &toks[i + 1..]),
                    None => (toks, &[]),
                };
            let used: std::cell::RefCell<std::collections::HashSet<&str>> = Default::default();
            let btn_gap = us * ui::ribbonw::BTN_GAP;
            let line_w = us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD);
            let run = |toks: &[&'static str], cx: &mut Context<Self>| -> Vec<ui::ribbonw::Group> {
            let mut groups: Vec<ui::ribbonw::Group> = Vec::new();
            let mut cur: Vec<gpui::AnyElement> = Vec::new();
            let mut cur_w = 0.0f32;
            // Whether the last button added was large, and whether the group has any other
            let prev_large = std::cell::Cell::new(false);
            let prev_stack = std::cell::Cell::new(false);
            let cur_small = std::cell::Cell::new(false);
            // Whether the group before was a small one (the Copy and Paste group is)
            let prev_group_small = std::cell::Cell::new(true);
            let mut stack: Option<(Vec<gpui::AnyElement>, f32)> = None;
            let flush = |cur: &mut Vec<gpui::AnyElement>, w: &mut f32, groups: &mut Vec<ui::ribbonw::Group>| {
                if !cur.is_empty() {
                    // A group of large buttons only pads 6 px at each side of its line, a group
                    // with small buttons 10 px (`.group`, `.group.small`)
                    let pad = if cur_small.get() { ui::ribbonw::GROUP_PAD } else { ui::ribbonw::GROUP_PAD_LARGE };
                    // Between a large and a small group the line has 6 px on the side of the
                    // large one and 10 px on the other: this group's left margin moves by 4 px
                    let shift = if cur_small.get() == prev_group_small.get() {
                        0.0
                    } else if cur_small.get() {
                        us * 4.0
                    } else {
                        -us * 4.0
                    };
                    let el = div().flex().flex_row().items_center().ml(px(shift))
                        .children(std::mem::take(cur))
                        .child(ui::ribbonw::group_gap_pad(&chrome, us, pad));
                    groups.push(ui::ribbonw::Group { el: el.into_any_element(), width: *w + us * (1.0 + 2.0 * pad) + shift });
                    prev_group_small.set(cur_small.get());
                    *w = 0.0;
                    prev_large.set(false);
                    prev_stack.set(false);
                    cur_small.set(false);
                }
            };
            let add = |cur: &mut Vec<gpui::AnyElement>, w: &mut f32, el: gpui::AnyElement, bw: f32, large: bool, stack: bool| {
                // Two large buttons stand 1 px apart. A column of small buttons is a group of
                // its own in Euro-Office: 10 px from the next column, 10 px before it and 6 px
                // before a large button; other buttons 4 px
                let gap = if cur.is_empty() {
                    0.0
                } else if large && prev_large.get() {
                    us * ui::ribbonw::LARGE_GAP
                } else if stack {
                    us * 10.0
                } else if prev_stack.get() && large {
                    us * 6.0
                } else {
                    btn_gap
                };
                prev_stack.set(stack);
                *w += bw + gap;
                if !large {
                    cur_small.set(true);
                }
                prev_large.set(large);
                cur.push(div().ml(px(gap)).child(el).into_any_element());
            };
            for &tok in toks {
                match tok {
                    "‖" => flush(&mut cur, &mut cur_w, &mut groups),
                    "[" => stack = Some((Vec::new(), 0.0)),
                    "]" => {
                        if let Some((v, w)) = stack.take() {
                            let col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP)).children(v);
                            add(&mut cur, &mut cur_w, col.into_any_element(), w, false, true);
                        }
                    }
                    // Euro-Office's Zoom is a combo box with the caption "Zoom" under it; it
                    // stands for the zoom in, zoom out and 100 % buttons
                    "zoom-in" => {
                        for id in ["zoom-in", "zoom-out", "zoom100"] {
                            used.borrow_mut().insert(id);
                        }
                        let cap = ui::t!("cap_zoom");
                        let w = us * ui::ribbonw::ZOOM_W.max(ui::ribbonw::text_width(cap, ui::ribbonw::TEXT) + 8.0);
                        let val: SharedString = format!("{}%", (self.zoom * 100.0).round() as u32).into();
                        let el = div().id("h-zoom-combo").relative().flex().flex_col().items_center()
                            .justify_center().gap(px(us * 4.0)).w(px(w)).flex_none()
                            .child(if let Some(ed) = self.name_edit.as_ref().filter(|_| self.zoom_typing) {
                                // Typing a number: Enter applies it, Esc leaves it
                                div().w(px(us * ui::ribbonw::ZOOM_W))
                                    .child(ui::controls::field(SharedString::from(crate::form::with_caret(ed, true)), true, true, &chrome, us))
                            } else {
                                div().relative().w(px(us * ui::ribbonw::ZOOM_W)).child(ui::controls::combo(
                                    "h-zoom-combo-box", val, false, !dlg_open, &chrome, us, cx,
                                    move |this: &mut Calc, cx| this.run_from_ribbon("zoom-menu", 0.0, cx),
                                )).child(mark("zoom-menu"))
                                // The text part (not the arrow) takes typing
                                .when(!dlg_open, |d| d.child(div().id("h-zoom-text").absolute().top_0().left_0().bottom_0()
                                    .w(px(us * (ui::ribbonw::ZOOM_W - 16.0))).cursor_text()
                                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.commit();
                                        this.zoom_typing = true;
                                        this.name_edit = Some(Editor::new(&format!("{}", (this.zoom * 100.0).round() as u32)));
                                        cx.notify();
                                    })))
                                )
                            })
                            .child(div().text_size(px(us * ui::ribbonw::TEXT)).child(cap));
                        add(&mut cur, &mut cur_w, el.into_any_element(), w, false, false);
                    }
                    _ => {
                        let (id, cap) = match tok.strip_prefix('+') {
                            Some(r) => (r, true),
                            None => (tok, false),
                        };
                        if let Some(cmd) = items.iter().find(|c| c.id == id) {
                            used.borrow_mut().insert(cmd.id);
                            let (el, w) = mk_btn_ex(cmd, cap, stack.is_some(), cx);
                            match stack.as_mut() {
                                Some((v, sw)) => {
                                    v.push(el);
                                    *sw = sw.max(w);
                                }
                                None => add(&mut cur, &mut cur_w, el, w, last_large.get(), false),
                            }
                        }
                    }
                }
            }
            flush(&mut cur, &mut cur_w, &mut groups);
            groups
            };
            let mut groups = ui::ribbonw::build_fitting(avail, || {
                let mut g = run(main_toks, cx);
                g.splice(0..0, clip_group(cx));
                g
            });
            let mut extra = run(extra_toks, cx);
            // Buttons the table does not name (the user's own buttons too) stand last
            // (the buttons of the document screen that this screen does not handle are left out)
            let rest: Vec<&&ribbon::Cmd> = items
                .iter()
                .filter(|c| !used.borrow().contains(c.id))
                // Paste name is in the Named ranges list (as Euro-Office has it), so it
                // takes no room of its own in the Formula tab
                .filter(|c| c.id != "paste-name")
                .filter(|c| c.id.starts_with(ribbon::USER_PREFIX) || Calc::HANDLED.contains(&c.id))
                .collect();
            if !rest.is_empty() {
                let mut row = div().flex().flex_row().items_center().gap(px(btn_gap));
                let mut w = 0.0f32;
                for (n, cmd) in rest.into_iter().enumerate() {
                    let (el, bw) = mk_btn(cmd, cx);
                    row = row.child(el);
                    w += bw + if n > 0 { btn_gap } else { 0.0 };
                }
                extra.push(ui::ribbonw::Group {
                    el: row.child(ui::ribbonw::group_gap(&chrome, us)).into_any_element(),
                    width: w + line_w,
                });
            }
            // The buttons of this program that Euro-Office does not have go to the more panel
            // first. When they do not fit, the more button takes room of its own, so the groups of
            // Euro-Office (and their captions) are fitted to the row without it
            let all_w: f32 = groups.iter().chain(extra.iter()).map(|g| g.width).sum();
            if all_w > avail + 0.5 && !extra.is_empty() {
                groups = ui::ribbonw::build_fitting(avail - us * (ui::ribbonw::MORE_W + ui::ribbonw::TRAIL_W), || {
                    let mut g = run(main_toks, cx);
                    g.splice(0..0, clip_group(cx));
                    g
                });
            }
            let n_main = groups.len();
            let low: Vec<usize> = (n_main..n_main + extra.len()).collect();
            groups.extend(extra);
            cmds = cmds.child(ui::ribbonw::card_with_low("ribbon", groups, &low, avail, self.more_open, &chrome, us, cx,
                |this: &mut Calc, open, _cx| this.more_open = open));
        } else {
            // The other tabs (the context tabs and the user's Python buttons): one group
            // of buttons, in the shared card. The macro buttons stand last, whatever order the
            // merged table has them in (Euro-Office's View tab ends with them)
            let avail = self.ribbon_room_w() - us * 32.0 + us * ui::ribbonw::TRAIL_W;
            let groups = ui::ribbonw::build_fitting(avail, || {
            let is_macro = |c: &&ribbon::Cmd| matches!(c.id, "macros" | "macros-record" | "macros-pause");
            let all: Vec<&ribbon::Cmd> = items.iter().copied().collect();
            let mut items: Vec<&ribbon::Cmd> = all.iter().copied().filter(|c| !is_macro(c)).collect();
            for id in ["macros", "macros-record", "macros-pause"] {
                items.extend(all.iter().copied().filter(|c| c.id == id));
            }
            let btn_gap = us * ui::ribbonw::BTN_GAP;
            let line_w = us * (1.0 + 2.0 * ui::ribbonw::GROUP_PAD);
            let mut groups: Vec<ui::ribbonw::Group> = Vec::new();
            let mut row = div().flex().flex_row().items_center().gap(px(btn_gap));
            let (mut rw, mut n) = (0.0f32, 0usize);
            let mut i = 0;
            while i < items.len() {
                let cmd = items[i];
                // Euro-Office's View tab: a separator, Macros (large), and Record macro
                // over Pause recording as two small buttons with captions
                if cmd.id == "macros" && n > 0 {
                    row = row.child(ui::ribbonw::group_gap(&chrome, us));
                    rw += line_w;
                }
                if cmd.id == "macros-record" {
                    let mut col = div().flex().flex_col().gap(px(us * ui::ribbonw::ROW_GAP));
                    let (el, mut w) = mk_btn_cap(cmd, true, cx);
                    col = col.child(el);
                    if let Some(p) = items.get(i + 1).filter(|c| c.id == "macros-pause") {
                        let (el, pw) = mk_btn_cap(p, true, cx);
                        col = col.child(el);
                        w = w.max(pw);
                        i += 1;
                    }
                    row = row.child(col);
                    rw += w + if n > 0 { btn_gap } else { 0.0 };
                    n += 1;
                    i += 1;
                    continue;
                }
                let (el, w) = mk_btn(cmd, cx);
                row = row.child(el);
                rw += w + if n > 0 { btn_gap } else { 0.0 };
                n += 1;
                i += 1;
            }
            groups.push(ui::ribbonw::Group { el: row.into_any_element(), width: rw + line_w });
            groups.splice(0..0, clip_group(cx));
            groups
            });
            cmds = cmds.child(ui::ribbonw::card("ribbon", groups, avail, self.more_open, &chrome, us, cx,
                |this: &mut Calc, open, _cx| this.more_open = open));
        }
        let bar = if self.tab == 0 || (!self.show_toolbar && !self.tb_peek) {
            // The File page has no ribbon buttons (Euro-Office); a collapsed ribbon shows the tabs only
            div().flex().flex_col().children((!part).then_some(top)).child(tabs)
        } else if !self.show_toolbar {
            // Collapsed ribbon opened by a tab: drawn over the sheet, as Euro-Office does
            div().flex().flex_col().children((!part).then_some(top)).child(tabs)
                .child(div().relative().w_full().h(px(0.0)).child(gpui::deferred(
                    div().absolute().top_0().left_0().w_full().occlude()
                        .child(ui::theme::ribbon_card(cmds, &chrome, us))).with_priority(2)))
        } else {
            div().flex().flex_col().children((!part).then_some(top)).child(tabs)
                .child(ui::theme::ribbon_card(cmds, &chrome, us))
        };
        (bar, part_ribbon)
    }
}

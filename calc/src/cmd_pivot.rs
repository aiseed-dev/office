//! Commands of pivot tables, slicers, sparklines and the Table Design tab
use crate::*;

impl Calc {
    /// `pivot-insert`
    pub(crate) fn cmd_pivot_insert(&mut self) {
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

    /// `insslicer`
    pub(crate) fn cmd_insslicer(&mut self) {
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

    /// `td-torange`
    pub(crate) fn cmd_td_torange(&mut self) {
        self.commit();
        let p = self.cursor;
        self.checkpoint();
        let theme = self.book.theme.clone();
        let styles = self.book.cell_style_list();
        let style_of = |n: Option<&str>| styles.iter().find(|(s, _)| s == n.unwrap_or("")).map(|(_, f)| f);
        match typeset::tabledesign::to_range_keeping_look(&mut self.book.sheets[self.active], p, &theme, &style_of) {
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

    /// `td-resize`
    pub(crate) fn cmd_td_resize(&mut self) {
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

    /// `pivot-source`
    pub(crate) fn cmd_pivot_source(&mut self) {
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

    /// `pivot-refresh`
    pub(crate) fn cmd_pivot_refresh(&mut self, cx: &mut Context<Self>) {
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

    /// `pivot-refresh-all`
    pub(crate) fn cmd_pivot_refresh_all(&mut self, cx: &mut Context<Self>) {
        self.commit();
        let n = self.book.pivots.len();
        if n == 0 {
            self.status = ui::t!("workbook_no_pivots").into();
        } else {
            // One Undo brings all of them back
            self.checkpoint_book();
            self.pivot_one_step = true;
            for i in 0..n {
                let d = self.book.pivots[i].clone();
                self.spawn_pivot(d, Some(i), cx);
            }
            self.pivot_one_step = false;
            self.status = ui::tf!("refreshing_pivot_tables", n).into();
        }
    }

    /// `pivot-fields`
    pub(crate) fn cmd_pivot_fields(&mut self) {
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

    /// `pivot-showas`
    pub(crate) fn cmd_pivot_showas(&mut self) {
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

    /// `pivot-style`
    pub(crate) fn cmd_pivot_style(&mut self) {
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

    /// `pivot-select`
    pub(crate) fn cmd_pivot_select(&mut self) {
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

    /// `pivot-totals` / `pivot-subtotals` / `pivot-blank` / `pivot-layout`
    pub(crate) fn cmd_pivot_totals(&mut self, id: &str, cx: &mut Context<Self>) {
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
                    let mut d = self.book.pivots[i].clone();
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

    /// `td-header` / `td-band-row` / `td-band-col` / `td-first` and others
    pub(crate) fn cmd_td_header(&mut self, id: &str) {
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

    /// `td-total`
    pub(crate) fn cmd_td_total(&mut self) {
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

    /// `inssparkline`
    pub(crate) fn cmd_inssparkline(&mut self) {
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

    /// `pivot-chart`
    pub(crate) fn cmd_pivot_chart(&mut self, cx: &mut Context<Self>) {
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
}

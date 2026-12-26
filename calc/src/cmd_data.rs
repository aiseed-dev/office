//! Commands of the Data tab: filters, validation, tracing, what-if
use crate::*;

impl Calc {
    /// `setfilter`
    pub(crate) fn cmd_setfilter(&mut self) {
        // One Undo step brings the filter (and the rows it hid) back
        self.commit();
        self.store_filter();
        // The filter of the sheet that holds the cursor goes; on a table the button
        // switches the table's own filter buttons off
        let at = self.cursor;
        let own = self.focus_filter_at(at)
            && self.auto_filter.as_ref().is_some_and(|f| !self.book.sheets[self.active].tables.iter().any(|t| t.filter && t.a == f.range.0));
        if own {
            self.checkpoint();
            self.drop_focused_filter();
            self.status = ui::t!("filter_range_removed").into();
        } else if let Some(i) = self.auto_filter.as_ref().and_then(|f| self.book.sheets[self.active].tables.iter().position(|t| t.filter && t.a == f.range.0)).filter(|_| self.auto_filter.is_some() && self.cursor_in_focused_filter()) {
            // On a table the button switches the table's own filter buttons off
            self.checkpoint();
            self.book.sheets[self.active].tables[i].filter = false;
            self.apply_table_filter(i);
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
            // A sheet has one AutoFilter of its own: a new one takes the place of the old
            let old = self.book.sheets[self.active].filter.as_ref().map(|f| f.a);
            if let Some(o) = old {
                let tables = self.book.sheets[self.active].tables.clone();
                let is_own = |f: &AutoFilter| f.range.0 == o && !tables.iter().any(|t| t.filter && t.a == o);
                if self.auto_filter.as_ref().is_some_and(is_own) {
                    self.drop_focused_filter();
                }
                self.more_filters.retain(|f| !is_own(f));
            }
            let f = AutoFilter { range: (a, b), hide: Default::default(), conds: Default::default() };
            self.add_filter(f);
            self.focus_filter_at(a);
            self.status = ui::tf!(
                "filter_range_set_use",
                a.a1(), b.a1()
            )
            .into();
        }
        self.sync_filter_hidden();
    }

    /// `clear-filter`
    pub(crate) fn cmd_clear_filter(&mut self) {
        // **掛かっていないのに「解きました」と言わない**
        // (2026-08-21 の B-5)。灰色にするからには、押したときの
        // 返事も本当のことを言います
        let at = self.cursor;
        self.focus_filter_at(at);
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

    /// `trace-prec`
    pub(crate) fn cmd_trace_prec(&mut self) {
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

    /// `trace-dep`
    pub(crate) fn cmd_trace_dep(&mut self) {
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

    /// `remove-arrows`
    pub(crate) fn cmd_remove_arrows(&mut self) {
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

    /// `inscheckbox`
    pub(crate) fn cmd_inscheckbox(&mut self) {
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

    /// `subtotal`
    pub(crate) fn cmd_subtotal(&mut self) {
        self.commit();
        // One cell: the block of filled cells around it (as for Sort and Filter)
        let (a, b) = self.sel_rect();
        let (a, b) = if a == b { self.sheet().current_region(a, b) } else { (a, b) };
        if b.row <= a.row {
            self.status = ui::t!("data_rows_needed_below").into();
        } else {
            self.close_menus();
            self.open_subtotal(a, b);
        }
    }

    /// `hide-details` / `show-details`
    pub(crate) fn cmd_hide_details(&mut self, id: &str) {
        self.commit();
        let hide = id == "hide-details";
        let (a, b) = self.sel_rect();
        let (rows_ext, cols_ext) = self.sheet().extent();
        let whole_rows =
            self.anchor.is_some() && a.row == 0 && b.row + 1 >= rows_ext.max(1);
        let on_cols = whole_rows && !(a.col == 0 && b.col + 1 >= cols_ext.max(1));
        // The groups whose summary row (column) is in the selection, else the deepest
        // group the selection touches; the same change as the button of the group
        let (rows, lo, hi) = if on_cols { (false, a.col, b.col) } else { (true, a.row, b.row) };
        let n = self.group_details(rows, lo, hi, hide);
        if n == 0 {
            let any = if rows { !self.sheet().row_outline.is_empty() } else { !self.sheet().col_outline.is_empty() };
            self.status = if !any {
                if rows { ui::t!("no_grouped_rows_selection") } else { ui::t!("no_grouped_columns_selection") }
            } else if hide {
                ui::t!("collapsed")
            } else {
                ui::t!("expanded")
            }
            .into();
        } else {
            self.status = if hide { ui::t!("collapsed") } else { ui::t!("expanded") }.into();
        }
    }

    /// `goal-seek`
    pub(crate) fn cmd_goal_seek(&mut self) {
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

    /// `data-external-links`
    pub(crate) fn cmd_data_external_links(&mut self, cx: &mut Context<Self>) {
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
                        crate::recalc_opened(&mut other);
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

    /// `flash-fill`
    pub(crate) fn cmd_flash_fill(&mut self, cx: &mut Context<Self>) {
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

    /// `csv-kind`
    pub(crate) fn cmd_csv_kind(&mut self) {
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

    /// `dv-mark`
    pub(crate) fn cmd_dv_mark(&mut self, cx: &mut Context<Self>) {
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
                    // (A number is judged by its value, not by how it is shown)
                    let text = sh.get(p).map(|x| match &x.value {
                        Value::Number(n) => n.to_string(),
                        v => v.display(),
                    }).unwrap_or_default();
                    // 空欄は規則の `allow_blank` に従う(打つときと同じ)
                    if text.is_empty() {
                        if !v.allow_blank {
                            found.push((si, p));
                        }
                        continue;
                    }
                    if !v.for_cell(p).passes_in(&self.book, si, &text) {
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

    /// `scenario`
    pub(crate) fn cmd_scenario(&mut self) {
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
}

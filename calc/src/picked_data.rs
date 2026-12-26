//! What a choice from a list does: data, formulas, sheets and the file
//!
//! A method that answers `false` keeps the kind and the note of the list: the choice opened
//! another list, or it did nothing.
use crate::*;

impl Calc {
    /// `name-scope`
    pub(crate) fn picked_name_scope(&mut self, v: &str) -> bool {
        let Some((name, range)) = self.name_new.take() else { return false };
        let scoped = v == "sheet_only";
        let s = &mut self.book.sheets[self.active];
        s.names.retain(|d| d.name != name);
        s.names.push(book::DefinedName {
            name: name.clone(),
            range: range.clone(),
            scoped,
        });
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.status = if scoped {
            ui::tf!("name_usable_sheet_only", name, range).into()
        } else {
            ui::tf!("name_usable_any_sheet", name, range).into()
        };
        true
    }

    /// `fn-complete`
    pub(crate) fn picked_fn_complete(&mut self, v: &str) {
        let t = self.input.text().to_string();
        let cur = self.input.cursor().min(t.len());
        let tok_len: usize = t[..cur]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
            .map(|c| c.len_utf8())
            .sum();
        let start = cur - tok_len;
        let mut t2 = t.clone();
        t2.replace_range(start..cur, &format!("{v}("));
        self.input = Editor::new(&t2);
        self.input.move_to(start + v.len() + 1, false);
        self.edit_armed = true;
        self.formula_assist();
    }

    /// `prot-allow`
    pub(crate) fn picked_prot_allow(&mut self, v: &str) -> bool {
        let name = v.trim_start_matches(['☑', '☐']).trim().to_string();
        self.commit();
        if self.password_holds_protection() {
            self.close_pick();
            return false;
        }
        self.dirty = true;
        self.sheet_mut().protect_allow.toggle(&name);
        let a = self.sheet().protect_allow.clone();
        // 印は見出しだけに付ける(鍵は名前そのまま — sheet 側の照合に渡る)
        let items: Vec<(String, String)> = a
            .items()
            .iter()
            .map(|(n, on)| {
                let l = crate::util::protect_allow_label(n);
                (n.to_string(), format!("{} {}", if *on { "☑" } else { "☐" }, l))
            })
            .collect();
        let at = self.pick.as_ref().map(|(_, at)| *at).unwrap_or_else(|| self.pop_anchor());
        self.pick_kind = "prot-allow";
        self.pick = Some((items, at));
        let on = a.items().iter().find(|(n, _)| *n == name).map(|(_, o)| *o);
        let label = crate::util::protect_allow_label(&name);
        self.status = match on {
            Some(true) => ui::tf!("allowed", label).into(),
            _ => ui::tf!("forbade", label).into(),
        };
        false // pick_kind を "value" に戻さない(続けて入切する)
    }

    /// `paste-name`
    pub(crate) fn picked_paste_name(&mut self, v: &str) {
        // 鍵は `name:名前` か `table:名前` — 名前は鍵から取り出す
        let name = v
            .strip_prefix("name:")
            .or_else(|| v.strip_prefix("table:"))
            .unwrap_or(v)
            .to_string();
        if self.input.text().is_empty() {
            self.input = Editor::new("=");
        }
        self.input.insert(&name);
        self.edit_armed = true;
        self.status = ui::tf!("put_formula", name).into();
    }

    /// `recover-every`
    pub(crate) fn picked_recover_every(&mut self, v: &str) {
        // **鍵をそのまま文に差し込まない。** v は日本語の鍵なので、
        // 訳した文の中に日本語が残ってしまう(zh-tw の訳者が見つけた)
        let (secs, every) = match v {
            "every_minute" => (60, ui::t!("every_minute")),
            "every_5_minutes" => (300, ui::t!("every_5_minutes")),
            "every_10_minutes" => (600, ui::t!("every_10_minutes")),
            _ => (0, ""),
        };
        self.recover_secs = secs;
        self.status = if self.recover_secs == 0 {
            ui::t!("not_keeping_auto_recovery").into()
        } else {
            ui::tf!("backing_up_every_original", every).into()
        };
    }

    /// `slicer-col`
    pub(crate) fn picked_slicer_col(&mut self, v: &str) -> bool {
        let Some(col) = (0..256).find(|c| crate::col_name(*c) == v) else { return false };
        // 同じ列をもう一度選んだら**その板を閉じる**(☑ を外す)
        if let Some(i) = self.slicers.iter().position(|s| s.col == col) {
            self.slicers.remove(i);
            self.slicer_sel = self.slicer_sel.min(self.slicers.len().saturating_sub(1));
            self.slicer_cfg &= !self.slicers.is_empty();
            self.status = ui::tf!("closed_slicer_column", crate::col_name(col)).into();
            return false;
        }
        self.slicers.push(Slicer { col, ..Default::default() });
        self.slicer_sel = self.slicers.len() - 1;
        self.status = ui::tf!(
            "slicer_tap_value_column",
            crate::col_name(col)
        )
        .into();
        true
    }

    /// `unhide`
    pub(crate) fn picked_unhide(&mut self, v: &str) {
        if let Some((_, path)) = self.pick_paths.iter().find(|(n, _)| n == v).cloned() {
            if let Ok(i) = path.to_string_lossy().parse::<usize>() {
                if i < self.book.sheets.len() {
                    self.checkpoint_book();
                    self.book.sheets[i].hidden = false;
                    self.switch_sheet(i);
                    self.dirty = true;
                    self.status = ui::tf!("sheet_unhidden", v).into();
                }
            }
        }
        self.pick_paths.clear();
    }

    /// `calc-pick`
    pub(crate) fn picked_calc_pick(&mut self, v: &str, cx: &mut Context<Self>) {
        self.close_pick();
        match v {
            "book" => {
                // The same as F9
                crate::recalc_full(&mut self.book);
                self.status = ui::t!("recalculated_whole_workbook").into();
            }
            "sheet" => {
                // The same as Shift+F9
                // Worked out inside the book: another sheet that a formula reads stays visible
                self.book.sheets[self.active].forget_file_values();
                recalc_book(&mut self.book, self.active);
                self.status = ui::t!("recalculated_sheet_only").into();
            }
            _ => self.run_cmd("calc-mode-toggle", cx),
        }
    }

    /// `changes-pick`
    pub(crate) fn picked_changes_pick(&mut self, v: &str) -> bool {
        if v == "track-start" {
            self.track_changes();
            return false;
        }
        // 「日時 シート!A1 …」の形からシート名と番地を取る
        if let Some(tok) = v.split_whitespace().nth(2) {
            if let Some((sh, a1)) = tok.rsplit_once('!') {
                if let Some(i) = self.book.sheets.iter().position(|s| s.name == sh) {
                    self.active = i;
                }
                if let Some(p) = Pos::parse(a1) {
                    self.anchor = None;
                    self.cursor = p;
                    self.follow();
                    self.sync_input();
                    self.status = ui::tf!("jumped_2", tok).into();
                }
            }
        }
        true
    }

    /// `pivot-sort-pick`
    pub(crate) fn picked_pivot_sort_pick(&mut self, v: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.pivot_at(self.cursor).or_else(|| self.pivot_flt.as_ref().map(|(p, _, _)| *p)) {
            let so = match v {
                "labels_z" | "labels_z_2" | "largest_value_first" | "smallest_value_first" => {
                    v.to_string()
                }
                _ => String::new(), // そのまま
            };
            if let Some(mut d) = self.book.pivots.get(i).cloned() {
                d.sort = so;
                self.spawn_pivot(d, Some(i), cx);
            }
        }
    }

    /// `pivot-showas-pick`
    pub(crate) fn picked_pivot_showas_pick(&mut self, v: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.pivot_at(self.cursor) {
            let sa = match v {
                "total" | "running_total" | "difference" => v.to_string(),
                _ => String::new(), // そのまま
            };
            if let Some(mut d) = self.book.pivots.get(i).cloned() {
                d.show_as = sa.clone();
                // 累計と差は積み上げなので、小計・総計を落とす
                // (途中に総計が挟まると読み違えるため)
                if sa == "running_total" || sa == "difference" {
                    d.totals = false;
                    d.subtotals = false;
                }
                self.spawn_pivot(d, Some(i), cx);
            }
        }
    }

    /// `pivot-style-pick`
    pub(crate) fn picked_pivot_style_pick(&mut self, v: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.pivot_at(self.cursor) {
            let style = match v {
                "green" | "orange" | "grey" => v.to_string(),
                _ => String::new(), // 青(既定)
            };
            if let Some(mut d) = self.book.pivots.get(i).cloned() {
                d.style = style;
                self.spawn_pivot(d, Some(i), cx);
            }
        }
    }

    /// `pivot-filter-pick`
    pub(crate) fn picked_pivot_filter_pick(&mut self, v: &str, cx: &mut Context<Self>) -> bool {
        if v == "show_everything_again" {
            if let Some((pi, field, _)) = self.pivot_flt.take() {
                if let Some(mut d) = self.book.pivots.get(pi).cloned() {
                    d.hide.retain(|(f, _)| *f != field);
                    self.spawn_pivot(d, Some(pi), cx);
                }
            }
            return false;
        }
        if v == "filter_label" {
            // 含む/で始まる/で終わる 語 — 合う値以外を hide に落とす
            self.prompt = Some(("pivot-label", Editor::new("")));
            return false; // pivot_flt はパネルの確定まで持つ
        }
        if v == "filter_value" {
            let cur = self
                .pivot_flt
                .as_ref()
                .and_then(|(pi, _, _)| self.book.pivots.get(*pi))
                .and_then(|d| d.vfilter.as_ref())
                .map(|(op, th)| format!("{op} {th}"))
                .unwrap_or_default();
            self.prompt = Some(("pivot-vfilter", Editor::new(&cur)));
            return false;
        }
        if v == "sort" {
            let at = self.pop_anchor();
            let Some(pi) = self.pivot_flt.as_ref().map(|(p, _, _)| *p) else { return false };
            let cur = self.book.pivots.get(pi).map(|d| d.sort.clone()).unwrap_or_default();
            let items: Vec<(String, String)> = [
                // **「そのまま」を流用しない。** あちらは計算の種類の
                // 選択肢で、全言語で「計算しない」と訳されている —
                // 並べ替えの一覧に置くと意味が変わる(2026-08-13、
                // 訳す人が気づいた)
                ui::item!("not_sort"),
                ui::item!("labels_z"),
                ui::item!("labels_z_2"),
                ui::item!("largest_value_first"),
                ui::item!("smallest_value_first"),
            ]
            .iter()
            .map(|(k, l)| {
                let key = if *k == "not_sort" { "" } else { *k };
                (k.to_string(), if key == cur { format!("✓ {l}") } else { l.to_string() })
            })
            .collect();
            self.pick_note = Some(ui::t!("sort_value_means_leftmost").into());
            self.pick_kind = "pivot-sort-pick";
            self.pick = Some((items, at));
            return false;
        }
        if v == "group" {
            let at = self.pop_anchor();
            let field = self.pivot_flt.as_ref().map(|(_, f, _)| f.clone()).unwrap_or_default();
            self.pick_note =
                Some(ui::tf!("group_pick_unit", field).into());
            self.pick_kind = "pivot-group-pick";
            self.pick = Some((
                menu(&[
                    ui::item!("months"),
                    ui::item!("quarters"),
                    ui::item!("years"),
                    ui::item!("number_range"),
                    ui::item!("ungroup"),
                ]),
                at,
            ));
            return false;
        }
        if v == "apply_filter" {
            let Some((pi, field, hidden)) = self.pivot_flt.take() else { return false };
            if let Some(mut d) = self.book.pivots.get(pi).cloned() {
                d.hide.retain(|(f, _)| *f != field);
                if !hidden.is_empty() {
                    d.hide.push((field, hidden.into_iter().collect()));
                }
                self.spawn_pivot(d, Some(pi), cx);
            }
            return false;
        }
        if let Some((_, _, hidden)) = &mut self.pivot_flt {
            let v = v.to_string();
            if !hidden.remove(&v) {
                hidden.insert(v);
            }
        }
        self.pivot_filter_pick();
        false
    }

    /// `cond-manage-pick`
    pub(crate) fn picked_cond_manage_pick(&mut self, v: &str) -> bool {
        let Some(i) = v.split(')').next().and_then(|n| n.trim().parse::<usize>().ok())
        else { return false };
        let i = i - 1;
        if i >= self.book.sheets[self.active].cond.len() { return false }
        self.cond_pend = Some(i);
        let at = self.pop_anchor();
        self.pick_note = Some(ui::tf!("what_rule", i + 1).into());
        self.pick_kind = "cond-act-pick";
        self.pick = Some((
            menu(&[ui::item!("go_there"), ui::item!("delete_rule")]),
            at,
        ));
        false
    }

    /// `cond-act-pick`
    pub(crate) fn picked_cond_act_pick(&mut self, v: &str) -> bool {
        let Some(i) = self.cond_pend.take() else { return false };
        let Some(rule) = self.book.sheets[self.active].cond.get(i).cloned() else {
            return false;
        };
        if v == "go_there" {
            let (a, b) = rule.range;
            self.anchor = Some(b);
            self.cursor = a;
            self.sync_input();
            self.status = ui::tf!("jumped", a.a1(), b.a1()).into();
        } else {
            self.checkpoint();
            self.book.sheets[self.active].cond.remove(i);
            self.dirty = true;
            self.status = ui::tf!(
                "removed_rule",
                rule.range.0.a1(), rule.range.1.a1(), cond_kind_name(&rule.kind)
            )
            .into();
        }
        true
    }

    /// `csv-import-pick`
    pub(crate) fn picked_csv_import_pick(&mut self, v: &str, cx: &mut Context<Self>) -> bool {
        if v.starts_with("→ ") {
            // 取り込む(下ごしらえ済みの grid を流し込む)
            let Some(pend) = self.import_pend.take() else { return false };
            if pend.grid.is_empty() {
                self.status = ui::t!("no_rows_read_check").into();
                self.import_pend = Some(pend);
                self.import_pick();
                return false;
            }
            self.checkpoint();
            let n_rows = pend.grid.len();
            let n = crate::util::paste_typed_text(
                &mut self.book.sheets[self.active],
                pend.dest,
                &pend.grid,
                self.book.date1904,
            );
            recalc_book(&mut self.book, self.active);
            self.dirty = true;
            self.sync_input();
            self.status = ui::tf!(
                "imported_rows_fields_values",
                n_rows, n, pend.dest.a1()
            )
            .into();
            return false;
        }
        // PDF: 表を次のものへ回す
        let table_head = format!("{}: ", ui::t!("table_2"));
        if v.starts_with(&table_head) {
            if let Some(p) = &mut self.import_pend {
                if !p.pdf.is_empty() {
                    p.pdf_at = (p.pdf_at + 1) % p.pdf.len();
                    p.grid = p.pdf[p.pdf_at].2.clone();
                }
            }
            self.import_pick();
            return false;
        }
        let enc_head = format!("{}: ", ui::t!("encoding"));
        let delim_head = format!("{}: ", ui::t!("delimiter"));
        let dest_head = format!("{}: ", ui::t!("destination"));
        if v.starts_with(&enc_head) {
            if let Some(pend) = &mut self.import_pend {
                pend.enc = (pend.enc + 1) % crate::py::import_encs().len();
            }
            self.import_reparse(cx);
            return false;
        }
        if v.starts_with(&delim_head) {
            let mut ask_custom = false;
            if let Some(pend) = &mut self.import_pend {
                pend.delim = (pend.delim + 1) % crate::py::import_delims().len();
                // 実体は3つ目へ移った(1つ目=鍵, 2つ目=見出し)
                ask_custom =
                    crate::py::import_delims()[pend.delim].2 == "other_2";
            }
            if ask_custom {
                self.prompt = Some(("csv-delim", Editor::new("")));
            } else {
                self.import_reparse(cx);
            }
            return false;
        }
        if v.starts_with(&dest_head) {
            let cur = self
                .import_pend
                .as_ref()
                .map(|p| p.dest.a1())
                .unwrap_or_default();
            self.prompt = Some(("csv-dest", Editor::new(&cur)));
            return false;
        }
        // プレビューの行は何もしない(パネルは開いたまま)
        self.import_pick();
        false
    }

    /// `dedup-pick`
    pub(crate) fn picked_dedup_pick(&mut self, v: &str) -> bool {
        let header_label = ui::t!("first_row_header_keep").to_string();
        if v == format!("→ {}", ui::t!("delete")) {
            let Some((list, header)) = self.dedup_pend.take() else { return false };
            let cols: Vec<u32> =
                list.iter().filter(|(_, _, on)| *on).map(|(c, _, _)| *c).collect();
            if cols.is_empty() {
                self.status = ui::t!("pick_least_one_column").into();
                self.dedup_pend = Some((list, header));
                self.dedup_pick();
                return false;
            }
            self.checkpoint();
            let all = cols.len() == list.len();
            let n = self.book.sheets[self.active]
                .remove_duplicate_rows_in(header, if all { &[] } else { &cols });
            self.dirty = true;
            recalc_book(&mut self.book, self.active);
            self.sync_input();
            // 何件消したかを黙らない
            self.status = ui::tf!("duplicate_rows_removed", n).into();
        } else if let Some((list, header)) = &mut self.dedup_pend {
            if v == header_label {
                *header = !*header;
            } else if let Some(item) = list.iter_mut().find(|(_, n, _)| *n == v) {
                item.2 = !item.2;
            }
            self.dedup_pick();
            return false;
        }
        true
    }

    /// `pivot-group-pick`
    pub(crate) fn picked_pivot_group_pick(&mut self, v: &str, cx: &mut Context<Self>) -> bool {
        let Some((pi, field, _)) = self.pivot_flt.clone() else { return false };
        if v == "number_range" {
            self.prompt = Some(("pivot-group-width", Editor::new("")));
            return false;
        }
        let Some(mut d) = self.book.pivots.get(pi).cloned() else { return false };
        d.group_by.retain(|(f, _)| *f != field);
        if v != "ungroup" {
            d.group_by.push((field, v.to_string()));
        }
        self.pivot_flt = None;
        self.spawn_pivot(d, Some(pi), cx);
        true
    }

    /// `repair`
    pub(crate) fn picked_repair(&mut self, v: &str) -> bool {
        let Some((path, bytes)) = self.repair_pend.take() else { return false };
        // **矢印では分けられません**(2026-08-26)。鍵が記号に
        // なったので、拾う操作の鍵と名指しで比べます。控えの名前は
        // ファイル名なので、この鍵と重なりません
        if v != "salvage_what_can_read" {
            // 控えから開く。**元のファイルは触りません**
            let record = ops::history::list(Some(&path));
            if let Some((_, q)) = record.into_iter().find(|(n, _)| *n == v) {
                self.open_version(&q);
            }
            return false;
        }
        let s = sheet::xlsx::salvage(&bytes);
        if !s.any() {
            self.status =
                ui::t!("nothing_salvaged_no_part").into();
            return false;
        }
        match sheet::xlsx::read_damaged(std::io::Cursor::new(s.bytes)) {
            Ok((mut book, rep)) => {
                crate::recalc_opened(&mut book);
                // **読めなかった部品を一件ずつ並べます。**
                // 「修復しました」だけでは、どこに穴が空いたか分かりません
                let mut notes: Vec<gpui::SharedString> = s
                    .lost
                    .iter()
                    .map(|(n, why)| {
                        gpui::SharedString::from(
                            ui::tf!("not_read_3", n.clone(), why.clone())
                                .to_string(),
                        )
                    })
                    .collect();
                if notes.is_empty() {
                    notes.push(gpui::SharedString::from(
                        ui::t!("every_part_salvaged_only")
                            .to_string(),
                    ));
                }
                let status = ui::tf!(
                    "opened_salvaged_parts_not",
                    s.kept.len(),
                    s.lost.len()
                )
                .to_string();
                // Parts that are not in the zip, and parts that are cut off
                notes.extend(ui::damaged::part_lines(&rep.broken).into_iter().map(gpui::SharedString::from));
                let mut parts: Vec<String> = s.lost.iter().map(|(n, _)| n.clone()).chain(rep.broken).collect();
                if parts.is_empty() {
                    // Only the directory of the zip was broken
                    parts.push("zip".to_string());
                }
                self.adopt_salvaged(path, book, notes, status, parts);
            }
            Err(e) => {
                self.status =
                    ui::tf!("not_open_even_salvaged", e).into()
            }
        }
        true
    }

    /// `scenario`
    pub(crate) fn picked_scenario(&mut self, v: &str) -> bool {
        if v.starts_with("new_scenario_current_values") {
            let (a, b) = self.sel_rect();
            let n = (b.row - a.row + 1) as usize * (b.col - a.col + 1) as usize;
            if n > 64 {
                self.status = ui::t!(
                    "too_many_cells_selected"
                )
                .into();
                return false;
            }
            self.prompt = Some(("scenario-name", Editor::new("")));
            self.status =
                ui::tf!("type_name_scenario_press", n)
                    .into();
            return false;
        }
        if v.starts_with("delete_scenario") {
            let at = self.pop_anchor();
            let items: Vec<(String, String)> = self
                .sheet()
                .scenarios
                .iter()
                .map(|s| (s.name.clone(), s.name.clone()))
                .collect();
            self.pick_note = Some(ui::t!("choose_scenario_delete").into());
            self.pick_kind = "scenario-del";
            self.pick = Some((items, at));
            return false;
        }
        let name = v.to_string();
        let Some(sc) = self.sheet().scenarios.iter().find(|s| s.name == name).cloned()
        else {
            return false;
        };
        self.checkpoint();
        for (p, val) in &sc.cells {
            self.sheet_mut().set(*p, book::Cell::input(val));
        }
        crate::recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.status =
            ui::tf!("applied_scenario_cells_ctrl", name, sc.cells.len())
                .into();
        true
    }

    /// `slicer-refs`
    pub(crate) fn picked_slicer_refs(&mut self, v: &str, cx: &mut Context<Self>) -> bool {
        let name = v.to_string();
        let existed = self.book.pivots.iter().any(|d| d.name == name);
        if existed {
            if let Some(sl) = self.slicers.get_mut(self.slicer_sel) {
                if let Some(i) = sl.pivots.iter().position(|x| *x == name) {
                    sl.pivots.remove(i);
                } else {
                    sl.pivots.push(name);
                }
            }
            // 繋いだ(外した)その場で、いまの絞りを合わせる
            self.slicer_push_to_pivots(self.slicer_sel, cx);
        }
        self.slicer_refs_pick();
        false
    }

    /// `pivot-suggest`
    pub(crate) fn picked_pivot_suggest(&mut self, v: &str, cx: &mut Context<Self>) -> bool {
        if v.starts_with("choose_fields_myself_rows") {
            self.status =
                ui::t!("click_headers_lay_out").into();
            self.pivot_pick("pivot-rows-pick");
            return false;
        }
        let Some(i) = v.strip_prefix('#').and_then(|x| x.parse::<usize>().ok()) else {
            return false;
        };
        let Some(sg) = self.pivot_suggests.get(i).cloned() else { return false };
        let Some(mut pend) = self.pivot_pend.take() else { return false };
        pend.rows_sel = sg.rows_sel;
        pend.cols_sel = sg.cols_sel;
        let value = sg.value;
        self.insert_pivot(pend, value, sg.agg, cx);
        true
    }

    /// `pivot-rows-pick`
    pub(crate) fn picked_pivot_rows_pick(&mut self, v: &str) -> bool {
        if v == "next_choose_columns" {
            let ok = self
                .pivot_pend
                .as_ref()
                .map(|p| !p.rows_sel.is_empty())
                .unwrap_or(false);
            if !ok {
                self.status =
                    ui::t!("pick_least_one_header").into();
            } else {
                self.status = ui::t!("headers_spread_columns_optional").into();
                self.pivot_pick("pivot-cols-pick");
                return false;
            }
        } else if let Some(p) = &mut self.pivot_pend {
            let h = v.to_string();
            if let Some(i) = p.rows_sel.iter().position(|x| *x == h) {
                p.rows_sel.remove(i);
            } else if p.headers.contains(&h) {
                p.rows_sel.push(h);
            }
        }
        self.pivot_pick("pivot-rows-pick");
        false
    }

    /// `pivot-cols-pick`
    pub(crate) fn picked_pivot_cols_pick(&mut self, v: &str) -> bool {
        if v == "done_columns_optional" {
            self.status = ui::t!("click_header_use_values").into();
            self.pivot_pick("pivot-val-pick");
            return false;
        }
        if let Some(p) = &mut self.pivot_pend {
            let h = v.to_string();
            if let Some(i) = p.cols_sel.iter().position(|x| *x == h) {
                p.cols_sel.remove(i);
            } else if p.headers.contains(&h) {
                p.cols_sel.push(h);
            }
        }
        self.pivot_pick("pivot-cols-pick");
        false
    }

    /// `pivot-val-pick`
    pub(crate) fn picked_pivot_val_pick(&mut self, v: &str) -> bool {
        let known = self
            .pivot_pend
            .as_ref()
            .map(|p| p.headers.contains(&v.to_string()))
            .unwrap_or(false);
        if known {
            if let Some(p) = &mut self.pivot_pend {
                p.val_sel = v.to_string();
            }
            self.status = ui::tf!("how_should_aggregated", v).into();
            self.pivot_pick("pivot-agg-pick");
            return false;
        }
        true
    }

    /// `sort-expand`
    pub(crate) fn picked_sort_expand(&mut self, v: &str) {
        let asc = self.sort_pend.take().unwrap_or(true);
        if v.starts_with("expand_selection_neighbouring_columns") {
            self.sort_expanded(asc);
        } else if v.starts_with("sort_selection_only_fall") {
            let (a, b) = self.sel_rect();
            self.sort_range_now(a, b, asc);
        } else {
            self.status = ui::t!("sort_cancelled").into();
        }
    }

    /// `sheet-move-copy`
    pub(crate) fn picked_sheet_move_copy(&mut self, v: &str) {
        // The sheet the tab menu was opened on is the one to move or copy.
        if let Some(t) = self.sheet_menu_at {
            match v {
                "duplicate" | "move_left" | "move_right" => {
                    self.sheet_menu_at = Some(t);
                    self.sheet_menu_action(v);
                }
                _ => self.sheet_menu_at = None,
            }
        }
    }

    /// `history` / `plugin`
    pub(crate) fn picked_history(&mut self, v: &str, cx: &mut Context<Self>) {
        let plugin = self.pick_kind == "plugin";
        let hit = self.pick_paths.iter().find(|(n, _)| n == v).cloned();
        if let Some((_, path)) = hit {
            if plugin {
                match std::fs::read_to_string(&path) {
                    Ok(code) => self.run_python(code, cx),
                    Err(e) => self.status = ui::tf!("cant_read", e).into(),
                }
            } else {
                self.open_version(&path);
            }
        }
        self.pick_paths.clear();
    }
}

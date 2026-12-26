//! Commands of the page setup, printing and the view of a sheet
use crate::*;

impl Calc {
    /// `pageorient`
    pub(crate) fn cmd_pageorient(&mut self) {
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

    /// `pagesize`
    pub(crate) fn cmd_pagesize(&mut self) {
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

    /// `zoom-menu`
    pub(crate) fn cmd_zoom_menu(&mut self) {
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

    /// `margins-menu` / `orient-menu` / `size-menu` / `area-menu`
    pub(crate) fn cmd_margins_menu(&mut self, id: &str) {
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

    /// `printarea`
    pub(crate) fn cmd_printarea(&mut self) {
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

    /// `sheet-view`
    pub(crate) fn cmd_sheet_view(&mut self) {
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

    /// `rtl-sheet`
    pub(crate) fn cmd_rtl_sheet(&mut self) {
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

    /// `scale`
    pub(crate) fn cmd_scale(&mut self) {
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

    /// `pagebreak`
    pub(crate) fn cmd_pagebreak(&mut self) {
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

    /// `printarea-add`
    pub(crate) fn cmd_printarea_add(&mut self) {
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

    /// `view-normal` / `view-pagebreak`
    pub(crate) fn cmd_view_normal(&mut self, id: &str) {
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

    /// `show-breaks`
    pub(crate) fn cmd_show_breaks(&mut self) {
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

    /// `fit-pages`
    pub(crate) fn cmd_fit_pages(&mut self) {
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

    /// `printtitles`
    pub(crate) fn cmd_printtitles(&mut self) {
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

    /// `print-gridlines`
    pub(crate) fn cmd_print_gridlines(&mut self) {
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

    /// `print-headings`
    pub(crate) fn cmd_print_headings(&mut self) {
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

    /// `split`
    pub(crate) fn cmd_split(&mut self) {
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

    /// `freeze`
    pub(crate) fn cmd_freeze(&mut self) {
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
}

//! What a choice from a list does: the look of cells, shapes and the page
//!
//! A method that answers `false` keeps the kind and the note of the list: the choice opened
//! another list, or it did nothing.
use crate::*;

impl Calc {
    /// `size`
    pub(crate) fn picked_size(&mut self, v: &str) {
        if let Ok(pt) = v.parse::<f32>() {
            // 自由入力(打った数)は 4〜409pt・0.5 刻みに黙って丸める。
            // **丸めは画面の入力だけ** — 模型と Python の口には掛けない
            // (round_size を通すのはここ=画面から入る道の1箇所)
            let pt = ui::combo::parse_size_text(&pt.to_string()).unwrap_or(pt);
            self.fmt(move |f| f.size_c = Some((pt * 100.0) as u32));
            self.status =
                ui::tf!("font_size_set_pt", ui::combo::size_label(pt)).into();
        }
    }

    /// `shape-cat`
    pub(crate) fn picked_shape_cat(&mut self, v: &str) -> bool {
        let items = shape_gallery(v);
        if items.is_empty() {
            return false;
        }
        let at = self
            .pick
            .as_ref()
            .map(|(_, at)| *at)
            .unwrap_or_else(|| self.pop_anchor());
        self.pick_kind = "shape";
        self.pick_note = Some(SharedString::from(shape_cat_label(v).to_string()));
        self.pick = Some((menu(&items), at));
        false // pick_kind を戻さない(2段目へ)
    }

    /// `shape`
    pub(crate) fn picked_shape(&mut self, v: &str) {
        // **鍵をそのまま文に差し込まない。** v は日本語の鍵なので、
        // 訳した文の中に日本語が残ってしまう(一覧は ui::item! で組んである)
        let (kind, name) = shape_kind(v);
        // 自由な形は**点を持って生まれる**(点が無いと何も描けない)。
        // 三角に置いて、そこからポイント編集で好きな形にする
        let pts = if kind == "path" {
            vec![
                book::PathPoint::at(0.05, 0.9),
                book::PathPoint::at(0.5, 0.1),
                book::PathPoint::at(0.95, 0.9),
            ]
        } else {
            Vec::new()
        };
        // Euro-Office: the gallery keeps the shape and the pointer draws it on the sheet
        self.shape_pending = Some((kind, pts, name));
        self.status = ui::t!("shape_draw_hint").into();
    }

    /// `scheme`
    pub(crate) fn picked_scheme(&mut self, v: &str) {
        if let Some((_, cols)) = book::theme::SCHEMES.iter().find(|(n, _)| *n == v) {
            self.checkpoint_book();
            // The theme belongs to the book: the step holds it too
            let old = crate::UndoStep::Theme(self.active, self.book.theme.clone());
            if let Some(step) = self.undo_stack.last_mut() {
                step.push(old);
            }
            self.book.theme = cols.iter().map(|c| c.to_string()).collect();
            // Every colour that was chosen from the theme is worked out again (the cells,
            // the formats of whole columns and rows, the styles of the book and the sheet
            // tabs), so that they follow the theme
            let theme = self.book.theme.clone();
            let mut n = 0usize;
            for sh in &mut self.book.sheets {
                for cell in sh.cells.values_mut() {
                    n += book::theme::follow(&mut cell.fmt, &theme);
                }
                for f in sh.col_fmt.values_mut().chain(sh.row_fmt.values_mut()) {
                    n += book::theme::follow(f, &theme);
                }
                for r in &mut sh.cond {
                    n += book::theme::follow_look(&mut r.look, &theme);
                }
                if let Some(old) = sh.tab_color.clone() {
                    let th = sh.theme_colors.get(&old).and_then(|t| t.strip_prefix("theme:")).and_then(|t| t.split_once(':')).map(|(i, tint)| (i.parse::<u8>().ok(), tint.parse::<f32>().unwrap_or(0.0)));
                    if let Some((Some(i), tint)) = th {
                        let new = format!("FF{}", book::theme::resolve(&theme, i, tint));
                        if new != old {
                            if let Some(v) = sh.theme_colors.remove(&old) {
                                sh.theme_colors.insert(new.clone(), v);
                            }
                            sh.tab_color = Some(new);
                            n += 1;
                        }
                    }
                }
            }
            for (_, _, f) in &mut self.book.named_styles {
                n += book::theme::follow(f, &theme);
            }
            for (_, f) in &mut self.book.named_styles_new {
                n += book::theme::follow(f, &theme);
            }
            self.dirty = true;
            let label = crate::util::color_scheme_label(v);
            self.status = ui::tf!("colour_scheme_applied_colours", label, n)
            .into();
        }
    }

    /// `pagebreak`
    pub(crate) fn picked_pagebreak(&mut self, v: &str) -> bool {
        self.commit();
        self.checkpoint();
        let (r, c) = (self.cursor.row, self.cursor.col);
        let cn = col_name(c);
        let sh = self.sheet_mut();
        if v == "pagebreak:all" {
            let n = sh.row_breaks.len() + sh.col_breaks.len();
            sh.row_breaks.clear();
            sh.col_breaks.clear();
            self.status = ui::tf!("removed_all_page_breaks", n).into();
        } else if v == "pagebreak:col" {
            if let Some(i) = sh.col_breaks.iter().position(|b| *b == c) {
                sh.col_breaks.remove(i);
                self.status = ui::tf!("removed_page_break_column", cn).into();
            } else if c == 0 {
                self.undo_stack.pop();
                self.status = ui::t!("nothing_break_before_column").into();
                return false;
            } else {
                sh.col_breaks.push(c);
                self.status = ui::tf!("new_sheet_paper_column", cn).into();
            }
        } else if let Some(i) = sh.row_breaks.iter().position(|b| *b == r) {
            sh.row_breaks.remove(i);
            self.status = ui::tf!("removed_page_break_row", r + 1).into();
        } else if r == 0 {
            self.undo_stack.pop();
            self.status = ui::t!("no_page_break_before").into();
            return false;
        } else {
            sh.row_breaks.push(r);
            self.status = ui::tf!("new_sheet_paper_row", r + 1).into();
        }
        self.dirty = true;
        true
    }

    /// `fit-pages`
    pub(crate) fn picked_fit_pages(&mut self, v: &str) {
        self.commit();
        self.checkpoint();
        let sh = self.sheet_mut();
        // **鍵をそのまま文に差し込まない。** 見出しを一緒に持って回る
        let (w, h, label) = match v {
            "fit_all_columns_one" => {
                (Some(1), None, ui::t!("fit_all_columns_one"))
            }
            "fit_all_rows_one" => {
                (None, Some(1), ui::t!("fit_all_rows_one"))
            }
            "fit_sheet_one_page" => (Some(1), Some(1), ui::t!("fit_sheet_one_page")),
            "2_pages_wide_1" => {
                (Some(2), Some(1), ui::t!("2_pages_wide_1"))
            }
            _ => (None, None, ""),
        };
        sh.fit_to_w = w;
        sh.fit_to_h = h;
        self.dirty = true;
        self.status = if w.is_none() && h.is_none() {
            ui::t!("no_longer_fitting_paper").into()
        } else {
            ui::tf!("set_applies_pdf_saving", label).into()
        };
    }

    /// `arrows-pick`
    pub(crate) fn picked_arrows_pick(&mut self, v: &str) {
        self.close_pick();
        let removed = match v {
            "prec" => self.trace_prec,
            "dep" => !self.trace_prec,
            _ => true,
        };
        if removed {
            self.trace.clear();
            self.status = ui::t!("trace_cleared").into();
        } else {
            self.status = ui::t!("no_trace_arrows_showing").into();
        }
    }

    /// `lay-margins` / `lay-orient` / `lay-size` / `lay-area`
    pub(crate) fn picked_lay_margins(&mut self, v: &str, cx: &mut Context<Self>) {
        let kind = self.pick_kind;
        self.close_pick();
        if v == "custom" && kind == "lay-margins" {
            self.open_margins_dlg();
        } else if v == "custom" {
            // Euro-Office's spreadsheet editor has no page size window: Page Setup has it
            self.open_page_setup();
        } else if kind == "lay-area" {
            match v {
                "set" if self.anchor.is_some() => self.run_cmd("printarea", cx),
                "set" => self.status = ui::t!("select_print_area_shift").into(),
                "add" => self.run_cmd("printarea-add", cx),
                _ => {
                    self.checkpoint();
                    self.sheet_mut().print_areas.clear();
                    self.dirty = true;
                    self.status = ui::t!("print_area_cleared_everything").into();
                }
            }
        } else if let Some((k, n)) = v.split_once(':').and_then(|(k, n)| Some((k, n.parse::<u32>().ok()?))) {
            self.checkpoint();
            let sh = self.sheet_mut();
            match k {
                "m" => {
                    if let Some(m) = Self::MARGIN_SETS.get(n as usize) {
                        sh.margins_mm = Some(*m);
                    }
                }
                "o" => sh.landscape = n == 1,
                _ => sh.paper_size = (n != 9).then_some(n),
            }
            self.dirty = true;
        }
    }

    /// `freeze`
    pub(crate) fn picked_freeze(&mut self, v: &str) {
        if v != "shadow_frozen_edge" {
            self.checkpoint();
        }
        match v {
            "unfreeze" => {
                self.frozen = None;
                self.status = ui::t!("panes_unfrozen").into();
            }
            "freeze_top_row" => {
                self.split = None;
                self.frozen = Some(Pos::new(1, 0));
                self.status = ui::t!("top_row_frozen").into();
            }
            "freeze_first_column" => {
                self.split = None;
                self.frozen = Some(Pos::new(0, 1));
                self.status = ui::t!("first_column_frozen").into();
            }
            "shadow_frozen_edge" => {
                self.freeze_shadow = !self.freeze_shadow;
                self.status = if self.freeze_shadow {
                    ui::t!("frozen_panes_get_shadow").into()
                } else {
                    ui::t!("frozen_pane_shadow_removed").into()
                };
            }
            _ => {
                // いまの位置で固定(その上と左が留まる)
                if self.cursor.row == 0 && self.cursor.col == 0 {
                    self.status = ui::t!("put_cursor_where_panes").into();
                } else {
                    // 固定と分割は同時に立てません(帯が二重になります)
                    self.split = None;
                    self.frozen = Some(self.cursor);
                    self.status = ui::tf!("frozen_row_column", self.cursor.row, self.cursor.col).into();
                }
            }
        }
        self.mirror_frozen();
        if v != "shadow_frozen_edge" {
            self.dirty = true;
        }
    }

    /// `hf-pick`
    pub(crate) fn picked_hf_pick(&mut self, v: &str) -> bool {
        if v == "clear_all" {
            self.checkpoint();
            self.sheet_mut().header = None;
            self.sheet_mut().footer = None;
            self.dirty = true;
            self.status = ui::t!("header_footer_removed").into();
        } else {
            let name = v.split(':').next().unwrap_or(v).trim();
            let (footer, slot) = match name {
                "header_left" => (false, 0u8),
                "header_centre" => (false, 1),
                "header_right" => (false, 2),
                "footer_left" => (true, 0),
                "footer_centre" => (true, 1),
                _ => (true, 2),
            };
            let raw = if footer {
                self.sheet().footer.clone()
            } else {
                self.sheet().header.clone()
            };
            let (l, c, r) = book::hf_split(raw.as_deref().unwrap_or(""));
            let cur = match slot { 0 => l, 1 => c, _ => r };
            self.hf_pend = Some((footer, slot));
            self.prompt = Some(("hf-edit", Editor::new(&cur)));
            return false; // パネルの確定まで
        }
        true
    }

    /// `shape-fill-type`
    pub(crate) fn picked_shape_fill_type(&mut self, v: &str) {
        let keep = self.shape_sel.and_then(|i| self.sheet().shapes_new.get(i)).and_then(|sp| sp.fill.clone());
        if v == "none" {
            self.shape_edit(|sp| { sp.fill = None; sp.fill_grad = None; });
            self.status = ui::t!("fill_removed").into();
        } else {
            let c = keep.unwrap_or_else(|| "4472C4".to_string());
            self.shape_edit(move |sp| sp.fill = Some(c));
            self.status = ui::tf!("fill_set", "").into();
        }
    }

    /// `shape-fill-color` / `shape-line-color`
    pub(crate) fn picked_shape_fill_color(&mut self, v: &str) {
        let fill = self.pick_kind == "shape-fill-color";
        if v.starts_with("other") {
            let cur = self.shape_sel.and_then(|i| self.sheet().shapes_new.get(i)).and_then(|sp| {
                if fill { sp.fill.clone() } else { sp.line.clone() }
            }).unwrap_or_default();
            self.prompt = Some((if fill { "shape-fill-rgb" } else { "shape-line-rgb" }, Editor::new(&cur)));
        } else {
            let c = v.strip_prefix('#').map(|h| h.to_uppercase());
            // The first row: no fill for the fill, "automatic" (black) for the line
            let c = c.or_else(|| (!fill).then(|| "000000".to_string()));
            let tag = c.clone().unwrap_or_default();
            self.shape_edit(move |sp| {
                if fill { sp.fill = c; sp.fill_grad = None; } else { sp.line = c; }
            });
            if !tag.is_empty() { self.add_recent_color(&tag); }
            self.status = if fill {
                if tag.is_empty() { ui::t!("fill_removed").into() } else { ui::tf!("fill_set", format!("#{tag}")).into() }
            } else {
                ui::tf!("made_line", format!("#{tag}")).into()
            };
        }
    }

    /// `shape-line-size`
    pub(crate) fn picked_shape_line_size(&mut self, v: &str) {
        if v == "none" {
            self.shape_edit(|sp| sp.line = None);
            self.status = ui::t!("removed_line").into();
        } else if let Ok(w) = v.parse::<f32>() {
            self.shape_edit(move |sp| {
                sp.line_w = w;
                if sp.line.is_none() { sp.line = Some("000000".into()); }
            });
            self.status = ui::tf!("line_width_pt", format!("{w}")).into();
        }
    }

    /// `cell-ins-pick` / `cell-del-pick`
    pub(crate) fn picked_cell_ins_pick(&mut self, v: &str, cx: &mut Context<Self>) -> bool {
        let ins = self.pick_kind == "cell-ins-pick";
        let id = match (v, ins) {
            ("shift_cells_right", _) => "inscell-right",
            ("shift_cells_down", _) => "inscell-down",
            ("shift_cells_left", _) => "delcell-left",
            ("shift_cells_up", _) => "delcell-up",
            ("entire_row", true) => "insrows",
            ("entire_row", false) => "delrows",
            ("entire_column", true) => "inscols",
            ("entire_column", false) => "delcols",
            _ => return false,
        };
        self.run_cmd(id, cx);
        true
    }

    /// `merge-pick`
    pub(crate) fn picked_merge_pick(&mut self, v: &str) -> bool {
        let kind = match v {
            "merge_across_row_row" => "横方向",
            "merge_cells_leave_alignment" => "結合だけ",
            "unmerge" => "解除",
            _ => "centre",
        };
        self.merge_selection(kind);
        if self.pick.is_some() {
            return false; // 値の確認へ(pick_kind を戻さない)
        }
        true
    }

    /// `currency`
    pub(crate) fn picked_currency(&mut self, v: &str) -> bool {
        // More formats: the Number Format dialog, as in Euro-Office
        if v == "currency_more" {
            self.open_numfmt();
            return false;
        }
        let Some((_, label, sym, dec)) =
            currencies().iter().find(|(k, _, _, _)| *k == v).cloned()
        else {
            return false;
        };
        let pattern = book::datetime_names::names(ui::language()).currency_pattern;
        let code = currency_code(sym, dec, pattern);
        let c = code.clone();
        self.fmt(move |f| f.number_format = Some(c.clone()));
        self.status =
            ui::tf!("currency_set_code", label, code).into();
        true
    }

    /// `datefmt`
    pub(crate) fn picked_datefmt(&mut self, v: &str) -> bool {
        let Some((_, label, code)) =
            date_formats().into_iter().find(|(k, _, _)| *k == v)
        else {
            return false;
        };
        let c = code.clone();
        self.fmt(move |f| f.number_format = Some(c.clone()));
        self.status = ui::tf!("date_style_set_code", label, code).into();
        true
    }

    /// `numfmt-pick`
    pub(crate) fn picked_numfmt_pick(&mut self, v: &str) -> bool {
        if v.starts_with("other") {
            // More formats: the Number Format dialog
            self.open_numfmt();
            return false;
        }
        if let Some((_, label, code)) = Calc::eo_numfmts().into_iter().find(|(k, _, _)| *k == v) {
            let c = code.clone();
            self.fmt(move |f| f.number_format = c.clone());
            // The label, not the key (the code is the format code itself, untranslated)
            self.status = match &code {
                Some(c) => ui::tf!("number_format_set_code", label, c).into(),
                None => ui::t!("number_format_reset_general").into(),
            };
        }
        true
    }

    /// `changecase`
    pub(crate) fn picked_changecase(&mut self, v: &str) -> bool {
        let large = self.is_large();
        let (a, b) = if large {
            match self.large_sel() {
                Ok(r) => r,
                Err(why) => {
                    self.status = why.into();
                    return false;
                }
            }
        } else {
            self.sel_rect()
        };
        // A large table takes the new texts together or not at all
        let mut put: Vec<(Pos, Cell)> = Vec::new();
        if !large {
            self.checkpoint();
        }
        let mut n = 0usize;
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                let p = Pos::new(r, c);
                let Some(cell) = self.shown_cell(p).map(|x| x.into_owned()) else { continue };
                if cell.formula.is_some() {
                    continue; // 式の結果は触らない(次の計算で戻ってしまう)
                }
                let book::Value::Text(t) = &cell.value else { continue };
                let new_t = change_case(t, v);
                if new_t != *t {
                    let mut cell = cell;
                    cell.value = book::Value::Text(new_t);
                    if large {
                        put.push((p, cell));
                    } else {
                        self.sheet_mut().set(p, cell);
                    }
                    n += 1;
                }
            }
        }
        if large && n > 0 {
            if let Err(why) = self.large_apply(put) {
                self.status = why.into();
                return false;
            }
        }
        if n == 0 {
            if !large {
                self.undo_stack.pop();
            }
            self.status = ui::t!("nothing_selection_changes_case").into();
        } else {
            self.dirty = true;
            self.sync_input();
            self.status = ui::tf!("changed_case_cells", n).into();
        }
        true
    }

    /// `orient-pick`
    pub(crate) fn picked_orient_pick(&mut self, v: &str) -> bool {
        // **鍵をそのまま文に差し込まない。** 見出しを一緒に持って回る
        let (deg, label): (Option<i32>, &'static str) = match v {
            "no_rotation" => (Some(0), ui::t!("no_rotation")),
            "rotate_up_45" => (Some(45), ui::t!("rotate_up_45")),
            "rotate_down_45" => (Some(135), ui::t!("rotate_down_45")),
            "rotate_up_90" => (Some(90), ui::t!("rotate_up_90")),
            "rotate_down_90" => (Some(180), ui::t!("rotate_down_90")),
            "vertical_stack_one_character" => (Some(255), ui::t!("vertical_stack_one_character")),
            "cell_align_format" => {
                // Euro-Office opens its Format Cells dialog on the alignment tab; the
                // cell settings panel on the right has the angle and the text control
                self.right_open = true;
                self.right_face = 0;
                return false;
            }
            _ => (None, ""),
        };
        match deg {
            Some(0) => {
                self.fmt(|f| f.rotation = None);
                self.status = ui::t!("text_orientation_reset").into();
            }
            Some(d) => {
                self.fmt(move |f| f.rotation = Some(d));
                self.status = if d == 255 {
                    ui::t!("text_stacked_vertically").into()
                } else {
                    ui::tf!("text_set", label).into()
                };
            }
            None => {
                // その他 = 任意の角度(-90〜90)
                self.prompt = Some(("text-angle", Editor::new("")));
                return false; // パネルの確定まで
            }
        }
        true
    }

    /// `font-color`
    pub(crate) fn picked_font_color(&mut self, v: &str) -> bool {
        if v.starts_with("other") {
            let cur = self.last_font_color.clone().or_else(|| self.sheet().get(self.cursor).and_then(|x| x.fmt.color.clone()));
            self.open_color_dlg("font-color-rgb", cur);
            return false; // パネルの確定まで
        }
        // A colour of the palette
        if let Some(hx) = v.strip_prefix('#') {
            // A colour of the theme is kept as the theme colour (number and tint)
            let th = ui::palette::take_theme();
            let hx = th.map_or_else(|| hx.to_string(), |(i, t)| book::theme::resolve(&self.book.theme, i, t as f32 / 1000.0));
            let c = Some(hx.clone());
            self.last_font_color = c.clone();
            self.fmt(move |f| {
                f.color = c.clone();
                f.color_theme = th;
            });
            self.status = ui::tf!("font_colour_set", format!("#{hx}")).into();
            return false;
        }
        if let Some((_, label, hx)) = font_colors().iter().find(|(k, _, _)| *k == v) {
            let c = hx.map(|h| h.to_string());
            self.last_font_color = c.clone();
            self.fmt(move |f| f.color = c.clone());
            // 鍵ではなく見出し(訳した文に日本語を混ぜない)
            self.status = if hx.is_some() {
                ui::tf!("font_colour_set", label).into()
            } else {
                ui::t!("font_colour_reset_automatic").into()
            };
        }
        true
    }

    /// `fill-color`
    pub(crate) fn picked_fill_color(&mut self, v: &str) -> bool {
        if v.starts_with("other") {
            let cur = self.last_fill_color.clone().or_else(|| self.sheet().get(self.cursor).and_then(|x| x.fmt.fill.clone()));
            self.open_color_dlg("fill-color-rgb", cur);
            return false; // パネルの確定まで
        }
        // A colour of the palette: a solid fill (a pattern or a gradient goes away)
        if let Some(hx) = v.strip_prefix('#') {
            let th = ui::palette::take_theme();
            let hx = th.map_or_else(|| hx.to_string(), |(i, t)| book::theme::resolve(&self.book.theme, i, t as f32 / 1000.0));
            let c = Some(hx.clone());
            self.last_fill_color = c.clone();
            self.fmt(move |f| {
                f.fill = c.clone();
                f.fill_theme = th;
                f.fill_pattern = None;
                f.fill_bg = None;
                f.fill_grad = None;
            });
            self.status = ui::tf!("fill_set", format!("#{hx}")).into();
            return false;
        }
        // 2段目へ(柄・グラデーション)。1段目と同じ場所に重ねる
        if v == "apply_pattern" || v == "gradient" {
            let at = self
                .pick
                .as_ref()
                .map(|(_, at)| *at)
                .unwrap_or_else(|| self.pop_anchor());
            let grad = v.starts_with("gradient_2");
            self.pick_kind = if grad { "fill-grad" } else { "fill-pattern" };
            self.pick_note = Some(
                if grad { ui::t!("gradient_2") } else { ui::t!("pattern") }.into(),
            );
            self.pick = Some((menu(&if grad { grad_dirs() } else { fill_patterns() }), at));
            return false;
        }
        if v == "pattern_background_colour" {
            // **柄が無いときは効かない。そう言う** — 押して何も
            // 起きないと、鍵が効かないのか柄が無いのか分からない
            let has = self
                .sheet()
                .get(self.cursor)
                .map(|c| c.fmt.fill_pattern.is_some())
                .unwrap_or(false);
            if !has {
                self.status =
                    ui::t!("cell_no_pattern_pick").into();
                return false;
            }
            let cur = self.sheet().get(self.cursor).and_then(|x| x.fmt.fill_bg.clone());
            self.open_color_dlg("fill-bg-rgb", cur);
            return false;
        }
        if let Some((_, label, hx)) = fill_colors().iter().find(|(k, _, _)| *k == v) {
            let c = hx.map(|h| h.to_string());
            self.last_fill_color = c.clone();
            // **色を選ぶ = べた塗り。** 柄と虹は外す — 単色を選んだのに
            // 前の網目が残っていたら、選んだ物と見える物が食い違う
            self.fmt(move |f| {
                f.fill = c.clone();
                f.fill_pattern = None;
                f.fill_bg = None;
                f.fill_grad = None;
            });
            // 鍵ではなく見出し(訳した文に日本語を混ぜない)
            self.status = if hx.is_some() {
                ui::tf!("fill_set", label).into()
            } else {
                ui::t!("fill_removed").into()
            };
        }
        true
    }

    /// `fill-pattern`
    pub(crate) fn picked_fill_pattern(&mut self, v: &str) -> bool {
        let Some(p) = pattern_kind(v) else { return false };
        let now = self.sheet().get(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
        // 色が無いまま柄だけ掛けると、白地に白の柄=何も見えない
        let fg = now.fill.clone().unwrap_or_else(|| "808080".into());
        let bg = now.fill_bg.clone().unwrap_or_else(|| "FFFFFF".into());
        self.fmt(move |f| {
            f.fill = Some(fg.clone());
            f.fill_pattern = Some(p.to_string());
            f.fill_bg = Some(bg.clone());
            f.fill_grad = None; // 柄と虹は排他(xlsx も塗りの要素は一つ)
        });
        let label = fill_patterns().iter().find(|(k, _)| *k == v).map(|(_, l)| *l).unwrap_or("");
        self.status =
            ui::tf!("pattern_set_foreground_current", label).into();
        true
    }

    /// `fill-grad`
    pub(crate) fn picked_fill_grad(&mut self, v: &str) -> bool {
        let Some((deg, path)) = grad_dir_of(v) else { return false };
        let now = self.sheet().get(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
        // いまの塗りの色から白へ。色が無ければ薄い青から白へ
        let from = now.fill.clone().unwrap_or_else(|| "DEEAF6".into());
        self.fmt(move |f| {
            f.fill_grad = Some(book::Gradient { center: None, alphas: Vec::new(),
                degree_c: deg,
                stops: vec![(0, from.clone()), (1000, "FFFFFF".into())],
                path: path.then(|| "path".to_string()),
            });
            f.fill_pattern = None;
            f.fill_bg = None;
        });
        let label = grad_dirs().iter().find(|(k, _)| *k == v).map(|(_, l)| *l).unwrap_or("");
        self.status =
            ui::tf!("gradient_set_current_fill", label).into();
        true
    }

    /// `tab-color`
    pub(crate) fn picked_tab_color(&mut self, v: &str) -> bool {
        if v.starts_with("other") {
            let cur = self.book.sheets.get(self.sheet_menu_at.unwrap_or(self.active))
                .and_then(|s| s.tab_color.clone())
                .map(|h| h.trim_start_matches("FF").to_string());
            self.open_color_dlg("tab-color-rgb", cur);
            return false; // the sheet stays chosen until the colour is typed
        }
        self.set_tab_color(v);
        true
    }
}

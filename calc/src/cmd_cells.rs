//! Commands that fill, clear, merge and format cells, and insert objects
use crate::*;

impl Calc {
    /// `copystyle`
    pub(crate) fn cmd_copystyle(&mut self) {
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

    /// `incfont` / `decfont`
    pub(crate) fn cmd_incfont(&mut self, id: &str) {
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

    /// `cell-ins` / `cell-del`
    pub(crate) fn cmd_cell_ins(&mut self, id: &str) {
        self.commit();
        let at = self.pop_anchor();
        let ins = id == "cell-ins";
        let shift = if ins {
            [ui::item!("shift_cells_right"), ui::item!("shift_cells_down")]
        } else {
            [ui::item!("shift_cells_left"), ui::item!("shift_cells_up")]
        };
        // The entries that Euro-Office greys out for this selection are left out
        let all = [
            (shift[0], self.shift_allowed(true)),
            (shift[1], self.shift_allowed(false)),
            (ui::item!("entire_row"), self.lines_allowed(true)),
            (ui::item!("entire_column"), self.lines_allowed(false)),
        ];
        let items: Vec<(&str, &str)> = all.iter().filter(|(_, ok)| *ok).map(|(i, _)| *i).collect();
        if items.is_empty() {
            return;
        }
        self.pick_kind = if ins { "cell-ins-pick" } else { "cell-del-pick" };
        self.pick = Some((menu(&items), at));
    }

    /// `clear`
    pub(crate) fn cmd_clear(&mut self) {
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

    /// `fill-num` / `fill-down`
    pub(crate) fn cmd_fill_num(&mut self, id: &str) {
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

    /// `fill-up` / `fill-left`
    pub(crate) fn cmd_fill_up(&mut self, id: &str) {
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

    /// `fill-right`
    pub(crate) fn cmd_fill_right(&mut self) {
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

    /// `merge`
    pub(crate) fn cmd_merge(&mut self) {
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

    /// `names-menu`
    pub(crate) fn cmd_names_menu(&mut self) {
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

    /// `img-movefrwd` / `img-movebkwd`
    pub(crate) fn cmd_img_movefrwd(&mut self, id: &str) {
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

    /// `img-align` / `shapes-merge`
    pub(crate) fn cmd_img_align(&mut self, id: &str) {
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

    /// `format`
    pub(crate) fn cmd_format(&mut self) {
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

    /// `cell-format`
    pub(crate) fn cmd_cell_format(&mut self) {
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

    /// `fontname`
    pub(crate) fn cmd_fontname(&mut self) {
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

    /// `fontsize`
    pub(crate) fn cmd_fontsize(&mut self) {
        let at = self.pop_anchor();
        let cur = ui::combo::size_label(self.cur_size_pt());
        // Euro-Office's list (Toolbar.js cmbFontSize): 8 to 96
        const EO_SIZES: [f32; 17] = [
            8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0, 72.0, 96.0,
        ];
        let vals: Vec<(String, String)> = plain(EO_SIZES.into_iter().map(ui::combo::size_label));
        self.open_combo("size", vals, at, &cur);
    }

    /// `align-just`
    pub(crate) fn cmd_align_just(&mut self) {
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

    /// `text-orient`
    pub(crate) fn cmd_text_orient(&mut self) {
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

    /// `ref-style`
    pub(crate) fn cmd_ref_style(&mut self) {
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

    /// `insert-function`
    pub(crate) fn cmd_insert_function(&mut self) {
        self.fn_dlg = Some(FnDlg {
            search: Editor::new(""),
            group: FN_RECENT,
            sel: 0,
            open: false,
        });
        self.status =
            ui::t!("insert_function_type_filter").into();
    }

    /// `colorschemas`
    pub(crate) fn cmd_colorschemas(&mut self) {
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

    /// `show-headings`
    pub(crate) fn cmd_show_headings(&mut self) {
        self.checkpoint();
        self.show_headers = !self.show_headers;
        self.store_sheet_view();
        self.status = if self.show_headers {
            ui::t!("headings_shown").into()
        } else {
            ui::t!("headings_hidden_column_width").into()
        };
    }

    /// `show-zeros`
    pub(crate) fn cmd_show_zeros(&mut self) {
        self.checkpoint();
        self.show_zeros = !self.show_zeros;
        self.store_sheet_view();
        self.status = if self.show_zeros {
            ui::t!("zeros_shown").into()
        } else {
            ui::t!("zeros_hidden_display_only").into()
        };
    }

    /// `autofit-col` / `autofit-row`
    pub(crate) fn cmd_autofit_col(&mut self, id: &str) {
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

    /// `inschart`
    pub(crate) fn cmd_inschart(&mut self, cx: &mut Context<Self>) {
        self.commit();
        if self.anchor.is_none() {
            self.status =
                ui::t!("select_range_chart_first").into();
        } else {
            let (a, b) = self.sel_rect();
            self.insert_chart(a, b, cx);
        }
    }

    /// `format-menu` / `paste-menu` / `sum-menu` / `fill-menu` and others
    pub(crate) fn cmd_format_menu(&mut self, id: &str) {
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

    /// `fillparag`
    pub(crate) fn cmd_fillparag(&mut self) {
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

    /// `fillparag-now`
    pub(crate) fn cmd_fillparag_now(&mut self) {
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

    /// `currency`
    pub(crate) fn cmd_currency(&mut self) {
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

    /// `datefmt`
    pub(crate) fn cmd_datefmt(&mut self) {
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

    /// `fn-math` / `fn-text` / `fn-logical` / `fn-recent` and others
    pub(crate) fn cmd_fn_math(&mut self, f: &str) {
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
}

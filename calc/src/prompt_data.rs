//! What the text of an input box does: data, formulas, sheets and the file
use crate::*;

impl Calc {
    /// `csv-delim`
    pub(crate) fn prompt_csv_delim(&mut self, kind: &'static str, text: String, cx: &mut Context<Self>) {
        let t = text.trim();
        let Some(c0) = t.chars().next() else {
            self.status = ui::t!("type_one_delimiter_character").into();
            self.prompt = Some((kind, Editor::new("")));
            return;
        };
        if let Some(pend) = &mut self.import_pend {
            pend.custom = c0.to_string();
        }
        self.import_reparse(cx);
    }

    /// `csv-dest`
    pub(crate) fn prompt_csv_dest(&mut self, kind: &'static str, text: String) {
        let Some(p2) = Pos::parse(text.trim()) else {
            self.status = ui::t!("not_valid_cell_use").into();
            self.prompt = Some((kind, Editor::new(text.trim())));
            return;
        };
        if let Some(pend) = &mut self.import_pend {
            pend.dest = p2;
        }
        self.import_pick();
    }

    /// `calc-iter`
    pub(crate) fn prompt_calc_iter(&mut self, kind: &'static str, text: String) {
        let t = text.trim();
        if t.is_empty() {
            self.book.calc_iter = None;
            self.dirty = true;
            self.status = ui::t!("iterative_calculation_off_circular").into();
            return;
        }
        let mut it = t.split_whitespace();
        let n: Option<u32> = it.next().and_then(|v| v.parse().ok());
        let d: Option<f64> = match it.next() {
            Some(v) => v.parse().ok(),
            None => Some(0.001),
        };
        match (n, d) {
            (Some(n), Some(d)) if n >= 1 && d >= 0.0 => {
                self.book.calc_iter = Some((n, d));
                self.dirty = true;
                recalc_book(&mut self.book, self.active);
                self.sync_input();
                self.status = ui::tf!(
                    "iterative_calculation_max_passes",
                    n, d
                )
                .into();
            }
            _ => {
                self.status = ui::t!("use_form_100_0").into();
                self.prompt = Some((kind, Editor::new(t)));
            }
        }
    }

    /// `pivot-label`
    pub(crate) fn prompt_pivot_label(&mut self, text: String, cx: &mut Context<Self>) {
        let Some((pi, field, _)) = self.pivot_flt.take() else { return };
        let t = text.trim();
        if t.is_empty() {
            self.status = ui::t!("condition_empty_e_g").into();
            return;
        }
        let (op, word) = match t.split_once(char::is_whitespace) {
            Some((a, b)) if ["含む", "で始まる", "で終わる"].contains(&a) => {
                (a.to_string(), b.trim().to_string())
            }
            _ => ("含む".into(), t.to_string()),
        };
        let ok = |v: &str| match op.as_str() {
            "で始まる" => v.starts_with(&word),
            "で終わる" => v.ends_with(&word),
            _ => v.contains(&word),
        };
        let vals = self.pivot_field_values(pi, &field);
        let hidden: Vec<String> = vals.into_iter().filter(|v| !ok(v)).collect();
        if let Some(mut d) = self.book.pivots.get(pi).cloned() {
            d.hide.retain(|(f, _)| *f != field);
            if !hidden.is_empty() {
                d.hide.push((field, hidden));
            }
            self.spawn_pivot(d, Some(pi), cx);
        }
    }

    /// `pivot-vfilter`
    pub(crate) fn prompt_pivot_vfilter(&mut self, kind: &'static str, text: String, cx: &mut Context<Self>) {
        let Some((pi, _, _)) = self.pivot_flt.take() else { return };
        let t = text.trim();
        let Some(mut d) = self.book.pivots.get(pi).cloned() else { return };
        if t.is_empty() {
            d.vfilter = None;
        } else {
            let (op, num) = match t.split_once(char::is_whitespace) {
                Some((a, b)) if [">", ">=", "<", "<=", "="].contains(&a) => {
                    (a.to_string(), b.trim())
                }
                _ => {
                    self.status =
                        ui::t!("use_form_1000_operators").into();
                    self.prompt = Some((kind, Editor::new(t)));
                    self.pivot_flt = Some((pi, String::new(), Default::default()));
                    return;
                }
            };
            let Ok(th) = num.parse::<f64>() else {
                self.status = ui::t!("threshold_not_number").into();
                self.prompt = Some((kind, Editor::new(t)));
                self.pivot_flt = Some((pi, String::new(), Default::default()));
                return;
            };
            d.vfilter = Some((op, th));
        }
        self.spawn_pivot(d, Some(pi), cx);
    }

    /// `pivot-group-width`
    pub(crate) fn prompt_pivot_group_width(&mut self, kind: &'static str, text: String, cx: &mut Context<Self>) {
        let Some((pi, field, _)) = self.pivot_flt.take() else { return };
        let Ok(w) = text.trim().parse::<f64>() else {
            self.status = ui::t!("width_not_number_e").into();
            self.prompt = Some((kind, Editor::new(text.trim())));
            self.pivot_flt = Some((pi, field, Default::default()));
            return;
        };
        if w <= 0.0 {
            self.status = ui::t!("width_must_greater_than").into();
            self.prompt = Some((kind, Editor::new(text.trim())));
            self.pivot_flt = Some((pi, field, Default::default()));
            return;
        }
        let Some(mut d) = self.book.pivots.get(pi).cloned() else { return };
        d.group_by.retain(|(f, _)| *f != field);
        d.group_by.push((field, format!("幅:{w}")));
        self.spawn_pivot(d, Some(pi), cx);
    }

    /// `time-zone`
    pub(crate) fn prompt_time_zone(&mut self, text: String) {
        let t = text.trim();
        if t.is_empty() || book::tz::is_zone(t) {
            ui::settings::set("time_zone", t);
            let shown = if t.is_empty() {
                ui::tf!("this_computer_zone", book::tz::machine_zone()).to_string()
            } else {
                t.to_string()
            };
            self.status = ui::tf!("used_next_xlsx_open", shown).into();
        } else {
            self.status = ui::tf!("unknown_time_zone", t).into();
        }
    }

    /// `comment-reply`
    pub(crate) fn prompt_comment_reply(&mut self, text: String) {
        let t = text.trim().to_string();
        if t.is_empty() {
            self.status = ui::t!("reply_empty_nothing_added").into();
            return;
        }
        let p = self.cursor;
        if !self.book.sheets[self.active].comments.contains_key(&p) {
            self.status = ui::t!("cell_no_comment").into();
            return;
        }
        self.checkpoint();
        let Some(th) = self.book.sheets[self.active].comments.get_mut(&p) else { return };
        // 名乗りは共同編集の名前を使う。無ければ空のまま —
        // **「不明」のような名前を作らない**
        let who = ui::comment_author();
        th.entries.push(book::CommentEntry { who, when: crate::util::comment_when(), text: t });
        self.dirty = true;
        self.status =
            ui::tf!("replied_comment_kept_save", p.a1()).into();
    }

    /// `sort-by`
    pub(crate) fn prompt_sort_by(&mut self, text: String, ed: Editor) {
        if text.is_empty() {
            self.status = ui::t!("sort_cancelled").into();
            return;
        }
        self.commit();
        let (ta, tb, theader) = self.sort_target();
        let cols = tb.col + 1;
        let heads: Vec<String> = (0..cols)
            .map(|c| {
                self.sheet()
                    .get(Pos::new(ta.row, c))
                    .map(|x| x.value.display())
                    .unwrap_or_default()
            })
            .collect();
        let mut keys: Vec<(u32, bool)> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for raw in text.split([',', '、']) {
            let t = raw.trim();
            if t.is_empty() {
                continue;
            }
            let low = t.to_lowercase();
            // **打つのは利用者なので、鍵ではなく訳と比べます**
            // (2026-08-26)。日本語の画面では「区分 降順」と打ちます
            let (name, asc) = if let Some(n) = t.strip_suffix(ui::t!("descending")) {
                (n.trim(), false)
            } else if let Some(n) = t.strip_suffix(ui::t!("ascending")) {
                (n.trim(), true)
            } else if low.ends_with("desc") {
                (t[..t.len() - 4].trim_end(), false)
            } else if low.ends_with("asc") {
                (t[..t.len() - 3].trim_end(), true)
            } else {
                (t, true)
            };
            let col = heads
                .iter()
                .position(|h| h == name)
                .map(|i| i as u32)
                .or_else(|| {
                    // 列の字(A・B・AA…)でも指せる
                    if !name.is_empty()
                        && name.chars().all(|c| c.is_ascii_alphabetic())
                    {
                        Pos::parse(&format!("{}1", name.to_uppercase())).map(|p| p.col)
                    } else {
                        None
                    }
                });
            let Some(col) = col else {
                // 打ち直せるようにパネルを開いたまま返す
                self.prompt = Some(("sort-by", ed));
                self.status = ui::tf!(
                    "no_header_named_available",
                    name,
                    heads.iter().filter(|h| !h.is_empty()).cloned()
                        .collect::<Vec<_>>().join(" / ")
                )
                .into();
                return;
            };
            keys.push((col, asc));
            names.push(format!(
                "{} {}",
                if heads.get(col as usize).map(|h| !h.is_empty()).unwrap_or(false) {
                    heads[col as usize].clone()
                } else {
                    Pos::new(0, col).a1().trim_end_matches('1').to_string()
                },
                if asc { ui::t!("ascending") } else { ui::t!("descending") }
            ));
        }
        if keys.is_empty() {
            self.status = ui::t!("sort_cancelled").into();
            return;
        }
        if self.sort_blocked_by_merge(ta, tb) {
            return;
        }
        self.checkpoint();
        self.book.sheets[self.active].sort_region(ta, tb, &keys, theader, false, false, true);
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!(
            "sorted_header_row_kept",
            names.join(" → ")
        )
        .into();
    }

    /// `sheet-rename`
    pub(crate) fn prompt_sheet_rename(&mut self, text: String) {
        let Some(t) = self.sheet_menu_at.take() else { return };
        if t >= self.book.sheets.len() {
            return;
        }
        // タブのダブルクリックからも来るので、ここでも構造の保護を見る
        if self.structure_locked() {
            return;
        }
        let old = self.book.sheets[t].name.clone();
        if text.is_empty() || text == old {
            self.status = ui::t!("name_unchanged").into();
            return;
        }
        // xlsx のシート名の決まり: 31字まで・: \\ / ? * [ ] は使えない
        if !sheet_name_valid(&text) {
            self.status = ui::tf!("cannot_sheet_name_up", text)
            .into();
            return;
        }
        if sheet_name_taken(&self.book, &text, Some(t)) {
            self.status = ui::tf!("already_exists", text).into();
            return;
        }
        self.checkpoint_book(); // 名前と式の書き換えを1手で戻せる
        // 文字列の中(INDIRECT("古!A1") 等)は**書き換えない** —
        // Excel も追随させないし、文字列は data であって参照ではない。
        // ただし黙って壊さない: 残る数を数えて言う
        let stale = stale_in_strings(&self.book, &old);
        let n = rename_sheet_refs(&mut self.book, &old, &text);
        self.book.sheets[t].rename(&text);
        recalc_book(&mut self.book, t);
        self.dirty = true;
        let head = if n > 0 {
            ui::tf!("renamed_formula_references_updated", old, text, n)
                .to_string()
        } else {
            ui::tf!("renamed_2", old, text).to_string()
        };
        self.status = if stale > 0 {
            ui::tf!(
                "but_inside_strings_indirect",
                head, old, stale
            )
            .into()
        } else {
            head.into()
        };
    }

    /// `name`
    pub(crate) fn prompt_name(&mut self, text: String) {
        if text.is_empty() {
            self.status = ui::t!("no_name_given").into();
            return;
        }
        let ok = text.chars().all(|c| c.is_alphanumeric() || c == '_')
            && !text.chars().next().unwrap().is_ascii_digit()
            && Pos::parse(&text).is_none();
        if !ok {
            self.status = ui::tf!("cant_name_letters_digits", text)
            .into();
            return;
        }
        let (a, b) = self.sel_rect();
        let range = if self.anchor.is_some() {
            format!("{}:{}", a.a1(), b.a1())
        } else {
            a.a1()
        };
        // 適用範囲を訊く2段目へ(本家の「新しい名前」も範囲を選ばせる)
        self.name_new = Some((text.clone(), range.clone()));
        self.pick_kind = "name-scope";
        self.pick_note = Some(ui::tf!("scope_name", text, range).into());
        let at = self.pop_anchor();
        self.pick = Some((
            menu(&[
                ui::item!("whole_workbook_use_any"),
                ui::item!("sheet_only"),
            ]),
            at,
        ));
    }

    /// `pivot-src`
    pub(crate) fn prompt_pivot_src(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(i) = self.pivot_at(self.cursor) else {
            self.status = ui::t!("put_cursor_pivot").into();
            return;
        };
        // `Sheet1!A1:C20` か `A1:C20`(いまのシート)
        let (name, range_of) = match text.rsplit_once('!') {
            Some((s0, r)) => (s0.trim().to_string(), r.trim().to_string()),
            None => (self.sheet().name.clone(), text.trim().to_string()),
        };
        let Some((a0, b0)) = range_of.split_once(':') else {
            self.status = ui::t!("write_range_like_a1_c20").into();
            return;
        };
        let (Some(a0), Some(b0)) = (
            Pos::parse(&a0.replace('$', "").to_uppercase()),
            Pos::parse(&b0.replace('$', "").to_uppercase()),
        ) else {
            self.status = ui::tf!("cant_read_range", range_of).into();
            return;
        };
        let Some(si) = self.book.sheets.iter().position(|s| s.name == name) else {
            self.status = ui::tf!("there_no_sheet", name).into();
            return;
        };
        if b0.row <= a0.row {
            self.status = ui::t!("data_rows_needed_below").into();
            return;
        }
        // **いま使っている見出しが新しい範囲にあるか。** 無ければ
        // 作り直しても空になります — 黙って空にせず、先に言います
        let heading: Vec<String> = (a0.col..=b0.col)
            .map(|c| {
                self.book.sheets[si]
                    .get(Pos::new(a0.row, c))
                    .map(|x| x.value.display())
                    .unwrap_or_default()
            })
            .collect();
        let d = self.book.pivots[i].clone();
        let needed: Vec<&String> = d
            .rows_sel
            .iter()
            .chain(d.cols_sel.iter())
            .chain(std::iter::once(&d.value))
            .filter(|h| !h.is_empty())
            .collect();
        let missing: Vec<String> =
            needed.iter().filter(|h| !heading.contains(h)).map(|h| h.to_string()).collect();
        if !missing.is_empty() {
            self.status = ui::tf!(
                "new_range_no_such",
                missing.join("・")
            )
            .into();
            return;
        }
        // The table stays on its sheet; only what it reads changes
        let mut d = d;
        d.source = if name == d.sheet { String::new() } else { name.clone() };
        d.source_name = String::new();
        d.src = (a0, b0);
        self.status = ui::tf!(
            "source_table_repointed_rebuilding",
            name,
            a0.a1(),
            b0.a1()
        )
        .into();
        self.spawn_pivot(d, Some(i), cx);
    }

    /// `comment`
    pub(crate) fn prompt_comment(&mut self, text: String) {
        let p = self.cursor;
        // One step of Undo for the comment, its reply, its change and its removal
        if !text.is_empty() || self.book.sheets[self.active].comments.contains_key(&p) {
            self.checkpoint();
        }
        if text.is_empty() {
            if self.book.sheets[self.active].comments.remove(&p).is_some() {
                self.dirty = true;
                self.status = ui::tf!("comment_removed", p.a1()).into();
            }
        } else {
            // 頭の文だけ差し替える(返信と解決の印は残す)
            let sh = &mut self.book.sheets[self.active];
            match sh.comments.get_mut(&p) {
                Some(th) if !th.entries.is_empty() => th.entries[0].text = text,
                _ => {
                    // The author and the time shown on the typing card stay with it
                    let first = book::CommentEntry {
                        who: ui::comment_author(),
                        when: crate::util::comment_when(),
                        text,
                    };
                    sh.comments.insert(p, book::CommentThread { done: false, entries: vec![first] });
                }
            }
            self.dirty = true;
            self.status = ui::tf!("comment_added_kept_save", p.a1()).into();
        }
    }

    /// `cond-gt` / `cond-lt`
    pub(crate) fn prompt_cond_gt(&mut self, kind: &'static str, text: String) {
        let Ok(value) = text.parse::<f64>() else {
            self.status = ui::tf!("not_number", text).into();
            return;
        };
        self.checkpoint();
        let range = self.sel_rect();
        let gt = kind == "cond-gt";
        self.book.sheets[self.active].cond.insert(0, book::CondRule {
            range,
            kind: book::CondKind::Cmp(
                if gt { book::CondOp::Gt } else { book::CondOp::Lt },
                value,
            ),
            look: book::CondLook {
                fill: Some(if gt { "E2EFDA".into() } else { "FCE4D6".into() }),
                ..Default::default()
            },
        });
        self.dirty = true;
        // 比べ方は**先に1つの句に組んで**から差し込む。trf の {} は
        // 左から順に埋まるだけなので、「100 より大きい値」を数と語に
        // 割ると語順を変えられない言語(独・西・伊・葡・尼)が壊れる
        let what = if gt {
            ui::tf!("values_greater_than", value)
        } else {
            ui::tf!("values_less_than", value)
        };
        self.status = ui::tf!("coloring", range.0.a1(), range.1.a1(), what).into();
    }

    /// `cond-between`
    pub(crate) fn prompt_cond_between(&mut self, text: String) {
        let t = text.replace('~', "〜");
        let Some((a1, b1)) = t.split_once('〜') else {
            self.status = ui::t!("use_form_8_15").into();
            self.prompt = Some(("cond-between", Editor::new(&text)));
            return;
        };
        let (Ok(lo), Ok(hi)) = (a1.trim().parse::<f64>(), b1.trim().parse::<f64>())
        else {
            self.status = ui::t!("use_form_8_15").into();
            self.prompt = Some(("cond-between", Editor::new(&text)));
            return;
        };
        self.checkpoint();
        let range = self.sel_rect();
        self.book.sheets[self.active].cond.insert(0, book::CondRule {
            range,
            kind: book::CondKind::Between(lo.min(hi), lo.max(hi), false),
            look: book::CondLook {
                fill: Some("FFF2CC".into()),
                ..Default::default()
            },
        });
        self.dirty = true;
        self.status = ui::tf!("filling_values_between", range.0.a1(), range.1.a1(), lo.min(hi), lo.max(hi)).into();
    }

    /// `cond-text`
    pub(crate) fn prompt_cond_text(&mut self, text: String) {
        if text.is_empty() {
            self.status = ui::t!("enter_text_look").into();
            return;
        }
        self.checkpoint();
        let range = self.sel_rect();
        self.book.sheets[self.active].cond.insert(0, book::CondRule {
            range,
            kind: book::CondKind::Text(text.clone()),
            look: book::CondLook {
                fill: Some("FFF2CC".into()),
                ..Default::default()
            },
        });
        self.dirty = true;
        self.status = ui::tf!("filling_cells_containing", range.0.a1(), range.1.a1(), text).into();
    }

    /// `cond-top` / `cond-bottom`
    pub(crate) fn prompt_cond_top(&mut self, kind: &'static str, text: String) {
        let Ok(n) = text.trim().parse::<u32>() else {
            self.status = ui::t!("enter_count_ascii_digits").into();
            self.prompt = Some((kind, Editor::new(&text)));
            return;
        };
        let bottom = kind == "cond-bottom";
        self.checkpoint();
        let range = self.sel_rect();
        self.book.sheets[self.active].cond.insert(0, book::CondRule {
            range,
            kind: book::CondKind::Top(n.max(1), bottom),
            look: book::CondLook {
                fill: Some(if bottom { "FCE4D6".into() } else { "D9E1F2".into() }),
                ..Default::default()
            },
        });
        self.dirty = true;
        // ここも句ごと1つの引数にする。区切りは**日本語の型の中**に
        // 入れた(「上位 10 件」)— 訳の末尾に空白を仕込ませない
        let what = if bottom {
            ui::tf!("bottom_3", n.max(1))
        } else {
            ui::tf!("top_3", n.max(1))
        };
        self.status = ui::tf!("coloring", range.0.a1(), range.1.a1(), what).into();
    }

    /// `py`
    pub(crate) fn prompt_py(&mut self, text: String, cx: &mut Context<Self>) {
        let t = text.trim().to_string();
        if t.is_empty() {
            // **空 Enter = 置き場の一覧。** 前はここからファイル選択が
            // 出て、どこの .py でも走らせられた(2026-08-16 に閉じた —
            // 発注者「calc, writer から起動できるのは、置き場を固定する
            // のがいい」)。外から来た物は置き場に置いてから選ぶ
            self.open_macros(None, cx);
        } else if t == "@計算" || t == "@calc" {
            self.run_py_calc(cx);
        } else if t == "@" || t == "@list" {
            // The code is only in the binder's .py files (the book does not
            // carry it). **Two kinds** — funcs = called from a formula,
            // plugins = a macro a person runs; showing only one makes the
            // other look gone
            let old: Vec<&str> =
                self.book.scripts.iter().map(|(n, _)| n.as_str()).collect();
            let found = pyrun::entry::discover_here();
            let line = |g: &str| {
                found.group(g).map(|e| e.name.clone()).collect::<Vec<_>>().join(" / ")
            };
            let funcs = line(pyrun::entry::FUNCS);
            let plugs = [line(pyrun::entry::PLUGINS), line(pyrun::entry::RIBBON)]
                .into_iter()
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" / ");
            let mut msg = if funcs.is_empty() && plugs.is_empty() {
                match (crate::py::binder(), found.errors.first()) {
                    (_, Some(e)) => e.clone(),
                    (Some(b), None) => {
                        ui::tf!("no_py_files_yet", b.display().to_string()).to_string()
                    }
                    (None, None) => crate::py::no_binder_message(),
                }
            } else {
                let mut s = String::new();
                if !funcs.is_empty() {
                    s.push_str(&ui::tf!("functions_funcs", funcs));
                }
                if !plugs.is_empty() {
                    if !s.is_empty() {
                        s.push_str("  ");
                    }
                    s.push_str(&ui::tf!("macros_plugins", plugs));
                }
                s
            };
            if !old.is_empty() {
                msg.push_str(&ui::tf!(
                    "old_code_carried_book",
                    old.join(" ")
                ));
            }
            self.status = msg.into();
        } else if t.starts_with("@save") {
            // Decided 2026-08-09: data and programs are not in one file.
            // Functions are not carried in the book either; they live in
            // the binder
            self.status = ui::tf!(
                "books_not_carry_code",
                crate::py::binder().map(|b| b.display().to_string()).unwrap_or_default()
            )
            .into();
        } else if let Some(name) = t.strip_prefix("@del ") {
            // 古いブックに載っていたコードを、保存を待たずに外す
            let name = name.trim();
            let before = self.book.scripts.len();
            self.book.scripts.retain(|(n, _)| n != name);
            if self.book.scripts.len() < before {
                self.dirty = true;
                self.status = ui::tf!("removed_workbook", name).into();
            } else {
                self.status = ui::tf!("not_exist", name).into();
            }
        } else if let Some(name) = t.strip_prefix("@edit") {
            // `@edit name` opens the macros dialog on that macro
            self.open_macros(Some(name.trim()), cx);
        } else if let Some(name) = t.strip_prefix("@export ") {
            // 古いブックに載っていたコードの取り出し口(実行はしない。
            // 中身を見て、良ければ自分で plugins へ置く — それが取り込みの門)
            self.export_python_dialog(name.trim().to_string(), cx);
        } else if let Some(rest) = t.strip_prefix('@') {
            // 実行するのは**手元(plugins)の .py だけ**(発注者確定
            // 2026-08-08 → 2026-08-09 に関数まで拡張)。ブックに載って
            // 旅してきたコードは実行しない — ファイルは実行の起点になれない。
            // サンドボックスは従来どおり必須、網は既定で閉じ
            // 「@名前 net」とその場で打ったときだけ開く
            // サンドボックスを着せなくなったので網の区別は無くなった。
            // 黙って受けると「網ありで動いた」と誤解されるので、断って言う
            if let Some(n) = rest.trim().strip_suffix(" net") {
                self.status = ui::tf!(
                    "net_no_longer_needed",
                    n.trim()
                )
                .into();
                return;
            }
            let name = rest.trim();
            let found = pyrun::entry::discover_here();
            if found.get(pyrun::entry::PLUGINS, name).is_some()
                || found.get(pyrun::entry::RIBBON, name).is_some()
            {
                self.run_macro_named(None, name, cx);
            } else if self.book.scripts.iter().any(|(n, _)| n == name) {
                // Code carried in an old book is run neither as a function nor as a procedure
                self.status = ui::tf!(
                    "code_carried_book_not",
                    name,
                    name,
                    crate::py::binder().map(|b| b.display().to_string()).unwrap_or_default()
                )
                .into();
            } else {
                self.status = match crate::py::binder() {
                    Some(b) => {
                        ui::tf!("there_no_py_files", name, b.display().to_string()).into()
                    }
                    None => crate::py::no_binder_message().into(),
                };
            }
        } else {
            self.run_python(t, cx);
        }
    }

    /// `split-delim`
    pub(crate) fn prompt_split_delim(&mut self, text: String) {
        let delim = if text.is_empty() { ",".to_string() } else { text };
        // Cells to the right that hold data are replaced only after the question
        // (Euro-Office asks "The destination cell range can contain data")
        let (a, b) = self.sel_rect();
        let hit = (a.row..=b.row).any(|r| {
            let p = Pos::new(r, a.col);
            match self.sheet().get(p).map(|c| &c.value) {
                Some(book::Value::Text(t)) if t.contains(&delim) => {
                    (1..t.split(&delim).count() as u32).any(|k| {
                        self.sheet().get(Pos::new(r, a.col + k)).is_some_and(|c| c.formula.is_some() || c.value != book::Value::Empty)
                    })
                }
                _ => false,
            }
        });
        if hit {
            self.ask(ui::t!("confirm_move_cell_range"), crate::MsgYes::Split(delim));
            return;
        }
        self.split_text_do(&delim);
    }

    /// `goal-target`
    pub(crate) fn prompt_goal_target(&mut self, text: String) {
        // 「D6=765600」の形
        let Some((cell_s, val_s)) = text.split_once('=') else {
            self.status = ui::t!("use_form_cell_target").into();
            return;
        };
        let (Some(p), Ok(v)) = (Pos::parse(cell_s), val_s.trim().parse::<f64>()) else {
            self.status = ui::t!("cant_parse_e_g").into();
            return;
        };
        self.goal = Some((p, v));
        self.prompt = Some(("goal-var", Editor::new("")));
    }

    /// `dt-col`
    pub(crate) fn prompt_dt_col(&mut self, text: String) {
        let t = text.trim().to_string();
        if t.is_empty() {
            self.status = ui::t!("data_table_cancelled").into();
            return;
        }
        let Some(p) = Pos::parse(&t) else {
            self.status = ui::t!("cant_read_input_cell").into();
            self.prompt = Some(("dt-col", Editor::new(&t)));
            return;
        };
        self.dt_col = Some(p);
        self.prompt = Some(("dt-row", Editor::new("")));
    }

    /// `dt-row`
    pub(crate) fn prompt_dt_row(&mut self, text: String) {
        let Some(ci) = self.dt_col.take() else { return };
        let t = text.trim().to_string();
        if t.is_empty() {
            self.data_table(Some(ci), None);
            return;
        }
        match Pos::parse(&t) {
            Some(ri) => self.data_table(Some(ci), Some(ri)),
            None => {
                self.status = ui::t!("cant_read_row_input").into();
                self.dt_col = Some(ci);
                self.prompt = Some(("dt-row", Editor::new(&t)));
            }
        }
    }

    /// `pw-open`
    pub(crate) fn prompt_pw_open(&mut self, text: String) {
        let Some(p) = self.pw_pending.take() else { return };
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => {
                self.status = ui::tf!("cant_open", e).into();
                return;
            }
        };
        self.reading = Some(ops::Seen::of(&p, bytes.clone()));
        match ooxml::crypt::decrypt(&bytes, &text) {
            Ok(plain) => {
                // The copy of a recovery is opened as an unnamed workbook that
                // keeps the password, so that the next save is encrypted too
                let recover = self.pw_recover.take().filter(|(rp, _)| *rp == p);
                self.open_plain(p.clone(), plain);
                if self.path.as_deref() == Some(p.as_path()) {
                    if let Some((_, name)) = recover {
                        self.set_path(None);
                        self.dirty = true;
                        self.recovered_from = Some(p.clone());
                        self.encrypt_pw = Some(text);
                        self.status = ui::tf!("opened_backup_original_check", name).into();
                    } else {
                        self.encrypt_pw = Some(text);
                        self.status =
                            ui::tf!("saving_keeps_same_password", self.status).into();
                    }
                }
            }
            Err(e) => {
                // パネルは開いたまま。打ち直せる
                self.pw_pending = Some(p);
                self.pw_show = false;
                self.prompt = Some(("pw-open", Editor::new("")));
                self.status = e.into();
            }
        }
    }

    /// `pw-set`
    pub(crate) fn prompt_pw_set(&mut self, text: String) {
        if text.is_empty() {
            self.pw_first = None;
            self.encrypt_pw = None;
            self.status = ui::t!("encryption_off_next_save").into();
        } else {
            self.pw_first = Some(text);
            self.pw_show = false;
            self.prompt = Some(("pw-set2", Editor::new("")));
            self.status = ui::t!("lets_check_type_same").into();
        }
    }

    /// `pw-set2`
    pub(crate) fn prompt_pw_set2(&mut self, text: String) {
        let first_time = self.pw_first.take();
        if first_time.as_deref() == Some(text.as_str()) {
            self.encrypt_pw = first_time;
            self.dirty = true;
            self.status =
                ui::t!("next_save_encrypted_password").into();
        } else {
            // **前の設定は触りません。** 半端に掛かった状態を作らない
            self.status =
                ui::t!("two_passwords_differ_encryption").into();
        }
    }

    /// `scenario-name`
    pub(crate) fn prompt_scenario_name(&mut self, text: String) {
        let name = text.trim().to_string();
        if name.is_empty() {
            self.status = ui::t!("name_empty_nothing_made").into();
            return;
        }
        let (a, b) = self.sel_rect();
        let mut cells: Vec<(Pos, String)> = Vec::new();
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                let p = Pos::new(r, c);
                // **式のセルは入れません。** 式を字で書き戻すと、
                // 当てた瞬間に式が消えます(比べる先が壊れる)
                let cell = self.sheet().get(p);
                if cell.is_some_and(|x| x.formula.is_some()) {
                    continue;
                }
                let v = cell.map(|x| x.value.display()).unwrap_or_default();
                if !v.is_empty() {
                    cells.push((p, v));
                }
            }
        }
        if cells.is_empty() {
            self.status = ui::t!(
                "there_no_values_keep"
            )
            .into();
            return;
        }
        let n_cells = cells.len();
        let before = self.sheet().scenarios.len();
        self.sheet_mut().scenarios.retain(|s| s.name != name);
        let overwrite = self.sheet().scenarios.len() < before;
        self.sheet_mut().scenarios.push(book::Scenario {
            name: name.clone(),
            cells,
            comment: String::new(),
        });
        self.dirty = true;
        self.status = if overwrite {
            ui::tf!("scenario_kept_again_cells", name, n_cells).into()
        } else {
            ui::tf!("scenario_kept_cells_saving", name, n_cells)
                .into()
        };
    }

    /// `prop-author-add`
    pub(crate) fn prompt_prop_author_add(&mut self, text: String) {
        let name = text.trim().to_string();
        if name.is_empty() {
            return;
        }
        if self.book.props.creators.contains(&name) {
            self.status = ui::tf!("already_one_authors", name).into();
            return;
        }
        self.book.props.creators.push(name);
        self.dirty = true;
        self.status =
            ui::t!("author_added_goes_into").into();
    }

    /// `prop-add-value`
    pub(crate) fn prompt_prop_add_value(&mut self, text: String) {
        let Some((name, kind)) = self.prop_add.take() else { return };
        use book::{CustomProp, CustomVal};
        let value = match kind {
            PropKind::Text => CustomVal::Text(text),
            PropKind::Number => match text.trim().parse::<f64>() {
                Ok(n) => CustomVal::Number(n),
                Err(_) => {
                    self.status =
                        ui::tf!("not_read_number_nothing", text)
                            .into();
                    return;
                }
            },
            PropKind::Date => CustomVal::Date(text.trim().to_string()),
            PropKind::Bool => CustomVal::Bool(PropKind::is_yes(&text)),
        };
        // 名前はブックの中で一意。同じ名前があれば差し替える
        let props = &mut self.book.props.custom;
        match props.iter().position(|p| p.name == name) {
            Some(i) => props[i].value = value,
            None => props.push(CustomProp { name: name.clone(), value, link: None }),
        }
        self.dirty = true;
        self.status =
            ui::tf!("property_recorded_goes_into", name).into();
    }

    /// `prop-title` / `prop-keywords` / `prop-subject` / `prop-desc`
    pub(crate) fn prompt_prop_title(&mut self, kind: &'static str, text: String) {
        let f = match kind {
            "prop-title" => &mut self.book.props.title,
            "prop-keywords" => &mut self.book.props.keywords,
            "prop-subject" => &mut self.book.props.subject,
            _ => &mut self.book.props.description,
        };
        *f = text;
        self.dirty = true;
        self.status =
            ui::t!("workbook_info_recorded_goes").into();
    }

    /// `table-resize`
    pub(crate) fn prompt_table_resize(&mut self, text: String) {
        let p = self.cursor;
        let Some(i) = self.sheet().tables.iter().position(|t| t.contains(p)) else {
            return;
        };
        let parse = |t: &str| -> Option<(Pos, Pos)> {
            let (x, y) = t.split_once(':')?;
            Some((Pos::parse(x.trim())?, Pos::parse(y.trim())?))
        };
        match parse(&text) {
            None => {
                self.status = ui::t!("write_range_like_a1").into();
                self.prompt = Some(("table-resize", Editor::new(&text)));
            }
            Some((a, b)) if b.row < a.row || b.col < a.col => {
                self.status = ui::t!("top_left_bottom_right").into();
                self.prompt = Some(("table-resize", Editor::new(&text)));
            }
            Some((a, b)) => {
                self.checkpoint();
                self.store_filter();
                {
                    let sh = &mut self.book.sheets[self.active];
                    let t = &mut sh.tables[i];
                    t.a = a;
                    t.b = b;
                    // The filter of the table follows its range (header and data, not
                    // the totals row); a column that is no longer in the table loses its
                    // criterion (18.5.1.2 autoFilter@ref lies inside the table)
                    let (name, last) = (t.name.clone(), if t.totals { b.row.saturating_sub(1) } else { b.row });
                    if let Some(f) = sh.table_filters.get_mut(&name) {
                        f.a = a;
                        f.b = Pos::new(last.max(a.row), b.col);
                        f.cols.retain(|c| c.col >= a.col && c.col <= b.col);
                    }
                }
                // Formulas that use the table (`Tbl1[qty]`) read the new range
                recalc_book(&mut self.book, self.active);
                self.load_filter();
                self.dirty = true;
                self.status = ui::tf!("table_resized", a.a1(), b.a1())
                .into();
            }
        }
    }

    /// `chat`
    pub(crate) fn prompt_chat(&mut self, text: String) {
        if text.is_empty() {
            self.status = ui::t!("no_message_left").into();
        } else if let Some(cp) = self.chat_path() {
            let stamp = ui::now_stamp();
            let line = format!("[{stamp}] {}: {text}\n", lock_identity());
            use std::io::Write as _;
            let r = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&cp)
                .and_then(|mut f| f.write_all(line.as_bytes()));
            self.status = match r {
                Ok(_) => ui::tf!("message_left", cp.file_name().unwrap_or_default().to_string_lossy())
                .into(),
                Err(e) => ui::tf!("cant_write", e).into(),
            };
        }
    }

    /// `link`
    pub(crate) fn prompt_link(&mut self, text: String) {
        let p = self.cursor;
        if text.is_empty() {
            if self.book.sheets[self.active].links.remove(&p).is_some() {
                self.dirty = true;
                self.status = ui::tf!("unlinked", p.a1()).into();
            }
        } else {
            self.book.sheets[self.active].links.insert(p, text);
            self.dirty = true;
            self.status =
                ui::tf!("added_link_ctrl_click", p.a1()).into();
            // 続けて表示テキスト(セルに見せる文字)。本家のリンク設定の欄と同じ
            let cur = self.sheet().get(p).map(|c| c.value.display()).unwrap_or_default();
            self.prompt = Some(("link-text", Editor::new(&cur)));
        }
    }

    /// `link-text`
    pub(crate) fn prompt_link_text(&mut self, text: String) {
        let p = self.cursor;
        if !text.is_empty() {
            let cur = self.sheet().get(p).map(|c| c.value.display()).unwrap_or_default();
            if text != cur {
                self.checkpoint();
                let mut cell = self.sheet().cell_or_line(p);
                let v = book::Cell::input(&text);
                cell.formula = v.formula;
                cell.value = v.value;
                self.book.sheets[self.active].set(p, cell);
                recalc_book(&mut self.book, self.active);
                self.dirty = true;
                self.sync_input();
            }
        }
    }
}

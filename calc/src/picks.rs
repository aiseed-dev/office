//! main.rs からの純移動(2026-08-06 の分割)。挙動は変えない。

use crate::*;

impl Calc {
    /// 一覧を閉じる。**絞り込みの検索欄と選択も必ず一緒に片づける** —
    /// pick だけ消して pick_filter を残すと、次に開いた素の一覧へ古い打鍵が流れる。
    pub(crate) fn close_pick(&mut self) {
        self.pick = None;
        self.pick_checked.clear();
        self.pick_note = None;
        self.pick_filter = None;
        self.pick_sel = 0;
        self.pick_kbd = false;
    }

    /// 絞り込みつきの一覧([`ui::combo::Kind::Filter`])を開く。
    ///
    /// 書体・入力規則など、数が増える一覧に使う。打鍵は検索欄へ流れ、打つほど
    /// 絞られる。**開くとき今の値([`current`])の位置へ選択を送る**(絞り込み前の
    /// 全体の中の位置。合致が無ければ先頭)。素の一覧を開くときは pick を直に組む。
    pub(crate) fn open_combo(
        &mut self,
        kind: &'static str,
        items: Vec<(String, String)>,
        at: (f32, f32),
        current: &str,
    ) {
        let borrowed: Vec<(&str, &str)> =
            items.iter().map(|(k, l)| (k.as_str(), l.as_str())).collect();
        self.pick_sel = ui::combo::current_index(&borrowed, current);
        // A font that is not installed marks no row, as in Euro-Office
        if kind == "font" && !borrowed.iter().any(|(k, _)| *k == current) {
            self.pick_sel = usize::MAX;
        }
        self.pick_kind = kind;
        self.pick_filter = Some(Editor::new(""));
        self.pick = Some((items, at));
    }

    /// いま画面に出ている(=絞り込み後の)一覧の項。検索欄が無ければ全部。
    /// **添字は絞り込み後の並び**で数える(↑↓・Enter・マウスがこれを見る)。
    pub(crate) fn pick_visible(&self) -> Vec<(String, String)> {
        let Some((items, _)) = &self.pick else { return Vec::new() };
        let Some(ed) = &self.pick_filter else { return items.clone() };
        let borrowed: Vec<(&str, &str)> =
            items.iter().map(|(k, l)| (k.as_str(), l.as_str())).collect();
        ui::combo::filter(&borrowed, ed.text())
            .into_iter()
            .map(|i| items[i].clone())
            .collect()
    }

    /// 絞り込みつきの一覧が開いていて、打鍵がその検索欄へ流れるべきか。
    pub(crate) fn pick_filtering(&self) -> bool {
        self.pick.is_some() && self.pick_filter.is_some()
    }

    /// 検索欄を打ち替えたときの後始末(選択を先頭へ戻す)。
    pub(crate) fn pick_filter_edited(&mut self) {
        self.pick_sel = 0;
    }

    /// The function list of a formula being typed is open (it takes the arrow keys, Tab and Enter)
    pub(crate) fn fn_complete_open(&self) -> bool {
        self.pick.is_some() && self.pick_kind == "fn-complete" && self.editing()
    }

    /// 一覧の中の選択を1つ動かす(↑↓)。**絞り込み後の件数**で端を止める。
    pub(crate) fn pick_move(&mut self, down: bool) {
        let n = self.pick_visible().len();
        // The first arrow key shows the selection where it is (the first row)
        // The formula's function list shows its first row selected from the start
        let first = !self.pick_kbd && self.pick_filter.is_none() && self.pick_kind != "fn-complete";
        self.pick_kbd = true;
        if n == 0 {
            self.pick_sel = 0;
            return;
        }
        if first {
            return;
        }
        self.pick_sel = if self.pick_sel == usize::MAX {
            0
        } else if down {
            (self.pick_sel + 1).min(n - 1)
        } else {
            self.pick_sel.saturating_sub(1)
        };
    }

    /// いま選んでいる項を確定する(Enter)。
    ///
    /// 渡すのは項の**キー**です(クリックと同じ)。見出しを渡すと、キーで引く
    /// 一覧(推奨グラフ・名前の範囲など)が効きません(2026-09-02 に直した)。
    /// 絞り込みつきで**一覧に合致が無い**ときは、打った字そのものを確定する
    /// (書体は一覧に無い名前も打てる・入力規則は規則側の決めに従う)。
    pub(crate) fn pick_confirm(&mut self, cx: &mut Context<Self>) {
        // The size box applies what is typed (Euro-Office: 1 to 300 in half points); a wrong text
        // changes nothing and the box stays open
        if self.pick_kind == "size" {
            let typed = self.pick_filter.as_ref().map(|e| e.text().trim().to_string()).unwrap_or_default();
            if !typed.is_empty() {
                if let Some(pt) = ui::combo::parse_size_text(&typed) {
                    self.close_pick();
                    self.apply_pick(&pt.to_string(), cx);
                } else {
                    self.status = ui::tf!("not_number", typed).into();
                }
                return;
            }
        }
        let vis = self.pick_visible();
        let chosen = if let Some((key, _)) = vis.get(self.pick_sel) {
            key.clone()
        } else if let Some(ed) = &self.pick_filter {
            // 合致なし — 打った字を確定(空なら何もしない)
            let t = ed.text().trim().to_string();
            if t.is_empty() {
                return;
            }
            t
        } else {
            return;
        };
        self.close_pick();
        self.apply_pick(&chosen, cx);
    }

    /// 一覧から選んだものを適用する(pick_kind で意味が変わる)。
    pub(crate) fn apply_pick(&mut self, v: &str, cx: &mut Context<Self>) {
        self.apply_pick_inner(v, cx);
        // A choice that wrote the cell under the cursor (Scenario, a value of a list, …)
        self.refresh_stale_input();
    }

    fn apply_pick_inner(&mut self, v: &str, cx: &mut Context<Self>) {
        // 「✓ 」は「今これが効いている」、「☑ /☐ 」は入切の印
        // (値そのものではないので、ここで剥がしてから照合する)
        let v = v.strip_prefix("✓ ").unwrap_or(v);
        let v = v.strip_prefix("☑ ").or_else(|| v.strip_prefix("☐ ")).unwrap_or(v);
        match self.pick_kind {
            "font" => {
                let name = v.to_string();
                self.fmt(move |f| f.font = Some(name.clone()));
                // 最近使った書体を新しい順に最大12(recent_symbols と同じ運び)
                self.recent_fonts.retain(|x| x != v);
                self.recent_fonts.insert(0, v.to_string());
                self.recent_fonts.truncate(12);
                self.status = ui::tf!("font_set", v).into();
            }
            "size" => self.picked_size(v),
            // 名前の適用範囲(2段目)。**ここで初めて名前を入れる** —
            // 途中でやめたら何も残らない
            "name-scope" => {
                if !self.picked_name_scope(v) {
                    return;
                }
            }
            // 分類を選んだ段。**2段目は1段目と同じ場所に重ねる**(目が飛ばない)
            "shape-cat" => {
                if !self.picked_shape_cat(v) {
                    return;
                }
            }
            "shape" => self.picked_shape(v),
            "scheme" => self.picked_scheme(v),
            // 直入力の補完: 打ちかけの名前を選んだ関数に置き換えて ( まで入れる
            "fn-complete" => self.picked_fn_complete(v),
            "func-cat" => {
                let id = util::fn_group_cmd(v);
                self.run_cmd(id, cx);
            }
            // 保護中に許す操作。押すたびに入切して、一覧をその場で描き直す
            // (閉じない — 何個も入切したいので)
            "prot-allow" => {
                if !self.picked_prot_allow(v) {
                    return;
                }
            }
            // 名前を式へ差し込む。**打っている所に入れる**(末尾ではない)。
            // まだ式を始めていなければ「=」から始めてあげる
            "paste-name" => self.picked_paste_name(v),
            // **書き出す形を選ぶ**(手引き
            // `docs/ja/commands/ファイル/名前を付けてダウンロード.adoc`)。
            // 形ごとに、もとからある書き出しの道へ渡します
            "f-export" => match v {
                "xlsx" => self.run_cmd("f-saveas", cx),
                "xltx" => self.save_as_type("XLTX", "xltx", cx),
                "ots" => self.save_as_type("OTS", "ots", cx),
                "csv" => self.export_csv_dialog(cx),
                "html" => self.export_html_dialog(cx),
                _ => self.run_cmd("pdf", cx),
            },
            "csv-kind" => {
                // ✓ は見出しだけに付く — 鍵はそのまま引き当てられる
                if let Some((k, l, _)) = Calc::csv_kinds().iter().find(|(k, _, _)| *k == v) {
                    self.csv_kind = k;
                    self.status =
                        ui::tf!("csv_written_now", l).into();
                }
            }
            // 自動復旧: 控えを開く。**原本ではなく控えを開く** — 中身を見て、
            // よければ名前を付けて保存する(黙って原本へ戻さない)
            "recover" => {
                let Some((name, path)) = self.pick_paths.iter().find(|(n, _)| n == v).cloned()
                else {
                    return;
                };
                self.open_recover(path, name);
            }
            "recover-every" => self.picked_recover_every(v),
            // 改ページの3択(横 / 縦 / すべて外す)
            "pagebreak" => {
                if !self.picked_pagebreak(v) {
                    return;
                }
            }
            // 紙 N 枚に収める
            "fit-pages" => self.picked_fit_pages(v),
            // コメントの見せ方を選んだ(2026-08-13)。一覧の板と、セルに出る
            // 付記は別の物 — 片方だけ切っても、もう片方は残る
            "comment-show" => match v {
                "list" => {
                    self.comment_list = match self.comment_list {
                        Some(_) => None,
                        None => Some(CommentList::default()),
                    };
                    self.left_open = self.comment_list.is_some();
                    self.sp.open = false;
                    self.status = if self.comment_list.is_some() {
                        ui::t!("comment_list_opened_whole").into()
                    } else {
                        ui::t!("comment_list_closed").into()
                    };
                }
                _ => {
                    self.show_comments = !self.show_comments;
                    // The comment of the cursor cell opens as a card and stays there
                    self.cm_pin = (self.show_comments && self.sheet().comments.contains_key(&self.cursor)).then_some(self.cursor);
                    self.status = if self.show_comments {
                        ui::t!("comments_shown").into()
                    } else {
                        ui::t!("comments_hidden_still_there").into()
                    };
                }
            },
            // どこまで消すかを選んだ(本家の「現在/自分/すべて」)
            "comment-del" => self.delete_comments(v),
            // 表のスタイルを選んだ(2026-08-12、台帳「テンプレート選択ギャラリー」)
            // スライサーにする列を選んだ(2026-08-13)
            "slicer-col" => {
                if !self.picked_slicer_col(v) {
                    return;
                }
            }
            "table-style" => self.table_style_chosen(v),
            "cell-style" => self.apply_style(v),
            "unhide" => self.picked_unhide(v),
            "zoom-pick" => {
                self.close_pick();
                if let Ok(p) = v.parse::<u32>() {
                    self.zoom = p as f32 / 100.0;
                }
            }
            "fn-cat-pick" => {
                self.close_pick();
                if let Some(f) = funcs::FUNCS.iter().find(|f| f.name == v) {
                    self.open_fn_args(f);
                }
            }
            "arrows-pick" => self.picked_arrows_pick(v),
            "calc-pick" => self.picked_calc_pick(v, cx),
            "names-pick" => {
                self.close_pick();
                match v {
                    "define" => self.open_name_edit(None, None),
                    "paste" => self.run_cmd("paste-name", cx),
                    _ => self.open_name_manager(),
                }
            }
            // The Layout tab's lists
            "lay-margins" | "lay-orient" | "lay-size" | "lay-area" => self.picked_lay_margins(v, cx),
            "freeze" => self.picked_freeze(v),
            // ピボットの聞き取り(クリックで入切 → 決定で次へ)。
            // 行 → 列 → 値 → 集計の4段。Esc でいつでもやめられる
            // 罫線: 辺の選択(ペンの線種・色で掛ける)
            // ヘッダー/フッター: 6つの区分から選んでパネルで打つ
            "hf-pick" => {
                if !self.picked_hf_pick(v) {
                    return;
                }
            }
            // The lists and colour grids of the shape settings in the right panel
            "shape-fill-type" => self.picked_shape_fill_type(v),
            "shape-fill-color" | "shape-line-color" => self.picked_shape_fill_color(v),
            "shape-line-size" => self.picked_shape_line_size(v),
            "shape-line-type" => {
                let d = (v != "solid").then(|| v.to_string());
                self.shape_edit(move |sp| {
                    sp.dash = d;
                    if sp.line.is_none() { sp.line = Some("000000".into()); }
                });
            }
            "shape-shadow" => {
                let on = v == "on";
                self.shape_edit(move |sp| sp.shadow = on);
                self.status = if on { ui::t!("added_shadow").into() } else { ui::t!("removed_shadow").into() };
            }
            "border-color-pick" => self.set_pen_color(v),
            // 変更履歴の一覧。選んだらその場所へ跳ぶ(戻す機能ではない)。
            // 先頭の「記録を始める」だけは新しい記録を始める
            "changes-pick" => {
                if !self.picked_changes_pick(v) {
                    return;
                }
            }
            "pivot-sort-pick" => self.picked_pivot_sort_pick(v, cx),
            "pivot-showas-pick" => self.picked_pivot_showas_pick(v, cx),
            "pivot-style-pick" => self.picked_pivot_style_pick(v, cx),
            "pivot-filter-pick" => {
                if !self.picked_pivot_filter_pick(v, cx) {
                    return;
                }
            }
            "cond-manage-pick" => {
                if !self.picked_cond_manage_pick(v) {
                    return;
                }
            }
            "cond-act-pick" => {
                if !self.picked_cond_act_pick(v) {
                    return;
                }
            }
            "csv-import-pick" => {
                if !self.picked_csv_import_pick(v, cx) {
                    return;
                }
            }
            "spark-kind-pick" => {
                let kind = match v {
                    "column_2" => "spark-col",
                    "win_loss" => "spark-wl",
                    _ => "spark",
                };
                self.insert_sparkline(kind);
            }
            "chart-kind-pick" => self.insert_chart_picked(v, cx),
            // The gallery with every category (a choice with the keys)
            "shape-all" => {
                crate::shapegal::remember_shape(v);
                self.pick_kind = "shape";
                self.apply_pick_inner(v, cx);
            }
            "dedup-pick" => {
                if !self.picked_dedup_pick(v) {
                    return;
                }
            }
            "pivot-group-pick" => {
                if !self.picked_pivot_group_pick(v, cx) {
                    return;
                }
            }
            // **壊れたブックの逃げ道**(開いて修復。2026-08-22)
            "repair" => {
                if !self.picked_repair(v) {
                    return;
                }
            }
            // シナリオ。名前を押すとその値を書き戻す
            "scenario" => {
                if !self.picked_scenario(v) {
                    return;
                }
            }
            "scenario-del" => {
                let name = v.to_string();
                let before = self.sheet().scenarios.len();
                self.sheet_mut().scenarios.retain(|s| s.name != name);
                if self.sheet().scenarios.len() < before {
                    self.dirty = true;
                    self.status = ui::tf!("deleted_scenario", name).into();
                }
            }
            // レポートの接続。押すたびに入切して、一覧は開いたまま
            "slicer-refs" => {
                if !self.picked_slicer_refs(v, cx) {
                    return;
                }
            }
            // おすすめを1つ選んだ。**ここで初めて作ります**
            "pivot-suggest" => {
                if !self.picked_pivot_suggest(v, cx) {
                    return;
                }
            }
            "pivot-rows-pick" => {
                if !self.picked_pivot_rows_pick(v) {
                    return;
                }
            }
            "pivot-cols-pick" => {
                if !self.picked_pivot_cols_pick(v) {
                    return;
                }
            }
            "pivot-val-pick" => {
                if !self.picked_pivot_val_pick(v) {
                    return;
                }
            }
            "pivot-agg-pick" => {
                let Some(pend) = self.pivot_pend.take() else { return };
                let agg =
                    pivot_aggs().iter().find(|(k, _)| *k == v).map(|(k, _)| *k).unwrap_or("sum");
                let value = pend.val_sel.clone();
                self.insert_pivot(pend, value, agg, cx);
            }
            // 並べ替えの「拡張しますか」(選択の横にデータが続いているとき)
            "sort-expand" => self.picked_sort_expand(v),
            // 消去の4択(すべて/書式/数式と値/コメント)
            // run_cmd を通すので操作の記録に残る
            "clear-pick" => {
                if matches!(v, "all" | "formats" | "formulas_and_values" | "comment") {
                    self.run_cmd(&format!("clear-{v}"), cx);
                } else if v == "hyperlink_menu" {
                    self.run_cmd("clear-link", cx);
                }
            }
            // セルの挿入・削除の4択。右へ/下へは選んだ範囲の形でずらし、
            // 行全体・列全体は範囲の行数(列数)ぶん出し入れする
            "cell-ins-pick" | "cell-del-pick" => {
                if !self.picked_cell_ins_pick(v, cx) {
                    return;
                }
            }
            // 結合の4択(本家のドロップダウン)
            "vert-pick" => {
                let w = if v == "super" { "super" } else { "sub" };
                self.last_vert = w;
                self.set_vert(w);
            }
            "merge-pick" => {
                if !self.picked_merge_pick(v) {
                    return;
                }
            }
            // 通貨を選んだ。**記号は選んだもの、並びは画面の言語**
            "currency" => {
                if !self.picked_currency(v) {
                    return;
                }
            }
            // 日付の形を選んだ
            "datefmt" => {
                if !self.picked_datefmt(v) {
                    return;
                }
            }
            "numfmt-pick" => {
                if !self.picked_numfmt_pick(v) {
                    return;
                }
            }
            "changecase" => {
                if !self.picked_changecase(v) {
                    return;
                }
            }
            "orient-pick" => {
                if !self.picked_orient_pick(v) {
                    return;
                }
            }
            "font-color" => {
                if !self.picked_font_color(v) {
                    return;
                }
            }
            "fill-color" => {
                if !self.picked_fill_color(v) {
                    return;
                }
            }
            // 柄を掛ける。**いまの塗りの色を前景に**、地は白から始める
            // (地は「柄の地の色…」で後から変えられる)
            "fill-pattern" => {
                if !self.picked_fill_pattern(v) {
                    return;
                }
            }
            "fill-grad" => {
                if !self.picked_fill_grad(v) {
                    return;
                }
            }
            "sheet-list" => {
                if let Ok(i) = v.parse::<usize>() {
                    if i < self.book.sheets.len() {
                        self.switch_sheet(i);
                    }
                }
            }
            "name-list" => {
                if v == "\u{1}manager" {
                    self.run_cmd("defname", cx);
                } else {
                    self.zoom_typing = false;
                    self.name_edit = Some(Editor::new(v));
                    self.commit_name_box();
                }
            }
            "status-menu" => {
                let at = ["status", "average", "count", "min", "max", "sum"]
                    .iter()
                    .position(|k| *k == v);
                if let Some(i) = at {
                    self.sb_show[i] = !self.sb_show[i];
                }
            }
            "sheet-move-copy" => self.picked_sheet_move_copy(v),
            "sheet-menu" => {
                self.sheet_menu_action(v);
                if self.pick.is_some() || self.prompt.is_some() {
                    return; // 2段目(色・改名・再表示)へ。pick_kind を戻さない
                }
            }
            "tab-color" => {
                if !self.picked_tab_color(v) {
                    return;
                }
            }
            "history" | "plugin" => self.picked_history(v, cx),
            // The lists of Align and Merge Shapes of the ribbon: the id of the item is the command
            "sh-align" | "sh-bool" => match v {
                "sh-b-union" => self.shapes_boolean(book::BoolOp::Union),
                "sh-b-inter" => self.shapes_boolean(book::BoolOp::Intersect),
                "sh-b-sub" => self.shapes_boolean(book::BoolOp::Subtract),
                other => self.shape_align(other),
            },
            // Only a list of plain values writes its choice into a cell; a list of another kind
            // that has no handler above does nothing (its id must never land in a cell)
            "value" => self.pick_value(v),
            _ => {}
        }
        self.pick_kind = "value";
        self.pick_note = None;
    }

    /// 一覧から選んだ値をセルに入れる(書式は据え置き)。
    /// 消去の実体。`kind` は all / formats / formulas_and_values / comment / link。
    /// リボンの「消去」の一覧と右クリックの「消去 ▸」の両方から来る
    pub(crate) fn clear_kind(&mut self, kind: &str) {
        // Every kind of clearing is refused over a part of an array formula (Euro-Office:
        // CannotChangeFormulaArray), as the Delete key is
        if self.clear_cuts_array() {
            self.status = ui::t!("cant_change_array").into();
            return;
        }
        // A large table has no cell formats to clear; "all" clears the values, as Delete does
        if self.is_large() {
            match kind {
                "formats" => return self.large_refuse(),
                "all" | "formulas_and_values" => {
                    self.commit();
                    match self.large_clear_check() {
                        Ok((a, b)) => {
                            self.checkpoint_range(a, b);
                            let n = self.clear_range();
                            self.status = ui::tf!("contents_cells_cleared_formatting", n).into();
                        }
                        Err(why) => self.status = why.into(),
                    }
                    return;
                }
                _ => {}
            }
        }
        match kind {
            "all" => {
                self.commit();
                self.checkpoint();
                self.drop_covered_arrays();
                let (a, b) = self.sel_rect();
                let mut n = 0usize;
                let kept: std::collections::BTreeSet<u32> = (a.row..=b.row).filter(|r| self.row_left_alone(*r)).collect();
                for r in a.row..=b.row {
                    if kept.contains(&r) {
                        continue;
                    }
                    for c in a.col..=b.col {
                        n += self.book.sheets[self.active]
                            .cells
                            .remove(&Pos::new(r, c))
                            .is_some() as usize;
                    }
                }
                // Clear All also takes the links and the comments of the cells (Euro-Office)
                let sh = &mut self.book.sheets[self.active];
                let out = |p: &Pos| p.row < a.row || p.row > b.row || p.col < a.col || p.col > b.col || kept.contains(&p.row);
                sh.links.retain(|p, _| out(p));
                sh.link_tips.retain(|p, _| out(p));
                sh.link_display.retain(|p, _| out(p));
                sh.comments.retain(|p, _| out(p));
                sh.comment_keep.retain(|p, _| out(p));
                sh.comment_vml.retain(|p, _| out(p));
                // Euro-Office's Clear All also takes the merged cells that touch the range, and the
                // conditional formats and data validations that lie wholly in it
                sh.merges.retain(|(x, y)| !(x.row <= b.row && y.row >= a.row && x.col <= b.col && y.col >= a.col));
                let inside = |r: &(Pos, Pos)| r.0.row >= a.row && r.1.row <= b.row && r.0.col >= a.col && r.1.col <= b.col;
                sh.cond.retain(|c| !inside(&c.range));
                sh.validations.retain(|v| !inside(&v.range));
                recalc_book(&mut self.book, self.active);
                self.dirty = true;
                self.sync_input();
                self.status = ui::tf!("cells_cleared_contents_formatting", n).into();
            }
            "formulas_and_values" => {
                self.commit();
                self.checkpoint();
                let n = self.clear_range();
                self.status = ui::tf!("contents_cells_cleared_formatting", n).into();
            }
            "formats" => {
                let (a, b) = self.sel_rect();
                let n = (b.row - a.row + 1) * (b.col - a.col + 1);
                self.fmt(|f| *f = CellFormat::default());
                self.status = ui::tf!("formatting_cleared_values_kept", n).into();
            }
            "comment" => {
                self.checkpoint();
                let (a, b) = self.sel_rect();
                let sh = &mut self.book.sheets[self.active];
                let before = sh.comments.len();
                sh.comments.retain(|p, _| {
                    p.row < a.row || p.row > b.row || p.col < a.col || p.col > b.col
                });
                let n = before - sh.comments.len();
                if n == 0 {
                    self.undo_stack.pop();
                    self.status = ui::t!("no_comments_range").into();
                } else {
                    self.dirty = true;
                    self.status = ui::tf!("removed_comments", n).into();
                }
            }
            "link" => {
                self.checkpoint();
                let (a, b) = self.sel_rect();
                let sh = &mut self.book.sheets[self.active];
                let before = sh.links.len();
                sh.links.retain(|p, _| {
                    p.row < a.row || p.row > b.row || p.col < a.col || p.col > b.col
                });
                let n = before - sh.links.len();
                if n == 0 {
                    self.undo_stack.pop();
                    self.status = ui::t!("no_hyperlinks_range").into();
                } else {
                    self.dirty = true;
                    self.status = ui::tf!("removed_hyperlinks", n).into();
                }
            }
            _ => {}
        }
    }

    /// セル単位のシフト(挿入・削除)。選んだ範囲の大きさぶん動かす。
    /// 結合をまたぐときは断られる。`id` は inscell-right / inscell-down /
    /// delcell-left / delcell-up
    pub(crate) fn shift_cells(&mut self, id: &str) {
        // Shifting cells needs cells; a large table takes whole rows and columns only
        if self.is_large() {
            self.status = ui::t!("large_table_cells_shift").into();
            return;
        }
        if !self.shift_allowed(id.ends_with("right") || id.ends_with("left")) {
            return;
        }
        self.commit();
        // A protected sheet takes no shift of cells that way (Euro-Office disables the entries)
        if self.sheet().protected || self.part_ro() {
            self.refuse_locked();
            return;
        }
        {
            let (a, b) = self.sel_rect();
            let horizontal = id.ends_with("right") || id.ends_with("left");
            if self.array_blocks((a, b), horizontal, id.starts_with("delcell")) {
                self.status = ui::t!("cant_change_array").into();
                return;
            }
        }
        self.checkpoint_book();
        let (a, b) = self.sel_rect();
        let si = self.active;
        self.store_filter();
        let r = match id {
            "inscell-right" => self.book.insert_cells_at(si, a, b, true),
            "inscell-down" => self.book.insert_cells_at(si, a, b, false),
            "delcell-left" => self.book.delete_cells_with_tables(si, a, b, true),
            _ => self.book.delete_cells_with_tables(si, a, b, false),
        };
        match r {
            Ok(n) => {
                self.load_filter_with(false);
                recalc_book(&mut self.book, self.active);
                self.dirty = true;
                self.anchor = None;
                self.sync_input();
                self.status = ui::tf!("cells_shifted_references_moved", n).into();
            }
            Err(e) => {
                // 何も変えていないので、積んだ控えは戻す
                self.undo_stack.pop();
                self.status = if e == "table-part" { ui::t!("table_part_cannot_move").into() } else { e.into() };
            }
        }
    }

    /// What the selection allows of Insert and Delete (Euro-Office, Toolbar.js
    /// onApiSelectionChanged): whole rows leave out columns and the shifts left and right,
    /// whole columns leave out rows and the shifts up and down, the whole sheet leaves out
    /// nothing. A press of a left-out entry changes nothing (the program once took every column
    /// of the sheet for "Delete Columns" with a row selected).
    pub(crate) fn lines_allowed(&self, rows: bool) -> bool {
        let (a, b) = self.sel_rect();
        let whole_rows = a.col == 0 && b.col >= LAST_COL;
        let whole_cols = a.row == 0 && b.row >= LAST_ROW;
        if whole_rows && whole_cols {
            return true;
        }
        if rows { !whole_cols } else { !whole_rows }
    }

    /// The same for the shifts of cells (`horizontal`: right and left); an applied filter
    /// leaves them out too
    pub(crate) fn shift_allowed(&self, horizontal: bool) -> bool {
        let (a, b) = self.sel_rect();
        let whole_rows = a.col == 0 && b.col >= LAST_COL;
        let whole_cols = a.row == 0 && b.row >= LAST_ROW;
        if self.filter_active() {
            return false;
        }
        if whole_rows && whole_cols {
            return true;
        }
        if horizontal { !whole_rows } else { !whole_cols }
    }

    /// Euro-Office's checkShiftArrayFormulas: a delete or a shift that would cut an array
    /// formula in two is refused ("You cannot change part of an array"). `range` is what the
    /// press takes or moves (a whole line counts from its first cell to the end of the sheet).
    pub(crate) fn array_blocks(&self, range: (Pos, Pos), horizontal: bool, delete: bool) -> bool {
        let (a, b) = range;
        self.sheet().cse.iter().any(|(o, (h, w))| {
            let (r1, c1, r2, c2) = (o.row, o.col, o.row + h - 1, o.col + w - 1);
            let hit = a.row <= r2 && b.row >= r1 && a.col <= c2 && b.col >= c1;
            let inside = a.row <= r1 && b.row >= r2 && a.col <= c1 && b.col >= c2;
            if delete && hit && !inside {
                return true;
            }
            if horizontal {
                (a.row > r1 && a.row <= r2) || (b.row >= r1 && b.row < r2) || (a.col > c1 && a.col <= c2)
            } else {
                (a.col > c1 && a.col <= c2) || (b.col >= c1 && b.col < c2) || (a.row > r1 && a.row <= r2)
            }
        })
    }

    /// 行全体・列全体の挿入と削除。選んだ範囲の行数(列数)ぶん行う
    pub(crate) fn whole_lines(&mut self, insert: bool, rows: bool) {
        if self.large_whole_lines(insert, rows) {
            return;
        }
        if !self.lines_allowed(rows) {
            return;
        }
        self.commit();
        // Every path (ribbon, context menu, keys) comes here: a protected sheet allows what its
        // list says, and rows and columns with a locked cell are never deleted (Excel and
        // Euro-Office)
        if self.sheet().protected || self.part_ro() {
            let a = self.sheet().protect_allow.clone();
            let ok = !self.part_ro()
                && match (insert, rows) {
                    (true, true) => a.insert_rows,
                    (true, false) => a.insert_cols,
                    (false, true) => a.delete_rows && !self.sel_rows_have_locked(),
                    (false, false) => a.delete_cols && !self.sel_cols_have_locked(),
                };
            if !ok {
                self.refuse_locked();
                return;
            }
        }
        {
            let (a, b) = self.sel_rect();
            let range = match (insert, rows) {
                (true, true) => (Pos::new(a.row, 0), Pos::new(LAST_ROW, LAST_COL)),
                (false, true) => (Pos::new(a.row, 0), Pos::new(b.row, LAST_COL)),
                (true, false) => (Pos::new(0, a.col), Pos::new(LAST_ROW, LAST_COL)),
                (false, false) => (Pos::new(0, a.col), Pos::new(LAST_ROW, b.col)),
            };
            if self.array_blocks(range, !rows, !insert) {
                self.status = ui::t!("cant_change_array").into();
                return;
            }
        }
        self.checkpoint_book();
        let (a, b) = self.sel_rect();
        let si = self.active;
        // Deleting rows of a filtered table takes only the rows that show: the rows the filter
        // hides stay (Euro-Office breaks the selection at them)
        let skip_hidden = !insert && rows && self.filter_active();
        let at_rows: Vec<u32> = if rows {
            (a.row..=b.row).rev().filter(|r| !(skip_hidden && self.sheet().filter_hidden.contains(r))).collect()
        } else {
            (a.col..=b.col).rev().collect()
        };
        let n = at_rows.len();
        // The filters live in the model while the lines move (the model moves the filters, the
        // tables and what they keep); the screen takes them back afterwards
        self.store_filter();
        if insert {
            // The lines come in at the first line of the selection, one after the other
            for _ in 0..n {
                let at = if rows { a.row } else { a.col };
                if rows { self.book.insert_row_at(si, at) } else { self.book.insert_col_at_with(si, at, &column_word()) }
            }
        } else {
            // The lines go in runs (the rows a filter hides stay), the last run first
            let mut runs: Vec<(u32, u32)> = Vec::new();
            for at in at_rows.iter().rev().copied() {
                match runs.last_mut() {
                    Some(r) if r.1 + 1 == at => r.1 = at,
                    _ => runs.push((at, at)),
                }
            }
            // Refused as a whole, before anything changes (Euro-Office: "you cannot move a
            // part of the table")
            if let Some(e) = runs.iter().find_map(|(lo, hi)| self.book.can_remove_lines(si, *lo, *hi, rows).err()) {
                self.undo_stack.pop();
                self.status = if e == "table-part" { ui::t!("table_part_cannot_move").into() } else { e.into() };
                return;
            }
            for (lo, hi) in runs.into_iter().rev() {
                let _ = self.book.remove_lines_at(si, lo, hi, rows);
            }
        }
        self.load_filter_with(false);
        self.sync_filter_hidden();
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        // The selection stays, as in Euro-Office, so a second press takes the next lines
        self.sync_input();
        self.status = match (insert, rows) {
            (true, true) => ui::tf!("rows_inserted", n),
            (false, true) => ui::tf!("rows_deleted", n),
            (true, false) => ui::tf!("columns_inserted", n),
            (false, false) => ui::tf!("columns_deleted", n),
        }
        .into();
    }

    pub(crate) fn pick_value(&mut self, v: &str) {
        let p = self.cursor;
        if self.is_large() {
            // The value of a list goes in as a typed value: it must fit the column
            match self.large_apply(vec![(p, Cell::input(v))]) {
                Ok(_) => self.status = ui::tf!("entered_into", p.a1()).into(),
                Err(why) => self.status = why.into(),
            }
            return;
        }
        self.checkpoint();
        let fmt = self.sheet().get(p).map(|c| c.fmt.clone()).unwrap_or_default();
        let mut cell = Cell::input(v);
        cell.fmt = fmt;
        self.book.sheets[self.active].set(p, cell);
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("entered_into", p.a1()).into();
    }

    /// The menu entries that need no window handle, so that the API can press them too
    /// (`pick:<id>`).
    pub(crate) fn pick_plain(&mut self, id: &str, cx: &mut Context<Self>) {
        match id {
            "fill-down" | "fill-right" | "fill-up" | "fill-left" | "fill-series" => self.run_cmd(id, cx),
            "dir-ltr" | "dir-rtl" => {
                let rtl = id == "dir-rtl";
                self.fmt(|f| f.rtl_text = rtl);
                self.status = ui::t!("right_left_text_cell").into();
            }
            "dir-sheet" => self.run_cmd("rtl-sheet", cx),
            // Euro-Office's Conditional Formatting menu
            "cfq-formula" => {
                self.commit();
                self.open_cf_edit_preset(crate::cfdlg::Cat::Formula, 0, false);
            }
            // A preset of the Data bars, Color scales and Icon sets galleries: the rule is put
            // on the selection at once, as Euro-Office does
            id if id.starts_with("cfg-") => {
                let mut it = id["cfg-".len()..].split('-');
                let kind = it.next().unwrap_or("");
                let i: usize = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                if let Some((kind, opts)) = crate::cfdlg::gallery_rule(kind, i) {
                    self.commit();
                    self.checkpoint();
                    let range = self.sel_rect();
                    self.book.sheets[self.active].cond.insert(0, book::CondRule { range, kind, look: book::CondLook { opts, ..Default::default() } });
                    self.dirty = true;
                    self.status = ui::t!("cf_rule_set").into();
                }
            }
            id if id.starts_with("cfp-") => {
                use crate::cfdlg::Cat;
                let mut it = id["cfp-".len()..].split('-');
                let ci: usize = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                let r = it.next().unwrap_or("0");
                let pct = r.ends_with('p');
                let rule: usize = r.trim_end_matches('p').parse().unwrap_or(0);
                let cat = [Cat::Value, Cat::TopBottom, Cat::Average, Cat::Text, Cat::Time, Cat::Blanks, Cat::Dup]
                    .get(ci).copied().unwrap_or(Cat::Value);
                self.commit();
                self.open_cf_edit_preset(cat, rule, pct);
            }
            "cond-clear-sheet" => {
                self.commit();
                self.checkpoint();
                let n = self.book.sheets[self.active].cond.len();
                self.book.sheets[self.active].cond.clear();
                self.dirty = true;
                self.status = ui::tf!("rules_removed", n).into();
            }
            "cond-clear" => {
                self.commit();
                self.checkpoint();
                let (a, b) = self.sel_rect();
                let before = self.book.sheets[self.active].cond.len();
                self.book.sheets[self.active].cond.retain(|r| {
                    let (ra, rb) = r.range;
                    // 選んだ範囲と重なる規則を消す
                    !(ra.row <= b.row && rb.row >= a.row && ra.col <= b.col && rb.col >= a.col)
                });
                let n = before - self.book.sheets[self.active].cond.len();
                self.dirty = true;
                self.status = ui::tf!("rules_removed", n).into();
            }
            _ => {}
        }
    }

    pub(crate) fn menu_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let menu_was_at = self.menu_at.take();
        self.menu_sub = None;
        self.menu_rib = None;
        // The colour grid of the Format menu's Tab Color row: the colour is put on the tab of
        // the shown sheet at once
        if let Some(c) = id.strip_prefix("fm-tabcolor:") {
            self.sheet_menu_at = Some(self.active);
            match c {
                "top" => self.set_tab_color("no_colour"),
                "more" => {
                    let cur = self.sheet().tab_color.clone().map(|h| h.trim_start_matches("FF").to_string());
                    self.open_color_dlg("tab-color-rgb", cur);
                }
                hex => {
                    self.add_recent_color(hex);
                    self.set_tab_color(&format!("#{hex}"));
                }
            }
            cx.notify();
            return;
        }
        match id {
            // The Format button's menu (the sheet's own commands work on the shown sheet)
            "fm-rename" | "fm-move" | "fm-tabcolor" | "fm-protect" | "fm-hide-sheet"
            | "fm-show-sheet" => {
                self.sheet_menu_at = Some(self.active);
                let v = match id {
                    "fm-rename" => "rename",
                    "fm-move" => "move_copy",
                    "fm-tabcolor" => "tab_colour",
                    "fm-hide-sheet" => "hide",
                    "fm-show-sheet" => "unhide",
                    _ if self.sheet().protected => "unprotect_sheet",
                    _ => "protect_sheet",
                };
                self.pick_kind = "sheet-menu";
                self.sheet_menu_action(v);
            }
            "fm-hide-rows" => self.hide_lines("hide-rows"),
            "fm-hide-cols" => self.hide_lines("hide-cols"),
            "fm-show-rows" => self.hide_lines("unhide-rows"),
            "fm-show-cols" => self.hide_lines("unhide-cols"),
            "fm-lock" => self.run_cmd("cell-lock", cx),
            "fm-cells" => self.run_cmd("cell-format", cx),
            "cut" => self.a_cut(&ui::Cut, window, cx),
            "copy" => self.a_copy(&ui::Copy, window, cx),
            "paste" => self.a_paste(&ui::Paste, window, cx),
            // 図形の専用メニュー(実体は main.rs の shape_menu_action)
            "sh-cut" | "sh-copy" | "sh-paste" | "sh-del" | "sh-front" | "sh-forward"
            | "sh-backward" | "sh-back" | "sh-rot-r" | "sh-rot-l" | "sh-flip-h"
            | "sh-flip-v" | "sh-save" | "sh-settings" | "sh-points" => {
                self.shape_menu_action(id)
            }
            "sh-b-union" => self.shapes_boolean(book::BoolOp::Union),
            "sh-b-inter" => self.shapes_boolean(book::BoolOp::Intersect),
            "sh-b-sub" => self.shapes_boolean(book::BoolOp::Subtract),
            "sh-al-l" | "sh-al-c" | "sh-al-r" | "sh-al-t" | "sh-al-m" | "sh-al-b"
            | "sh-dist-h" | "sh-dist-v" => self.shape_align(id),
            "fill-down" | "fill-right" | "fill-up" | "fill-left" | "fill-series" | "dir-ltr" | "dir-rtl" | "dir-sheet"
            | "cond-clear" | "cond-clear-sheet" | "cfq-formula" => {
                self.pick_plain(id, cx);
            }
            id if id.starts_with("cfp-") || id.starts_with("cfg-") => self.pick_plain(id, cx),
            "sort-custom" => {
                self.commit();
                self.open_sort_dlg();
            }
            "ps-dialog" => self.open_paste_special(),
            "phonetic-show" | "phonetic-edit" | "phonetic-dlg" => self.run_cmd(id, cx),
            // One of the twelve kinds of the Paste Special window, pasted at once
            id if id.starts_with("ps-w") => {
                if let Ok(k) = id["ps-w".len()..].parse::<usize>() {
                    self.close_menus();
                    self.paste_special_ok(crate::pastedlg::PasteDlg { what: k, op: 0, skip_blanks: false, transpose: false }, cx);
                }
            }
            "ps-values" => self.paste_special("values", cx),
            "ps-formulas" => self.paste_special("formulas", cx),
            "ps-formats" => self.paste_special("formats", cx),
            "ps-transpose" => self.paste_special("transpose", cx),
            // 消去。右クリックの「消去 ▸」とリボンの一覧が同じ処理を使う
            "clear-all" => self.run_cmd("clear-all", cx),
            "clear-text" => self.run_cmd("clear-formulas_and_values", cx),
            "clear-fmt" => self.run_cmd("clear-formats", cx),
            "clear-comment" => self.run_cmd("clear-comment", cx),
            "clear-link" => self.run_cmd("clear-link", cx),
            "insrow" => {
                if !self.large_line_cmd(true, true) {
                    self.whole_lines(true, true);
                }
            }
            "delrow" => {
                if !self.large_line_cmd(false, true) {
                    self.whole_lines(false, true);
                }
            }
            "inscol" => {
                if !self.large_line_cmd(true, false) {
                    self.whole_lines(true, false);
                }
            }
            "delcol" => {
                if !self.large_line_cmd(false, false) {
                    self.whole_lines(false, false);
                }
            }
            "sort-asc" | "sort-desc" => self.sort_active(id == "sort-asc"),
            "sort-fill-top" | "sort-font-top" => self.sort_color_top(id == "sort-fill-top"),
            id if id.starts_with("subt-") => self.set_subtotal_kind(&id["subt-".len()..]),
            // 選んだ値で絞り込む = その列で「選んだ値以外」を隠す
            // (オートフィルタの1操作。▼で選び直せる)
            "filter-set" => {
                let p = self.cursor;
                // The text the value list shows for the cell (a number with its format)
                let v = crate::filtio::filter_text(self.shown_cell(p).as_deref(), self.book.date1904);
                if !self.focus_filter_at(p) {
                    self.run_cmd("setfilter", cx);
                }
                if self.auto_filter.is_none() {
                    return; // 張れなかった(空の表)。理由は setfilter が言っている
                }
                let (vals, _) = self.filter_values(p.col);
                let hide: std::collections::BTreeSet<String> =
                    vals.into_iter().map(|(s, _)| s).filter(|s| *s != v).collect();
                let f = self.auto_filter.as_mut().unwrap();
                if hide.is_empty() {
                    f.hide.remove(&p.col);
                } else {
                    f.hide.insert(p.col, hide);
                }
                self.sync_filter_hidden();
                let label = if v.is_empty() { ui::t!("blank").to_string() } else { v };
                self.status = ui::tf!("showing_only_change_header", label).into();
            }
            "filter-clear" => self.run_cmd("clear-filter", cx),
            "numfmt-more" => self.open_numfmt(),
            "reapply" => self.filter_reapply_now(),
            // セル単位のシフト(挿入・削除)。リボンの一覧と同じ処理
            "inscell-right" | "inscell-down" | "delcell-left" | "delcell-up" => {
                self.run_cmd(id, cx)
            }
            "cond-neg" => {
                self.commit();
                self.checkpoint();
                let range = self.sel_rect();
                self.book.sheets[self.active].cond.insert(0, book::CondRule {
                    range,
                    kind: book::CondKind::Cmp(book::CondOp::Lt, 0.0),
                    look: book::CondLook {
                        color: Some("C00000".into()),
                        ..Default::default()
                    },
                });
                self.dirty = true;
                self.status = ui::tf!("values_below_0_shown", range.0.a1(), range.1.a1()).into();
            }
            "cond-gt" => {
                self.commit();
                self.prompt = Some(("cond-gt", Editor::new("")));
            }
            "cond-lt" => {
                self.commit();
                self.prompt = Some(("cond-lt", Editor::new("")));
            }
            "cond-between" => {
                self.commit();
                self.prompt = Some(("cond-between", Editor::new("")));
            }
            "cond-text" => {
                self.commit();
                self.prompt = Some(("cond-text", Editor::new("")));
            }
            "cond-top" | "cond-bottom" => {
                let bottom = id == "cond-bottom";
                self.commit();
                self.prompt = Some((
                    if bottom { "cond-bottom" } else { "cond-top" },
                    Editor::new("10"),
                ));
            }
            // パネルの要らない規則はその場で掛ける
            // 第2版: バー/スケール/アイコン(範囲の最小〜最大が物差し)
            "cond-bar" | "cond-scale" | "cond-icons" => self.cond_visual(id),
            "cond-manage" => self.open_cf_manager(),
            "cond-new" => {
                self.commit();
                self.open_cf_edit(None, None);
            }
            "cond-dup" | "cond-uniq" | "cond-avg-above" | "cond-avg-below" => {
                self.commit();
                self.checkpoint();
                let range = self.sel_rect();
                use book::{CondKind, CondLook, CondRule};
                let (kind, color, fill, said) = match id {
                    "cond-dup" => (
                        CondKind::Dup(false),
                        Some("9C0006".to_string()),
                        Some("FFC7CE".to_string()),
                        ui::t!("duplicate_values_shown_red").to_string(),
                    ),
                    "cond-uniq" => (
                        CondKind::Dup(true),
                        None,
                        Some("E2EFDA".to_string()),
                        ui::t!("unique_values_filled").to_string(),
                    ),
                    "cond-avg-above" => (
                        CondKind::Avg(false),
                        None,
                        Some("E2EFDA".to_string()),
                        ui::t!("above_average_values_filled").to_string(),
                    ),
                    _ => (
                        CondKind::Avg(true),
                        None,
                        Some("FCE4D6".to_string()),
                        ui::t!("below_average_values_filled").to_string(),
                    ),
                };
                self.book.sheets[self.active]
                    .cond
                    .push(CondRule {
                        range,
                        kind,
                        look: CondLook { color, fill, ..Default::default() },
                    });
                self.dirty = true;
                self.status =
                    format!("{}:{} — {}", range.0.a1(), range.1.a1(), said).into();
            }
            // 見出しの右クリック: 行・列の非表示と再表示
            "hide-rows" | "hide-cols" | "unhide-rows" | "unhide-cols" => self.hide_lines(id),
            // 見出しの右クリック: 幅・高さの数値指定(選んだ列・行ぶん)
            "colw" => {
                // The dialog speaks Excel's digits, as Excel's does
                let basis = self.book.col_basis;
                // The current width, also when the column has the sheet's default width
                let cur = self
                    .sheet()
                    .col_xlsx_to_write(self.cursor.col, &basis)
                    .or_else(|| self.sheet().default_col_xlsx_to_write(&basis))
                    .map(|w| format!("{w:.2}"))
                    .unwrap_or_default();
                self.prompt = Some(("col-width", Editor::new(&cur)));
            }
            "rowh" => {
                let cur = self
                    .sheet()
                    .row_height
                    .get(&self.cursor.row)
                    .copied()
                    .or(self.sheet().default_row_height)
                    .unwrap_or(book::DEFAULT_ROW_PT);
                // The box shows the current height, also when the row has the default one
                let cur = format!("{cur:.1}");
                self.prompt = Some(("row-height", Editor::new(&cur)));
            }
            "picklist" => self.open_pick_list(),
            "defname" => {
                self.commit();
                self.prompt = Some(("name", Editor::new("")));
            }
            // コメントの一覧の板(ブック全体)。並べ替えと跳び先はこの板が持つ
            "comment-list" => {
                self.comment_list = match self.comment_list {
                    Some(_) => None,
                    None => Some(CommentList::default()),
                };
                self.left_open = self.comment_list.is_some();
                self.sp.open = false;
                self.status = if self.comment_list.is_some() {
                    ui::t!("comment_list_opened_whole").into()
                } else {
                    ui::t!("comment_list_closed").into()
                };
            }
            // コメントの筋に返信を足す(本家の「返信を追加」)
            "comment-reply" => {
                self.commit();
                if !self.sheet().comments.contains_key(&self.cursor) {
                    self.status = ui::t!("cell_no_comment").into();
                    return;
                }
                self.prompt = Some(("comment-reply", Editor::new("")));
            }
            // 解決の印を入切する。**筋ごと**に立つ(返信1つだけは解決できない)
            "comment-done" => {
                self.commit();
                let p = self.cursor;
                if !self.sheet().comments.contains_key(&p) {
                    self.status = ui::t!("cell_no_comment").into();
                    return;
                }
                self.checkpoint();
                let th = self.book.sheets[self.active].comments.get_mut(&p).unwrap();
                th.done = !th.done;
                let now = th.done;
                self.dirty = true;
                self.status = if now {
                    ui::t!("marked_resolved").into()
                } else {
                    ui::t!("resolved_mark_removed").into()
                };
            }
            "co-addcomment" => {
                self.commit();
                // 打ち直すのは**筋の頭の文**(返信は別の口で足す)
                let cur = self
                    .sheet()
                    .comments
                    .get(&self.cursor)
                    .map(|t| t.text().to_string())
                    .unwrap_or_default();
                self.prompt = Some(("comment", Editor::new(&cur)));
            }
            "hyperlink" => self.open_link_dlg(),
            "fmtcells" => {
                // メニューの出ていた場所の近くに小窓を開く
                self.fmt_panel = Some(menu_was_at.unwrap_or((self.head_w_full() + 24.0, ROW_H + 24.0)));
            }
            "freeze" => self.run_cmd("freeze", cx),
            // Euro-Office's freeze entry: it freezes at the cursor, or unfreezes when frozen
            "freeze-ctx" => {
                self.pick_kind = "freeze";
                self.apply_pick(if self.frozen.is_some() { "unfreeze" } else { "freeze_cursor_rows_above" }, cx);
            }
            // Select in a table: row, entire column (header to total), column data, table
            "tsel-row" | "tsel-col" | "tsel-data" | "tsel-all" => self.table_select(id),
            // 数値の書式・関数はリボンと同じ配線を通す
            "comma" | "currency" | "percents" | "digit-inc" | "digit-dec"
            | "sum" | "average" | "count" | "max" | "min" | "insert-function" => self.run_cmd(id, cx),
            _ => {}
        }
        cx.notify();
    }

    /// 第2版の条件付き書式: バー/スケール/アイコン(範囲の最小〜最大が物差し)
    pub(crate) fn cond_visual(&mut self, id: &str) {
        self.commit();
        self.checkpoint();
        let range = self.sel_rect();
        use book::{CondKind, CondLook, CondRule};
        let (kind, said) = match id {
            "cond-bar" => (
                CondKind::Bar("638EC6".into()),
                ui::t!("data_bars_added_bar").to_string(),
            ),
            "cond-scale" => (
                CondKind::Scale("F8696B".into(), Some("FFEB84".into()), "63BE7B".into()),
                ui::t!("colour_scale_applied_low").to_string(),
            ),
            _ => (
                CondKind::Icons("3Arrows".into()),
                ui::t!("three_arrows_added_low").to_string(),
            ),
        };
        self.book.sheets[self.active]
            .cond
            .push(CondRule { range, kind, look: CondLook::default() });
        self.dirty = true;
        self.status = format!("{}:{} — {}", range.0.a1(), range.1.a1(), said).into();
    }

    /// 子メニューの中身 (id, 名前, 押せるか)。
    /// **並びと名前は Euro-Office に合わせ、未実装は灰色**(リボンと同じ方針)。
    pub(crate) fn menu_sub_entries(&self, sub: &str) -> Vec<(&'static str, &'static str, bool)> {
        match sub {
            "cf-val" | "cf-avg" | "cf-txt" | "cf-date" | "cf-blank" | "cf-dup" => {
                use crate::cfdlg::{Cat, CFP};
                let ci = match sub {
                    "cf-val" => 0, "cf-avg" => 2, "cf-txt" => 3, "cf-date" => 4, "cf-blank" => 5, _ => 6,
                };
                let cat = [Cat::Value, Cat::TopBottom, Cat::Average, Cat::Text, Cat::Time, Cat::Blanks, Cat::Dup][ci];
                cat.rules().into_iter().enumerate().map(|(r, l)| (CFP[ci][r], l, true)).collect()
            }
            "cf-tb" => vec![
                ("cfp-1-0", ui::t!("cfm_top_items"), true),
                ("cfp-1-0p", ui::t!("cfm_top_pct"), true),
                ("cfp-1-1", ui::t!("cfm_bottom_items"), true),
                ("cfp-1-1p", ui::t!("cfm_bottom_pct"), true),
            ],
            "cf-clr" => vec![
                ("cond-clear", ui::t!("cfm_clear_sel"), true),
                ("cond-clear-sheet", ui::t!("cfm_clear_sheet"), true),
            ],
            "tsel" => vec![
                ("tsel-row", ui::t!("ctx_sel_row"), true),
                ("tsel-col", ui::t!("ctx_sel_col"), true),
                ("tsel-data", ui::t!("ctx_sel_data"), true),
                ("tsel-all", ui::t!("ctx_sel_table"), true),
            ],
            "ins" => vec![
                ("inscell-right", ui::t!("ctx_shift_right"), self.shift_allowed(true)),
                ("inscell-down", ui::t!("ctx_shift_down"), self.shift_allowed(false)),
                ("insrow", ui::t!("ctx_entire_row"), self.lines_allowed(true)),
                ("inscol", ui::t!("ctx_entire_col"), self.lines_allowed(false)),
            ],
            "del" => vec![
                ("delcell-left", ui::t!("ctx_shift_left"), self.shift_allowed(true)),
                ("delcell-up", ui::t!("ctx_shift_up"), self.shift_allowed(false)),
                ("delrow", ui::t!("ctx_entire_row"), self.lines_allowed(true)),
                ("delcol", ui::t!("ctx_entire_col"), self.lines_allowed(false)),
            ],
            // Row height and column width of the headings' menu (Euro-Office)
            "rowh-sub" => vec![
                ("autofit-row", ui::t!("ctx_auto_row"), true),
                ("rowh", ui::t!("ctx_custom_row"), true),
            ],
            "colw-sub" => vec![
                ("autofit-col", ui::t!("ctx_auto_col"), true),
                ("colw", ui::t!("ctx_custom_col"), true),
            ],
            // The Format button's Hide and Show (rows, columns, sheet)
            "fm-hide" => vec![
                ("fm-hide-rows", ui::t!("rp_rows"), true),
                ("fm-hide-cols", ui::t!("rp_columns"), true),
                ("fm-hide-sheet", ui::t!("fm_sheet"), self.book.sheets.iter().filter(|s| !s.hidden).count() > 1),
            ],
            "fm-show" => vec![
                ("fm-show-rows", ui::t!("rp_rows"), true),
                ("fm-show-cols", ui::t!("rp_columns"), true),
                ("fm-show-sheet", ui::t!("sheets"), self.book.sheets.iter().any(|s| s.hidden)),
            ],
            // 図形の配置(重なり順)と回転
            "sh-order" => vec![
                ("sh-front", ui::t!("ctx_front"), true),
                ("sh-forward", ui::t!("ctx_forward"), true),
                ("sh-backward", ui::t!("ctx_backward"), true),
                ("sh-back", ui::t!("ctx_back"), true),
                // Euro-Office puts Group and Ungroup here; shapes cannot be grouped yet
                ("sh-group", ui::t!("ctx_group"), false),
                ("sh-ungroup", ui::t!("ctx_ungroup"), false),
            ],
            "sh-rotate" => vec![
                ("sh-rot-r", ui::t!("ctx_rot_cw"), true),
                ("sh-rot-l", ui::t!("ctx_rot_ccw"), true),
                ("sh-flip-v", ui::t!("ctx_flip_v"), true),
                ("sh-flip-h", ui::t!("ctx_flip_h"), true),
            ],
            // Euro-Office's Merge shapes: union, combine, fragment, intersect, subtract
            "sh-bool" => vec![
                ("sh-b-union", ui::t!("ctx_union"), true),
                ("sh-b-combine", ui::t!("ctx_combine"), false),
                ("sh-b-fragment", ui::t!("ctx_fragment"), false),
                ("sh-b-inter", ui::t!("ctx_intersect"), true),
                ("sh-b-sub", ui::t!("ctx_subtract"), true),
            ],
            // Left, centre, right, top, middle and bottom, then the two distributions
            "sh-align" => {
                let n = self.shape_sel.is_some() as usize + self.shape_multi.len();
                vec![
                    ("sh-al-l", ui::t!("ctx_al_left"), n >= 2),
                    ("sh-al-c", ui::t!("ctx_al_center"), n >= 2),
                    ("sh-al-r", ui::t!("ctx_al_right"), n >= 2),
                    ("sh-al-t", ui::t!("ctx_al_top"), n >= 2),
                    ("sh-al-m", ui::t!("ctx_al_middle"), n >= 2),
                    ("sh-al-b", ui::t!("ctx_al_bottom"), n >= 2),
                    ("sh-dist-h", ui::t!("ctx_dist_h"), n >= 3),
                    ("sh-dist-v", ui::t!("ctx_dist_v"), n >= 3),
                ]
            }
            "clr" => vec![
                // 本家の消去は5択(すべて/テキスト/書式/コメント/ハイパーリンク)
                ("clear-all", ui::t!("ctx_clear_all"), true),
                ("clear-text", ui::t!("ctx_clear_text"), true),
                ("clear-fmt", ui::t!("ctx_clear_format"), true),
                ("clear-comment", ui::t!("ctx_clear_comments"), !self.sheet().comments.is_empty()),
                ("clear-link", ui::t!("ctx_clear_links"), !self.sheet().links.is_empty()),
            ],
            // 本家の合計行のセル右の▼と同じ8択(SUBTOTAL の集計番号)
            "subtotal" => vec![
                ("subt-9", "sum", true),
                ("subt-1", "average", true),
                ("subt-3", "count", true),
                ("subt-4", "maximum", true),
                ("subt-5", "minimum", true),
                ("subt-7", "stddev", true),
                ("subt-10", "variance", true),
                ("subt-none", "なし(式を消す)", true),
            ],
            "sort" => {
                let f = self.sheet().get(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
                vec![
                    ("sort-asc", ui::t!("ctx_asc"), true),
                    ("sort-desc", ui::t!("ctx_desc"), true),
                    ("sort-fill-top", ui::t!("ctx_sort_cell_color"), f.fill.is_some()),
                    ("sort-font-top", ui::t!("ctx_sort_font_color"), f.color.is_some()),
                    // Euro-Office's custom sort opens the Sort window
                    ("sort-custom", ui::t!("ctx_custom_sort"), true),
                ]
            }
            "filter" => vec![
                ("filter-set", ui::t!("ctx_filter_value"), true),
                // Euro-Office's filters by cell colour and font colour are not made yet
                ("filter-fill", ui::t!("ctx_filter_cell_color"), false),
                ("filter-font", ui::t!("ctx_filter_font_color"), false),
                ("filter-clear", ui::t!("ctx_filter_clear"), self.auto_filter.is_some()),
            ],
            "pastesp" => vec![
                ("ps-dialog", ui::t!("paste_special"), true),
                ("ps-values", "値だけ(Ctrl+Shift+V)", true),
                ("ps-formulas", "式をそのまま(ずらさない)", true),
                ("ps-formats", "書式だけ", self.clip_cells.is_some()),
                ("ps-transpose", "行と列を入れ替えて(値を)", true),
            ],
            "numfmt" => vec![
                ("comma", "桁区切り(1,000)", true),
                ("currency", "通貨(¥)", true),
                ("percents", "パーセント(%)", true),
                ("digit-inc", "小数を増やす", true),
                ("digit-dec", "小数を減らす", true),
                ("numfmt-more", "その他の表示形式…", true),
            ],
            _ => vec![],
        }
    }

    pub(crate) fn a_context_menu(&mut self, _: &ui::ContextMenu, _: &mut Window, cx: &mut Context<Self>) {
        // キーボードから: カーソルのセルのそば(セルが画面の外なら左上)に出す
        let (x, y) = self
            .cell_origin_px(self.cursor)
            .map(|(x, y)| (x + 16.0, y + 16.0))
            .unwrap_or((self.head_w_full() + 16.0, ROW_H + 16.0));
        self.menu_at = Some((x, y));
        self.menu_sub = None;
        cx.notify();
    }

    /// 名前ボックスの Enter。番地(B12)・範囲(A1:C9)・定義済みの名前なら
    /// そこへ飛ぶ。知らない名前なら**いまの選択に名前を付ける**(Excel と同じ)
    pub(crate) fn commit_name_box(&mut self) {
        let Some(ed) = self.name_edit.take() else { return };
        let t = ed.text().trim().to_string();
        if std::mem::take(&mut self.zoom_typing) {
            // The Zoom box of the View tab: a number, with or without the percent sign
            if let Ok(p) = t.trim_end_matches('%').trim().parse::<u32>() {
                let p = p.clamp(10, 500);
                self.zoom = p as f32 / 100.0;
            }
            return;
        }
        if t.is_empty() {
            return;
        }
        let up = t.to_uppercase();
        let jump = |this: &mut Self, a: Pos, b: Option<Pos>| {
            this.commit();
            this.cursor = a;
            this.anchor = b;
            this.sync_input();
            this.follow();
        };
        if let Some((a, b)) = up.split_once(':') {
            if let (Some(pa), Some(pb)) = (Pos::parse(a), Pos::parse(b)) {
                jump(self, pa, Some(pb));
                self.status = ui::tf!("selected_2", up).into();
                return;
            }
        }
        if let Some(p) = Pos::parse(&up) {
            jump(self, p, None);
            self.status = ui::tf!("moved", p.a1()).into();
            return;
        }
        // 定義済みの名前ならそこへ
        if let Some(r) = self
            .sheet()
            .names
            .iter()
            .find(|d| d.name.eq_ignore_ascii_case(&t))
            .cloned()
        {
            let up = r.range.to_uppercase();
            if let Some((a, b)) = up.split_once(':') {
                if let (Some(pa), Some(pb)) = (Pos::parse(a), Pos::parse(b)) {
                    jump(self, pa, Some(pb));
                    self.status = ui::tf!("selected_name", t, up).into();
                    return;
                }
            }
            if let Some(p) = Pos::parse(&up) {
                jump(self, p, None);
                self.status = ui::tf!("moved_name", t, up).into();
                return;
            }
        }
        // 新しい名前 = いまの選択に付ける
        let range = if self.anchor.is_some() {
            let (a, b) = self.sel_rect();
            format!("{}:{}", a.a1(), b.a1())
        } else {
            self.cursor.a1()
        };
        self.checkpoint();
        self.sheet_mut().names.push(book::DefinedName::new(t.clone(), range.clone()));
        self.dirty = true;
        self.status = ui::tf!("assigned_name_recall_name", t, range).into();
    }

    /// 式の直入力の支援。=を打っている間だけ:
    /// - 打ちかけの関数名(2字以上)には**補完の一覧**(セルの下。押すと入る)
    /// - 開いた括弧の中では、**いま打っている引数のヒント**をステータスバーに
    pub(crate) fn formula_assist(&mut self) {
        let t = self.input.text().to_string();
        if !t.starts_with('=') {
            if self.pick_kind == "fn-complete" {
                self.pick = None;
                self.pick_note = None;
            }
            return;
        }
        let cur = self.input.cursor().min(t.len());
        // --- 補完: カーソルの直前の識別子(英字はじまり・2字以上) ---
        let token: String = {
            let rev: String = t[..cur]
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
                .collect();
            rev.chars().rev().collect()
        };
        let mut showed = false;
        if token.len() >= 2 && token.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            let up = token.to_uppercase();
            // The function whose whole name was typed comes first (=sum shows SUM),
            // then the longer names that start with it
            let mut cands: Vec<String> = funcs::FUNCS
                .iter()
                .filter(|f| f.name.starts_with(&up) && f.name != up)
                .map(|f| f.name.to_string())
                .take(12)
                .collect();
            if funcs::FUNCS.iter().any(|f| f.name == up) {
                cands.insert(0, up.clone());
                cands.truncate(12);
            }
            if !cands.is_empty() {
                if let Some((x, y)) = self.cell_origin_px(self.cursor) {
                    let h = self.row_px(self.cursor.row);
                    // Each typed character starts the choice over
                    self.pick_kbd = false;
                    self.pick_sel = 0;
                    self.pick_kind = "fn-complete";
                    // 関数名は式に打ち込む字そのもの — **絶対に訳さない**
                    self.pick = Some((plain(cands), (x, y + h)));
                    showed = true;
                }
            }
        }
        if !showed && self.pick_kind == "fn-complete" {
            self.pick = None;
            self.pick_note = None;
        }
        // --- 引数のヒント: いちばん内側の閉じていない関数と、何番目の引数か ---
        let mut stack: Vec<(String, usize)> = Vec::new();
        let mut in_str = false;
        let mut ident = String::new();
        for ch in t[..cur].chars() {
            match ch {
                '"' => in_str = !in_str,
                _ if in_str => {}
                '(' => {
                    stack.push((ident.to_uppercase(), 0));
                    ident.clear();
                }
                ')' => {
                    stack.pop();
                    ident.clear();
                }
                ',' => {
                    if let Some((_, n)) = stack.last_mut() {
                        *n += 1;
                    }
                    ident.clear();
                }
                c if c.is_ascii_alphanumeric() || c == '.' => ident.push(c),
                _ => ident.clear(),
            }
        }
        if let Some((name, argi)) = stack.last() {
            if let Some(f) = funcs::FUNCS.iter().find(|f| f.name == name) {
                let hint = f
                    .arg_desc()
                    .get(*argi)
                    .or(f.arg_desc().last())
                    .copied()
                    .unwrap_or("");
                let names = parse_fn_args(f.args());
                let arg_name = names
                    .get(*argi)
                    .or(names.last())
                    .map(|(n, _)| n.clone())
                    .unwrap_or_default();
                self.status =
                    format!("{}{} — {}{}", f.name, f.args(), arg_name, hint).into();
            }
        }
    }

    /// 「関数を挿入」の次へ = 選んだ関数の**引数の画面**へ進む(本家の第2段)
    pub(crate) fn fn_next(&mut self) {
        let Some(d) = self.fn_dlg.take() else { return };
        let list = fn_filtered(d.search.text(), d.group);
        let Some(f) = list.get(d.sel.min(list.len().saturating_sub(1))).copied() else {
            self.status = ui::t!("no_function_matches").into();
            return;
        };
        self.open_fn_args(f);
    }

    /// Opens the Function Arguments window for a function
    pub(crate) fn open_fn_args(&mut self, f: &'static funcs::FnInfo) {
        let names = parse_fn_args(f.args());
        let eds = (0..names.len()).map(|_| Editor::new("")).collect();
        self.fn_args = Some(FnArgs {
            f,
            names,
            eds,
            focus: 0,
            result: String::new(),
            arg_results: Vec::new(),
            pick_from: None,
        });
        self.fn_args_recalc();
        self.status = ui::t!(
            "function_arguments_tab_next")
        .into();
    }

    /// 引数の画面の中身から式の文字を組む(埋めた欄まで)
    pub(crate) fn fn_args_formula(&self) -> Option<String> {
        let a = self.fn_args.as_ref()?;
        let vals: Vec<String> = a.eds.iter().map(|e| e.text().trim().to_string()).collect();
        let mut last = 0;
        for (i, v) in vals.iter().enumerate() {
            if !v.is_empty() {
                last = i + 1;
            }
        }
        Some(format!("{}({})", a.f.name, vals[..last].join(", ")))
    }

    /// 関数の結果の下見。**表の複製**の空きセルで計算する(ゴールシークと
    /// 同じ流儀 — 本物の表は触らない)
    pub(crate) fn fn_args_recalc(&mut self) {
        let Some(fstr) = self.fn_args_formula() else { return };
        let mut s = self.sheet().clone();
        let (rows, _) = s.extent();
        let p = Pos::new(rows + 2, 0);
        s.set(p, Cell::input(&format!("={fstr}")));
        recalc(&mut s);
        let out = s.get(p).map(|c| c.value.display()).unwrap_or_default();
        // The value of each box: a range as {a, b; c, d}, anything else worked out as a formula
        let texts: Vec<String> = self.fn_args.as_ref().map(|a| a.eds.iter().map(|e| e.text().trim().to_string()).collect()).unwrap_or_default();
        let mut each = Vec::new();
        for t in &texts {
            if t.is_empty() {
                each.push(String::new());
                continue;
            }
            let range = t.replace('$', "");
            let range = range.split_once(':').and_then(|(x, y)| Some((Pos::parse(x.trim())?, Pos::parse(y.trim())?)));
            if let Some((a, b)) = range {
                let (r0, r1, c0, c1) = (a.row.min(b.row), a.row.max(b.row), a.col.min(b.col), a.col.max(b.col));
                let rows: Vec<String> = (r0..=r1.min(r0 + 4)).map(|r| {
                    (c0..=c1.min(c0 + 4)).map(|c| s.get(Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default())
                        .collect::<Vec<_>>().join(", ")
                }).collect();
                let more = if r1 > r0 + 4 || c1 > c0 + 4 { "; ..." } else { "" };
                each.push(format!("{{{}{more}}}", rows.join("; ")));
                continue;
            }
            let q = Pos::new(rows + 3, 0);
            s.set(q, Cell::input(&format!("={t}")));
            recalc(&mut s);
            each.push(s.get(q).map(|c| c.value.display()).unwrap_or_default());
        }
        if let Some(a) = &mut self.fn_args {
            a.result = out;
            a.arg_results = each;
        }
    }

    /// 引数の画面の OK。組んだ式をセルへ(編集中ならカーソルに差し込み)
    pub(crate) fn fn_args_ok(&mut self) {
        let Some(fstr) = self.fn_args_formula() else {
            self.fn_args = None;
            return;
        };
        if let Some(a) = self.fn_args.take() {
            fn_note_used(a.f.name);
        }
        if self.editing() || self.edit_armed {
            self.input.insert(&fstr);
        } else {
            self.input = Editor::new(&format!("={fstr}"));
            let end = self.input.text().len();
            self.input.move_to(end, false);
        }
        self.edit_armed = true;
        self.status = ui::t!("formula_inserted_enter_confirm").into();
    }

    /// F2 = このセルを編集(次の打鍵が**追記**になる。Excel と同じ)
    pub(crate) fn a_edit_cell(&mut self, _: &ui::EditCell, _: &mut Window, cx: &mut Context<Self>) {
        if self.prompt.is_some() {
            return;
        }
        // F2 gives the editor the focus: typed-over entry becomes edit mode (arrows move the caret)
        self.edit_enter = false;
        self.bar_edit = false;
        if !self.edit_armed {
            self.input.move_to(self.input.text().len(), false);
        }
        self.edit_armed = true;
        self.status = ui::t!("editing_typing_appends_cell").into();
        cx.notify();
    }

    /// 元の表から、ある見出しの値の候補(重複は畳む。上限は自衛)。
    pub(crate) fn pivot_field_values(&self, pi: usize, field: &str) -> Vec<String> {
        let Some(d) = self.book.pivots.get(pi) else { return Vec::new() };
        let mut vals = pivot::labels(&self.book, d, &crate::py::pivot_spec(d), field);
        vals.truncate(1000);
        vals
    }

    /// ピボットの絞り込みの一覧(見出しの ▼)。☑ = 表示、☐ = 隠す。
    /// 組み直しては出し直す(クリックのたび)
    pub(crate) fn pivot_filter_pick(&mut self) {
        let Some((pi, field, hidden)) = self.pivot_flt.clone() else { return };
        // 値の候補は元の表から(重複は畳む。上限は自衛)
        let vals = self.pivot_field_values(pi, &field);
        if vals.is_empty() {
            return;
        }
        // 値は帳票の中身 — 訳さない。入切の印は見出しにだけ付ける
        let mut items: Vec<(String, String)> = vals
            .iter()
            .map(|v| {
                let label =
                    if hidden.contains(v) { format!("☐ {v}") } else { format!("☑ {v}") };
                (v.clone(), label)
            })
            .collect();
        items.extend(menu(&[
            ui::item!("apply_filter"),
            ui::item!("show_everything_again"),
            ui::item!("filter_label"),
            ui::item!("filter_value"),
            ui::item!("group"),
            ui::item!("sort"),
        ]));
        let at = self.pop_anchor();
        let pname = self.book.pivots.get(pi).map(|d| d.name.clone()).unwrap_or_default();
        self.pick_note = Some(
            ui::tf!("filter_shown_hidden", pname, field).into(),
        );
        self.pick_kind = "pivot-filter-pick";
        self.pick = Some((items, at));
    }

    /// ピボットの聞き取りの一覧を(いまの控えから)組み直して開く。
    /// クリックのたびに呼ばれる — ✓ の付け外しはここで反映される
    /// 合計行のセルの集計のしかたを替える(=SUM/=SUBTOTAL → =SUBTOTAL(n, 範囲))。
    /// The table whose total row holds the cell `p`
    pub(crate) fn total_row_table(&self, p: Pos) -> Option<usize> {
        self.sheet().tables.iter().position(|t| t.totals && p.row == t.b.row && (t.a.col..=t.b.col).contains(&p.col))
    }

    pub(crate) fn set_subtotal_kind(&mut self, kind: &str) {
        let p = self.cursor;
        // In the total row of a table the function is chosen for any cell, also an empty one;
        // the range is the data of the column, and the numbers are the ones that skip hidden
        // rows (101…), as Excel and Euro-Office write them
        let in_total = self.total_row_table(p).map(|i| self.sheet().tables[i].clone());
        let f = match self.sheet().get(p).and_then(|c| c.formula.clone()) {
            Some(f) => f,
            None => match &in_total {
                Some(t) => {
                    let col = Pos::new(0, p.col).a1().trim_end_matches(char::is_numeric).to_string();
                    let from = t.a.row + u32::from(t.header) + 1;
                    format!("SUBTOTAL(109,{col}{from}:{col}{})", t.b.row)
                }
                None => return,
            },
        };
        // いまの式から範囲を取り出す(SUM(範囲) / SUBTOTAL(番号, 範囲))
        let inner = f
            .find('(')
            .and_then(|i| f.rfind(')').map(|j| &f[i + 1..j]))
            .unwrap_or("");
        let range = inner.split_once(',').map(|(_, r)| r).unwrap_or(inner).trim().to_string();
        let code = match (&in_total, kind.parse::<u32>()) {
            (Some(_), Ok(n)) if n <= 11 => (n + 100).to_string(),
            _ => kind.to_string(),
        };
        if range.is_empty() {
            self.status = ui::t!("not_read_range_formula").into();
            return;
        }
        self.commit();
        self.checkpoint();
        let mut cell = self.sheet().cell_or_line(p);
        if kind == "none" {
            cell.formula = None;
            cell.value = book::Value::Empty;
            self.book.sheets[self.active].set(p, cell);
            self.status = ui::t!("removed_total_formula_format").into();
        } else {
            let v = book::Cell::input(&format!("=SUBTOTAL({code},{range})"));
            cell.formula = v.formula;
            cell.value = v.value;
            self.book.sheets[self.active].set(p, cell);
            let name = match kind {
                "1" => ui::t!("average"),
                "3" => ui::t!("count"),
                "4" => ui::t!("maximum"),
                "5" => ui::t!("minimum"),
                "7" => ui::t!("stddev"),
                "10" => ui::t!("variance"),
                _ => ui::t!("sum"),
            };
            self.status =
                ui::tf!("changed_over_filtered_out", p.a1(), range, name).into();
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
    }

    /// スパークラインを置く(kind: spark=折れ線 / spark-col=縦棒 / spark-wl=勝ち負け)。
    /// その時の値で描く固定の絵 — データに追従しない(文言でそう言う)
    pub(crate) fn insert_sparkline(&mut self, kind: &str) {
        let (a, b) = self.sel_rect();
        let mut vals: Vec<f64> = Vec::new();
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                if let Some(cell) = self.sheet().get(Pos::new(r, c)) {
                    if let book::Value::Number(n) = cell.value {
                        vals.push(n);
                    }
                }
            }
        }
        if vals.len() < 2 {
            self.status = ui::t!("least_two_numbers_needed").into();
            return;
        }
        let (lo, hi) = vals
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        let n = vals.len();
        let (points, base): (Vec<(f32, f32)>, f32) = match kind {
            // 縦棒: 0 を物差しに入れて、底(0 の高さ)から棒を立てる
            "spark-col" => {
                let lo2 = lo.min(0.0);
                let hi2 = hi.max(0.0);
                let span = (hi2 - lo2).max(1e-9);
                let base = (1.0 - ((0.0 - lo2) / span)) as f32;
                (
                    vals.iter()
                        .enumerate()
                        .map(|(i, v)| {
                            (
                                (i as f32 + 0.5) / n as f32,
                                (1.0 - ((v - lo2) / span)) as f32,
                            )
                        })
                        .collect(),
                    base,
                )
            }
            // 勝ち負け: 符号だけ(正は上へ・負は下へ同じ長さ。0 は底のまま)
            "spark-wl" => (
                vals.iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let y = if *v > 0.0 { 0.1 } else if *v < 0.0 { 0.9 } else { 0.5 };
                        ((i as f32 + 0.5) / n as f32, y)
                    })
                    .collect(),
                0.5,
            ),
            // 折れ線(従来)
            _ => {
                let span = (hi - lo).max(1e-9);
                (
                    vals.iter()
                        .enumerate()
                        .map(|(i, v)| {
                            (
                                i as f32 / (n - 1) as f32,
                                (1.0 - ((v - lo) / span)) as f32,
                            )
                        })
                        .collect(),
                    0.0,
                )
            }
        };
        // 置き場所はいまのセル(選択の中なら右のセル)、大きさはそのセル
        let at = if (a.row..=b.row).contains(&self.cursor.row)
            && (a.col..=b.col).contains(&self.cursor.col)
        {
            Pos::new(a.row, b.col + 1)
        } else {
            self.cursor
        };
        self.checkpoint();
        let z = self.zoom.max(0.01);
        let (w, h) = ((self.col_px(at.col) - 2.0) / z, (self.row_px(at.row) - 2.0) / z);
        self.sheet_mut().shapes_new.push(book::SheetShape {
            at,
            width_px: w,
            height_px: h,
            kind: kind.into(),
            fill: None,
            line: Some("1B6E3C".into()),
            // 組でこしらえた点を、形の点(制御点は無し=折れ線)へ包む。
            // **包むのは一番外で1回** — 分岐ごとに包むと読みにくい
            points: points
                .into_iter()
                .map(|(x, y)| book::PathPoint::at(x, y))
                .collect(),
            base,
            ..Default::default()
        });
        self.dirty = true;
        let said = match kind {
            "spark-col" => ui::t!("column_sparkline"),
            "spark-wl" => ui::t!("win_loss_sparkline"),
            _ => ui::t!("line_sparkline"),
        };
        self.status = ui::tf!(
            "placed_fixed_picture_current",
            said, at.a1()
        )
        .into();
    }

    /// 重複の削除のパネル — 比べる列の入切と「先頭行は見出し」。
    pub(crate) fn dedup_pick(&mut self) {
        let Some((list, header)) = &self.dedup_pend else { return };
        let at = self.pop_anchor();
        // 列の名は帳票の見出しの字 — 訳さない。入切の印は見出しにだけ
        let mut items: Vec<(String, String)> = Vec::new();
        for (_, name, on) in list {
            items.push((
                name.clone(),
                format!("{} {}", if *on { "☑" } else { "☐" }, name),
            ));
        }
        // 下の2つは受け側(apply_pick)も同じ ui::t! で組み直して照合する —
        // 鍵と見出しを分けず、両端で同じ字にしておく
        let header_label = ui::t!("first_row_header_keep").to_string();
        items.push((
            header_label.clone(),
            format!("{} {}", if *header { "☑" } else { "☐" }, header_label),
        ));
        let del = format!("→ {}", ui::t!("delete"));
        items.push((del.clone(), del));
        self.pick_note = Some(ui::t!("remove_duplicates_columns_compare").into());
        self.pick_kind = "dedup-pick";
        self.pick = Some((items, at));
    }

    /// **スライサーの絞りを、繋いだピボットへ押し出す**(レポートの接続。
    /// 2026-08-21 の D群)。
    ///
    /// ピボットの絞りは「隠す値」で持っています。スライサーは逆に「選んだ値」
    /// なので、**その列に実際にある値から選んだ分を引いて**隠す値にします。
    /// 空の選択は素通しなので、隠す値も空にします。
    ///
    /// 見出しの字が繋いだピボットに無ければ、その1枚は飛ばします。元の表を
    /// 差し替えた後などに起こります — 黙って全部隠したピボットを作らないためです。
    pub(crate) fn slicer_push_to_pivots(&mut self, si: usize, cx: &mut Context<Self>) {
        let Some(sl) = self.slicers.get(si) else { return };
        if sl.pivots.is_empty() {
            return;
        }
        let col = sl.col;
        let sel = sl.sel.clone();
        let grain = sl.grain.clone();
        let names = sl.pivots.clone();
        let heading = self
            .sheet()
            .get(Pos::new(0, col))
            .map(|c| c.value.display())
            .unwrap_or_default();
        if heading.is_empty() {
            return;
        }
        let mut pressed = 0usize;
        for name in names {
            let Some(pi) = self.book.pivots.iter().position(|d| d.name == name) else { continue };
            // その見出しをピボットが使っていなければ触らない
            let in_use = {
                let d = &self.book.pivots[pi];
                d.rows_sel.contains(&heading) || d.cols_sel.contains(&heading)
            };
            if !in_use {
                continue;
            }
            // **値はピボットの元の表から集めます。** シート全体から集めると、
            // ピボットを置いた先の空欄まで「(空白)」として拾います
            // (2026-08-21 に試験で出ました)
            let (a, b) = self.book.pivots[pi].src;
            let Some(si2) = self.book.sheets.iter().position(|x| x.name == self.book.pivots[pi].source_sheet())
            else {
                continue;
            };
            let sh = &self.book.sheets[si2];
            let Some(c2) = (a.col..=b.col).find(|&c| {
                sh.get(Pos::new(a.row, c)).map(|x| x.value.display()).unwrap_or_default() == heading
            }) else {
                continue;
            };
            // ピボットの絞りは**生の値**で持ちます。粒(月・四半期・年)で
            // まとめているときは、選んだ束に入らない生の値を全部隠します
            let mut every: Vec<String> = (a.row + 1..=b.row)
                .map(|r| match sh.get(Pos::new(r, c2)).map(|x| x.value.display()) {
                    Some(v) if !v.is_empty() => v,
                    _ => ui::t!("pivot_blank").to_string(),
                })
                .collect();
            every.sort();
            every.dedup();
            let hide: Vec<String> = if sel.is_empty() {
                Vec::new()
            } else if grain.is_empty() {
                every.into_iter().filter(|v| !sel.contains(v)).collect()
            } else {
                let d1904 = self.book.date1904;
                every
                    .into_iter()
                    .filter(|v| {
                        let n = v.parse::<f64>().ok();
                        match crate::util::date_bucket(n, v, &grain, d1904) {
                            Some(b) => !sel.contains(&b),
                            None => true, // 日付として読めない行は隠す
                        }
                    })
                    .collect()
            };
            let mut d = self.book.pivots[pi].clone();
            d.hide.retain(|(f, _)| *f != heading);
            if !hide.is_empty() {
                d.hide.push((heading.clone(), hide));
            }
            self.spawn_pivot(d, Some(pi), cx);
            pressed += 1;
        }
        if pressed > 0 {
            self.status = ui::tf!("connected_pivottables_filtered_same", pressed).into();
        }
    }

    /// **日付の単位を次のものへ回す**(タイムライン)。
    ///
    /// 粒が変わると札の意味が変わるので、**選びは捨てます** — 「2026-08」を
    /// 選んだまま年に切り替えると、どの札にも当たらず全部消えます。
    pub(crate) fn slicer_cycle_grain(&mut self, cx: &mut Context<Self>) {
        // 順繰り: 値そのもの → 月 → 四半期 → 年 → 値そのもの
        let grains = crate::util::slicer_grains();
        let Some(sl) = self.slicers.get_mut(self.slicer_sel) else { return };
        let next_of = match grains.iter().position(|(k, _)| *k == sl.grain) {
            Some(i) if i + 1 < grains.len() => grains[i + 1].0,
            Some(_) => "",
            None => grains[0].0,
        };
        let k = next_of;
        sl.grain = k.to_string();
        sl.sel.clear();
        let grain = crate::util::slicer_grain_label(k);
        self.status = if k.is_empty() {
            ui::t!("listing_values_themselves_filter").into()
        } else {
            ui::tf!("grouping_dates_filter_cleared", grain).into()
        };
        self.slicer_push_to_pivots(self.slicer_sel, cx);
    }

    /// **レポートの接続** — このスライサーをどのピボットにつなぐかを選ぶ一覧。
    pub(crate) fn slicer_refs_pick(&mut self) {
        let Some(sl) = self.slicers.get(self.slicer_sel) else {
            self.status = ui::t!("select_slicer_first").into();
            return;
        };
        if self.book.pivots.is_empty() {
            self.status =
                ui::t!("workbook_no_pivottable_make").into();
            return;
        }
        let joint = sl.pivots.clone();
        let at = self.pop_anchor();
        // 鍵はピボットの名前。印は見出しにだけ付ける(照合は鍵で)
        let items: Vec<(String, String)> = self
            .book
            .pivots
            .iter()
            .map(|d| {
                let on = joint.contains(&d.name);
                (d.name.clone(), format!("{} {}", if on { "☑" } else { "☐" }, d.name))
            })
            .collect();
        self.pick_note =
            Some(ui::t!("filtering_slicer_filters_connected").into());
        self.pick_kind = "slicer-refs";
        self.pick = Some((items, at));
    }

    /// **おすすめのピボットを並べる。**候補が1つでもあれば真を返します。
    ///
    /// 候補の作り方は `util::pivot_suggestions` に純関数で置いてあります。
    /// 乱数も学習も使いません — 同じ表からは毎回同じ候補が出ます。
    pub(crate) fn pivot_suggest_pick(&mut self) -> bool {
        let Some(pend) = &self.pivot_pend else { return false };
        let (a, b) = (pend.a, pend.b);
        let headers = pend.headers.clone();
        let sh = self.sheet();
        let cols: Vec<Vec<String>> = (a.col..=b.col)
            .map(|c| {
                (a.row + 1..=b.row)
                    .map(|r| {
                        sh.get(Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default()
                    })
                    .collect()
            })
            .collect();
        let cands = crate::util::pivot_suggestions(&headers, &cols);
        if cands.is_empty() {
            return false;
        }
        let at = self.pop_anchor();
        // 鍵は番号。見出しの字は帳票の中身なので、鍵にすると訳の照合に紛れます
        let mut items: Vec<(String, String)> = cands
            .iter()
            .enumerate()
            .map(|(i, s)| (format!("#{i}"), crate::util::pivot_suggest_label(s)))
            .collect();
        items.extend(menu(&[ui::item!("choose_fields_myself_rows")]));
        self.pivot_suggests = cands;
        self.pick_note =
            Some(ui::t!("layouts_table_can_make").into());
        self.pick_kind = "pivot-suggest";
        self.pick = Some((items, at));
        true
    }

    pub(crate) fn pivot_pick(&mut self, kind: &'static str) {
        let Some(pend) = &self.pivot_pend else { return };
        let at = self.pop_anchor();
        // 見出しの字は帳票の中身 — 鍵も見出しもそのまま。印は見出しにだけ付ける
        let mut items: Vec<(String, String)> = Vec::new();
        let note: SharedString = match kind {
            "pivot-rows-pick" => {
                for h in &pend.headers {
                    let on = pend.rows_sel.contains(h);
                    items.push((
                        h.clone(),
                        format!("{} {}", if on { "☑" } else { "☐" }, h),
                    ));
                }
                items.extend(menu(&[ui::item!("next_choose_columns")]));
                ui::t!("pivot_1_4_headers").into()
            }
            "pivot-cols-pick" => {
                for h in pend.headers.iter().filter(|h| !pend.rows_sel.contains(h)) {
                    let on = pend.cols_sel.contains(h);
                    items.push((
                        h.clone(),
                        format!("{} {}", if on { "☑" } else { "☐" }, h),
                    ));
                }
                items.extend(menu(&[ui::item!("done_columns_optional")]));
                ui::t!("pivot_2_4_headers").into()
            }
            "pivot-val-pick" => {
                items.extend(plain(pend.headers.clone()));
                ui::t!("pivot_3_4_one").into()
            }
            _ => {
                // 集計の名はピボットの定義に書き込む字 — 鍵は訳さず、画面は見出し
                items.extend(menu(&pivot_aggs()));
                ui::tf!("pivot_4_4_how", pend.val_sel).into()
            }
        };
        self.pick_note = Some(note);
        self.pick_kind = kind;
        self.pick = Some((items, at));
    }

    /// 罫線を選択に掛ける(ペンの線種・色で)。which は一覧の項目名
    /// Puts the line style with the key `v` (a key of `border_styles`) into the pen.
    pub(crate) fn set_pen_style(&mut self, v: &str) {
        if let Some((_, label, b)) = border_styles().iter().find(|(k, _, _)| *k == v) {
            self.pen_style = *b;
            // The label, not the key (a translated sentence must not carry Japanese)
            self.status = ui::tf!("line_style_applies_when", label).into();
        }
    }

    /// Puts a line colour into the pen: a key of `font_colors`, `#RRGGBB`, or the "More colors"
    /// row (which opens the colour window; `pick_kind` stays until the window is closed).
    pub(crate) fn set_pen_color(&mut self, v: &str) {
        if v.starts_with("other") {
            let cur = self.pen_color.map(|v| format!("{v:06X}"));
            self.open_color_dlg("border-color-rgb", cur);
            return;
        }
        if let Some(hx) = v.strip_prefix('#') {
            self.pen_theme = ui::palette::take_theme();
            let hx = self.pen_theme.map_or_else(|| hx.to_string(), |(i, t)| book::theme::resolve(&self.book.theme, i, t as f32 / 1000.0));
            self.pen_color = u32::from_str_radix(&hx, 16).ok();
            self.status = ui::tf!("line_colour_applies_when", format!("#{hx}")).into();
            return;
        }
        self.pen_theme = None;
        if let Some((_, label, hx)) = font_colors().iter().find(|(k, _, _)| *k == v) {
            self.pen_color = hx.and_then(|h| u32::from_str_radix(h, 16).ok());
            self.status = ui::tf!("line_colour_applies_when", label).into();
        }
    }

    /// The line style list of the Cell settings panel: the drawn samples of the Borders menu's
    /// Line Style submenu, at the place `panel_anchor` set
    pub(crate) fn open_border_style_pick(&mut self) {
        let at = self.pop_anchor();
        self.border_sub = None;
        self.border_style_only = true;
        self.border_pal = Some(at);
    }

    /// Opens one of the lists of the shape settings in the right panel (the kind says which):
    /// the type of fill, the line size, the line type, the shadow, or the colour grids of the
    /// fill and the line. The caller has set the place with `panel_anchor`.
    pub(crate) fn open_shape_pick(&mut self, kind: &'static str) {
        let at = self.pop_anchor();
        let Some(sp) = self.shape_sel.and_then(|i| self.sheet().shapes_new.get(i)).cloned() else { return };
        let mark = |on: bool, l: String| if on { format!("✓ {l}") } else { l };
        let items: Vec<(String, String)> = match kind {
            "shape-fill-type" => vec![
                ("none".into(), mark(sp.fill.is_none(), ui::t!("cs_no_fill").to_string())),
                ("color".into(), mark(sp.fill.is_some(), ui::t!("cs_color_fill").to_string())),
            ],
            "shape-line-size" => {
                let mut v = vec![("none".to_string(), mark(sp.line.is_none(), ui::t!("rp_no_line").to_string()))];
                for w in [0.5f32, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0] {
                    let on = sp.line.is_some() && (sp.line_w - w).abs() < 0.05;
                    v.push((format!("{w}"), mark(on, format!("{w} pt"))));
                }
                v
            }
            "shape-line-type" => {
                let cur = sp.dash.clone().unwrap_or_else(|| "solid".into());
                [
                    ("solid", "──────────"),
                    ("sysDot", ". . . . . . . ."),
                    ("sysDash", "╌╌╌╌╌╌╌╌╌╌"),
                    ("dash", "── ── ── ──"),
                    ("dashDot", "── . ── . ──"),
                    ("lgDash", "───── ─────"),
                    ("lgDashDot", "───── . ─────"),
                    ("lgDashDotDot", "──── . . ────"),
                ]
                .iter()
                .map(|(k, l)| (k.to_string(), mark(*k == cur, l.to_string())))
                .collect()
            }
            "shape-shadow" => vec![
                ("off".into(), mark(!sp.shadow, ui::t!("rp_no_shadow").to_string())),
                ("on".into(), mark(sp.shadow, ui::t!("rp_shadow_bottom_right").to_string())),
            ],
            _ => font_colors().iter().map(|(k, l, _)| (k.to_string(), l.to_string())).collect(),
        };
        self.pick_note = None;
        self.pick_kind = kind;
        self.pick = Some((items, at));
    }

    /// 線の色のパネル(ペンに入る)。罫線パレットからも来る
    pub(crate) fn open_border_color_pick(&mut self) {
        let at = self.pop_anchor();
        let mut items: Vec<(String, String)> =
            font_colors().iter().map(|(k, l, _)| (k.to_string(), l.to_string())).collect();
        items.extend(menu(&[ui::item!("other_type_rrggbb")]));
        self.pick_note = Some(ui::t!("line_colour_goes_into").into());
        self.pick_kind = "border-color-pick";
        self.pick = Some((items, at));
    }

    /// Where a list opened from a control of the right panel goes: just under the
    /// place that was clicked. Call before opening the list, then clear `pop_at`.
    pub(crate) fn panel_anchor(&mut self, e: &gpui::ClickEvent) {
        let (px, py, _, _) = self.pane_box.get();
        let (x, y) = (f32::from(e.position().x), f32::from(e.position().y));
        self.pop_btn_w.set(200.0);
        self.pop_top.set(y - 11.0 - py);
        self.pop_at = Some(((x - 24.0 - px).max(0.0), y + 11.0 - py));
    }

    pub(crate) fn apply_borders(&mut self, which: &str) {
        self.last_border = which.to_string();
        let (a, b) = self.sel_rect();
        let e = book::Edge::line(self.pen_style, self.pen_color);
        let pen_theme = self.pen_theme;
        self.checkpoint();
        let sh = &mut self.book.sheets[self.active];
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                let p = Pos::new(r, c);
                let mut cell = sh.cell_or_line(p);
                let old_sides = cell.fmt.borders.sides();
                let bd = &mut cell.fmt.borders;
                match which {
                    "bottom_border" => {
                        if r == b.row { bd.bottom = e }
                    }
                    "top_border" => {
                        if r == a.row { bd.top = e }
                    }
                    "left_border" => {
                        if c == a.col { bd.left = e }
                    }
                    "right_border" => {
                        if c == b.col { bd.right = e }
                    }
                    "outline" => {
                        if r == a.row { bd.top = e }
                        if r == b.row { bd.bottom = e }
                        if c == a.col { bd.left = e }
                        if c == b.col { bd.right = e }
                    }
                    "all_borders_grid" => {
                        *bd = book::Borders {
                            top: e, bottom: e, left: e, right: e, ..*bd
                        };
                    }
                    // 内側だけ(外周には引かない)— 帳票の中身の区切り
                    "inside_vertical_border" => {
                        if c > a.col { bd.left = e }
                        if c < b.col { bd.right = e }
                    }
                    "inside_horizontal_border" => {
                        if r > a.row { bd.top = e }
                        if r < b.row { bd.bottom = e }
                    }
                    // both inner directions in one step (the right panel's "inner" button)
                    "inside_borders" => {
                        if c > a.col { bd.left = e }
                        if c < b.col { bd.right = e }
                        if r > a.row { bd.top = e }
                        if r < b.row { bd.bottom = e }
                    }
                    // Euro-Office's diagonal items: a line from corner to corner in every cell
                    "diag_down" => {
                        bd.diag = e;
                        bd.diag_down = true;
                    }
                    "diag_up" => {
                        bd.diag = e;
                        bd.diag_up = true;
                    }
                    _ => *bd = book::Borders::NONE, // 罫線を消す
                }
                // A side that was drawn now has the theme colour of the pen, when the pen has one;
                // a side that changed otherwise has none (ECMA-376 18.8.3)
                let now = cell.fmt.borders.sides();
                for k in 0..5 {
                    if now[k] != old_sides[k] {
                        cell.fmt.borders.themes[k] = if now[k] == e { pen_theme } else { None };
                    }
                }
                sh.set(p, cell);
            }
        }
        self.dirty = true;
        // 引き当ては鍵で済んだ。報せるのは**見出し**(訳された名前)
        let label = crate::util::border_kind_label(which);
        self.status = ui::tf!("borders_applied_ctrl_z", label, a.a1(), b.a1()).into();
    }

    /// 「データの入力規則」のパネルを開く(いまの規則を下敷きに)
    pub(crate) fn dv_open(&mut self) {
        let v = self.sheet().validation_at(self.cursor).cloned();
        let mut d = DvDlg {
            tab: 0,
            kind: 0,
            op: 0,
            allow_blank: true,
            apply_same: false,
            hide_arrow: false,
            err_style: 0,
            eds: std::array::from_fn(|_| Editor::new("")),
            focus: 0,
            combo_focus: true,
            menu: 0,
            keep: None,
            was: v.clone(),
        };
        if let Some(v) = &v {
            d.allow_blank = v.allow_blank;
            d.hide_arrow = v.hide_arrow;
            if let Some((t, m)) = &v.input_msg {
                d.eds[2] = Editor::new(t);
                d.eds[3] = Editor::new(m);
            }
            if let Some((s, t, m)) = &v.error_msg {
                d.err_style = dv_styles().iter().position(|(k, _)| k == s).unwrap_or(0);
                d.eds[4] = Editor::new(t);
                d.eds[5] = Editor::new(m);
            }
            match v.kind.as_str() {
                "" => d.kind = 0,
                "whole" => d.kind = 1,
                "decimal" => d.kind = 2,
                "list" => d.kind = 3,
                "date" => d.kind = 4,
                "time" => d.kind = 5,
                "textLength" => d.kind = 6,
                "custom" => d.kind = 7,
                // A kind this does not know is kept as it is
                _ => {
                    d.kind = 8;
                    d.keep = Some(v.clone());
                }
            }
            if d.kind == 3 {
                // 直書きは中身、参照は = 付き(従来の書き方)
                let f = v.formula.trim();
                let init = match f.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                    Some(inner) => inner.to_string(),
                    None if f.is_empty() => String::new(),
                    None => format!("={f}"),
                };
                d.eds[0] = Editor::new(&init);
            } else if d.kind == 7 {
                d.eds[0] = Editor::new(&v.formula);
            } else if matches!(d.kind, 1 | 2 | 4 | 5 | 6) {
                d.op = dv_ops().iter().position(|(k, _)| *k == v.op).unwrap_or(0);
                d.eds[0] = Editor::new(&v.formula);
                d.eds[1] = Editor::new(&v.formula2);
            }
        }
        self.dv_dlg = Some(d);
    }

    /// 「データの入力規則」の OK。選択の範囲に規則を掛ける(重なる規則は
    /// 入れ替え)。読めない条件はパネルを開いたまま言い返す
    /// **入力規則の小窓のドロップダウンを鍵で動かす**(2026-08-20。手順3)。
    ///
    /// 前はマウスでしか選べませんでした。リボンの一覧は前から ↑↓・Enter・
    /// Esc で完結するので、小窓だけ取り残されていました。
    ///
    /// 開いているドロップダウンの選択を1つ送ります。動かしたら真。
    pub(crate) fn dv_menu_move(&mut self, downward: bool) -> bool {
        let Some(d) = &mut self.dv_dlg else { return false };
        let n = match d.menu {
            1 => crate::util::dv_kinds().len(),
            2 => crate::util::dv_ops().len(),
            3 => crate::util::dv_styles().len(),
            _ => return false,
        };
        let now = match d.menu {
            1 => &mut d.kind,
            2 => &mut d.op,
            _ => &mut d.err_style,
        };
        // 端では止めます(巡回しません — どちらが端か分からなくなるため)
        *now = if downward { (*now + 1).min(n - 1) } else { now.saturating_sub(1) };
        true
    }

    /// **開いているドロップダウンを Enter で閉じる**(選んだ物はもう入っている)。
    /// 閉じたら真。
    pub(crate) fn dv_menu_enter(&mut self) -> bool {
        let Some(d) = &mut self.dv_dlg else { return false };
        if d.menu == 0 {
            return false;
        }
        d.menu = 0;
        true
    }

    /// **Esc で閉じるのはドロップダウンだけ**(小窓は残す)。閉じたら真。
    pub(crate) fn dv_menu_esc(&mut self) -> bool {
        self.dv_menu_enter()
    }

    pub(crate) fn dv_ok(&mut self, cx: &mut Context<Self>) {
        let Some(mut d) = self.dv_dlg.take() else { return };
        let f = |i: usize| -> String { d.eds[i].text().trim().to_string() };
        let (a, b) = self.sel_rect();
        let input_msg = {
            let (t, m) = (f(2), f(3));
            (!t.is_empty() || !m.is_empty()).then_some((t, m))
        };
        let error_msg = {
            let (t, m) = (f(4), f(5));
            (!t.is_empty() || !m.is_empty())
                .then_some((dv_styles()[d.err_style].0.to_string(), t, m))
        };
        let new_v: Option<book::Validation> = match d.kind {
            // A kind this does not know is kept as it is: only the messages and the blanks change
            8 => d.keep.take().map(|mut v| {
                v.range = (a, b);
                v.input_msg = input_msg.clone();
                v.error_msg = error_msg.clone();
                v.allow_blank = d.allow_blank;
                v
            }),
            // すべての値: 条件なし。文言も何も無ければ「規則なし」= 外す
            0 => (input_msg.is_some() || error_msg.is_some() || !d.allow_blank).then(|| {
                let mut v = book::Validation::list((a, b), String::new());
                v.kind = String::new();
                v.input_msg = input_msg.clone();
                v.error_msg = error_msg.clone();
                v.allow_blank = d.allow_blank;
                v
            }),
            // リスト: 直書き(甲,乙,丙)か範囲の参照(=D2:D5)
            3 => {
                let text = f(0);
                if text.is_empty() {
                    self.status =
                        ui::t!("write_source_values_e").into();
                    self.dv_dlg = Some(d);
                    cx.notify();
                    return;
                }
                let formula = match text.strip_prefix('=') {
                    Some(r) => r.trim().to_string(),
                    None => format!("\"{}\"", text.replace('"', "")),
                };
                let mut v = book::Validation::list((a, b), formula);
                // The choices of `=INDIRECT(A2)` are known once A2 is filled in
                let later = v.formula.contains('(') && !v.formula.starts_with('"');
                if !later && v.options_in(&self.book, self.active).is_empty() {
                    // A rule whose choices cannot be read is not made
                    self.status =
                        ui::t!("cant_read_choices_e").into();
                    self.dv_dlg = Some(d);
                    cx.notify();
                    return;
                }
                v.input_msg = input_msg.clone();
                v.error_msg = error_msg.clone();
                v.allow_blank = d.allow_blank;
                v.hide_arrow = d.hide_arrow;
                Some(v)
            }
            // Custom: one formula that must be true for the typed value
            7 => {
                let formula = f(0);
                let formula = formula.strip_prefix('=').unwrap_or(&formula).trim().to_string();
                if formula.is_empty() {
                    self.status = ui::t!("write_condition_value_ascii").into();
                    self.dv_dlg = Some(d);
                    cx.notify();
                    return;
                }
                Some(book::Validation {
                    range: (a, b),
                    formula,
                    kind: "custom".into(),
                    op: String::new(),
                    formula2: String::new(),
                    input_msg: input_msg.clone(),
                    error_msg: error_msg.clone(),
                    allow_blank: d.allow_blank,
                    hide_arrow: d.hide_arrow,
                })
            }
            // Whole number, decimal, date, time and text length
            k => {
                let ops = dv_ops();
                let (opk, _) = ops[d.op.min(ops.len() - 1)];
                let need2 = matches!(opk, "between" | "notBetween");
                // IME の全角の数・記号は半角にならす(打ち直させない)
                let norm = |t: String| -> String {
                    t.chars()
                        .map(|c| match c {
                            '\u{FF10}'..='\u{FF19}' => {
                                char::from(b'0' + (c as u32 - 0xFF10) as u8)
                            }
                            '\u{FF0E}' => '.',
                            '\u{FF0D}' | '\u{2212}' => '-',
                            _ => c,
                        })
                        .collect()
                };
                // A date or a time is kept as its serial number: read as a formula, 2026/4/1
                // would be a division
                let limit = |t: String| -> String {
                    if !matches!(DV_KIND_XLSX[k], "date" | "time") || t.starts_with('=') || t.parse::<f64>().is_ok() {
                        return t.strip_prefix('=').map(str::to_string).unwrap_or(t);
                    }
                    book::calc::typed::interpret(&t, self.book.date1904).map(|x| x.value.to_string()).unwrap_or(t)
                };
                let (f1, f2) = (limit(norm(f(0))), limit(norm(f(1))));
                if f1.is_empty() || (need2 && f2.is_empty()) {
                    self.status = ui::t!("write_condition_value_ascii").into();
                    self.dv_dlg = Some(d);
                    cx.notify();
                    return;
                }
                Some(book::Validation {
                    range: (a, b),
                    formula: f1,
                    kind: DV_KIND_XLSX[k].into(),
                    op: opk.into(),
                    formula2: if need2 { f2 } else { String::new() },
                    input_msg: input_msg.clone(),
                    error_msg: error_msg.clone(),
                    allow_blank: d.allow_blank,
                    hide_arrow: d.hide_arrow,
                })
            }
        };
        self.checkpoint();
        // 「同じ設定の他のすべてのセル」: 開いたときの規則と同じ条件の規則を
        // 先に差し替える(範囲は据え置き)
        if d.apply_same {
            if let (Some(was), Some(nv)) = (&d.was, &new_v) {
                for x in self.book.sheets[self.active].validations.iter_mut() {
                    if x.kind == was.kind
                        && x.op == was.op
                        && x.formula == was.formula
                        && x.formula2 == was.formula2
                    {
                        let range = x.range;
                        *x = nv.clone();
                        x.range = range;
                    }
                }
            }
        }
        // 選択に重なる規則は入れ替える(重ね掛けは分かりにくい)
        // (a rule that covers more cells keeps the cells outside the selection)
        let had = self.book.sheets[self.active].clear_validations_in(a, b);
        match new_v {
            Some(v) => {
                let said = if v.kind == "list" {
                    ui::tf!("options", v.options_in(&self.book, self.active).join(" / ")).to_string()
                } else if v.kind.is_empty() {
                    ui::t!("message_only_values_not").to_string()
                } else {
                    v.describe()
                };
                self.book.sheets[self.active].validations.push(v);
                self.status = ui::tf!(
                    "validation_applied_kept_xlsx",
                    a.a1(), b.a1(), said
                )
                .into();
            }
            None if had => {
                self.status = ui::t!("validation_removed_range").into();
            }
            None => {
                self.undo_stack.pop();
                self.status = ui::t!("no_validation_rule_nothing").into();
            }
        }
        self.dirty = true;
        cx.notify();
    }

    /// ▼のパネルの開閉(見出しのボタンから。同じ列ならしまう)
    pub(crate) fn toggle_filter_panel(&mut self, col: u32) {
        match &self.filter_panel {
            Some((c, _)) if *c == col => self.filter_ok(),
            _ => {
                // Put away what is hidden now, so that Cancel can bring it back
                self.filter_backup = self.auto_filter.as_ref().map(|f| f.hide.clone());
                self.thin_filter.reset();
                self.filter_panel = Some((col, Editor::new("")));
            }
        }
    }

    /// OK of the filter list: keep what the checks hide.
    pub(crate) fn filter_ok(&mut self) {
        self.filter_panel = None;
        self.filter_backup = None;
    }

    /// Cancel of the filter list (and Esc): put back what was hidden before it was opened.
    pub(crate) fn filter_cancel(&mut self) {
        if let (Some(f), Some(b)) = (self.auto_filter.as_mut(), self.filter_backup.take()) {
            f.hide = b;
            self.filter_note();
        }
        self.filter_panel = None;
    }

    /// ▼のパネル: 値ひとつの入切。空になったらその列は素通しに戻す
    pub(crate) fn filter_toggle_value(&mut self, col: u32, v: &str) {
        let Some(f) = &mut self.auto_filter else { return };
        f.conds.remove(&col);
        let set = f.hide.entry(col).or_default();
        if !set.remove(v) {
            set.insert(v.to_string());
        }
        if set.is_empty() {
            f.hide.remove(&col);
        }
        self.filter_note();
    }

    /// ▼のパネル: (すべて選択)。全部見えていれば全部隠し、そうでなければ全部見せる
    pub(crate) fn filter_toggle_all(&mut self, col: u32, all: Vec<String>) {
        let Some(f) = &mut self.auto_filter else { return };
        let had_cond = f.conds.remove(&col).is_some();
        if f.hide.remove(&col).is_none() || had_cond {
            if !had_cond {
                f.hide.insert(col, all.into_iter().collect());
            }
        }
        self.filter_note();
    }

    /// ▼のパネル: この列の絞り込みを解く
    pub(crate) fn filter_clear_col(&mut self, col: u32) {
        if let Some(f) = &mut self.auto_filter {
            f.hide.remove(&col);
            f.conds.remove(&col);
        }
        self.filter_note();
    }

    /// Reapply: values are looked at as they are, so only the numbers of Top 10 and the average
    /// need working out again; then the rows that show are counted
    pub(crate) fn filter_reapply_now(&mut self) {
        self.filter_reapply();
        if let Some((total, shown)) = self.filter_counts() {
            self.status = ui::tf!("filter_reapplied_rows_shown", total, shown).into();
        }
    }

    /// After every filtering operation, says in the status bar how many rows are now visible
    pub(crate) fn filter_note(&mut self) {
        self.sync_filter_hidden();
        self.status = match self.filter_counts() {
            Some((total, shown)) => {
                ui::tf!("filtering_rows_shown_display", total, shown).into()
            }
            None => ui::t!("no_filter_everything_visible_2").into(),
        };
    }

    pub(crate) fn a_cancel(&mut self, _: &ui::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        if self.sort_dlg.is_some() {
            self.sort_dlg_esc();
            cx.notify();
            return;
        }
        if self.form.is_some() {
            self.form_esc();
            cx.notify();
            return;
        }
        self.cancel_now(cx);
    }

    /// Esc の中身。窓を要らないので、受け口の「押す」(`press` の id `escape`)からも呼べる
    pub fn cancel_now(&mut self, cx: &mut Context<Self>) {
        // Esc leaves the text of a shape and keeps what was typed
        if self.shape_text_active() {
            self.finish_shape_text();
            cx.notify();
            return;
        }
        // The warning window closes with Esc
        if self.close_msg() {
            cx.notify();
            return;
        }
        // Esc in the search panel: an open list closes first, then the keys go back to the sheet
        if self.sp_focus || self.sp.combo.is_some() {
            if self.sp.combo.take().is_none() {
                self.sp_focus = false;
            }
            cx.notify();
            return;
        }
        // **開いているドロップダウンだけ閉じる**(小窓は残す。手順3)。
        // Esc で小窓ごと消えると、打ち込んだ設定まで捨てることになります
        if self.dv_menu_esc() {
            cx.notify();
            return;
        }
        // Esc closes the open ribbon drop-downs first
        if self.popups_close_all() {
            cx.notify();
            return;
        }
        // パネルの焦点は Esc で表へ返す(パネルは開いたまま)
        if self.fl_focus {
            self.fl_focus = false;
            self.status = ui::t!("back_text_editing").into();
            cx.notify();
            return;
        }
        // The macros dialog: Esc closes the window on top, then the dialog
        if self.macro_dlg.is_some() {
            self.macro_key_escape(cx);
            cx.notify();
            return;
        }
        if self.quit_ask {
            self.quit_ask = false;
            self.status = ui::t!("quit_cancelled").into();
            cx.notify();
            return;
        }
        // The File page: Esc leaves a focused field of the Print page first, then the page
        // (the writer does the same)
        if self.tab == 0 {
            if self.print.as_ref().is_some_and(|p| p.focus.is_some()) {
                self.print_focus(None);
            } else {
                self.tab = self.prev_tab.max(1);
            }
            cx.notify();
            return;
        }
        // 名前ボックス・関数の小窓は最優先で閉じる
        self.zoom_typing = false;
        if self.name_edit.take().is_some()
            || self.fn_args.take().is_some()
            || self.fn_dlg.take().is_some()
        {
            cx.notify();
            return;
        }
        // キーヒントはいちばん先に畳む(重なっている物の最前)
        if self.key_hint.take().is_some() {
            self.status = ui::t!("key_hints_closed").into();
            cx.notify();
            return;
        }
        // 絞り込みつきの一覧(書体・入力規則)は Esc で検索欄ごと閉じる。
        // 素の一覧は下の `||` の列で従来どおり閉じる
        if self.pick_filtering() {
            self.close_pick();
            cx.notify();
            return;
        }
        // 入力のパネル → 一覧 → 子メニュー → 親メニュー → 書式の小窓 → コピーの破線、
        // の順で閉じる
        self.pivot_pend = None; // 聞き取り途中のピボット・小計は Esc でやめる
        self.sort_pend = None; // 並べ替えの「拡張しますか」も
        self.pivot_flt = None; // ピボットの絞り込みの聞き取りも
        self.hf_pend = None; // ヘッダー/フッターの聞き取りも
        if self.brush.take().is_some() {
            self.status = ui::t!("format_painting_cancelled").into();
        }
        self.menu_head = None; // 見出しメニューの印も畳む
        // 親を通らずに開いた子の品書きは、子と親をまとめて閉じる。
        // 片方ずつ閉じると押した覚えのない親が出てくる
        if self.menu_direct && self.menu_sub.take().is_some() {
            self.menu_at = None;
            self.menu_direct = false;
            cx.notify();
            return;
        }
        self.dedup_pend = None;
        self.cond_pend = None;
        self.import_pend = None;
        self.border_pal = None;

        self.pw_pending = None; // パスワード待ちも Esc でやめる(開かない)
        self.pw_recover = None; // the copy of a recovery stays where it is
        self.pw_first = None; // 初回の控えも捨てる(途中でやめたら残さない)
        // 入力規則のパネル: 開いたドロップダウン → パネル、の順で閉じる
        if let Some(d) = &mut self.dv_dlg {
            if d.menu != 0 {
                d.menu = 0;
            } else {
                self.dv_dlg = None;
                self.status = ui::t!("validation_cancelled").into();
            }
            cx.notify();
            return;
        }
        if self.shape_pending.take().is_some() {
            self.shape_rubber = None;
            self.status = ui::t!("back_cell_operations").into();
            cx.notify();
            return;
        }
        if self.tool.take().is_some() {
            self.ink_cur = None;
            self.status = ui::t!("back_cell_operations").into();
        }
        self.shape_multi.clear();
        if self.filter_panel.is_some() {
            self.filter_cancel();
            self.pick_kind = "value";
            self.pick_note = None;
            self.sheet_menu_at = None;
            cx.notify();
            return;
        }
        // Esc は**設定の板 → スライサーの板を1枚**の順で閉じる。
        // 何枚でも開ける造りなので、まとめて畳むと押し間違いで全部消える
        if std::mem::take(&mut self.slicer_cfg)
            || self.close_slicer()
            || self.prompt.take().is_some()
            || self.pick.take().is_some()
            || self.menu_sub.take().is_some()
            || self.menu_at.take().is_some()
            || self.fmt_panel.take().is_some()
            || self.clip_range.take().is_some()
            || self.shape_sel.take().is_some()
            || self.rsel.take().is_some()
            || self.img_sel.take().is_some()
        {
            // 一覧・パネルを閉じたら意味づけも戻す(タブのメニューの狙い先も)
            self.pick_kind = "value";
            self.pick_note = None;
            self.sheet_menu_at = None;
            cx.notify();
        } else if self.editing() {
            // 打ちかけを捨てて、セルの保存内容に戻す
            // (入力規則で堰き止められたときの逃げ道でもある)
            self.sync_input();
            self.status = ui::t!("input_cancelled").into();
            cx.notify();
        } else if self.edit_armed {
            // F2 だけ押して何も打っていない — 編集をやめる
            self.edit_armed = false;
            cx.notify();
        }
    }

    /// 入力のパネルを確定する(Enter)。
    pub(crate) fn finish_prompt(&mut self, cx: &mut Context<Self>) {
        let Some((kind, ed)) = self.prompt.take() else { return };
        let text = ed.text().trim().to_string();
        match kind {
            // テキスト取り込み: その他の区切り(1文字)
            "csv-delim" => self.prompt_csv_delim(kind, text, cx),
            // テキスト取り込み: 置き場所(A1 の形)
            "csv-dest" => self.prompt_csv_dest(kind, text),
            // 反復計算の入切(回数 変化量。空 Enter = 切)
            "calc-iter" => self.prompt_calc_iter(kind, text),
            // ピボット: ラベルで絞る(含む/で始まる/で終わる 語)。
            // 合う値**以外**を hide に落とす — 既存の絞り込み機構に乗せる
            "pivot-label" => self.prompt_pivot_label(text, cx),
            // ピボット: 値で絞る(> 1000 の形。空 Enter = 解除)
            "pivot-vfilter" => self.prompt_pivot_vfilter(kind, text, cx),
            // ピボット: 数の幅でグループ化(例: 100)
            "pivot-group-width" => self.prompt_pivot_group_width(kind, text, cx),
            // 列の幅・行の高さの数値指定(選んだ列・行ぶん。空 = 既定に戻す)
            "col-width" | "row-height" => self.prompt_col_width(kind, text),
            // ヘッダー/フッターの1区分(空 Enter = その区分を消す)
            "hf-edit" => self.prompt_hf_edit(text),
            // 文字の色・塗りの直指定(RRGGBB)。空 Enter = 自動/塗りなし
            "font-color-rgb" | "fill-color-rgb" => self.prompt_font_color_rgb(kind, text),
            // コメントに書き残す名乗り。器は settings.toml(言語と同じ所)
            // The time zone for the next xlsx that is opened. Empty = the
            // computer's zone. A name that is not in the IANA database is
            // refused rather than kept
            "time-zone" => self.prompt_time_zone(text),
            "user-name" => {
                let t = text.trim();
                ui::settings::set("user_name", t);
                self.status = if t.is_empty() {
                    ui::t!("stay_anonymous_no_name").into()
                } else {
                    ui::tf!("comments_write_now_signed", t).into()
                };
            }
            // コメントへの返信。**筋の後ろに足す**(頭の文は書き換えない)
            "comment-reply" => self.prompt_comment_reply(text),
            // 柄の地の色(patternFill の bgColor)。柄が掛かっているときだけ意味を持つ
            "fill-bg-rgb" => self.prompt_fill_bg_rgb(kind, text),
            // 文字の角度の直指定(-90〜90。xlsx の encode は負を 90+|d| で)
            "text-angle" => self.prompt_text_angle(text),
            // The colour of a sheet tab typed as RRGGBB. Empty = no colour
            "tab-color-rgb" => self.prompt_tab_color_rgb(kind, text),
            // 罫線の色の直指定(RRGGBB)。空 Enter = 自動(黒)
            "border-color-rgb" => self.prompt_border_color_rgb(text),
            // カスタムの数値書式(xlsx のコードをそのまま)。空 Enter = 一般に戻す
            "numfmt-custom" => self.prompt_numfmt_custom(text),
            // 並べ替えの基準(複数可)。「見出し名か列の字 [昇順|降順]」を
            // カンマ区切りで。向きを省けば昇順
            "sort-by" => self.prompt_sort_by(text, ed),
            "sheet-rename" => self.prompt_sheet_rename(text),
            "name" => self.prompt_name(text),
            // **ピボットの元の表の差し替え**(2026-08-21 の D群)
            "pivot-src" => self.prompt_pivot_src(text, cx),
            "comment" => self.prompt_comment(text),
            "cond-gt" | "cond-lt" => self.prompt_cond_gt(kind, text),
            // 条件付き書式のパネル(間・文字・上位/下位N)
            "cond-between" => self.prompt_cond_between(text),
            "cond-text" => self.prompt_cond_text(text),
            "cond-top" | "cond-bottom" => self.prompt_cond_top(kind, text),
            "py" => self.prompt_py(text, cx),
            "shape-text" => {
                self.prompt = Some((kind, ed));
                self.finish_shape_text();
            }
            // 図形の塗り・線の色の直指定(RRGGBB)。空 Enter = なし
            "shape-fill-rgb" | "shape-line-rgb" => self.prompt_shape_fill_rgb(kind, text),
            // The size of the selected picture typed into its spin box (centimetres)
            "img-w" | "img-h" => match text.trim().replace(',', ".").parse::<f32>() {
                Ok(v) if v.is_finite() && v > 0.0 => self.image_resize(kind == "img-w", v),
                _ => {
                    self.status = ui::t!("rp_image_size_cm").into();
                    self.prompt = Some((kind, Editor::new(text.trim())));
                }
            },
            // The opacity of the shape typed into the spin box (per cent)
            "shape-alpha" => match text.trim().trim_end_matches('%').trim().parse::<f32>() {
                Ok(p) if p.is_finite() => {
                    let a = (p.clamp(0.0, 100.0)) / 100.0;
                    self.shape_edit(move |sp| sp.alpha = a);
                    self.status = ui::tf!("opacity_2", format!("{:.0}", a * 100.0)).into();
                }
                _ => {
                    self.status = ui::t!("shape_alpha_percent").into();
                    self.prompt = Some(("shape-alpha", Editor::new(text.trim())));
                }
            },
            // 図形の回転の直指定(度・時計回り)。空 Enter = 0 に戻す
            "shape-rot" => self.prompt_shape_rot(text),
            // **一覧の仕事**(作る・名前を変える・消す。2026-08-26)
            "fl-name" => {
                self.fl_commit(text);
                recalc_book(&mut self.book, self.active);
            }
            "split-delim" => self.prompt_split_delim(text),
            "goal-target" => self.prompt_goal_target(text),
            // データテーブル 1/2 — 列の入力セル(空 Enter = やめる)
            "dt-col" => self.prompt_dt_col(text),
            // データテーブル 2/2 — 行の入力セル(空 Enter = 1変数)
            "dt-row" => self.prompt_dt_row(text),
            "goal-var" => {
                let Some((target, goal)) = self.goal.take() else { return };
                let Some(var) = Pos::parse(&text) else {
                    self.status = ui::t!("cant_parse_variable_cell").into();
                    return;
                };
                self.goal_seek(target, goal, var);
            }
            // パスワードのパネル。開き待ちがあれば解いて開き、
            // 無ければ「次の保存から暗号化」を決める(空なら解除)
            "pw-open" => self.prompt_pw_open(text),
            // **2回聞きます**(2026-08-21 の D群)。打ち間違えたパスワードで
            // 包むと、そのファイルは誰にも開けません。元に戻す手がありません
            "pw-set" => self.prompt_pw_set(text),
            "pw-set2" => self.prompt_pw_set2(text),
            // 予測シート — 何期先まで
            "forecast-h" => {
                let h = text.trim().parse::<usize>().unwrap_or(6).clamp(1, 60);
                self.forecast_run(h, cx);
            }
            // シナリオの名前。**いま選んでいるセルの値をそのまま控えます**
            "scenario-name" => self.prompt_scenario_name(text),
            "equation" => {
                if text.is_empty() {
                    self.status = ui::t!("formula_empty_nothing_placed").into();
                } else {
                    self.insert_equation(text, cx);
                }
            }
            // 著者を1人足す(dc:creator は `;` 区切りで何人でも入る)
            "prop-author-add" => self.prompt_prop_author_add(text),
            // カスタムプロパティ 1/3 — 名前。2段目(型)へ送る
            "prop-add-name" => {
                let name = text.trim().to_string();
                if name.is_empty() {
                    self.status = ui::t!("name_empty_nothing_added").into();
                    return;
                }
                self.prop_add = Some((name, PropKind::Text));
                self.prompt = Some(("prop-add-type", Editor::new("")));
            }
            // カスタムプロパティ 2/3 — 型。空 Enter は文字
            "prop-add-type" => {
                let Some((name, _)) = self.prop_add.take() else { return };
                self.prop_add = Some((name, PropKind::parse(&text)));
                self.prompt = Some(("prop-add-value", Editor::new("")));
            }
            // カスタムプロパティ 3/3 — 値。**ここで初めて足す**
            "prop-add-value" => self.prompt_prop_add_value(text),
            // ブックの情報(保存で docProps/core.xml へ)
            "prop-title" | "prop-keywords" | "prop-subject" | "prop-desc" => self.prompt_prop_title(kind, text),
            "large-table" => self.finish_large_dialog(&text),
            "phonetic-edit" => self.finish_phonetic_edit(&text),
            "table-resize" => self.prompt_table_resize(text),
            "chat" => self.prompt_chat(text),
            "link" => self.prompt_link(text),
            // リンクの表示テキスト。空 Enter = セルはそのまま
            "link-text" => self.prompt_link_text(text),
            _ => {}
        }
    }

    /// 選んだ範囲の**外周だけ**に罫線(帳票の枠)。
    pub(crate) fn border_outline(&mut self) {
        if self.is_large() {
            self.large_refuse();
            return;
        }
        self.commit();
        self.checkpoint();
        let (a, b) = self.sel_rect();
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                let p = Pos::new(r, c);
                let mut cell = self.sheet().cell_or_line(p);
                if r == a.row { cell.fmt.borders.top = book::Edge::THIN }
                if r == b.row { cell.fmt.borders.bottom = book::Edge::THIN }
                if c == a.col { cell.fmt.borders.left = book::Edge::THIN }
                if c == b.col { cell.fmt.borders.right = book::Edge::THIN }
                self.book.sheets[self.active].set(p, cell);
            }
        }
        self.dirty = true;
        self.status = ui::t!("outer_border_drawn").into();
    }

    /// 書式の小窓のボタン。
    pub(crate) fn fmt_panel_action(&mut self, id: &str, cx: &mut Context<Self>) {
        match id {
            "close" => self.fmt_panel = None,
            "b-all" => {
                self.fmt(|f| f.borders = Borders::ALL);
                self.status = ui::t!("grid_borders_drawn").into();
            }
            "b-out" => self.border_outline(),
            "b-none" => {
                self.fmt(|f| f.borders = Borders::NONE);
                self.status = ui::t!("borders_removed").into();
            }
            "numfmt-none" => {
                self.fmt(|f| f.number_format = None);
                self.status = ui::t!("number_format_cleared").into();
            }
            id if id.starts_with("fill-") => {
                let v = id.trim_start_matches("fill-").to_string();
                if v == "none" {
                    self.fmt(|f| f.fill = None);
                } else {
                    self.fmt(move |f| f.fill = Some(v.clone()));
                }
            }
            id if id.starts_with("color-") => {
                let v = id.trim_start_matches("color-").to_string();
                if v == "none" {
                    self.fmt(|f| f.color = None);
                } else {
                    self.fmt(move |f| f.color = Some(v.clone()));
                }
            }
            other => self.run_cmd(other, cx),
        }
    }

    /// 「ドロップダウンリストから選択」。同じ列に既にある値の一覧を出す
    /// (Excel の Alt+↓ と同じ発想。入力規則が無くても、列の値は候補になる)。
    pub(crate) fn open_pick_list(&mut self) {
        // 入力規則があればその候補(規則に書かれた順のまま)。無ければ同じ列の値
        let from_rule = self
            .sheet()
            .validation_at(self.cursor)
            .map(|v| v.for_cell(self.cursor).options_in(&self.book, self.active))
            .filter(|o| !o.is_empty());
        let mut vals: Vec<String> = from_rule.clone().unwrap_or_default();
        if vals.is_empty() {
            let col = self.cursor.col;
            let (rows, _) = self.sheet().extent();
            for r in 0..rows {
                if r == self.cursor.row {
                    continue;
                }
                if let Some(c) = self.sheet().get(Pos::new(r, col)) {
                    // 式の結果ではなく「打つもの」を候補にする(文字の値だけ)
                    if c.formula.is_none() {
                        let v = c.value.display();
                        if !v.is_empty() && !vals.contains(&v) {
                            vals.push(v);
                        }
                    }
                }
            }
            if vals.is_empty() {
                self.status = ui::t!("column_no_values_yet").into();
                return;
            }
            vals.sort();
        }
        let at = self.pop_anchor();
        let cur = self.input.text().to_string();
        // 打つほど絞られるコンボ。**数百件でも切り捨てない** — 絞り込みで足りる。
        // 一覧に無い値の扱いは入力規則側の決めに従う(コンボでは丸めない・撥ねない)。
        // 同じ列に打たれている値そのもの — 訳す物ではない
        self.open_combo("value", plain(vals), at, &cur);
    }

    /// シートを切り替える。いまの編集を確定し、場所はシートごとに覚えている。
    /// 絞り込みは解く(別のシートの列で絞ったままは意味を持たない)。
    pub(crate) fn switch_sheet(&mut self, i: usize) {
        if i >= self.book.sheets.len() || i == self.active {
            return;
        }
        if !self.commit() {
            return; // 入力規則で戻された。切り替えると打った文字が消える
        }
        self.remember_ui();
        // The filter of the sheet that is left goes to the model, and the new sheet's own
        // filter (and the filter buttons of its table) comes from it, as when a sheet is shown
        // for an undo
        self.sync_filter_rows();
        self.active = i;
        self.restore_ui();
        self.anchor = None;
        self.filter_panel = None;
        self.load_filter_with(true);
        self.sync_input();
        self.status = ui::tf!("sheet", self.sheet().name).into();
    }

    /// Whether the workbook structure is protected ("Protect Workbook" on the Protection tab).
    /// If it is, the reason is shown in the status bar and this returns true. Call it at the
    /// start of adding, deleting, copying, reordering and renaming a sheet.
    pub(crate) fn structure_locked(&mut self) -> bool {
        if self.book.lock_structure {
            self.status = ui::t!("book_structure_locked_refused").into();
            return true;
        }
        false
    }

    /// シートを1枚足して、そこへ移る。
    pub(crate) fn add_sheet(&mut self) {
        if self.structure_locked() {
            return;
        }
        let name = unique_sheet_name(&self.book);
        let fresh = self.book.fresh_sheet(&name);
        self.checkpoint_layout();
        self.book.sheets.push(fresh);
        self.dirty = true;
        self.switch_sheet(self.book.sheets.len() - 1);
    }

    /// Where a list opened from the status bar goes: above the bar with its left edge at
    /// `x` (window coordinates), so that Euro-Office's menus of the status bar open the
    /// same way. Returns the position for `self.pick`.
    pub(crate) fn status_pop(&self, x: f32, width: f32) -> (f32, f32) {
        let (px, py, _, _) = self.pane_box.get();
        let top = self.view_h_px - self.ui_scale * ui::theme::size::STATUS_H;
        self.pop_top.set(top - py);
        self.pop_btn_w.set(width);
        (x - px, top - py)
    }

    /// Starts renaming a sheet in its tab (a box in the tab with the name selected; Enter keeps the
    /// name, Esc leaves it)
    pub(crate) fn begin_sheet_rename(&mut self, i: usize) {
        self.sheet_menu_at = Some(i);
        // The tab has to be on show for its box to be seen
        if i < self.tab_first {
            self.tab_first = i;
        }
        let mut ed = Editor::new(&self.book.sheets[i].name);
        ed.select_all();
        self.prompt = Some(("sheet-rename", ed));
    }

    /// The menu of a sheet tab, in Euro-Office's order: Insert, Delete, Rename, Move or
    /// copy, Hide, Hidden (only when a sheet is hidden), Protect, Tab color. It opens above
    /// the tab, at the place that was clicked.
    pub(crate) fn open_sheet_menu(&mut self, i: usize, x: f32) {
        self.sheet_menu_at = Some(i);
        self.pick_kind = "sheet-menu";
        let at = self.status_pop(x, 190.0);
        self.sheet_menu_x = at.0;
        // 保護は**そのシートの今の状態で言い分を変える**。
        // 「保護する/解除する」が分かれていないと、押すまで
        // どちらになるか分からない
        let prot = if self.book.sheets.get(i).map(|s| s.protected).unwrap_or(false) {
            ui::item!("unprotect_sheet")
        } else {
            ("protect_sheet", ui::t!("tabm_protect"))
        };
        let any_hidden = self.book.sheets.iter().any(|s| s.hidden);
        let mut items = vec![
            ("insert", ui::t!("tabm_insert")),
            ("delete", ui::t!("tabm_delete")),
            ("rename", ui::t!("tabm_rename")),
            ("move_copy", ui::t!("tabm_move_copy")),
            ("hide", ui::t!("tabm_hide")),
        ];
        // Large table: on an ordinary sheet one item makes it a table kept in columns; on a
        // large table the file name can be changed and the table can go back to cells
        // (this item is in this menu only)
        if self.book.sheets.get(i).is_some_and(|s| s.data.is_some()) {
            items.push(("large_table", ui::t!("large_table_file_name")));
            items.push(("large_table_cells", ui::t!("large_table_to_cells")));
        } else {
            items.push(("large_table", ui::t!("large_table")));
        }
        if any_hidden {
            items.push(("unhide", ui::t!("tabm_hidden")));
        }
        items.push(prot);
        items.push(("tab_colour", ui::t!("tabm_tab_color")));
        self.pick = Some((menu(&items), at));
    }

    /// The list of sheets (Euro-Office's button beside Add sheet): every sheet, the one
    /// being shown marked; choosing one shows it.
    pub(crate) fn open_sheet_list(&mut self, x: f32) {
        self.close_menus();
        self.pick_kind = "sheet-list";
        let at = self.status_pop(x, 160.0);
        self.pick_paths = Vec::new();
        let mut items = Vec::new();
        for (i, s) in self.book.sheets.iter().enumerate() {
            if s.hidden {
                continue;
            }
            // The key carries the sheet's number; a sheet name is the book's own text and
            // is never translated.
            let label = if i == self.active { format!("✓ {}", s.name) } else { s.name.clone() };
            items.push((i.to_string(), label));
        }
        self.pick = Some((items, at));
    }

    /// The list of names under the name box's arrow: Manager first, then the defined names
    /// (a name is the book's own text, never translated); choosing one goes there.
    pub(crate) fn open_name_list(&mut self, x: f32) {
        self.close_menus();
        self.commit();
        self.pick_kind = "name-list";
        let (px, _, _, _) = self.pane_box.get();
        // just under the name box, which sits above the sheet
        self.pop_top.set(-30.0);
        self.pop_btn_w.set(110.0);
        let at = ((x - px - 60.0).max(0.0), -2.0);
        let mut items = vec![("\u{1}manager".to_string(), ui::t!("nb_manager").to_string())];
        for d in &self.sheet().names {
            items.push((d.name.clone(), d.name.clone()));
        }
        self.pick = Some((items, at));
    }

    /// The menu of the status bar (Euro-Office's): which items it shows. Each line is
    /// marked while it is on; the figures show an example from the selection.
    pub(crate) fn open_status_menu(&mut self, x: f32) {
        self.close_menus();
        self.pick_kind = "status-menu";
        let at = self.status_pop(x, 190.0);
        let m = self.sel_math();
        let rows: [(&str, &str, String); 6] = [
            ("status", ui::t!("sbm_status"), String::new()),
            ("average", ui::t!("sbm_average"),
                m.as_ref().filter(|m| m.nums > 0)
                    .map(|m| Value::Number((m.sum / m.nums as f64 * 1e5).round() / 1e5).display())
                    .unwrap_or_default()),
            ("count", ui::t!("sbm_count"), m.as_ref().map(|m| m.count.to_string()).unwrap_or_default()),
            ("min", ui::t!("sbm_min"),
                m.as_ref().filter(|m| m.nums > 0).map(|m| Value::Number(m.min).display()).unwrap_or_default()),
            ("max", ui::t!("sbm_max"),
                m.as_ref().filter(|m| m.nums > 0).map(|m| Value::Number(m.max).display()).unwrap_or_default()),
            ("sum", ui::t!("sbm_sum"),
                m.as_ref().filter(|m| m.nums > 0).map(|m| Value::Number(m.sum).display()).unwrap_or_default()),
        ];
        self.pick = Some((
            rows.iter()
                .enumerate()
                .map(|(i, (k, l, ex))| {
                    let mark = if self.sb_show[i] { "✓ " } else { "　" };
                    let ex = if ex.is_empty() { String::new() } else { format!("  {ex}") };
                    (k.to_string(), format!("{mark}{l}{ex}"))
                })
                .collect(),
            at,
        ));
    }

    /// The list of sheets changed by a step that `checkpoint_layout` took first: the older
    /// steps keep their sheet numbers, because Undo brings the old list back before it reaches them
    pub(crate) fn sheets_changed(&mut self) {
        self.clip_range = None;
        self.dirty = true;
    }

    /// シートを削除する(タブのメニューと橋(rpc)の共有 — 同じ作法で断る)。
    /// 返りは消したシートの名前。元に戻す操作でシートの並びごと戻る(checkpoint_layout)。
    pub(crate) fn delete_sheet_check(&self, t: usize) -> Result<(), String> {
        if t >= self.book.sheets.len() {
            return Err(ui::t!("there_no_such_sheet").to_string());
        }
        if self.book.lock_structure {
            return Err(ui::t!("book_structure_locked_refused").to_string());
        }
        if self.book.sheets.len() <= 1 {
            return Err(ui::t!("cant_delete_last_sheet").to_string());
        }
        if self.book.sheets.iter().enumerate().filter(|(i, s)| *i != t && !s.hidden).count()
            == 0
        {
            return Err(ui::t!(
                "cant_delete_no_visible"
            )
            .to_string());
        }
        Ok(())
    }

    pub(crate) fn delete_sheet_at(&mut self, t: usize) -> Result<String, String> {
        self.delete_sheet_check(t)?;
        if !self.commit() {
            return Err(ui::t!("what_typing_rejected_validation").to_string());
        }
        self.remember_ui();
        self.checkpoint_layout();
        let name = self.book.sheets[t].name.clone();
        self.book.remove_sheet(t);
        self.sheet_ui.remove(t);
        self.watch.retain(|w| w.0 != t);
        for w in self.watch.iter_mut() {
            if w.0 > t {
                w.0 -= 1;
            }
        }
        if self.active >= t && self.active > 0 {
            self.active -= 1;
        }
        if self.book.sheets[self.active].hidden {
            if let Some(i) = self.book.sheets.iter().position(|s| !s.hidden) {
                self.active = i;
            }
        }
        self.sheets_changed();
        self.restore_ui();
        self.sync_input();
        // The formulas that read the sheet are errors now, on whichever sheet they are
        crate::recalc_all(&mut self.book);
        Ok(name)
    }

    /// シートを複製する(タブのメニューと橋(rpc)の共有)。写しは元の右隣に
    /// 入り、そこへ移る。名前は省略なら「名前 (2)」の流儀、指定ならシート名の
    /// 決まり(31字・: \\ / ? * [ ] 不可・重複不可)で検査。返りは写しの名前。
    pub(crate) fn copy_sheet_at(&mut self, t: usize, name: Option<&str>) -> Result<String, String> {
        if t >= self.book.sheets.len() {
            return Err(ui::t!("there_no_such_sheet").to_string());
        }
        if self.book.lock_structure {
            return Err(ui::t!("book_structure_locked_refused").to_string());
        }
        let new_name = match name {
            None => copy_sheet_name(&self.book, &self.book.sheets[t].name),
            Some(n) => {
                if !sheet_name_valid(n) {
                    return Err(ui::tf!(
                        "cannot_sheet_name_up",
                        n
                    )
                    .to_string());
                }
                if sheet_name_taken(&self.book, n, None) {
                    return Err(ui::tf!("already_exists", n).to_string());
                }
                n.to_string()
            }
        };
        if !self.commit() {
            return Err(ui::t!("what_typing_rejected_validation").to_string());
        }
        self.remember_ui();
        self.checkpoint_layout();
        let mut copy = self.book.copy_of_sheet(t, &new_name);
        copy.hidden = false;
        let from = self.book.sheets[t].name.clone();
        self.book.sheets.insert(t + 1, copy);
        self.book.copy_pivots(&from, &new_name);
        self.sheet_ui.insert(t + 1, self.sheet_ui[t]);
        for w in self.watch.iter_mut() {
            if w.0 > t {
                w.0 += 1;
            }
        }
        self.sheets_changed();
        self.active = t + 1;
        self.restore_ui();
        self.sync_input();
        recalc_book(&mut self.book, self.active);
        Ok(new_name)
    }

    /// シートを隠す・戻す(タブのメニューと橋(rpc)の共有)。
    /// 最後の見えている1枚は隠せない。隠したのがいまのシートなら見える所へ移る。
    pub(crate) fn set_sheet_hidden(&mut self, t: usize, hidden: bool) -> Result<(), String> {
        if t >= self.book.sheets.len() {
            return Err(ui::t!("there_no_such_sheet").to_string());
        }
        if hidden
            && self.book.sheets.iter().enumerate().filter(|(i, s)| *i != t && !s.hidden).count()
                == 0
        {
            return Err(ui::t!("last_sheet_cant_hidden").to_string());
        }
        self.remember_ui();
        self.checkpoint_layout();
        self.book.sheets[t].hidden = hidden;
        if hidden && self.active == t {
            if let Some(i) = self.book.sheets.iter().position(|s| !s.hidden) {
                self.active = i;
                self.restore_ui();
                self.sync_input();
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// タブのメニューの実行。t = メニューが指しているシート
    pub(crate) fn sheet_menu_action(&mut self, v: &str) {
        let Some(t) = self.sheet_menu_at else { return };
        if t >= self.book.sheets.len() {
            self.sheet_menu_at = None;
            return;
        }
        self.remember_ui(); // sheet_ui をシート数まで育てておく(挿し外しの前提)
        // 構造を守っている間は、構成を変える項目を断る(隠す・戻す・色は通す)
        if matches!(v, "insert" | "delete" | "rename" | "duplicate" | "move_left" | "move_right")
            && self.structure_locked()
        {
            self.sheet_menu_at = None;
            return;
        }
        match v {
            "insert" => {
                let name = unique_sheet_name(&self.book);
                // Euro-Office inserts the new sheet before the one the menu was opened on
                let fresh = self.book.fresh_sheet(&name);
                self.checkpoint_layout();
                self.book.sheets.insert(t, fresh);
                self.sheet_ui.insert(t, (Pos::new(0, 0), Pos::new(0, 0), None));
                for w in self.watch.iter_mut() {
                    if w.0 >= t {
                        w.0 += 1;
                    }
                }
                self.sheets_changed();
                self.active = t;
                self.restore_ui();
                self.sync_input();
                self.status = ui::tf!("inserted_sheet", name).into();
            }
            "delete" => {
                // Euro-Office asks first; the sheet goes when OK is pressed
                self.sheet_menu_at = None;
                self.ask_delete_sheet(t);
                return;
            }
            "rename" => {
                self.begin_sheet_rename(t);
                return; // sheet_menu_at はパネルの確定まで持ち越す
            }
            "large_table" => {
                self.open_large_dialog(t);
                return;
            }
            "large_table_cells" => {
                self.sheet_menu_at = None;
                self.large_to_cells(t);
                return;
            }
            "move_copy" => {
                // Euro-Office's Move or Copy window
                self.sheet_menu_at = None;
                self.open_move_copy(t);
                return;
            }
            "duplicate" => {
                self.status = match self.copy_sheet_at(t, None) {
                    Ok(name) => ui::tf!("created_2", name).into(),
                    Err(e) => e.into(),
                };
            }
            "move_left" | "move_right" => {
                let to = if v == "move_left" {
                    t.checked_sub(1)
                } else {
                    (t + 1 < self.book.sheets.len()).then_some(t + 1)
                };
                let Some(to) = to else {
                    self.status = ui::t!("cant_move_way_already").into();
                    self.sheet_menu_at = None;
                    return;
                };
                self.checkpoint_layout();
                self.book.sheets.swap(t, to);
                self.sheet_ui.swap(t, to);
                for w in self.watch.iter_mut() {
                    w.0 = if w.0 == t { to } else if w.0 == to { t } else { w.0 };
                }
                if self.active == t {
                    self.active = to;
                } else if self.active == to {
                    self.active = t;
                }
                self.sheets_changed();
                self.status = ui::tf!("moved_sheet", self.book.sheets[to].name)
                    .into();
            }
            "hide" => {
                let name = self.book.sheets[t].name.clone();
                self.status = match self.set_sheet_hidden(t, true) {
                    Ok(()) => ui::tf!(
                        "hid_sheet_unhide_brings",
                        name
                    )
                    .into(),
                    Err(e) => e.into(),
                };
            }
            "unhide" => {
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
                    let at = self.status_pop(self.head_w_full() + 24.0, 190.0);
                    self.pick = Some((
                        // シート名は帳票の持ち物 — 訳さない
                        plain(hidden.into_iter().map(|(_, n)| n)),
                        at,
                    ));
                    self.status = ui::t!("hidden_sheets_pick_one").into();
                    self.sheet_menu_at = None;
                    return; // 2段目の一覧へ(pick_kind を戻さない)
                }
            }
            // シートのタブから保護を掛け外し。**そのシートを開いてから**掛ける —
            // いま見ているのと違うシートに黙って掛けない
            "protect_sheet" | "unprotect_sheet" => {
                if t < self.book.sheets.len() {
                    // Open the sheet first: the window protects the sheet it is for
                    self.protect_sheet_button(t);
                }
            }
            "tab_colour" => {
                self.pick_kind = "tab-color";
                // The palette opens to the right of the sheet menu, which is 190 px wide
                let (px, _, _, _) = self.pane_box.get();
                let mx = self.sheet_menu_x + px;
                let at = self.status_pop(mx + 190.0 * self.ui_scale, 190.0);
                self.pick = Some((
                    menu(&[
                        ui::item!("no_colour"),
                        ui::item!("red"),
                        ui::item!("orange"),
                        ui::item!("yellow"),
                        ui::item!("green"),
                        ui::item!("blue"),
                        ui::item!("purple"),
                        ui::item!("grey"),
                    ]),
                    at,
                ));
                return; // sheet_menu_at は色の決定まで持ち越す
            }
            _ => {}
        }
        self.sheet_menu_at = None;
    }

    /// The palette of Euro-Office for the colour lists (font, fill, border and tab colour),
    /// placed where the list would go. A press goes through `apply_pick` with `#RRGGBB`, the
    /// key of the first row, `other` for "More colors" or the key of an extra row.
    pub(crate) fn palette_panel(
        &self,
        vx: f32,
        vy: f32,
        c: &ui::theme::Chrome,
        us: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let kind = self.pick_kind;
        let cell_fmt = self.sheet().get(self.cursor).map(|x| x.fmt.clone());
        let (top, selected, extra): (_, Option<String>, Vec<(gpui::SharedString, gpui::SharedString)>) = match kind {
            "font-color" => (
                (ui::t!("automatic").into(), Some("000000".to_string())),
                cell_fmt.and_then(|f| f.color),
                vec![],
            ),
            "fill-color" => (
                (ui::t!("pal_no_fill").into(), None),
                cell_fmt.and_then(|f| f.fill),
                [ui::item!("apply_pattern"), ui::item!("gradient"), ui::item!("pattern_background_colour")]
                    .iter()
                    .map(|(k, l)| (k.to_string().into(), l.to_string().into()))
                    .collect(),
            ),
            "border-color-pick" => (
                (ui::t!("automatic").into(), Some("000000".to_string())),
                self.pen_color.map(|v| format!("{v:06X}")),
                vec![],
            ),
            "shape-fill-color" => (
                (ui::t!("pal_no_fill").into(), None),
                self.shape_sel.and_then(|i| self.sheet().shapes_new.get(i)).and_then(|sp| sp.fill.clone()),
                vec![],
            ),
            "shape-line-color" => (
                (ui::t!("automatic").into(), Some("000000".to_string())),
                self.shape_sel.and_then(|i| self.sheet().shapes_new.get(i)).and_then(|sp| sp.line.clone()),
                vec![],
            ),
            _ => (
                (ui::t!("pal_no_fill").into(), None),
                self.book.sheets.get(self.sheet_menu_at.unwrap_or(self.active))
                    .and_then(|s| s.tab_color.clone())
                    .map(|h| h.trim_start_matches("FF").to_string()),
                vec![],
            ),
        };
        let top_key = if kind == "fill-color" || kind == "tab-color" || kind == "shape-fill-color" {
            fill_colors()[0].0
        } else {
            font_colors()[0].0
        };
        let more_key = ui::item!("other_type_rrggbb").0;
        let spec = ui::palette::Spec {
            top: Some(top),
            theme: &self.book.theme,
            recent: &self.recent_colors,
            selected: selected.as_deref(),
            extra: &extra,
            labels: ui::palette::Labels {
                theme: ui::t!("pal_theme_colours").into(),
                standard: ui::t!("pal_standard_colours").into(),
                recent: ui::t!("pal_recent_colours").into(),
                more: ui::t!("pal_more_colours").into(),
            },
        };
        let (pane_x, pane_y, room_w, room_h) = self.root_pane();
        let w = us * ui::palette::WIDTH;
        let wx = (vx + pane_x).min(room_w - w - 8.0).max(0.0);
        let (up, at, _) =
            pop_place(self.pop_top.get() + pane_y, vy + pane_y, us * ui::palette::height(&spec), room_h);
        let pal = ui::palette::palette("pick-palette", &spec, c, us, cx, move |this: &mut Calc, pick, cx| {
            let key = match pick {
                ui::palette::Pick::Top => top_key.to_string(),
                ui::palette::Pick::Color(h) => format!("#{h}"),
                ui::palette::Pick::More => more_key.to_string(),
                ui::palette::Pick::Extra(k) => k,
            };
            this.close_pick();
            this.apply_pick(&key, cx);
        });
        let el = div().absolute().left(px(wx)).child(pal);
        if up { el.bottom(px(at)) } else { el.top(px(at)) }.into_any_element()
    }

    /// Keeps a colour chosen with "More colors" for the palette (newest first, ten at most).
    pub(crate) fn add_recent_color(&mut self, hex: &str) {
        let h = hex.trim_start_matches('#').to_uppercase();
        self.recent_colors.retain(|x| *x != h);
        self.recent_colors.insert(0, h);
        self.recent_colors.truncate(10);
    }

    /// シート見出しの色の決定(タブの色の2段目)
    pub(crate) fn set_tab_color(&mut self, v: &str) {
        let Some(t) = self.sheet_menu_at.take() else { return };
        if t >= self.book.sheets.len() {
            return;
        }
        // **鍵をそのまま文に差し込まない。** 見出しを一緒に持って回る
        // A colour of the theme is kept as the theme colour (ECMA-376 18.3.1.93 `tabColor@theme`)
        let theme = v.strip_prefix('#').and_then(|_| ui::palette::take_theme());
        let themed = theme.map(|(i, t)| format!("#{}", book::theme::resolve(&self.book.theme, i, t as f32 / 1000.0)));
        let v = themed.as_deref().unwrap_or(v);
        let custom = v.strip_prefix('#').map(|h| (format!("FF{h}"), format!("#{h}")));
        let (hex, label) = match v {
            _ if custom.is_some() => (None, ""),
            "red" => (Some("FFC00000"), ui::t!("red")),
            "orange" => (Some("FFED7D31"), ui::t!("orange")),
            "yellow" => (Some("FFFFC000"), ui::t!("yellow")),
            "green" => (Some("FF70AD47"), ui::t!("green")),
            "blue" => (Some("FF4472C4"), ui::t!("blue")),
            "purple" => (Some("FF7030A0"), ui::t!("purple")),
            "grey" => (Some("FF7F7F7F"), ui::t!("grey")),
            _ => (None, ""),
        };
        // 1手で戻せる(シート見出しの色もシートの中身 — checkpoint と同じ作法で番号つき)
        self.undo_stack.push(vec![crate::UndoStep::WholeBook(t, Box::new(self.book.sheets[t].clone()))]);
        self.redo_stack.clear();
        let hex = hex.map(|h| h.to_string()).or(custom.as_ref().map(|c| c.0.clone()));
        let label = custom.map(|c| c.1).unwrap_or_else(|| label.to_string());
        if let Some(old) = self.book.sheets[t].tab_color.take() {
            self.book.sheets[t].theme_colors.remove(&old);
        }
        if let (Some(h), Some((i, tint))) = (&hex, theme) {
            let tint = if tint == 0 { String::new() } else { (tint as f32 / 1000.0).to_string() };
            self.book.sheets[t].theme_colors.insert(h.clone(), format!("theme:{i}:{tint}"));
        }
        self.book.sheets[t].tab_color = hex.clone();
        self.dirty = true;
        self.status = if hex.is_some() {
            ui::tf!("tab_colour_set_kept", label).into()
        } else {
            ui::t!("tab_colour_removed").into()
        };
    }
}

impl Calc {
    /// Text to Columns: splits the text of the selected cells of the first column at `delim`
    pub(crate) fn split_text_do(&mut self, delim: &str) {
        let delim = delim.to_string();
        let (a, b) = self.sel_rect();
        let col = a.col;
        let targets: Vec<(Pos, String)> = (a.row..=b.row)
            .filter_map(|r| {
                let p = Pos::new(r, col);
                match self.sheet().get(p).map(|c| &c.value) {
                    Some(book::Value::Text(t)) if t.contains(&delim) => {
                        Some((p, t.clone()))
                    }
                    _ => None,
                }
            })
            .collect();
        if targets.is_empty() {
            self.status = ui::tf!("no_cell_selection_splits", delim).into();
            return;
        }
        self.checkpoint();
        let mut n = 0usize;
        for (p, t) in targets {
            for (k, part) in t.split(&delim).enumerate() {
                let q = Pos::new(p.row, p.col + k as u32);
                let fmt = self.sheet().get(q).map(|c| c.fmt.clone()).unwrap_or_default();
                // **字を割った結果は字のまま**(2026-08-25 発注者)。
                // `Cell::input` を通すと「090-1234-5678」を「-」で
                // 割った先が 90・1234・5678 になり、電話番号と
                // 郵便番号の頭の 0 が落ちます。割る前が字なら、
                // 割った後も字です — Excel のように列ごとの型を
                // 選ばせるのではなく、規則1つで塞ぎます
                let mut cell = Cell {
                    formula: None,
                    value: book::Value::Text(part.to_string()),
                    fmt: Default::default(),
                };
                cell.fmt = fmt;
                self.sheet_mut().set(q, cell);
                n += 1;
            }
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status =
            ui::tf!("split_into_columns_cells", n).into();
}
}

/// The word for "Column" in the language of the program, for the name of a table column
fn column_word() -> String {
    ui::tf!("column", "").trim().to_string()
}

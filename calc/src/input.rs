//! **座標と入力。** 当たり判定・カーソル移動・キーの動作・書式。
//!
//! 画面の px と行列の番号を行き来する所は全部ここ。

use crate::*;

impl Calc {
    /// 見出しの幅・高さ(表示タブで消せる。当たり判定も同じ値を使う)
    pub(crate) fn head_w(&self) -> f32 {
        self.og_w() + if self.show_headers { self.head_w_full() } else { 0.0 }
    }
    /// The row header column's width whether it is shown or not: it follows the digits of the
    /// last visible row, as in Euro-Office
    pub(crate) fn head_w_full(&self) -> f32 {
        head_width(self.view.row + self.rows_fit() + 1) * self.zoom
    }
    pub(crate) fn head_h(&self) -> f32 {
        self.og_h() + if self.show_headers { self.head_row_h() } else { 0.0 }
    }
    /// The height of the column header row, which grows with the zoom as in Euro-Office
    pub(crate) fn head_row_h(&self) -> f32 {
        ROW_H * self.zoom
    }

    /// The width of a column on screen: its millimetres at 96 dpi, the same
    /// width the print gives it, in whole pixels (see [`Self::row_px`])
    pub(crate) fn col_px(&self, c: u32) -> f32 {
        crate::state::whole_px(self.sheet().col_width_mm(c, &self.book.col_basis) * PX_PER_MM * self.zoom)
    }

    /// 列の左端(見出しの右から)
    pub(crate) fn col_x(&self, c: u32) -> f32 {
        (0..c).map(|i| self.col_px(i)).sum()
    }

    pub(crate) fn sel_rect(&self) -> (Pos, Pos) {
        if let Some((lo, hi, an)) = self.sel_box {
            let c = self.cursor;
            if self.anchor == an && (lo.row..=hi.row).contains(&c.row) && (lo.col..=hi.col).contains(&c.col) {
                return (lo, hi);
            }
        }
        let a = self.anchor.unwrap_or(self.cursor);
        let c = self.cursor;
        (Pos::new(a.row.min(c.row), a.col.min(c.col)),
         Pos::new(a.row.max(c.row), a.col.max(c.col)))
    }

    /// Euro-Office's Select in the menu of a table cell: the row of the cursor, the whole
    /// column, the data of the column (without the header and the total row), or the table
    pub(crate) fn table_select(&mut self, id: &str) {
        let Some(t) = self.sheet().tables.iter().find(|t| t.contains(self.cursor)).cloned() else { return };
        let (r0, r1) = (t.a.row + t.header as u32, t.b.row - t.totals as u32);
        let (col, row) = (self.cursor.col, self.cursor.row);
        let (a, b) = match id {
            "tsel-row" => (Pos::new(row, t.a.col), Pos::new(row, t.b.col)),
            "tsel-col" => (Pos::new(t.a.row, col), Pos::new(t.b.row, col)),
            "tsel-data" => (Pos::new(r0.min(r1), col), Pos::new(r1.max(r0), col)),
            _ => (t.a, t.b),
        };
        self.anchor = Some(a);
        self.cursor = b;
    }

    /// More than one cell is selected
    pub(crate) fn sel_is_range(&self) -> bool {
        let (a, b) = self.sel_rect();
        self.anchor.is_some() && a != b
    }

    /// Enter and Tab in a range: the active cell moves to the next (or previous) cell of the
    /// range, down the columns for Enter and along the rows for Tab, and wraps round at the end.
    /// The range stays selected (Euro-Office).
    pub(crate) fn select_step(&mut self, forward: bool, horizontal: bool) {
        if !self.commit() {
            return;
        }
        let (a, b) = self.sel_rect();
        let cur = self.active_cell();
        let (nr, nc) = ((b.row - a.row) as u64 + 1, (b.col - a.col) as u64 + 1);
        let (r, c) = ((cur.row.clamp(a.row, b.row) - a.row) as u64, (cur.col.clamp(a.col, b.col) - a.col) as u64);
        let total = nr * nc;
        let idx = if horizontal { r * nc + c } else { c * nr + r };
        let idx = if forward { (idx + 1) % total } else { (idx + total - 1) % total };
        let (r, c) = if horizontal { (idx / nc, idx % nc) } else { (idx % nr, idx / nr) };
        let at = Pos::new(a.row + r as u32, a.col + c as u32);
        self.sel_box = Some((a, b, self.anchor));
        self.cursor = at;
        self.follow();
        self.sync_input();
    }

    /// True while the selection is whole columns or whole rows or the whole sheet (kept with
    /// the anchor on the last row or column)
    pub(crate) fn whole_line_selected(&self) -> bool {
        self.anchor.is_some_and(|a| a.row == LAST_ROW || a.col == LAST_COL)
    }

    /// Shift+arrow. The active cell (the cursor) stays; the far corner of the range moves.
    pub(crate) fn extend(&mut self, dr: i32, dc: i32) {
        // The keys belong to a selected shape, picture or chart: no cell is selected by them
        if self.object_selected() {
            return;
        }
        if !self.commit() {
            return;
        }
        if self.whole_line_selected() {
            let r = (self.cursor.row as i32 + dr).max(0) as u32;
            let c = (self.cursor.col as i32 + dc).max(0) as u32;
            self.cursor = Pos::new(r.min(LAST_ROW), c.min(LAST_COL));
            self.follow();
            self.sync_input();
            return;
        }
        // After Enter or Tab moved the active cell inside the range, the range is kept by the
        // corner opposite to the active cell
        let far = self.anchor.unwrap_or(self.cursor);
        let r = (far.row as i32 + dr).max(0) as u32;
        let c = (far.col as i32 + dc).max(0) as u32;
        let far = Pos::new(r.min(LAST_ROW), c.min(LAST_COL));
        self.sel_box = None;
        self.anchor = Some(far);
        self.follow_pos(far);
        let (a, b) = self.sel_rect();
        self.status = format!("{}:{}", a.a1(), b.a1()).into();
        self.sync_input();
    }

    /// 見張りから1つ外す(札の × が呼ぶ)。**全部消すのはリボンの「見張り」**
    pub(crate) fn watch_remove(&mut self, si: usize, p: Pos) {
        let before = self.watch.len();
        self.watch.retain(|(s, q)| !(*s == si && *q == p));
        self.status = if self.watch.len() < before {
            ui::tf!("stopped_watching", p.a1()).into()
        } else {
            ui::t!("watch_already_gone").into()
        };
    }

    /// 見張りの札を押したときに、そのセルへ飛ぶ
    pub(crate) fn watch_goto(&mut self, si: usize, p: Pos) {
        self.commit();
        self.active = si.min(self.book.sheets.len().saturating_sub(1));
        self.cursor = p;
        self.anchor = None;
        self.follow();
        self.sync_input();
        self.status = ui::tf!("moved", p.a1()).into();
    }

    /// カーソルが見える位置まで窓を動かす。
    ///
    /// 固定や分割の帯があるときは、その分だけ動ける場所が狭くなります。
    /// 帯の中にカーソルが見えているなら、何も動かしません
    pub(crate) fn follow(&mut self) {
        self.follow_pos(self.cursor);
    }

    /// The same for a cell that is not the cursor: the far end of a range being extended
    pub(crate) fn follow_pos(&mut self, at: Pos) {
        let top = self.top_band();
        let left = self.left_band();
        let in_band =
            |band: Option<(u32, u32)>, v: u32| band.is_some_and(|(f, s)| f > 0 && (s..s + f).contains(&v));
        // The cell must be in view in full: the lines from the first shown one to it are added
        // up with their own sizes (a line that only half fits is not counted as shown), and when
        // they do not fit the window starts at the first line from which they do. The width
        // takes the row header of the window as it will be after the rows moved (it grows with
        // the digits of the last row).
        let band_px = |band: Option<(u32, u32)>, size: &dyn Fn(u32) -> f32| -> f32 {
            band.map_or(0.0, |(f, s)| (s..s + f).map(size).sum())
        };
        let chrome = if self.part.is_some() { self.head_h() + EST_ROW_H } else { 270.0 };
        let avail_h = self.view_h_px - chrome - band_px(top, &|r| self.row_px(r));
        // Before the window is drawn its size is not known: the old estimate stays
        let known = self.view_w_px > 0.0 && self.view_h_px > 0.0;
        // The grid pane as drawn (it is narrower than the window when a side panel is open)
        let pane_w = match self.pane_box.get().2 {
            w if w > 0.0 => w,
            _ => self.view_w_px,
        };
        let first_that_fits = |at: u32, avail: f32, size: &dyn Fn(u32) -> f32| -> u32 {
            let mut v = at;
            let mut sum = size(at);
            while v > 0 && sum + size(v - 1) <= avail {
                v -= 1;
                sum += size(v);
            }
            v
        };
        let fits = |from: u32, at: u32, avail: f32, size: &dyn Fn(u32) -> f32| -> bool {
            (from..=at).map(size).sum::<f32>() <= avail
        };
        let (nr, nc) = (self.rows_snug().saturating_sub(top.map_or(0, |(f, _)| f)).max(1), self.cols_snug().saturating_sub(left.map_or(0, |(f, _)| f)).max(1));
        if !in_band(top, at.row) {
            if at.row < self.view.row {
                self.view.row = at.row;
            } else if known {
                let size = |r: u32| self.row_px(r);
                if !fits(self.view.row, at.row, avail_h, &size) {
                    self.view.row = first_that_fits(at.row, avail_h, &size);
                }
            } else if at.row >= self.view.row + nr {
                self.view.row = at.row + 1 - nr;
            }
        }
        if !in_band(left, at.col) {
            if at.col < self.view.col {
                self.view.col = at.col;
            } else if known {
                // The row header is as wide as the rows now in view need
                let avail_w = pane_w - self.head_w() - 24.0 - band_px(left, &|c| self.col_px(c));
                let size = |c: u32| self.col_px(c);
                if !fits(self.view.col, at.col, avail_w, &size) {
                    self.view.col = first_that_fits(at.col, avail_w, &size);
                }
            } else if at.col >= self.view.col + nc {
                self.view.col = at.col + 1 - nc;
            }
        }
    }

    /// p を呑んでいる結合(あれば (左上, 右下))。
    pub(crate) fn merge_of(&self, p: Pos) -> Option<(Pos, Pos)> {
        self.sheet()
            .merges
            .iter()
            .copied()
            .find(|(a, b)| {
                (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
            })
    }

    pub(crate) fn move_cursor(&mut self, dr: i32, dc: i32) {
        // 普通の移動は選択を解く
        self.anchor = None;
        if !self.commit() {
            return; // 入力規則で戻された(status に候補が出ている)
        }
        let from = self.cursor;
        // The hidden rows (a filter's, a file's, grouped ones) and hidden columns are not
        // stops: a step goes to the next line that shows, and `dr` (a page, for Page Up and
        // Page Down) counts the lines that show, as in Euro-Office. Nothing is left to go to:
        // the cursor stays where it is.
        let (r, c) = {
            let sh = self.sheet();
            let row_shows = |r: u32| !(sh.row_hidden.contains(&r) || sh.filter_hidden.contains(&r));
            let col_shows = |c: u32| !sh.col_hidden.contains(&c);
            let walk = |start: u32, d: i32, max: u32, shows: &dyn Fn(u32) -> bool| -> u32 {
                let dir: i64 = if d < 0 { -1 } else { 1 };
                let mut cur = start as i64;
                for _ in 0..d.unsigned_abs() {
                    let mut nx = cur + dir;
                    while nx >= 0 && nx <= max as i64 && !shows(nx as u32) {
                        nx += dir;
                    }
                    if nx < 0 || nx > max as i64 {
                        break;
                    }
                    cur = nx;
                }
                cur as u32
            };
            (walk(self.cursor.row, dr, LAST_ROW, &row_shows), walk(self.cursor.col, dc, LAST_COL, &col_shows))
        };
        let mut np = Pos::new(r.min(LAST_ROW), c.min(LAST_COL));
        // 結合は1つのセルとして歩く(Excel と同じ):
        // 外から入ったら左上に立ち、左上から同じ向きへ動いたら反対側の外へ抜ける
        if let Some((a, b)) = self.merge_of(np) {
            let inside_from = self.merge_of(from) == Some((a, b));
            np = if inside_from {
                match (dr.signum(), dc.signum()) {
                    (1, _) => Pos::new((b.row + 1).min(LAST_ROW), np.col),
                    (-1, _) => {
                        if a.row == 0 { a } else { Pos::new(a.row - 1, np.col) }
                    }
                    (_, 1) => Pos::new(np.row, (b.col + 1).min(LAST_COL)),
                    (_, -1) => {
                        if a.col == 0 { a } else { Pos::new(np.row, a.col - 1) }
                    }
                    _ => a,
                }
            } else {
                a
            };
            // 抜けた先も別の結合なら、その左上へ
            if let Some((a2, _)) = self.merge_of(np) {
                np = a2;
            }
        }
        self.cursor = np;
        self.follow();
        self.sync_input();
    }

    // ---- 割り当てられた操作 ----
    pub(crate) fn a_backspace(&mut self, _: &ui::Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() {
            if let Some(e) = self.form_editor() { e.backspace(); }
            self.form_edited();
            cx.notify();
            return;
        }
        if self.fn_args.is_some() {
            self.editor().backspace();
            self.fn_args_recalc();
        } else if let Some(d) = &mut self.fn_dlg {
            d.search.backspace();
            d.sel = 0;
        } else if self.pick_filtering() {
            // コンボの検索欄の1文字削除(選択は先頭へ)
            self.editor().backspace();
            self.pick_filter_edited();
        } else if self.file_page_field()
            || self.sp_focus
            || self.macro_dlg.is_some()
            || self.name_edit.is_some()
            || self.filter_panel.is_some()
            || self.dv_dlg.is_some()
            || self.prompt.is_some()
        {
            // パネル・小窓の欄へ(editor() が今の宛先を知っている)
            self.editor().backspace();
            if self.sp_focus {
                self.sp_edited();
            }
        } else if self.editing() || self.edit_armed {
            self.input.backspace();
            self.dirty = true;
        } else if self.object_selected() {
            // A selected shape, picture or chart: Backspace does not clear the cell under it
        } else {
            // セルの上での BackSpace = 中身を消す(Excel と同じ。書式は残る)
            self.clear_selection_now();
        }
        cx.notify();
    }

    /// The array formulas that lie wholly in the selection go with their cells
    pub(crate) fn drop_covered_arrays(&mut self) {
        let (a, b) = self.sel_rect();
        self.book.sheets[self.active].cse.retain(|o, (h, w)| {
            !(a.row <= o.row && b.row >= o.row + *h - 1 && a.col <= o.col && b.col >= o.col + *w - 1)
        });
    }

    /// The range holds a part of an array formula, not the whole of it
    pub(crate) fn range_cuts_array(&self, a: Pos, b: Pos) -> bool {
        self.sheet().cse.iter().any(|(o, (h, w))| {
            let hit = a.row <= o.row + h - 1 && b.row >= o.row && a.col <= o.col + w - 1 && b.col >= o.col;
            let inside = a.row <= o.row && b.row >= o.row + h - 1 && a.col <= o.col && b.col >= o.col + w - 1;
            hit && !inside
        })
    }

    /// The last cell that a paste of `text` at the cursor fills
    pub(crate) fn paste_end(&self, text: &str) -> Option<Pos> {
        let internal = matches!(&self.clip, Some((_, tsv)) if tsv == text);
        let (h, w) = match (&self.clip_cells, internal) {
            (Some(cells), true) => (cells.len() as u32, cells.first().map_or(0, |r| r.len()) as u32),
            _ => {
                let (g, _) = crate::util::outside_grid(text);
                (g.len() as u32, g.iter().map(|r| r.len()).max().unwrap_or(0) as u32)
            }
        };
        (h > 0 && w > 0).then(|| Pos::new((self.cursor.row + h - 1).min(LAST_ROW), (self.cursor.col + w - 1).min(LAST_COL)))
    }

    pub(crate) fn clear_cuts_array(&self) -> bool {
        let (a, b) = self.sel_rect();
        self.range_cuts_array(a, b)
    }

    /// セルの上での BackSpace / Delete の実体。選択(無ければいまのセル)の
    /// 中身を消す。書式は残す。保護中は断る
    pub(crate) fn clear_selection_now(&mut self) {
        // 保護中でも、ロックを外したセルと守る範囲の外は消せます
        if self.cell_locked(self.cursor) || self.sel_locked() {
            self.refuse_locked();
            return;
        }
        if self.clear_cuts_array() {
            self.status = ui::t!("cant_change_array").into();
            return;
        }
        // 範囲のセルしか触らないので、差分で控えます(2026-08-31)
        let (mut a, mut b) = self.sel_rect();
        if self.is_large() {
            // Header cells cannot be emptied; the data cells of a table can
            match self.large_clear_check() {
                Ok(r) => (a, b) = r,
                Err(why) => {
                    self.status = why.into();
                    return;
                }
            }
        }
        // A pivot table all of whose cells are cleared goes with them, as in Excel and
        // Euro-Office
        let name = self.sheet().name.clone();
        let covers = |first: Pos, last: Pos| a.row <= first.row && a.col <= first.col && b.row >= last.row && b.col >= last.col;
        let gone: Vec<usize> = (0..self.book.pivots.len())
            .filter(|&i| {
                let d = &self.book.pivots[i];
                d.sheet == name && d.size.0 > 0 && d.size.1 > 0 && covers(d.dest, Pos::new(d.dest.row + d.size.0 - 1, d.dest.col + d.size.1 - 1))
            })
            .collect();
        let gone_carried = self.book.carried_pivots.iter().any(|c| c.sheet == name && c.at.is_some_and(|(x, y)| covers(x, y)));
        // A whole array formula or a pivot table that goes is a change of the sheet, not of
        // cells only
        if !gone.is_empty()
            || gone_carried
            || self.sheet().cse.iter().any(|(o, _)| (a.row..=b.row).contains(&o.row) && (a.col..=b.col).contains(&o.col))
        {
            self.checkpoint();
        } else {
            self.checkpoint_range(a, b);
        }
        for &i in gone.iter().rev() {
            self.book.pivots.remove(i);
        }
        self.book.carried_pivots.retain(|c| c.sheet != name || !c.at.is_some_and(|(x, y)| covers(x, y)));
        let n = self.clear_range();
        self.sync_input();
        self.status = ui::tf!("contents_cells_cleared_formatting", n).into();
    }
    /// 選んだ範囲の中身を消す(**書式は残す** — 帳票の枠を壊さない)。
    /// 控えを取ってから呼ぶこと。返すのは消したセルの数。
    pub(crate) fn clear_range(&mut self) -> usize {
        if self.is_large() {
            return self.large_clear_range();
        }
        let (a, b) = self.sel_rect();
        self.drop_covered_arrays();
        let mut n = 0usize;
        for r in a.row..=b.row {
            // The rows that a filter hides keep what they hold (Euro-Office)
            if self.row_left_alone(r) {
                continue;
            }
            for c in a.col..=b.col {
                let p = Pos::new(r, c);
                // The reading goes with the text (Excel)
                self.book.sheets[self.active].ph_set(p, None);
                if let Some(cell) = self.sheet().get(p).cloned() {
                    self.book.sheets[self.active].set(p, Cell {
                        formula: None,
                        value: Value::Empty,
                        fmt: cell.fmt,
                    });
                    n += 1;
                }
            }
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        n
    }

    pub(crate) fn a_delete(&mut self, _: &ui::Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() {
            if let Some(e) = self.form_editor() { e.delete(); }
            self.form_edited();
            cx.notify();
            return;
        }
        // パネル・小窓の欄が開いていれば、その欄の1文字削除(セルに流さない)
        if self.file_page_field()
            || self.sp_focus
            || self.macro_dlg.is_some()
            || self.name_edit.is_some()
            || self.fn_dlg.is_some()
            || self.pick_filtering()
            || self.filter_panel.is_some()
            || self.dv_dlg.is_some()
            || self.prompt.is_some()
        {
            self.editor().delete();
            if self.pick_filtering() {
                self.pick_filter_edited();
            }
            if self.sp_focus {
                self.sp_edited();
            }
            cx.notify();
            return;
        }
        if self.fn_args.is_some() {
            self.editor().delete();
            self.fn_args_recalc();
            cx.notify();
            return;
        }
        if self.cell_locked(self.cursor) || self.sel_locked() {
            self.refuse_locked();
            cx.notify();
            return;
        }
        // **配列数式は範囲ごと消す**(Excel と同じ)。一部だけ消すと、
        // 残りが古い値のまま取り残されて帳票が静かに嘘をつく
        {
            let (a, b) = self.sel_rect();
            let hit: Vec<Pos> = self
                .sheet()
                .cse
                .iter()
                .filter(|(o, (h, w))| {
                    // 選んだ範囲と配列の範囲が重なっているか
                    !(o.row + h - 1 < a.row || o.row > b.row
                        || o.col + w - 1 < a.col || o.col > b.col)
                })
                .map(|(o, _)| *o)
                .collect();
            if !hit.is_empty() {
                let covered = hit.iter().all(|o| {
                    let (h, w) = self.sheet().cse[o];
                    o.row >= a.row && o.col >= a.col
                        && o.row + h - 1 <= b.row && o.col + w - 1 <= b.col
                });
                if !covered {
                    self.status = ui::t!(
                        "cant_delete_part_array"
                    )
                    .into();
                    cx.notify();
                    return;
                }
                self.checkpoint();
                for o in hit {
                    let (h, w) = self.sheet_mut().cse.remove(&o).unwrap_or((1, 1));
                    for r in o.row..o.row + h {
                        for c in o.col..o.col + w {
                            let p = Pos::new(r, c);
                            if let Some(cell) = self.sheet_mut().cells.get_mut(&p) {
                                cell.formula = None;
                                cell.value = book::Value::Empty;
                            }
                        }
                    }
                }
                self.dirty = true;
                recalc_book(&mut self.book, self.active);
                self.sync_input();
                self.status = ui::t!("deleted_array_formula_ctrl").into();
                cx.notify();
                return;
            }
        }
        if let Some(i) = self.shape_sel.take() {
            // 束ねた選択(Ctrl+クリック)があればまとめて消す。
            // 後ろから消す=残りの番号がずれない
            let mut idx: Vec<usize> = std::mem::take(&mut self.shape_multi);
            idx.push(i);
            idx.sort_unstable();
            idx.dedup();
            idx.retain(|&k| k < self.sheet().shapes_new.len());
            if !idx.is_empty() {
                self.checkpoint();
                for k in idx.iter().rev() {
                    self.sheet_mut().shapes_new.remove(*k);
                }
                self.dirty = true;
                self.status = if idx.len() == 1 {
                    ui::t!("shape_deleted_ctrl_z").into()
                } else {
                    ui::tf!("deleted_shapes_ctrl_z", idx.len()).into()
                };
            }
            cx.notify();
            return;
        }
        if self.delete_rshape() {
            cx.notify();
            return;
        }
        if self.delete_selected_image() {
            cx.notify();
            return;
        }
        if self.editing() || self.edit_armed {
            // 編集中の Delete は1文字(いつもの文字カーソルの右)
            self.input.delete();
            self.dirty = true;
        } else if self.object_selected() {
            // The object could not be deleted (a group, a chart): the cell under it is left alone
        } else {
            // セルの上での Delete = 中身を消す(選択があれば選択ぶん。Excel と同じ)
            self.clear_selection_now();
        }
        cx.notify();
    }

    /// コピー。選んだ範囲(無ければいまのセル)を TSV で系のクリップボードへ。
    /// 他のアプリにはそのまま貼れる形で、アプリ内には起点を控えて式をずらせる形で。
    pub(crate) fn a_copy(&mut self, _: &ui::Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_now(cx)
    }
    pub(crate) fn copy_now(&mut self, cx: &mut Context<Self>) {
        self.copy_core(cx, true)
    }

    /// Copy. With `visible_only` the rows a filter hides are left out, and the rows that are
    /// left fill the clipboard one after the other (Euro-Office breaks the selection at them;
    /// `WorksheetView.changeSelectOnMultiSelect`). A cut takes the whole range.
    fn copy_core(&mut self, cx: &mut Context<Self>, visible_only: bool) {
        if let Some((_, ed)) = self.prompt.as_ref().filter(|_| self.shape_text_active()) {
            let sel = ed.selection();
            if sel.start != sel.end {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(ed.text()[sel].to_string()));
            }
            return;
        }
        // While the macros dialog is open the cells are not touched
        if let Some(d) = &self.macro_dlg {
            let ed = d.editor_ref();
            let sel = ed.selection();
            if sel.start != sel.end {
                let t = ed.text()[sel].to_string();
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(t));
                self.status = ui::t!("copied_code").into();
            }
            cx.notify();
            return;
        }
        // A selected shape is what Ctrl+C copies; the paste brings it back (Euro-Office)
        if self.shape_sel.is_some() && !self.editing() && self.macro_dlg.is_none() {
            self.shape_menu_action("sh-copy");
            self.shape_clip_live = true;
            cx.notify();
            return;
        }
        // A shape, picture or chart of the file is not copied as cells
        if (self.rsel.is_some() || self.img_sel.is_some()) && !self.editing() {
            cx.notify();
            return;
        }
        self.shape_clip_live = false;
        if self.input.has_selection() {
            // 数式バーの文字を選んでいるなら、その文字のコピー
            let sel = self.input.selection();
            if let Some(s) = self.input.text().get(sel) {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(s.to_string()));
                self.status = ui::t!("copied_2").into();
            }
            cx.notify();
            return;
        }
        let (a, b) = self.sel_rect();
        // On a large table a whole-column selection ends at the last row of the table, and a
        // very big range keeps only its text (the cells would cost more than the table)
        let (a, b, keep_cells) = if self.is_large() {
            match self.large_sel() {
                Ok((a, b)) => (a, b, (b.row - a.row + 1) as u64 * (b.col - a.col + 1) as u64 <= 200_000),
                Err(why) => {
                    self.status = why.into();
                    cx.notify();
                    return;
                }
            }
        } else {
            (a, b, true)
        };
        let rows: Vec<u32> = (a.row..=b.row)
            .filter(|r| !(visible_only && self.sheet().filter_hidden.contains(r)))
            .collect();
        let tsv = if rows.len() == (b.row - a.row + 1) as usize {
            range_tsv(self.sheet(), a, b)
        } else {
            rows.iter().map(|r| range_tsv(self.sheet(), Pos::new(*r, a.col), Pos::new(*r, b.col))).collect::<Vec<_>>().join("\n")
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(tsv.clone()));
        self.clip = Some((a, tsv));
        // セルそのものも控える(形式を選択して貼り付けの材料)
        self.clip_cells = keep_cells.then(|| {
            rows.iter().copied()
                .map(|r| {
                    (a.col..=b.col)
                        .map(|c| self.shown_cell(Pos::new(r, c)).map(|x| x.into_owned()))
                        .collect()
                })
                .collect::<Vec<Vec<_>>>()
        });
        self.clip_ph = if keep_cells {
            rows.iter().copied()
                .map(|r| (a.col..=b.col).map(|c| self.sheet().ph_get(Pos::new(r, c))).collect())
                .collect()
        } else {
            Vec::new()
        };
        self.clip_range = Some((self.active, a, b));
        self.clip_cut = false;
        self.status = ui::tf!("copied", a.a1(), b.a1()).into();
        cx.notify();
    }

    /// Cut: marks the cells like a copy; the paste moves them. A large table is cleared at once.
    pub(crate) fn a_cut(&mut self, _: &ui::Cut, _: &mut Window, cx: &mut Context<Self>) {
        self.cut_now(cx)
    }
    pub(crate) fn cut_now(&mut self, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            if let Some((_, ed)) = &mut self.prompt {
                let sel = ed.selection();
                if sel.start != sel.end {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(ed.text()[sel].to_string()));
                    ed.delete();
                }
            }
            return;
        }
        if self.shape_sel.is_some() && !self.editing() && self.macro_dlg.is_none() {
            self.shape_menu_action("sh-cut");
            self.shape_clip_live = true;
            cx.notify();
            return;
        }
        if (self.rsel.is_some() || self.img_sel.is_some()) && !self.editing() {
            cx.notify();
            return;
        }
        self.shape_clip_live = false;
        if let Some(d) = &mut self.macro_dlg {
            let sel = d.editor_ref().selection();
            if sel.start != sel.end {
                let t = d.editor_ref().text()[sel].to_string();
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(t));
                d.editor_mut().insert("");
                if let Some(p) = d.code_mut() {
                    p.follow();
                }
            }
            cx.notify();
            return;
        }
        if self.input.has_selection() {
            let sel = self.input.selection();
            if let Some(s) = self.input.text().get(sel) {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(s.to_string()));
                self.input.insert("");
                self.dirty = true;
                self.status = ui::t!("cut_selection").into();
            }
            cx.notify();
            return;
        }
        // The cells stay where they are, marked, until the paste moves them (Euro-Office)
        if !self.is_large() {
            if self.clear_cuts_array() {
                self.status = ui::t!("cant_change_array").into();
                cx.notify();
                return;
            }
            self.copy_core(cx, false);
            if let Some((_, a, b)) = self.clip_range {
                self.clip_cut = true;
                let n = (a.row..=b.row)
                    .flat_map(|r| (a.col..=b.col).map(move |c| Pos::new(r, c)))
                    .filter(|p| self.sheet().get(*p).is_some())
                    .count();
                self.status = ui::tf!("cut_cells", n).into();
            }
            cx.notify();
            return;
        }
        // A large table cannot be cut from its header row; the clipboard stays as it was
        let (a, b) = match self.large_clear_check() {
            Ok(r) => r,
            Err(why) => {
                self.status = why.into();
                cx.notify();
                return;
            }
        };
        let tsv = range_tsv(self.sheet(), a, b);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(tsv.clone()));
        self.clip = None;
        self.clip_cells = None;
        self.clip_range = None;
        self.clip_cut = false;
        self.checkpoint_range(a, b);
        let n = self.clear_range();
        self.status = ui::tf!("cut_cells", n).into();
        cx.notify();
    }

    /// 貼り付け。編集中なら文字として、そうでなければセルの格子として。
    pub(crate) fn a_paste(&mut self, _: &ui::Paste, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_now(cx)
    }
    pub(crate) fn paste_now(&mut self, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            let t = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
            if let Some((_, ed)) = &mut self.prompt {
                ed.insert(&t.replace("\r\n", "\n").replace('\r', "\n"));
            }
            return;
        }
        if self.macro_dlg.is_some() {
            let t = cx
                .read_from_clipboard()
                .and_then(|c| c.text())
                .unwrap_or_default();
            if let Some(d) = &mut self.macro_dlg {
                if !t.is_empty() {
                    d.editor_mut().insert(&t);
                    if let Some(p) = d.code_mut() {
                        p.follow();
                    }
                }
            }
            cx.notify();
            return;
        }
        // A read-only part takes nothing. On a protected sheet a paste goes where the cells are
        // unlocked; if any cell it would fill is locked, none is pasted (Euro-Office)
        if self.part_ro() {
            self.status =
                ui::t!("sheet_protected_protection_tab").into();
            cx.notify();
            return;
        }
        if self.sheet().protected && (self.shape_clip_live || self.object_selected()) {
            self.status =
                ui::t!("sheet_protected_protection_tab").into();
            cx.notify();
            return;
        }
        if self.sheet().protected && !self.editing() {
            let end = cx.read_from_clipboard().and_then(|c| c.text()).and_then(|t| self.paste_end(&t));
            let end = end.unwrap_or(self.cursor);
            let at = self.cursor;
            if (at.row..=end.row).any(|r| (at.col..=end.col).any(|c| self.cell_locked(Pos::new(r, c)))) {
                self.refuse_locked();
                cx.notify();
                return;
            }
        }
        if self.shape_clip_live && self.shape_clip.is_some() && !self.editing() {
            self.shape_menu_action("sh-paste");
            cx.notify();
            return;
        }
        // A selected shape takes the text into its own text; picture or chart: nothing reaches a cell
        if self.object_selected() {
            if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.is_empty()) {
                if self.shape_takes_typing() {
                    if let Some((_, ed)) = &mut self.prompt {
                        ed.insert(&t.replace("\r\n", "\n").replace('\r', "\n"));
                    }
                }
            }
            cx.notify();
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) else {
            self.status = ui::t!("nothing_paste").into();
            cx.notify();
            return;
        };
        if text.is_empty() {
            cx.notify();
            return;
        }
        if self.editing() {
            // 打ちかけの間は文字の貼り付け(書きかけの式に継ぎ足す使い方)
            self.input.insert(&text);
            self.dirty = true;
            cx.notify();
            return;
        }
        // The cells that come in must not cut an array formula in two (Euro-Office:
        // CannotChangeFormulaArray); one that lies wholly under them goes
        if let Some(end) = self.paste_end(&text) {
            if self.range_cuts_array(self.cursor, end) {
                self.status = ui::t!("cant_change_array").into();
                cx.notify();
                return;
            }
        }
        // アプリ内のコピーなら、式の相対参照を貼り付け先へずらす
        let shift = match &self.clip {
            Some((org, tsv)) if *tsv == text => Some((
                self.cursor.row as i64 - org.row as i64,
                self.cursor.col as i64 - org.col as i64,
            )),
            _ => None,
        };
        if self.is_large() {
            self.large_paste(&text, shift);
            cx.notify();
            return;
        }
        // The cells that were cut move to the cursor: the formulas that referred to them follow
        if let (true, Some((si, a, b)), Some(_)) = (self.clip_cut, self.clip_range, shift) {
            if si == self.active {
                let at = self.cursor;
                let (dr, dc) = (at.row as i64 - a.row as i64, at.col as i64 - a.col as i64);
                self.checkpoint_book();
                // Every reference to the cells follows them, in the other sheets too
                book::retarget_refs(&mut self.book, si, a, b, si, dr, dc);
                let n = self.book.sheets[self.active].move_range_keep_refs(a, b, dr, dc);
                self.clip = None;
                self.clip_cells = None;
                self.clip_range = None;
                self.clip_cut = false;
                recalc_book(&mut self.book, self.active);
                self.dirty = true;
                self.anchor = Some(at);
                self.cursor = Pos::new(b.row + at.row - a.row, b.col + at.col - a.col);
                self.sync_input();
                self.status = ui::tf!("pasted_cells_formatting_too", n).into();
                cx.notify();
                return;
            }
        }
        // A cut that goes to another sheet is a paste, then the source is cleared: one step for both
        let cut_from = self.clip_range.filter(|_| self.clip_cut && shift.is_some());
        if cut_from.is_some() {
            self.checkpoint_book();
        } else {
            self.checkpoint();
        }
        let at = self.cursor;
        if let Some(end) = self.paste_end(&text) {
            let sh = &mut self.book.sheets[self.active];
            sh.cse.retain(|o, _| !(o.row >= at.row && o.row <= end.row && o.col >= at.col && o.col <= end.col));
        }
        // **このアプリでコピーした範囲なら、書式も一緒に貼る**(本家と同じ。
        // 発注者 2026-08-14)。外から来た TSV には書式が無いので中身だけ —
        // その場合だけ貼り先の書式を据え置く(帳票の枠を壊さない)
        let (n, with_fmt) = match (&self.clip_cells, shift) {
            (Some(cells), Some(_)) => {
                let mut cells = cells.clone();
                let mut shift = shift;
                if let Some((si, a, b)) = cut_from {
                    // A cut keeps what the formulas point at: the references follow the cells
                    // (also those of the other sheets), and the formulas are not shifted
                    let (dr, dc) = (at.row as i64 - a.row as i64, at.col as i64 - a.col as i64);
                    book::retarget_refs(&mut self.book, si, a, b, self.active, dr, dc);
                    cells = (a.row..=b.row)
                        .map(|r| {
                            (a.col..=b.col)
                                .map(|c| self.book.sheets[si].get(Pos::new(r, c)).cloned())
                                .collect()
                        })
                        .collect();
                    shift = None;
                }
                let n = paste_all_cells(&mut self.book.sheets[self.active], at, &cells, shift);
                // The readings come with the cells (Excel); text from outside has none
                for (dr, row) in self.clip_ph.clone().into_iter().enumerate() {
                    for (dc, ph) in row.into_iter().enumerate() {
                        let p = Pos::new(at.row + dr as u32, at.col + dc as u32);
                        self.book.sheets[self.active].ph_set(p, ph);
                    }
                }
                (n, true)
            }
            _ => {
                let date1904 = self.book.date1904;
                let sheet = &mut self.book.sheets[self.active];
                match crate::util::outside_grid(&text) {
                    (grid, true) => {
                        let n = crate::util::paste_markdown_grid(sheet, at, &grid, date1904);
                        if grid.iter().flatten().any(|t| t.contains('\n')) {
                            self.refit_rows(at.row..=at.row + grid.len() as u32 - 1);
                        }
                        (n, false)
                    }
                    (grid, false) => (paste_grid(sheet, at, &grid, shift), false),
                }
            }
        };
        if let Some((si, a, b)) = cut_from {
            for r in a.row..=b.row {
                for c in a.col..=b.col {
                    let p = Pos::new(r, c);
                    self.book.sheets[si].cells.remove(&p);
                    self.book.sheets[si].ph_set(p, None);
                }
            }
            self.clip = None;
            self.clip_cells = None;
            self.clip_range = None;
            self.clip_cut = false;
            recalc_book(&mut self.book, si);
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = if with_fmt {
            ui::tf!("pasted_cells_formatting_too", n)
        } else {
            ui::tf!("pasted_cells_text_another", n)
        }
        .into();
        cx.notify();
    }
    /// 数式バーを打ちかけか(バーの中身がセルの保存内容から変わっているか)。
    /// バーには選んだセルの中身が常に写っているので、**空かどうかでは分からない**
    /// — 中身のあるセルで矢印が「見えない文字カーソル」に化け、
    /// セルから出られなくなる(踏んで直した)。
    /// 範囲を選んだまま打ち始めた — 字の入り先は**選択の起点**
    /// (Excel のアクティブセルと同じ)。cursor は動いた側の端に居るので、
    /// 両端を入れ替えて起点へ戻す。選択の範囲は変わらない。
    /// これが無いと「選んで 1 を打って Ctrl+D」の 1 が選択の下端に入り、
    /// 下向きコピーに上書きされて消える(発注者 2026-08-14 に報告された
    /// 「最後の行に入らない」の正体)
    pub(crate) fn edit_at_origin(&mut self) {
        // A whole column or row: the first cell of it goes under the cursor, and the selection
        // stays as it is (the box keeps its rectangle). Any other range has its active cell
        // under the cursor already.
        if let Some(origin) = self.whole_line_origin() {
            if origin != self.cursor {
                let (lo, hi) = self.sel_rect();
                self.sel_box = Some((lo, hi, self.anchor));
                self.cursor = origin;
                self.follow();
            }
        }
    }

    /// A cell typed over (Euro-Office's editor without focus): an arrow key ends the entry and
    /// moves. Not for a formula, where the caret keeps the arrow keys, and not while an input
    /// method holds marked text.
    pub(crate) fn enter_commits(&self) -> bool {
        self.edit_armed && self.edit_enter && !self.input.text().starts_with('=')
            && self.input.marked_range().is_none()
    }

    pub(crate) fn editing(&self) -> bool {
        // What the box shows for the cell: an array formula is in braces, and R1C1 changes the
        // references. Compared with the plain text, the first cell of an array always looked
        // edited (a paste went into the box, Backspace deleted a letter of it).
        let saved = self.input_text_of(self.active_cell());
        self.input.text() != saved
    }

    pub(crate) fn a_left(&mut self, _: &ui::Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.sp_focus {
            self.sp_editor().move_char(false, false);
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::Left) {
            cx.notify();
            return;
        }
        if self.form.is_some() {
            if let Some(e) = self.form_editor() { e.move_char(false, false); }
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() || self.file_page_field() {
            self.editor().move_char(false, false);
            cx.notify();
            return;
        }
        // 小窓 → パネル → 打ちかけの文字 → セル、の順で見る
        if self.fl_takes_keys() {
            self.fl_tree.select_side(false);
            cx.notify();
            return;
        }
        if let Some(ed) = &mut self.name_edit { ed.move_char(false, false) }
        else if self.fn_args.is_some() { self.editor().move_char(false, false) }
        else if let Some(d) = &mut self.fn_dlg { d.search.move_char(false, false) }
        else if let Some(ed) = &mut self.pick_filter { ed.move_char(false, false) }
        else if let Some((_, ed)) = &mut self.prompt { ed.move_char(false, false) }
        else if self.pick_by_key(0, -1, false) {}
        else if self.enter_commits() { self.move_cursor(0, -1) }
        else if self.editing() || self.edit_armed { self.input.move_char(false, false) }
        else { self.move_cursor(0, -1) }
        cx.notify();
    }
    pub(crate) fn a_right(&mut self, _: &ui::Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.sp_focus {
            self.sp_editor().move_char(true, false);
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::Right) {
            cx.notify();
            return;
        }
        if self.form.is_some() {
            if let Some(e) = self.form_editor() { e.move_char(true, false); }
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() || self.file_page_field() {
            self.editor().move_char(true, false);
            cx.notify();
            return;
        }
        if self.fl_takes_keys() {
            self.fl_tree.select_side(true);
            cx.notify();
            return;
        }
        if let Some(ed) = &mut self.name_edit { ed.move_char(true, false) }
        else if self.fn_args.is_some() { self.editor().move_char(true, false) }
        else if let Some(d) = &mut self.fn_dlg { d.search.move_char(true, false) }
        else if let Some(ed) = &mut self.pick_filter { ed.move_char(true, false) }
        else if let Some((_, ed)) = &mut self.prompt { ed.move_char(true, false) }
        else if self.pick_by_key(0, 1, false) {}
        else if self.enter_commits() { self.move_cursor(0, 1) }
        else if self.editing() || self.edit_armed { self.input.move_char(true, false) }
        else { self.move_cursor(0, 1) }
        cx.notify();
    }
    pub(crate) fn a_doc_home(&mut self, _: &ui::DocHome, _: &mut Window, cx: &mut Context<Self>) {
        // In the text of a shape Ctrl+Home goes to the start of the text
        if self.shape_text_active() {
            if let Some((_, ed)) = &mut self.prompt {
                let to = 0;
                ed.move_to(to, false);
            }
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.doc_edge(false, false);
            }
            cx.notify();
            return;
        }
        // Ctrl+Home は A1 へ(表計算の作法)
        self.anchor = None;
        if !self.commit() {
            cx.notify();
            return;
        }
        self.cursor = Pos::new(0, 0);
        self.follow();
        self.sync_input();
        cx.notify();
    }
    pub(crate) fn a_doc_end(&mut self, _: &ui::DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        // In the text of a shape Ctrl+End goes to the end of the text
        if self.shape_text_active() {
            if let Some((_, ed)) = &mut self.prompt {
                let to = ed.text().len();
                ed.move_to(to, false);
            }
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.doc_edge(true, false);
            }
            cx.notify();
            return;
        }
        // Ctrl+End は使われている範囲の右下へ
        self.anchor = None;
        if !self.commit() {
            cx.notify();
            return;
        }
        let (rows, cols) = self.sheet().extent();
        if rows > 0 {
            self.cursor = Pos::new(rows - 1, cols.saturating_sub(1));
        }
        self.follow();
        self.sync_input();
        cx.notify();
    }
    /// Where Ctrl+arrow goes (as in Euro-Office and Excel):
    /// - from a filled cell with a filled neighbour: to the end of the block of filled cells
    /// - otherwise (the cell or its neighbour is empty): to the next filled cell
    /// - when there is none: to the last visible row or column of the sheet
    ///
    /// Hidden rows and columns are stepped over, they are never a stop. The part of the
    /// sheet outside the used range is not walked: it holds nothing, so the jump goes
    /// straight to the end of the sheet (or, going up or left, into the used range).
    pub(crate) fn data_edge(&self, dr: i32, dc: i32) -> Pos {
        self.data_edge_from(self.cursor, dr, dc)
    }

    /// `data_edge` from any cell (Ctrl+Shift+arrow starts at the far end of the range)
    pub(crate) fn data_edge_from(&self, from: Pos, dr: i32, dc: i32) -> Pos {
        let sh = self.sheet();
        // A large table is asked directly, so a walk down a million rows builds nothing
        let data = sh.data.as_deref();
        let has = |p: Pos| match data {
            Some(d) => d.sheet_has_value(p),
            None => self.shown_cell(p).is_some_and(|c| !c.value.is_empty()),
        };
        let (rows, cols) = sh.extent();
        // The end of the sheet is where the cursor can go (a large table can be longer)
        let (last_row, last_col) = (LAST_ROW.max(rows.saturating_sub(1)), LAST_COL.max(cols.saturating_sub(1)));
        let vertical = dr != 0;
        let hidden = |p: Pos| {
            if vertical {
                sh.row_hidden.contains(&p.row) || sh.filter_hidden.contains(&p.row)
            } else {
                sh.col_hidden.contains(&p.col)
            }
        };
        // One step in the direction over hidden lines; `None` past the edge of the sheet
        let step = |p: Pos| -> Option<Pos> {
            let mut q = p;
            loop {
                let (r, c) = (q.row as i64 + dr as i64, q.col as i64 + dc as i64);
                if r < 0 || c < 0 || r > last_row as i64 || c > last_col as i64 {
                    return None;
                }
                q = Pos::new(r as u32, c as u32);
                if !hidden(q) {
                    return Some(q);
                }
            }
        };
        // The last visible row or column of the sheet in the direction
        let sheet_end = |p: Pos| -> Pos {
            let mut q = match (dr, dc) {
                (1, _) => Pos::new(last_row, p.col),
                (-1, _) => Pos::new(0, p.col),
                (_, 1) => Pos::new(p.row, last_col),
                _ => Pos::new(p.row, 0),
            };
            // A hidden last line: go back toward where the move started
            while hidden(q) {
                let (r, c) = (q.row as i64 - dr as i64, q.col as i64 - dc as i64);
                if r < 0 || c < 0 || r > last_row as i64 || c > last_col as i64 {
                    return p;
                }
                q = Pos::new(r as u32, c as u32);
            }
            q
        };
        let Some(next) = step(from) else { return from };
        if has(from) && has(next) {
            // To the end of the block (the stop is before the first empty cell)
            let mut cur = next;
            while let Some(n) = step(cur) {
                if !has(n) {
                    break;
                }
                cur = n;
            }
            return cur;
        }
        // To the next filled cell; none: the end of the sheet
        let mut cur = next;
        loop {
            if has(cur) {
                return cur;
            }
            let beyond = if dr > 0 { cur.row >= rows } else if dc > 0 { cur.col >= cols } else { false };
            if beyond {
                return sheet_end(from);
            }
            // Going up or left from outside the used range: nothing is there, enter it
            if dr < 0 && cur.row >= rows {
                if rows == 0 {
                    return sheet_end(from);
                }
                cur = Pos::new(rows - 1, cur.col);
                if hidden(cur) {
                    match step(cur) {
                        Some(n) => cur = n,
                        None => return cur,
                    }
                }
                continue;
            }
            if dc < 0 && cur.col >= cols {
                if cols == 0 {
                    return sheet_end(from);
                }
                cur = Pos::new(cur.row, cols - 1);
                if hidden(cur) {
                    match step(cur) {
                        Some(n) => cur = n,
                        None => return cur,
                    }
                }
                continue;
            }
            match step(cur) {
                Some(n) => cur = n,
                None => return cur,
            }
        }
    }

    /// Ctrl+矢印(移動)と Ctrl+Shift+矢印(選択を伸ばす)の共通の実体
    pub(crate) fn go_edge(&mut self, dr: i32, dc: i32, extend: bool, cx: &mut Context<Self>) {
        if extend && self.object_selected() {
            cx.notify();
            return;
        }
        if !self.commit() {
            cx.notify();
            return;
        }
        if extend && !self.whole_line_selected() {
            // The active cell stays; the far corner goes to the edge of the data
            let far = self.anchor.unwrap_or(self.cursor);
            self.sel_box = None;
            let to = self.data_edge_from(far, dr, dc);
            self.anchor = Some(to);
            self.follow_pos(to);
        } else {
            if !extend {
                self.anchor = None;
            }
            self.cursor = self.data_edge(dr, dc);
            self.follow();
        }
        self.sync_input();
        if extend {
            let (a, b) = self.sel_rect();
            self.status = format!("{}:{}", a.a1(), b.a1()).into();
        }
        cx.notify();
    }
    // Ctrl+矢印は素では「データの端へ」。**図形を選んでいる間だけ**
    // 1px 動かすほうへ回す(2026-08-13 発注者)。選んでいなければ従来どおり
    pub(crate) fn a_word_left(&mut self, _: &ui::WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_word(false, false);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.word_move(false, false);
            }
            cx.notify();
            return;
        }
        if self.nudge_shape(-1.0, 0.0) {
            cx.notify();
            return;
        }
        self.go_edge(0, -1, false, cx);
    }
    pub(crate) fn a_word_right(&mut self, _: &ui::WordRight, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_word(true, false);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.word_move(true, false);
            }
            cx.notify();
            return;
        }
        if self.nudge_shape(1.0, 0.0) {
            cx.notify();
            return;
        }
        self.go_edge(0, 1, false, cx);
    }
    pub(crate) fn a_sel_word_left(&mut self, _: &ui::SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_word(false, true);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.word_move(false, true);
            }
            cx.notify();
            return;
        }
        self.go_edge(0, -1, true, cx);
    }
    pub(crate) fn a_sel_word_right(
        &mut self,
        _: &ui::SelectWordRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shape_text_active() {
            self.shape_text_word(true, true);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.word_move(true, true);
            }
            cx.notify();
            return;
        }
        self.go_edge(0, 1, true, cx);
    }
    pub(crate) fn a_edge_up(&mut self, _: &ui::EdgeUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            cx.notify();
            return;
        }
        if self.nudge_shape(0.0, -1.0) {
            cx.notify();
            return;
        }
        self.go_edge(-1, 0, false, cx);
    }
    pub(crate) fn a_edge_down(&mut self, _: &ui::EdgeDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            cx.notify();
            return;
        }
        if self.nudge_shape(0.0, 1.0) {
            cx.notify();
            return;
        }
        self.go_edge(1, 0, false, cx);
    }
    pub(crate) fn a_sel_edge_up(&mut self, _: &ui::SelectEdgeUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            if let Some((_, ed)) = &mut self.prompt {
                ed.move_to(0, true);
            }
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            cx.notify();
            return;
        }
        self.go_edge(-1, 0, true, cx);
    }
    pub(crate) fn a_sel_edge_down(&mut self, _: &ui::SelectEdgeDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            if let Some((_, ed)) = &mut self.prompt {
                let n = ed.text().len();
                ed.move_to(n, true);
            }
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            cx.notify();
            return;
        }
        self.go_edge(1, 0, true, cx);
    }
    pub(crate) fn a_page_up(&mut self, _: &ui::PageUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.page(false, false);
            }
            cx.notify();
            return;
        }
        self.move_cursor(-(self.rows_snug() as i32 - 1).max(1), 0);
        cx.notify();
    }
    pub(crate) fn a_page_down(&mut self, _: &ui::PageDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.page(true, false);
            }
            cx.notify();
            return;
        }
        self.move_cursor((self.rows_snug() as i32 - 1).max(1), 0);
        cx.notify();
    }
    pub(crate) fn a_up(&mut self, _: &ui::Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.sp_combo_step(false) {
            cx.notify();
            return;
        }
        if self.shape_text_active() {
            self.shape_text_updown(false, false);
            cx.notify();
            return;
        }
        if self.form.is_some() {
            self.form_updown(false);
            cx.notify();
            return;
        }
        if self.fl_takes_keys() {
            self.fl_tree.select_step(false);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.move_line(false, false);
            }
        } else if let Some(a) = &mut self.fn_args {
            a.focus = a.focus.saturating_sub(1);
        } else if let Some(d) = &mut self.fn_dlg {
            d.sel = d.sel.saturating_sub(1);
        } else if self.dv_menu_move(false) {
            // 入力規則の小窓のドロップダウン(手順3)
        } else if self.pick_filtering() || self.fn_complete_open() {
            self.pick_move(false);
        } else if self.pick_by_key(-1, 0, false) {
            // A formula in enter mode: the reference cursor moves up
        } else if self.edit_armed && !self.enter_commits() && self.edit_vertical(true, false) {
            // Edit mode: Up moves the caret between lines
        } else {
            self.move_cursor(-1, 0);
        }
        cx.notify();
    }
    pub(crate) fn a_down(&mut self, _: &ui::Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.sp_combo_step(true) {
            cx.notify();
            return;
        }
        if self.shape_text_active() {
            self.shape_text_updown(true, false);
            cx.notify();
            return;
        }
        if self.form.is_some() {
            self.form_updown(true);
            cx.notify();
            return;
        }
        if self.fl_takes_keys() {
            self.fl_tree.select_step(true);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.move_line(true, false);
            }
        } else if let Some(a) = &mut self.fn_args {
            a.focus = (a.focus + 1).min(a.eds.len().saturating_sub(1));
        } else if let Some(d) = &mut self.fn_dlg {
            let n = fn_filtered(d.search.text(), d.group).len();
            d.sel = (d.sel + 1).min(n.saturating_sub(1));
        } else if self.dv_menu_move(true) {
            // 入力規則の小窓のドロップダウン(手順3)
        } else if self.pick_filtering() || self.fn_complete_open() {
            self.pick_move(true);
        } else if self.pick_by_key(1, 0, false) {
            // A formula in enter mode: the reference cursor moves down
        } else if self.edit_armed && !self.enter_commits() && self.edit_vertical(false, false) {
            // Edit mode: Down moves the caret between lines
        } else {
            self.move_cursor(1, 0);
        }
        cx.notify();
    }
    /// Home。.py の編集画面では「字の始まり ⇄ 行頭」を行き来します。
    /// 表ではその行の A 列へ移ります。セルの文字を打っている途中は
    /// 打ちかけの文の先頭へ動きます
    pub(crate) fn a_home(&mut self, _: &ui::Home, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_home_end(false, false);
            cx.notify();
            return;
        }
        if self.sp_focus {
            self.sp_editor().move_to(0, false);
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::Home) {
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.home(false);
            } else {
                self.editor().move_to(0, false);
            }
        } else if self.name_edit.is_some()
            || self.fn_args.is_some()
            || self.fn_dlg.is_some()
            || self.pick_filter.is_some()
            || self.prompt.is_some()
        {
            // 小窓の欄は Home を受けません(欄の左右は ← → で動かします)
        } else if self.editing() || self.edit_armed {
            self.input.move_to(0, false);
        } else {
            self.row_edge(false);
        }
        cx.notify();
    }
    /// End。表ではその行で使っている最後の列へ移ります
    pub(crate) fn a_end(&mut self, _: &ui::End, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_home_end(true, false);
            cx.notify();
            return;
        }
        if self.sp_focus {
            let n = self.sp_editor_ref().text().len();
            self.sp_editor().move_to(n, false);
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::End) {
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.end(false);
            } else {
                let n = self.editor_ref().text().len();
                self.editor().move_to(n, false);
            }
        } else if self.name_edit.is_some()
            || self.fn_args.is_some()
            || self.fn_dlg.is_some()
            || self.pick_filter.is_some()
            || self.prompt.is_some()
        {
        } else if self.editing() || self.edit_armed {
            let n = self.input.text().len();
            self.input.move_to(n, false);
        } else {
            self.row_edge(true);
        }
        cx.notify();
    }
    /// Shift+Home / Shift+End. The code of the macros dialog and the text of a cell being
    /// edited select to the start (end) of the line; on the grid the selection reaches the
    /// first column (the last used column) of the row
    pub(crate) fn select_row_edge(&mut self, last: bool, cx: &mut Context<Self>) {
        if self.object_selected() && self.macro_dlg.is_none() {
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                if last { p.end(true) } else { p.home(true) }
            } else {
                let n = if last { self.editor_ref().text().len() } else { 0 };
                self.editor().move_to(n, true);
            }
        } else if self.name_edit.is_some()
            || self.fn_args.is_some()
            || self.fn_dlg.is_some()
            || self.pick_filter.is_some()
            || self.prompt.is_some()
        {
        } else if self.editing() || self.edit_armed {
            let n = if last { self.input.text().len() } else { 0 };
            self.input.move_to(n, true);
        } else {
            // The far corner of the range moves (the active cell stays)
            let far = self.anchor.unwrap_or(self.cursor);
            let row = far.row;
            let to = if last {
                self.sheet()
                    .cells
                    .iter()
                    .filter(|(p, c)| p.row == row && (c.formula.is_some() || !c.value.is_empty()))
                    .map(|(p, _)| p.col)
                    .max()
                    .unwrap_or(far.col)
            } else {
                0
            };
            self.extend(0, to as i32 - far.col as i32);
        }
        cx.notify();
    }
    pub(crate) fn a_select_home(&mut self, _: &ui::SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_home_end(false, true);
            cx.notify();
            return;
        }
        self.select_row_edge(false, cx);
    }
    pub(crate) fn a_select_end(&mut self, _: &ui::SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_home_end(true, true);
            cx.notify();
            return;
        }
        self.select_row_edge(true, cx);
    }
    /// Shift+PageUp / Shift+PageDown: select by a page (the code and a cell being edited go
    /// to the start or the end of their text)
    pub(crate) fn select_page(&mut self, down: bool, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            if let Some((_, ed)) = &mut self.prompt {
                let n = if down { ed.text().len() } else { 0 };
                ed.move_to(n, true);
            }
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.page(down, true);
            }
        } else if self.editing() || self.edit_armed {
            let n = if down { self.input.text().len() } else { 0 };
            self.input.move_to(n, true);
        } else if self.name_edit.is_none() && self.fn_args.is_none() && self.fn_dlg.is_none() && self.prompt.is_none() {
            let page = (self.rows_snug() as i32 - 1).max(1);
            self.extend(if down { page } else { -page }, 0);
        }
        cx.notify();
    }
    pub(crate) fn a_select_page_up(&mut self, _: &ui::SelectPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.select_page(false, cx);
    }
    pub(crate) fn a_select_page_down(&mut self, _: &ui::SelectPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.select_page(true, cx);
    }
    /// いまの行の端へ。`last` が偽なら A 列、真ならその行で中身のある
    /// 最後の列です。行に中身が無ければ動きません
    pub(crate) fn row_edge(&mut self, last: bool) {
        self.anchor = None;
        if !self.commit() {
            return;
        }
        let row = self.cursor.row;
        let col = if last {
            let Some(c) = self
                .sheet()
                .cells
                .iter()
                .filter(|(p, c)| p.row == row && (c.formula.is_some() || !c.value.is_empty()))
                .map(|(p, _)| p.col)
                .max()
            else {
                return;
            };
            c
        } else {
            0
        };
        self.cursor = Pos::new(row, col);
        self.follow();
        self.sync_input();
    }
    pub(crate) fn a_tab(&mut self, _: &ui::Tab, _: &mut Window, cx: &mut Context<Self>) {
        if self.sp_focus {
            let max = if self.sp.replace { 1 } else { 0 };
            self.sp.field = if self.sp.field >= max { 0 } else { self.sp.field + 1 };
            cx.notify();
            return;
        }
        if self.sort_dlg.is_some() {
            self.sort_dlg_tab(false);
            cx.notify();
            return;
        }
        if self.form.is_some() {
            self.form_tab(false);
            cx.notify();
            return;
        }
        // The function list of a formula being typed: Tab inserts the selected function
        if self.fn_complete_open() {
            self.pick_confirm(cx);
            cx.notify();
            return;
        }
        // .py では字下げ(空白4つ)。Python は字下げが構文なので、
        // タブ文字ではなく空白で入れる
        if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
            p.indent(false);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            return;
        }
        if let Some(a) = &mut self.fn_args {
            if !a.eds.is_empty() {
                a.focus = (a.focus + 1) % a.eds.len();
            }
        } else if self.sel_is_range() {
            self.select_step(true, true);
        } else {
            let start = self
                .last_tab
                .filter(|(_, at)| *at == self.cursor)
                .map_or(self.cursor.col, |(c, _)| c);
            self.move_cursor(0, 1);
            self.last_tab = Some((start, self.cursor));
        }
        cx.notify();
    }
    /// Shift+Tab = 左へ(Tab の逆)。関数の引数の小窓では前の欄へ戻ります。
    pub(crate) fn a_shift_tab(&mut self, _: &ui::ShiftTab, _: &mut Window, cx: &mut Context<Self>) {
        if self.sort_dlg.is_some() {
            self.sort_dlg_tab(true);
            cx.notify();
            return;
        }
        if self.form.is_some() {
            self.form_tab(true);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.indent(true);
            }
            cx.notify();
            return;
        }
        if let Some(a) = &mut self.fn_args {
            if !a.eds.is_empty() {
                a.focus = (a.focus + a.eds.len() - 1) % a.eds.len();
            }
        } else if self.sel_is_range() {
            self.select_step(false, true);
        } else {
            self.move_cursor(0, -1);
        }
        cx.notify();
    }
    /// Ctrl+Shift+Enter = **昔ながらの配列数式**。選んだ範囲に同じ式を
    /// 入れ、範囲いっぱいに答えを配る。範囲を選んでいなければ今のセル1つ。
    ///
    /// 動的配列(FILTER などのスピル)がある今でもこれが要るのは、
    /// **古い帳票がこの形で書かれている**から。読めて書けて、同じ手で
    /// 直せないと乗り換えられない。
    /// Shift+F3 = 関数の挿入(本家と同じ鍵)
    pub(crate) fn a_insert_fn(&mut self, _: &ui::InsertFn, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("insert-function", cx);
        cx.notify();
    }
    /// Ctrl+Shift+% = パーセント書式
    pub(crate) fn a_percent(&mut self, _: &ui::PercentFmt, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("percents", cx);
        cx.notify();
    }
    /// Ctrl+P = 印刷。**こちらは紙に出す口を持たないので PDF にする** —
    /// 「印刷しました」と言って何も出ないより、出来た物を渡す
    pub(crate) fn a_print(&mut self, _: &ui::Print, _: &mut Window, cx: &mut Context<Self>) {
        // A part has no file dialogs and no window of its own to change
        if self.part.is_some() {
            return;
        }
        self.print_open();
        cx.notify();
    }
    /// F11 = 全画面(帳票を広く見る)
    pub(crate) fn a_fullscreen(&mut self, _: &ui::FullScreen, window: &mut Window, cx: &mut Context<Self>) {
        if self.part.is_some() {
            return;
        }
        window.toggle_fullscreen();
        self.status = ui::t!("toggled_full_screen_f11").into();
        cx.notify();
    }
    /// Ctrl+Shift+S = 名前を付けて保存
    pub(crate) fn a_save_as(&mut self, _: &ui::SaveAs, _: &mut Window, cx: &mut Context<Self>) {
        if self.part.is_some() {
            return;
        }
        self.save_as(cx);
        cx.notify();
    }

    /// Ctrl+0 = ズームを 100% に戻す
    pub(crate) fn a_zoom_reset(&mut self, _: &ui::ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom = 1.0;
        self.status = ui::t!("zoom_back_100").into();
        cx.notify();
    }
    /// F1 = the manual. **No help screen is built into the app.** The manual is a document
    /// under docs, so the status bar shows its path (more reliable than putting up a fake
    /// "help screen")
    pub(crate) fn a_help(&mut self, _: &ui::Help, _: &mut Window, cx: &mut Context<Self>) {
        self.status = ui::t!(
            "manual_docs_ja_calc"
        )
        .into();
        cx.notify();
    }
    /// Ctrl+; = 今日の日付、Ctrl+: = 今の時刻。**値として入れる** —
    /// TODAY() だと開くたびに変わって、いつ書いたか分からなくなる
    pub(crate) fn a_ins_date(&mut self, _: &ui::InsDate, _: &mut Window, cx: &mut Context<Self>) {
        self.insert_stamp(false, cx);
    }
    pub(crate) fn a_ins_time(&mut self, _: &ui::InsTime, _: &mut Window, cx: &mut Context<Self>) {
        self.insert_stamp(true, cx);
    }
    pub(crate) fn insert_stamp(&mut self, time: bool, cx: &mut Context<Self>) {
        if self.cell_locked(self.cursor) {
            self.refuse_locked();
            cx.notify();
            return;
        }
        // now_stamp は「YYYY-MM-DD HH:MM」。日付か時刻か、要る側だけ取る
        let stamp = now_stamp();
        let Some((date, clock)) = stamp.split_once(' ') else {
            // 黙って空を入れない
            self.status = ui::t!("couldnt_get_current_time").into();
            cx.notify();
            return;
        };
        let now = if time { clock.to_string() } else { date.to_string() };
        self.input.insert(&now);
        self.edit_armed = true;
        self.status = ui::tf!("put_enter_commits_value", now)
            .into();
        cx.notify();
    }
    /// Alt+PageUp / PageDown = 前後のシートへ
    pub(crate) fn a_prev_sheet(&mut self, _: &ui::PrevSheet, _: &mut Window, cx: &mut Context<Self>) {
        // Alt を使った組み合わせなので、キーヒントの見張りは倒す —
        // 離した拍子に札が出ては邪魔になる
        self.alt_armed = false;
        self.hop_sheet(-1, cx);
    }
    pub(crate) fn a_next_sheet(&mut self, _: &ui::NextSheet, _: &mut Window, cx: &mut Context<Self>) {
        // Alt を使った組み合わせなので、キーヒントの見張りは倒す —
        // 離した拍子に札が出ては邪魔になる
        self.alt_armed = false;
        self.hop_sheet(1, cx);
    }
    pub(crate) fn hop_sheet(&mut self, d: i32, cx: &mut Context<Self>) {
        // 隠したシートは飛ばす(タブに出ていないものへ行かない)
        let n = self.book.sheets.len();
        let mut i = self.active as i32;
        for _ in 0..n {
            i = (i + d).rem_euclid(n as i32);
            if !self.book.sheets[i as usize].hidden {
                self.switch_sheet(i as usize);
                cx.notify();
                return;
            }
        }
    }
    /// F4 = 参照の $ を回す(A1 → $A$1 → A$1 → $A1 → A1)。
    /// **打っている式の、カーソルの直前の参照**を回す
    /// Alt+S = スライサーの複数選択の入切、Alt+C = 絞りの解除。
    /// **板が開いている間だけの鍵。** 開いていないときは黙らずにそう言う —
    /// 押して何も起きないと、効かないのか開いていないのか分からない
    pub(crate) fn a_slicer_multi(&mut self, _: &ui::SlicerMulti, _: &mut Window, cx: &mut Context<Self>) {
        // Alt を使った組み合わせなので、キーヒントの見張りは倒す —
        // 離した拍子に札が出ては邪魔になる
        self.alt_armed = false;
        // 効くのは**いま触っている板**(何枚でも開ける造りになったので)
        let now = self.slicer_cur().map(|sl| {
            sl.multi = !sl.multi;
            sl.multi
        });
        self.status = match now {
            Some(true) => ui::t!("multi_select_pressed_values").into(),
            Some(false) => ui::t!("single_select_filter_one").into(),
            None => Self::no_slicer_msg().into(),
        };
        cx.notify();
    }
    pub(crate) fn a_slicer_clear(&mut self, _: &ui::SlicerClear, _: &mut Window, cx: &mut Context<Self>) {
        // Alt を使った組み合わせなので、キーヒントの見張りは倒す —
        // 離した拍子に札が出ては邪魔になる
        self.alt_armed = false;
        let hit = self.slicer_cur().map(|sl| sl.sel.clear()).is_some();
        self.status = if hit {
            ui::t!("slicer_filter_cleared").into()
        } else {
            Self::no_slicer_msg().into()
        };
        cx.notify();
    }
    pub(crate) fn no_slicer_msg() -> String {
        ui::t!("no_slicer_open_open")
            .to_string()
    }
    pub(crate) fn a_cycle_ref(&mut self, _: &ui::CycleRef, _: &mut Window, cx: &mut Context<Self>) {
        let t = self.input.text().to_string();
        if !t.starts_with('=') {
            self.status = ui::t!("f4_works_reference_inside").into();
            cx.notify();
            return;
        }
        match cycle_ref_at(&t, self.input.cursor()) {
            Some((txt, cur)) => {
                self.input = Editor::new(&txt);
                self.input.move_to(cur, false);
                self.edit_armed = true;
                self.status = ui::t!("cycled_reference_f4_again").into();
            }
            None => {
                self.status = ui::t!("no_reference_before_cursor").into();
            }
        }
        cx.notify();
    }

    /// Ctrl+E = フラッシュフィル
    pub(crate) fn a_flash_fill(&mut self, _: &ui::FlashFill, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("flash-fill", cx);
        cx.notify();
    }

    pub(crate) fn a_array_enter(&mut self, _: &ui::ArrayEnter, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.text().to_string();
        self.set_array_formula(&text, cx);
    }

    /// 選んでいる範囲に配列数式を入れる(Ctrl+Shift+Enter の中身)。
    /// 窓を要らない形にして、画面なしの試験からも呼べるようにしてある
    pub(crate) fn set_array_formula(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.to_string();
        if !text.starts_with('=') {
            self.status =
                ui::t!("array_formula_needs_formula").into();
            cx.notify();
            return;
        }
        if self.cell_locked(self.cursor) {
            self.refuse_locked();
            cx.notify();
            return;
        }
        // A large table has values only, no formulas
        if self.is_large() {
            self.large_refuse();
            cx.notify();
            return;
        }
        let (a, b) = self.sel_rect();
        let (h, w) = (b.row - a.row + 1, b.col - a.col + 1);
        self.checkpoint();
        // 起点に式、覆う範囲を控える。範囲の残りは計算が埋める
        let mut c = self.sheet().cell_or_line(a);
        c.formula = Some(text[1..].to_string());
        self.book.sheets[self.active].set(a, c);
        self.book.sheets[self.active].cse.insert(a, (h, w));
        self.cursor = a;
        self.anchor = None;
        self.dirty = true;
        recalc_book(&mut self.book, self.active);
        self.sync_input();
        self.status = ui::tf!(
            "put_array_formula_formula",
            a.a1(),
            b.a1()
        )
        .into();
        cx.notify();
    }

    pub(crate) fn a_enter(&mut self, _: &ui::Enter, _: &mut Window, cx: &mut Context<Self>) {
        // The warning window closes with Enter (a question with Yes as primary answers Yes)
        if self.enter_msg() {
            cx.notify();
            return;
        }
        // An open drop-down of the search panel closes; nothing is replaced
        if self.sp.combo.take().is_some() {
            cx.notify();
            return;
        }
        // Enter in the search box goes to the next result (Shift is not told apart here); in the
        // replace box it replaces
        if self.sp_focus {
            match self.sp.field {
                1 => self.sp_replace(),
                2 => self.sp_search(),
                _ => self.sp_step(true),
            }
            cx.notify();
            return;
        }
        if self.sort_dlg.is_some() {
            self.sort_dlg_enter();
            cx.notify();
            return;
        }
        if self.form.is_some() {
            self.form_enter(cx);
            cx.notify();
            return;
        }
        // パネルに焦点があれば、選んでいる物を開く
        if self.fl_takes_keys() {
            self.fl_open_selected();
            cx.notify();
            return;
        }
        // A field of the Print page applies what was typed
        if self.tab == 0 && self.file_view == 6 && self.print.as_ref().is_some_and(|p| p.focus.is_some()) {
            self.print_enter();
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            let fx = self.macro_dlg.as_mut().map(|d| d.enter()).unwrap_or_default();
            self.macro_effects(fx, cx);
            cx.notify();
            return;
        }
        if self.quit_ask {
            // Enter = 保存して終了(いちばん安全な既定)
            self.quit_ask = false;
            self.save(true, cx);
            cx.notify();
            return;
        }
        if self.name_edit.is_some() {
            self.commit_name_box();
            cx.notify();
            return;
        }
        if self.fn_args.is_some() {
            self.fn_args_ok();
            cx.notify();
            return;
        }
        if self.fn_dlg.is_some() {
            self.fn_next();
            cx.notify();
            return;
        }
        // The cell format panel applies its changes at once: Enter closes it, as OK does
        if self.fmt_panel.is_some() {
            self.fmt_panel = None;
            cx.notify();
            return;
        }
        // The function list of a formula being typed: Enter inserts the highlighted function
        // (the first row until an arrow key moves the choice), as Euro-Office does
        if self.fn_complete_open() {
            self.pick_confirm(cx);
            cx.notify();
            return;
        }
        // 絞り込みつきの一覧: Enter で選択中の項(合致が無ければ打った字)を確定
        if self.pick_filtering() {
            self.pick_confirm(cx);
            cx.notify();
            return;
        }
        if self.dv_dlg.is_some() {
            // **ドロップダウンが開いていれば、まずそれに決める**(手順3)。
            // 開いたまま Enter で小窓ごと閉じると、選んだつもりが入りません
            if self.dv_menu_enter() {
                cx.notify();
                return;
            }
            // 入力規則のパネルの Enter = OK(本家と同じ)
            self.dv_ok(cx);
            return;
        }
        if self.shape_text_active() {
            // Enter in the text of a shape is a new line
            self.shape_text_newline();
        } else if self.prompt.is_some() {
            self.finish_prompt(cx);
        } else if self.begin_shape_text() {
            // A selected shape: the caret goes into its text
        } else if self.sel_is_range() {
            self.last_tab = None;
            self.select_step(!self.enter_up, false);
        } else if self.enter_up {
            self.last_tab = None;
            self.move_cursor(-1, 0);
        } else {
            // After Tab, Tab, Enter the cursor goes back to the column the Tabs started in
            let back = self
                .last_tab
                .filter(|(_, at)| *at == self.cursor)
                .map_or(0, |(c, _)| c as i32 - self.cursor.col as i32);
            self.last_tab = None;
            self.move_cursor(1, back);
        }
        cx.notify();
    }
    /// Shift+Enter: the same as Enter, but the cursor moves up (Euro-Office)
    pub(crate) fn a_shift_enter(&mut self, _: &ui::ShiftEnter, w: &mut Window, cx: &mut Context<Self>) {
        // Shift+Enter in the text of a shape is a line break inside the paragraph (a:br)
        if self.shape_text_active() {
            if let Some((_, ed)) = &mut self.prompt {
                ed.insert(&book::LINE_BREAK.to_string());
            }
            cx.notify();
            return;
        }
        self.enter_up = true;
        self.a_enter(&ui::Enter, w, cx);
        self.enter_up = false;
    }
    pub(crate) fn a_select_left(&mut self, _: &ui::SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.editor().move_char(false, true);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            self.editor().move_char(false, true);
            cx.notify();
            return;
        }
        if self.pick_by_key(0, -1, true) {}
        else if self.editing() || self.edit_armed { self.input.move_char(false, true) }
        else { self.extend(0, -1) }
        cx.notify();
    }
    pub(crate) fn a_select_right(&mut self, _: &ui::SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.editor().move_char(true, true);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            self.editor().move_char(true, true);
            cx.notify();
            return;
        }
        if self.pick_by_key(0, 1, true) {}
        else if self.editing() || self.edit_armed { self.input.move_char(true, true) }
        else { self.extend(0, 1) }
        cx.notify();
    }
    pub(crate) fn a_select_up(&mut self, _: &ui::SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_updown(false, true);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.move_line(false, true);
            }
            cx.notify();
            return;
        }
        if self.pick_by_key(-1, 0, true) {
            // A formula: the reference grows
        } else if self.editing() || self.edit_armed {
            // The text of the open cell is selected, not cells
            if !self.edit_vertical(true, true) {
                self.input.move_to(0, true);
            }
        } else {
            self.extend(-1, 0);
        }
        cx.notify();
    }
    pub(crate) fn a_select_down(&mut self, _: &ui::SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.shape_text_active() {
            self.shape_text_updown(true, true);
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.move_line(true, true);
            }
            cx.notify();
            return;
        }
        if self.pick_by_key(1, 0, true) {
            // A formula: the reference grows
        } else if self.editing() || self.edit_armed {
            // The text of the open cell is selected, not cells
            if !self.edit_vertical(false, true) {
                self.input.move_to(self.input.text().len(), true);
            }
        } else {
            self.extend(1, 0);
        }
        cx.notify();
    }
    pub(crate) fn a_select_all(&mut self, _: &ui::SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all_now();
        cx.notify();
    }
    /// 全選択の実体。Ctrl+A ともリボンの「すべて選択」とも同じ道を通す
    /// (リボンだけバーの文字選択、という別物にしない)
    pub(crate) fn select_all_now(&mut self) {
        // .py の編集面が開いていれば、選ぶのは**コードの文字**(表ではない)
        if let Some(d) = &mut self.macro_dlg {
            d.editor_mut().select_all();
            return;
        }
        // A prompt (comment, picture size, …) selects its own text, not the cells under it
        if let Some((_, ed)) = &mut self.prompt {
            ed.select_all();
            return;
        }
        // The field of a dialog in front: Ctrl+A selects what is typed in it, not the cells
        if self.form.is_some() {
            if let Some(e) = self.form_editor() {
                e.select_all();
            }
            return;
        }
        if self.sp_focus {
            self.sp_editor().select_all();
            return;
        }
        // The size and name boxes are text fields: Ctrl+A selects what is typed in them
        if self.pick_filtering() {
            if let Some(ed) = &mut self.pick_filter {
                ed.select_all();
            }
            return;
        }
        if self.editing() || self.edit_armed {
            // A cell is open: all of its text
            self.input.select_all();
        } else {
            // All used cells of the sheet
            let (rows, cols) = self.sheet().extent();
            if rows == 0 {
                self.status = ui::t!("sheet_empty").into();
            } else {
                self.commit();
                self.anchor = Some(Pos::new(rows - 1, cols.saturating_sub(1)));
                self.cursor = Pos::new(0, 0);
                self.status = ui::tf!("a1_selected", self.anchor.unwrap_or(self.cursor).a1()).into();
                self.sync_input();
            }
        }
    }
    /// One undo step, for Ctrl+Z and for the ribbon / title bar button alike.
    pub(crate) fn undo_now(&mut self) {
        if let Some(d) = &mut self.macro_dlg {
            d.editor_mut().undo();
            if let Some(p) = d.code_mut() {
                p.follow();
            }
            return;
        }
        if !self.input.undo() {
            self.undo_sheet();
            self.restore_filter();
        }
    }
    /// After an undo or redo: the filter is the one the restored sheet holds (a step may have
    /// set or removed it), and the rows it hides are worked out again
    fn restore_filter(&mut self) {
        let sh = self.sheet();
        let in_model = sh.filter.is_some() || sh.tables.iter().any(|t| t.filter);
        if in_model || self.auto_filter.is_some() {
            self.load_filter();
        } else {
            self.sync_filter_hidden();
        }
    }
    pub(crate) fn redo_now(&mut self) {
        if let Some(d) = &mut self.macro_dlg {
            d.editor_mut().redo();
            if let Some(p) = d.code_mut() {
                p.follow();
            }
            return;
        }
        if !self.input.redo() {
            self.redo_sheet();
            self.restore_filter();
        }
    }
    pub(crate) fn a_undo(&mut self, _: &ui::Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.undo_now();
        cx.notify();
    }
    pub(crate) fn a_redo(&mut self, _: &ui::Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.redo_now();
        cx.notify();
    }
    /// F9 = ブック全体の再計算(計算方法が手動のときの手回し。自動でも害はない)
    /// Ctrl+F / Ctrl+H = 検索と置換のパネル。**受け口が無く、割り当てだけが
    /// あった** — 押しても何も起きない「キーの嘘」だった(2026-08-09)
    pub(crate) fn a_find(&mut self, _: &ui::Find, _: &mut Window, cx: &mut Context<Self>) {
        self.commit();
        self.sp_show(false);
        cx.notify();
    }
    /// Ctrl+H: the search panel with the replace part
    pub(crate) fn a_find_replace(&mut self, _: &ui::FindReplace, _: &mut Window, cx: &mut Context<Self>) {
        self.commit();
        self.sp_show(true);
        cx.notify();
    }
    /// 文字飾りの割り当て(本家 Ctrl+B / I / U / 5)。リボンのボタンと同じ道
    pub(crate) fn a_bold(&mut self, _: &ui::Bold, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("bold", cx);
        cx.notify();
    }
    pub(crate) fn a_italic(&mut self, _: &ui::Italic, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("italic", cx);
        cx.notify();
    }
    pub(crate) fn a_underline(&mut self, _: &ui::Underline, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("underline", cx);
        cx.notify();
    }
    pub(crate) fn a_strikeout(&mut self, _: &ui::Strikeout, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("strikeout", cx);
        cx.notify();
    }
    pub(crate) fn a_recalc(&mut self, _: &ui::Recalc, _: &mut Window, cx: &mut Context<Self>) {
        self.commit();
        // Calculate every sheet, so that "the whole workbook" in the status bar is true
        crate::recalc_full(&mut self.book);
        self.status = ui::t!("recalculated_whole_workbook").into();
        cx.notify();
    }
    /// Shift+F9 = いまのシートだけ再計算(大きなブックで待たされない)
    pub(crate) fn a_recalc_sheet(&mut self, _: &ui::RecalcSheet, _: &mut Window, cx: &mut Context<Self>) {
        self.commit();
        // Worked out inside the book, so that a formula still reads the other sheets
        self.book.sheets[self.active].forget_file_values();
        recalc_book(&mut self.book, self.active);
        self.status = ui::t!("recalculated_sheet_only").into();
        cx.notify();
    }
    /// Ctrl+K = ハイパーリンク(Excel と同じ)
    pub(crate) fn a_ins_link(&mut self, _: &ui::InsLink, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("inshyperlink", cx);
    }
    /// Ctrl+= / Ctrl+- = the UI font size (everything from the ribbon to the status bar)
    pub(crate) fn a_ui_bigger(&mut self, _: &ui::UiBigger, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("ui-bigger", cx);
    }
    pub(crate) fn a_ui_smaller(&mut self, _: &ui::UiSmaller, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("ui-smaller", cx);
    }
    /// Alt+Enter = セルの中の改行(Excel と同じ)。確定時に折り返しも立てる
    pub(crate) fn a_newline(&mut self, _: &ui::NewLine, _: &mut Window, cx: &mut Context<Self>) {
        // Alt を使った組み合わせなので、キーヒントの見張りは倒す —
        // 離した拍子に札が出ては邪魔になる
        self.alt_armed = false;
        if self.editing() || self.edit_armed {
            self.input.insert("\n");
            cx.notify();
        }
    }
    /// リボンのコマンド。数式タブは選択セルに関数を入れる。
    /// 選んでいるセルの見た目を変える。
    ///
    /// **値の無いセルにも掛ける** — 罫線だけを引くのは帳票では普通の操作。
    pub(crate) fn fmt(&mut self, f: impl Fn(&mut CellFormat)) {
        // A colour set directly is no longer the theme colour it was: the theme number and tint
        // go when the colour changes and the change did not set them (a pick from the theme
        // colours sets them with the colour)
        let f = move |c: &mut CellFormat| {
            let before = c.clone();
            f(c);
            c.drop_stale_themes(&before);
        };
        // A selected shape or text box takes the font, size, colour and alignment buttons
        if self.shape_fmt(&f) {
            return;
        }
        // 保護中でも「セルの書式設定」を許していれば通す。
        // **ロックそのものの掛け外しは書式ではない** — これを禁じると
        // 保護を解かないと記入欄を作れなくなる(卵と鶏)ので、保護中の
        // ロック操作は run_cmd 側で断る
        if self.part_ro() || (self.sheet().protected && !self.sheet().protect_allow.format_cells) {
            self.refuse_locked();
            return;
        }
        // Cells of a range with a password need the password also to be formatted
        if self.range_pw_hit().is_some() {
            self.refuse_locked();
            return;
        }
        // A large table has one format for each column, not for each cell
        if self.sheet().data.is_some() {
            self.large_fmt(&f);
            return;
        }
        // Part of the text of the cell being edited is selected: the look goes to that part
        // only, as runs of the cell's rich text, and the editing goes on
        if let Some((a, b, base)) = self.rich_ctx() {
            let (si, at) = (self.active, self.active_cell());
            let Some((_, _, rich)) = self.edit_rich.as_mut().filter(|(s, p, _)| *s == si && *p == at) else { return };
            let old = rich.look_at(a, &base);
            let mut new = old.clone();
            f(&mut new);
            let rich_attrs = |x: &CellFormat| (x.bold, x.italic, x.underline, x.strike, x.size_c, x.font.clone(), x.color.clone(), x.superscript, x.subscript);
            if rich_attrs(&old) != rich_attrs(&new) {
                // A button that changes anything else too goes through the cell
                let mut rest_new = new.clone();
                let mut rest_old = old.clone();
                for x in [&mut rest_new, &mut rest_old] {
                    (x.bold, x.italic, x.underline, x.strike, x.size_c, x.font, x.color, x.superscript, x.subscript) =
                        (false, false, false, false, None, None, None, false, false);
                }
                if rest_new == rest_old {
                    rich.restyle(a, b, &old, &new, &base);
                    self.dirty = true;
                    return;
                }
            }
        }
        self.commit();
        // 範囲選択があれば全部に掛ける。罫線も塗りも、帳票は範囲でやる仕事
        let (mut a, mut b) = self.sel_rect();
        // A merged cell is formatted in all its cells, so that unmerging it leaves them alike
        loop {
            let mut grew = false;
            for (x, y) in self.sheet().merges.clone() {
                let touches = x.row <= b.row && y.row >= a.row && x.col <= b.col && y.col >= a.col;
                if touches && (x.row < a.row || y.row > b.row || x.col < a.col || y.col > b.col) {
                    a = Pos::new(a.row.min(x.row), a.col.min(x.col));
                    b = Pos::new(b.row.max(y.row), b.col.max(y.col));
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        // **触るセルだけ控えます**(2026-08-31)。書式はセルの中身しか
        // 変えないので、シートを丸ごと写す必要がありません
        let mut resize = false;
        // The number format, the font or its size changed: a number can need a wider column
        let mut widen = false;
        let text_look = |f: &CellFormat| (f.number_format.clone(), f.size_c, f.font.clone());
        let whole_cols = a.row == 0 && b.row >= LAST_ROW;
        let whole_rows = a.col == 0 && b.col >= LAST_COL;
        if whole_cols || whole_rows {
            // Whole columns or rows: the look is kept for the line (column and row styles), and
            // the cells that are there take it as well. The step holds the whole sheet
            self.checkpoint();
            let sh = &mut self.book.sheets[self.active];
            let cols: Vec<u32> = if whole_cols { (a.col..=b.col).collect() } else { Vec::new() };
            let rows: Vec<u32> = if whole_rows { (a.row..=b.row).collect() } else { Vec::new() };
            let put = |m: &mut std::collections::BTreeMap<u32, CellFormat>, k: u32| {
                let mut nf = m.get(&k).cloned().unwrap_or_default();
                f(&mut nf);
                if nf.is_plain() {
                    m.remove(&k);
                } else {
                    m.insert(k, nf);
                }
            };
            // A row that has a format hides the column's where they meet, so that cell is made
            // first (it keeps the row's look) and takes the new look of the column
            for &c in &cols {
                let crossing: Vec<u32> = sh.row_fmt.keys().copied().filter(|r| !sh.cells.contains_key(&Pos::new(*r, c))).collect();
                for r in crossing {
                    let cell = sh.cell_or_line(Pos::new(r, c));
                    sh.cells.insert(Pos::new(r, c), cell);
                }
            }
            // Rows over columns that have a look: the cells where they meet are made first and
            // take the column's look, and the rows' change goes on top of it
            if !whole_cols {
                for &r in &rows {
                    let crossing: Vec<u32> = sh.col_fmt.keys().copied().filter(|c| !sh.cells.contains_key(&Pos::new(r, *c))).collect();
                    for c in crossing {
                        let cell = sh.cell_or_line(Pos::new(r, c));
                        sh.cells.insert(Pos::new(r, c), cell);
                    }
                }
            }
            for &c in &cols {
                put(&mut sh.col_fmt, c);
            }
            for &r in &rows {
                put(&mut sh.row_fmt, r);
            }
            let keys: Vec<Pos> = sh
                .cells
                .keys()
                .filter(|p| (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col))
                .copied()
                .collect();
            for p in keys {
                let mut c = sh.cells[&p].clone();
                let before = (c.fmt.size_c, c.fmt.wrap, c.fmt.rotation, c.fmt.font.clone());
                let looked = text_look(&c.fmt);
                f(&mut c.fmt);
                widen |= looked != text_look(&c.fmt);
                resize |= before != (c.fmt.size_c, c.fmt.wrap, c.fmt.rotation, c.fmt.font.clone());
                sh.set(p, c);
            }
        } else {
            self.checkpoint_cells(a, b);
            for r in a.row..=b.row {
                if self.row_left_alone(r) {
                    continue;
                }
                for cidx in a.col..=b.col {
                    let p = Pos::new(r, cidx);
                    let mut c = self.sheet().cell_or_line(p);
                    let before = (c.fmt.size_c, c.fmt.wrap, c.fmt.rotation, c.fmt.font.clone());
                    let looked = text_look(&c.fmt);
                    f(&mut c.fmt);
                    widen |= looked != text_look(&c.fmt);
                    resize |= before != (c.fmt.size_c, c.fmt.wrap, c.fmt.rotation, c.fmt.font.clone());
                    self.book.sheets[self.active].set(p, c);
                }
            }
        }
        // Larger text, a wrap or a turn makes the row taller at once, unless its height was set
        // by hand (the heights of the rows are in the undo step)
        if resize {
            self.refit_rows(0..=u32::MAX);
        }
        self.dirty = true;
        recalc_book(&mut self.book, self.active);
        if widen {
            self.widen_cols(a, b);
        }
        // The formula bar shows the cell as it is now (a percent turns 4 into 400%); left as it
        // was, the next commit would write the old text back
        self.sync_input();
    }

    /// Fits the rows of the sheet in front whose height was not set by hand
    pub(crate) fn refit_rows(&mut self, rows: std::ops::RangeInclusive<u32>) {
        let basis = self.book.col_basis;
        let std = self.book.default_font.clone();
        // An ods is measured as LibreOffice does, without `palt`
        let _plain = self.book.print_as_libreoffice.then(typeset::font::without_kana_palt);
        let sh = &mut self.book.sheets[self.active];
        // The fit sets the sheet's default row height when it has none; the sheet keeps
        // its own (an undo step holds the heights of the rows only)
        let default_row = sh.default_row_height;
        book::row_fit::refit_some(sh, rows, std.as_ref(), &basis);
        if default_row.is_none() {
            sh.default_row_height = None;
        }
    }

    /// Makes the columns wide enough for the numbers of the cells just changed, as Euro-Office
    /// does; a column that was given a width stays (`typeset::col_fit`). Call it after the step
    /// of Undo was made: the widths go back with it
    pub(crate) fn widen_cols(&mut self, a: Pos, b: Pos) {
        let si = self.active;
        let changed = typeset::col_fit::widen(&mut self.book, si, a, b);
        // A step that holds the whole sheet has the widths already
        if let Some(step) = self.undo_stack.last_mut().filter(|s| !changed.is_empty() && s.iter().any(|h| matches!(h, crate::UndoStep::Changes(i, ..) if *i == si))) {
            step.push(crate::UndoStep::ColWidth(si, changed));
        }
    }

    /// A button that switches a look on or off, as Euro-Office does it: the state of the active
    /// cell (the first of the selection) decides, and the whole selection gets the opposite of it.
    /// A selection with mixed cells ends up all alike after one press.
    pub(crate) fn fmt_toggle(&mut self, get: impl Fn(&CellFormat) -> bool, set: impl Fn(&mut CellFormat, bool)) {
        let at = self.active_cell();
        let mut now = self.sheet().get(at).map(|c| get(&c.fmt)).unwrap_or(false);
        // With a shape selected the buttons show and change the state of its text
        if let Some(l) = self.shape_look_now() {
            now = get(&l);
        }
        // Part of the text being edited: the state of its first character decides
        if let Some((a, _, base)) = self.rich_ctx() {
            let si = self.active;
            if let Some((_, _, rich)) = self.edit_rich.as_ref().filter(|(s, p, _)| *s == si && *p == at) {
                now = get(&rich.look_at(a, &base));
            }
        }
        self.fmt(|f| set(f, !now));
    }

    /// While a part of the text of a cell is selected in the cell editor (and the text is not a
    /// formula): the first and the end character index of the selection, and the format of the
    /// cell. The runs of the text are brought up to the text in the editor. None: the buttons
    /// format the whole cell.
    pub(crate) fn rich_ctx(&mut self) -> Option<(usize, usize, CellFormat)> {
        if !self.keeps_rich_runs() || !(self.editing() || self.edit_armed) || self.sheet().data.is_some() || self.part_ro() {
            return None;
        }
        let text = self.input.text().to_string();
        let sel = self.input.selection();
        if text.starts_with('=') || sel.is_empty() || sel.end > text.len() {
            return None;
        }
        let at = self.active_cell();
        let cell = self.sheet().get(at);
        // Only the text of a text cell has runs: a number or a date typed in is not rich text
        if cell.is_some_and(|c| c.formula.is_some()) || self.cell_locked(at) {
            return None;
        }
        let base = cell.map(|c| c.fmt.clone()).unwrap_or_default();
        let si = self.active;
        if !matches!(&self.edit_rich, Some((s, p, _)) if *s == si && *p == at) {
            self.edit_rich = Some((si, at, crate::richedit::RichEdit::plain(&text)));
        }
        if let Some((_, _, r)) = self.edit_rich.as_mut() {
            r.reconcile(&text);
        }
        let a = text[..sel.start].chars().count();
        let b = text[..sel.end].chars().count();
        Some((a, b, base))
    }

    /// 結合の種類を選んだ後の入り口。**値は消さない** — 左上以外の値は
    /// 隠れるだけで、解除で戻る。値が2つ以上見えているときは先に聞く
    /// (本家と同じ — 画面と Excel では各結合の左上しか見えなくなるから)
    pub(crate) fn merge_selection(&mut self, kind: &str) {
        let (a, b) = self.sel_rect();
        if a == b && kind == "解除" {
            if let Some((ma, mb)) = self.merge_of(a) {
                self.checkpoint();
                let n = self.book.sheets[self.active].unmerge(ma, mb);
                self.status = ui::tf!("merges_removed", n).into();
                self.dirty = true;
                return;
            }
        }
        if a == b {
            self.status = ui::t!("select_range_merge_shift").into();
            return;
        }
        if kind == "解除" {
            self.checkpoint();
            let n = self.book.sheets[self.active].unmerge(a, b);
            self.status = ui::tf!("merges_removed", n).into();
            self.dirty = true;
            return;
        }
        // Values that a merge would lose are asked about first, as Euro-Office does
        // (2026-12-22; it was "no question" from 2026-08-08). Python and the socket API merge
        // through `Sheet::merge` and never come here.
        if self.merge_loses_values(a, b, kind) {
            self.ask(ui::t!("warn_merge_lost_data"), crate::MsgYes::Merge(kind.to_string()));
            return;
        }
        self.merge_do(a, b, kind);
    }

    /// Euro-Office's condition for the question (sdkjs `getSelectionMergeInfo`): Merge and
    /// Center and Merge Cells ask when two or more cells hold a value; Merge Across asks when
    /// some row holds two or more. One value (wherever it is) or none: no question.
    pub(crate) fn merge_loses_values(&self, a: Pos, b: Pos, kind: &str) -> bool {
        let filled = |r: u32, c: u32| {
            self.sheet().get(Pos::new(r, c)).is_some_and(|x| !x.editable().trim().is_empty())
        };
        if kind == "横方向" {
            (a.row..=b.row).any(|r| (a.col..=b.col).filter(|c| filled(r, *c)).count() >= 2)
        } else {
            (a.row..=b.row).flat_map(|r| (a.col..=b.col).map(move |c| (r, c))).filter(|(r, c)| filled(*r, *c)).count() >= 2
        }
    }

    /// After a merge that was confirmed: say that the values were cleared (as it always did)
    pub(crate) fn warned_values_lost(&mut self, _a: Pos, _b: Pos) {
        self.status = ui::tf!("values_outside_top_left", self.status).into();
    }

    /// Does the merge. `kind`: centre, across (横方向) or cells only (結合だけ).
    ///
    /// What happens to the cells that are swallowed (they are cleared, or the first value moves
    /// into an empty top left) is done by `Sheet::merge` in the shared crate, so that a merge
    /// from Python gives the same result. Ctrl+Z (the checkpoint here) brings the values back.
    /// Across makes one merge per row, and each row is treated the same way.
    pub(crate) fn merge_do(&mut self, a: Pos, b: Pos, kind: &str) {
        self.checkpoint();
        let sh = &mut self.book.sheets[self.active];
        let bundles: Vec<(Pos, Pos)> = if kind == "横方向" {
            (a.row..=b.row)
                .map(|r| (Pos::new(r, a.col), Pos::new(r, b.col)))
                .collect()
        } else {
            vec![(a, b)]
        };
        let mut promoted = false;
        for (ba, bb) in bundles {
            promoted |= sh.merge(ba, bb);
        }

        match kind {
            // Across: one merge per row (Merge Across)
            "横方向" => {
                self.status = ui::tf!(
                    "merged_across_rows",
                    a.a1(), b.a1(), b.row - a.row + 1
                )
                .into();
            }
            // Cells only: the alignment is not touched (Merge Cells)
            "結合だけ" => {
                self.status = ui::tf!("merged_alignment_untouched", a.a1(), b.a1()).into();
            }
            _ => {
                // Merge and centre also centres (unmerging leaves the alignment alone)
                let mut anchor = sh.cell_or_line(a);
                anchor.fmt.align = book::HAlign::Center;
                anchor.fmt.valign = book::VAlign::Middle;
                sh.set(a, anchor);
                self.status =
                    ui::tf!("merged_centred", a.a1(), b.a1()).into();
            }
        }
        if promoted {
            // Say that the first value moved into the empty top left (no silent move)
            self.status = ui::tf!("top_left_empty_first", self.status).into();
        }
        self.dirty = true;
        // The values that were removed no longer count, and the formula bar still holds the
        // cell as it was: left alone, the next commit writes the removed value back
        recalc_book(&mut self.book, self.active);
        self.sync_input();
    }

    /// The first digit typed into a cell that is formatted as a percent brings the percent sign
    /// with it, and the caret stays before it: typing 5 gives 5%, not 500% (Euro-Office,
    /// `isAddPersentFormat`). Only for a number, not for a formula or text.
    pub(crate) fn percent_entry(&mut self, typed: &str) {
        if !typed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return;
        }
        let at = self.active_cell();
        let percent = self.sheet().get(at).and_then(|c| c.fmt.number_format.as_deref()).is_some_and(is_percent_format);
        if !percent || self.input.text().chars().any(|c| !(c.is_ascii_digit() || c == '.')) {
            return;
        }
        let end = self.input.text().len();
        self.input.move_to(end, false);
        self.input.insert("%");
        self.input.move_to(end, false);
    }

    /// Increase / Decrease Decimal. The new format comes from the active cell (the first cell of
    /// the selection) and is given to the whole selection (Euro-Office, `changeDigNum`). A General
    /// cell is first turned into the format that shows what General shows (0.256 into `0.000`).
    pub(crate) fn decimals(&mut self, d: i32) {
        let active = self.active_cell();
        let cell = self.sheet().get(active);
        let code = cell
            .and_then(|c| c.fmt.number_format.clone())
            .filter(|s| !s.eq_ignore_ascii_case("general") && !s.is_empty());
        let code = match code {
            Some(c) => c,
            None => match cell.map(|c| &c.value) {
                None | Some(Value::Empty) => "0".to_string(),
                Some(Value::Number(n)) => general_digits_code(*n),
                // Text, logical values and errors have no decimals to move
                _ => return,
            },
        };
        let Some(new) = book::shift_decimals(&code, d) else { return };
        self.fmt(move |f| f.number_format = Some(new.clone()));
    }

    // ---- 定番の増強(2026-08-14 発注者「割り当てが足りない」) ----
    // どれもリボンと同じ道(run_cmd)を通す — 鍵だけの別実装を作らない

    /// Ctrl+1 opens the Number Format dialog, as in Euro-Office.
    pub(crate) fn a_cell_format(&mut self, _: &ui::CellFormat, _: &mut Window, cx: &mut Context<Self>) {
        self.open_numfmt();
        cx.notify();
    }
    /// Alt+= = オートSUM(ホームの Σ と同じ)
    pub(crate) fn a_auto_sum(&mut self, _: &ui::AutoSum, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("sum", cx);
        cx.notify();
    }
    /// Ctrl+D = 下へコピー(フィルと同じ道)
    pub(crate) fn a_fill_down(&mut self, _: &ui::FillDown, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("fill-num", cx);
        cx.notify();
    }
    /// Ctrl+R = 右へコピー
    pub(crate) fn a_fill_right(&mut self, _: &ui::FillRight, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("fill-right", cx);
        cx.notify();
    }
    /// Ctrl+T = 表にする(すぐ作る側。色を選ぶのはリボンの表↧)
    pub(crate) fn a_make_table(&mut self, _: &ui::MakeTable, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("instable", cx);
        cx.notify();
    }
    /// Shift+F2 = コメント
    pub(crate) fn a_add_comment(&mut self, _: &ui::AddComment, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("co-addcomment", cx);
        cx.notify();
    }
    /// Ctrl+Shift+L = フィルタの付け外し(setfilter 自体が切替の作り)
    pub(crate) fn a_toggle_filter(&mut self, _: &ui::ToggleFilter, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("setfilter", cx);
        cx.notify();
    }
    /// Ctrl+G / F5 = ジャンプ。名前ボックスに焦点を移す(押した時と同じ)
    pub(crate) fn a_jump(&mut self, _: &ui::Jump, _: &mut Window, cx: &mut Context<Self>) {
        self.commit();
        self.zoom_typing = false;
        self.name_edit = Some(Editor::new(""));
        self.status = ui::t!(
            "name_box_go_cell")
        .into();
        cx.notify();
    }
    /// Ctrl+Space = 列の選択(いまの選択の列を丸ごと)
    pub(crate) fn a_select_col(&mut self, _: &ui::SelectCol, _: &mut Window, cx: &mut Context<Self>) {
        if self.editing() || self.macro_dlg.is_some() {
            return; // 打ちかけの間は触らない(字の入力と取り合わない)
        }
        self.select_col_now();
        cx.notify();
    }
    /// 列の丸ごと選択の実体(試験もここを叩く)
    pub(crate) fn select_col_now(&mut self) {
        self.commit();
        let (rows, _) = self.sheet().size();
        let (a, b) = self.sel_rect();
        self.anchor = Some(Pos::new(0, a.col));
        self.cursor = Pos::new(rows.max(1) - 1, b.col);
        self.status = ui::t!("column_selected_shift_space").into();
        self.sync_input();
    }
    /// Shift+Space = 行の選択(いまの選択の行を丸ごと)
    pub(crate) fn a_select_row(&mut self, _: &ui::SelectRow, _: &mut Window, cx: &mut Context<Self>) {
        // 打ちかけの間、Shift+Space は**空白の字**。捌きが鍵を食うので
        // 明示で入れる(黙って何も起きないのが一番悪い)
        if self.macro_dlg.is_some() {
            self.editor().insert(" ");
            cx.notify();
            return;
        }
        if self.editing() {
            self.input.insert(" ");
            self.dirty = true;
            cx.notify();
            return;
        }
        self.select_row_now();
        cx.notify();
    }
    /// 行の丸ごと選択の実体(試験もここを叩く)
    pub(crate) fn select_row_now(&mut self) {
        self.commit();
        let (_, cols) = self.sheet().size();
        let (a, b) = self.sel_rect();
        self.anchor = Some(Pos::new(a.row, 0));
        self.cursor = Pos::new(b.row, cols.max(1) - 1);
        self.status = ui::t!("row_selected_ctrl_space").into();
        self.sync_input();
    }
}

/// The number format that shows a number the way General does: as many digits after the point as
/// General shows (about ten digits in all), none for a whole number
fn general_digits_code(n: f64) -> String {
    let m = n.abs();
    if m == 0.0 || !m.is_finite() || m >= 1e10 || m < 1e-9 {
        return "0".to_string();
    }
    let int_digits = (m.log10().floor() as i32 + 1).max(1);
    let places = (10 - int_digits).clamp(0, 15) as usize;
    let shown = format!("{m:.places$}");
    let frac = shown.split_once('.').map(|(_, f)| f.trim_end_matches('0').len()).unwrap_or(0);
    if frac == 0 { "0".to_string() } else { format!("0.{}", "0".repeat(frac)) }
}

/// Whether a number format code shows a percent (a `%` that is not quoted or escaped)
fn is_percent_format(code: &str) -> bool {
    let mut quote = false;
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quote = !quote,
            '\\' | '_' | '*' if !quote => {
                chars.next();
            }
            '%' if !quote => return true,
            _ => {}
        }
    }
    false
}

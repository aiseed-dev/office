//! **シートの操作。** 行と列の出し入れ、並べ替え。**式の参照も連れて動く。**


use super::refs::*;
use super::types::*;

impl Sheet {
    /// 行を1つ挿し込む。**下にあるものを1つずつ下げる。**
    ///
    /// **残ったセルの式の参照も直す。** 直さないと、行を挿しただけで
    /// 式が別のセルを指し、間違った答えを黙って出す。
    pub fn insert_row(&mut self, at: u32) {
        self.insert_row_impl(at, true);
    }

    /// Like `insert_row`, but the references in formulas are left to the caller (`Book::retarget_line_edit`)
    pub fn insert_row_keep_refs(&mut self, at: u32) {
        self.insert_row_impl(at, false);
    }

    fn insert_row_impl(&mut self, at: u32, fix: bool) {
        // A large-table sheet has no cells: the table takes the change, and the heights and
        // groups of the rows move with it (a refused change stops here)
        if self.data.is_some() {
            if !self.data_insert_row(at) {
                return;
            }
        } else {
            self.shift(|p| p.row >= at, 1, 0);
            if fix {
                self.fix_formulas(at, 1, true);
            }
            self.shift_merges(at, 1, true);
        }
        self.remap_cell_tables(|p| Some(if p.row >= at { Pos::new(p.row + 1, p.col) } else { p }));
        self.shift_line_meta(at, 1, true);
    }

    /// 行を1つ抜く。
    pub fn remove_row(&mut self, at: u32) {
        self.remove_row_impl(at, true);
    }

    pub fn remove_row_keep_refs(&mut self, at: u32) {
        self.remove_row_impl(at, false);
    }

    fn remove_row_impl(&mut self, at: u32, fix: bool) {
        if self.data.is_some() {
            if !self.data_remove_row(at) {
                return;
            }
        } else {
            self.cells.retain(|p, _| p.row != at);
            self.shift(|p| p.row > at, -1, 0);
            if fix {
                self.fix_formulas(at, -1, true);
            }
            self.shift_merges(at, -1, true);
        }
        self.remap_cell_tables(|p| if p.row == at { None } else { Some(if p.row > at { Pos::new(p.row - 1, p.col) } else { p }) });
        self.shift_line_meta(at, -1, true);
    }

    pub fn insert_col(&mut self, at: u32) {
        self.insert_col_impl(at, true);
    }

    pub fn insert_col_keep_refs(&mut self, at: u32) {
        self.insert_col_impl(at, false);
    }

    fn insert_col_impl(&mut self, at: u32, fix: bool) {
        if self.data.is_some() {
            if !self.data_insert_col(at) {
                return;
            }
        } else {
            self.shift(|p| p.col >= at, 0, 1);
            if fix {
                self.fix_formulas(at, 1, false);
            }
            self.shift_merges(at, 1, false);
        }
        self.remap_cell_tables(|p| Some(if p.col >= at { Pos::new(p.row, p.col + 1) } else { p }));
        self.shift_line_meta(at, 1, false);
    }

    pub fn remove_col(&mut self, at: u32) {
        self.remove_col_impl(at, true);
    }

    pub fn remove_col_keep_refs(&mut self, at: u32) {
        self.remove_col_impl(at, false);
    }

    fn remove_col_impl(&mut self, at: u32, fix: bool) {
        if self.data.is_some() {
            if !self.data_remove_col(at) {
                return;
            }
        } else {
            self.cells.retain(|p, _| p.col != at);
            self.shift(|p| p.col > at, 0, -1);
            if fix {
                self.fix_formulas(at, -1, false);
            }
            self.shift_merges(at, -1, false);
        }
        self.remap_cell_tables(|p| if p.col == at { None } else { Some(if p.col > at { Pos::new(p.row, p.col - 1) } else { p }) });
        self.shift_line_meta(at, -1, false);
    }

    /// What belongs to a row or a column and not to a cell moves with it when one line is inserted
    /// (`delta` 1) or removed (`delta` -1) at `at`: the heights of rows, the widths of columns, the
    /// groups and the hidden lines. A large-table sheet uses it too, after the table took the
    /// change itself.
    pub fn shift_line_meta(&mut self, at: u32, delta: i64, is_row: bool) {
        let mv = |v: u32| -> Option<u32> {
            if delta > 0 {
                Some(if v >= at { v + 1 } else { v })
            } else if v == at {
                None
            } else {
                Some(if v > at { v - 1 } else { v })
            }
        };
        if is_row {
            self.row_height = self.row_height.iter().filter_map(|(r, h)| mv(*r).map(|r| (r, *h))).collect();
            self.row_height_auto = self.row_height_auto.iter().filter_map(|(r, h)| mv(*r).map(|r| (r, *h))).collect();
            // グループ化の深さと畳みも一緒に動かす(置き去りにすると
            // 別の行が畳まれて見える)
            self.row_outline = self.row_outline.iter().filter_map(|(r, l)| mv(*r).map(|r| (r, *l))).collect();
            self.row_hidden = self.row_hidden.iter().filter_map(|r| mv(*r)).collect();
            self.row_collapsed = self.row_collapsed.iter().filter_map(|r| mv(*r)).collect();
            // The page breaks (the row a new page starts at) move with their rows
            self.row_breaks = self.row_breaks.iter().filter_map(|r| mv(*r)).collect();
            // The format of a row (and the number of the file's own) goes with it
            self.row_fmt = std::mem::take(&mut self.row_fmt).into_iter().filter_map(|(r, f)| mv(r).map(|r| (r, f))).collect();
            self.row_xf = std::mem::take(&mut self.row_xf).into_iter().filter_map(|(r, x)| mv(r).map(|r| (r, x))).collect();
        } else {
            // The widths move with their columns, in both measures
            for m in [&mut self.col_mm, &mut self.col_xlsx, &mut self.col_mm_auto] {
                *m = m.iter().filter_map(|(c, w)| mv(*c).map(|c| (c, *w))).collect();
            }
            self.col_outline = self.col_outline.iter().filter_map(|(c, l)| mv(*c).map(|c| (c, *l))).collect();
            self.col_hidden = self.col_hidden.iter().filter_map(|c| mv(*c)).collect();
            self.col_collapsed = self.col_collapsed.iter().filter_map(|c| mv(*c)).collect();
            self.col_breaks = self.col_breaks.iter().filter_map(|c| mv(*c)).collect();
            self.col_fmt = std::mem::take(&mut self.col_fmt).into_iter().filter_map(|(c, f)| mv(c).map(|c| (c, f))).collect();
            self.col_xf = std::mem::take(&mut self.col_xf).into_iter().filter_map(|(c, x)| mv(c).map(|c| (c, x))).collect();
        }
    }

    /// **What a line that was just inserted takes from its neighbour**, as Euro-Office does
    /// (`Worksheet._insertRowsBefore` and `_insertColsBefore`, sdkjs cell/model/Workbook.js): a
    /// new row has the height, group level, format and cell formats of the row above it, a new
    /// column those of the column to its left (not the hidden state). The cells get the format
    /// only, no content. The borders of a new cell are those that the cell above (left) and
    /// the cell that was pushed down (right) have in common, so a frame is not doubled and a
    /// line between rows does not run through the new row. The first row and the first column
    /// have no neighbour: nothing is taken there. `at` is the place of the new line; the line
    /// that stood there is at `at + 1` now.
    pub fn inherit_line_format(&mut self, at: u32, is_row: bool) {
        if at == 0 {
            return;
        }
        let from = at - 1;
        if is_row {
            if let Some(h) = self.row_height.get(&from).copied() {
                self.row_height.insert(at, h);
            }
            if let Some(h) = self.row_height_auto.get(&from).copied() {
                self.row_height_auto.insert(at, h);
            }
            if let Some(l) = self.row_outline.get(&from).copied() {
                self.row_outline.insert(at, l);
            }
            if self.row_collapsed.contains(&from) {
                self.row_collapsed.insert(at);
            }
            if let Some(f) = self.row_fmt.get(&from).cloned() {
                self.row_fmt.insert(at, f);
            }
            if let Some(x) = self.row_xf.get(&from).copied() {
                self.row_xf.insert(at, x);
            }
        } else {
            if let Some(w) = self.col_mm.get(&from).copied() {
                self.col_mm.insert(at, w);
            }
            if let Some(w) = self.col_mm_auto.get(&from).copied() {
                self.col_mm_auto.insert(at, w);
            }
            if let Some(w) = self.col_xlsx.get(&from).copied() {
                self.col_xlsx.insert(at, w);
            }
            if let Some(l) = self.col_outline.get(&from).copied() {
                self.col_outline.insert(at, l);
            }
            if self.col_collapsed.contains(&from) {
                self.col_collapsed.insert(at);
            }
            if let Some(f) = self.col_fmt.get(&from).cloned() {
                self.col_fmt.insert(at, f);
            }
            if let Some(x) = self.col_xf.get(&from).copied() {
                self.col_xf.insert(at, x);
            }
        }
        if self.data.is_some() {
            return;
        }
        let src: Vec<(Pos, CellFormat)> = self
            .cells
            .iter()
            .filter(|(p, c)| (if is_row { p.row } else { p.col }) == from && !c.fmt.is_plain())
            .map(|(p, c)| (*p, c.fmt.clone()))
            .collect();
        for (p, mut fmt) in src {
            let (new, below) = if is_row {
                (Pos::new(at, p.col), Pos::new(at + 1, p.col))
            } else {
                (Pos::new(p.row, at), Pos::new(p.row, at + 1))
            };
            let other = self.cells.get(&below).map(|c| c.fmt.borders).unwrap_or_default();
            fmt.borders = common_borders(fmt.borders, other);
            if fmt.is_plain() {
                continue;
            }
            self.cells.insert(new, Cell { formula: None, value: Value::Empty, fmt });
        }
    }

    /// **The tables follow an inserted line** as the tables of Euro-Office do
    /// (`AutoFilters.insertRows` and `insertColumn`, sdkjs cell/model/autofilters.js): a line
    /// that comes in at or above the first line of a table moves the table, one that comes
    /// in inside it (after its first line, up to its last line) makes it one line bigger, one
    /// below it leaves it as it is. A column that comes in inside a table gets a name that is
    /// not taken ("Column1", `word` is the word for "Column"), written into its heading cell.
    /// `at` is the place of the new line.
    pub fn insert_into_tables(&mut self, at: u32, is_row: bool, word: &str) {
        let mut named: Vec<(Pos, String)> = Vec::new();
        for t in self.tables.iter_mut() {
            if is_row {
                if at <= t.a.row {
                    t.a.row += 1;
                    t.b.row += 1;
                } else if at <= t.b.row {
                    t.b.row += 1;
                }
            } else if at <= t.a.col {
                t.a.col += 1;
                t.b.col += 1;
            } else if at <= t.b.col {
                t.b.col += 1;
                let k = (at - t.a.col) as usize;
                if k <= t.total_keep.len() && !t.total_keep.is_empty() {
                    t.total_keep.insert(k, None);
                }
                if t.header {
                    let (a, b) = (t.a, t.b);
                    let taken: Vec<String> = (a.col..=b.col)
                        .filter(|c| *c != at)
                        .map(|c| match self.cells.get(&Pos::new(a.row, c)).map(|x| &x.value) {
                            Some(Value::Text(s)) => s.to_lowercase(),
                            _ => String::new(),
                        })
                        .collect();
                    let name = (1..)
                        .map(|i| format!("{word}{i}"))
                        .find(|n| !taken.contains(&n.to_lowercase()))
                        .expect("endless");
                    named.push((Pos::new(a.row, at), name));
                } else if k <= t.col_names.len() && !t.col_names.is_empty() {
                    let taken: Vec<String> = t.col_names.iter().map(|n| n.to_lowercase()).collect();
                    let name = (1..)
                        .map(|i| format!("{word}{i}"))
                        .find(|n| !taken.contains(&n.to_lowercase()))
                        .expect("endless");
                    t.col_names.insert(k, name);
                }
            }
        }
        for (p, name) in named {
            let mut c = self.cells.get(&p).cloned().unwrap_or_default();
            c.formula = None;
            c.value = Value::Text(name);
            self.cells.insert(p, c);
        }
    }

    /// 出し入れに合わせて、**残ったセルの式の参照も直す**。
    /// これをやらないと、行を挿しただけで式が別のセルを指す。
    fn fix_formulas(&mut self, at: u32, delta: i64, is_row: bool) {
        for c in self.cells.values_mut() {
            if let Some(f) = &c.formula {
                c.formula = Some(shift_refs(f, at, delta, is_row));
            }
        }
    }

    /// **範囲を動かす**(切り取って貼るのと同じ)。`dr` / `dc` は動かす量
    /// (下・右が正)。移った先にあった中身は上書きされる(Excel と同じ)。
    ///
    /// 参照の作法は**Excel の切り貼りに合わせる**:
    ///
    /// - **外から動かした範囲を指していた式は付いて動く**(`=B1+1` は
    ///   B1 が B6 へ動けば `=B6+1` に)。openpyxl はここを古びたままにする —
    ///   黙って別のセル(空になった B1)を指すより良い、がこちらの作法
    /// - 動かす範囲の**中の式はそのまま**(指していた先を指し続ける)。
    ///   `translate` を立てると、中の相対参照も同じ量だけずらす
    ///   (openpyxl の `translate=True` と同じ)
    ///
    /// 返りは動かしたセルの数。範囲の外へ(負の座標へ)は動かさない。
    pub fn move_range(&mut self, a: Pos, b: Pos, dr: i64, dc: i64, translate: bool) -> usize {
        self.move_range_impl(a, b, dr, dc, translate, true)
    }

    /// Like [`Sheet::move_range`], but the formulas are left as they are: the caller has
    /// already pointed every reference at the new place (`retarget_refs`, which also reaches
    /// the other sheets and tells a sheet's own references from those of other sheets)
    pub fn move_range_keep_refs(&mut self, a: Pos, b: Pos, dr: i64, dc: i64) -> usize {
        self.move_range_impl(a, b, dr, dc, false, false)
    }

    fn move_range_impl(&mut self, a: Pos, b: Pos, dr: i64, dc: i64, translate: bool, fix_refs: bool) -> usize {
        let (a, b) = (
            Pos::new(a.row.min(b.row), a.col.min(b.col)),
            Pos::new(a.row.max(b.row), a.col.max(b.col)),
        );
        if dr == 0 && dc == 0 {
            return 0;
        }
        if a.row as i64 + dr < 0 || a.col as i64 + dc < 0 {
            return 0; // 紙の外へは動かさない(黙って端に寄せない)
        }
        let inside = |p: Pos| {
            (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
        };
        let moved_to = |p: Pos| {
            Pos::new((p.row as i64 + dr) as u32, (p.col as i64 + dc) as u32)
        };
        // 1. 動かすセルを抜き取る(中の式は translate のときだけずらす)
        let taken: Vec<(Pos, Cell)> = self
            .cells
            .iter()
            .filter(|(p, _)| inside(**p))
            .map(|(p, c)| {
                let mut c = c.clone();
                if translate {
                    if let Some(f) = &c.formula {
                        c.formula = Some(offset_refs(f, dr, dc));
                    }
                }
                (moved_to(*p), c)
            })
            .collect();
        let n = taken.len();
        let keys: Vec<Pos> = self.cells.keys().filter(|p| inside(**p)).cloned().collect();
        for p in keys {
            self.cells.remove(&p);
        }
        // 2. **外に残った式の参照を追随させる。** 動かした範囲を指していた
        //    参照だけを動かす(中の式は上で扱った)
        let landing: Vec<Pos> = taken.iter().map(|(p, _)| *p).collect();
        for (p, c) in self.cells.iter_mut().filter(|_| fix_refs) {
            if landing.contains(p) {
                continue; // 上書きされる先は下で消える
            }
            if let Some(f) = &c.formula {
                c.formula = Some(map_refs(f, |r| {
                    if inside(r) { MapRef::To(moved_to(r)) } else { MapRef::Keep }
                }));
            }
        }
        // 3. 置く(先にあった中身は上書き — Excel と同じ)
        for (p, c) in taken {
            self.cells.insert(p, c);
        }
        // The per-cell tables (readings, links, comments...) move with the cells, and what stood at
        // the place they land on is replaced
        let dest = |p: Pos| {
            (a.row as i64 + dr..=b.row as i64 + dr).contains(&(p.row as i64))
                && (a.col as i64 + dc..=b.col as i64 + dc).contains(&(p.col as i64))
        };
        self.remap_cell_tables(|p| {
            if inside(p) {
                Some(moved_to(p))
            } else if dest(p) {
                None
            } else {
                Some(p)
            }
        });
        // 4. 結合も一緒に動かす(範囲に丸ごと入っている物だけ)
        for (x, y) in self.merges.iter_mut() {
            if inside(*x) && inside(*y) {
                *x = moved_to(*x);
                *y = moved_to(*y);
            }
        }
        n
    }

    /// 行・列の出し入れに合わせて結合の範囲も動かす。
    ///
    /// 削除では**上端と下端で動きが違う**: 上端が消えた行なら次の行が
    /// 滑り込む(据え置き)、下端が消えた行なら1つ縮む。
    fn shift_merges(&mut self, at: u32, delta: i64, is_row: bool) {
        let top = |v: u32| -> u32 {
            if delta > 0 {
                if v >= at { v + 1 } else { v }
            } else if v > at {
                v - 1
            } else {
                v
            }
        };
        let bottom = |v: u32| -> u32 {
            if delta > 0 {
                if v >= at { v + 1 } else { v }
            } else if v >= at {
                v.saturating_sub(1)
            } else {
                v
            }
        };
        for (a, b) in self.merges.iter_mut() {
            if is_row {
                a.row = top(a.row);
                b.row = bottom(b.row);
            } else {
                a.col = top(a.col);
                b.col = bottom(b.col);
            }
        }
        // 1セルに潰れた・裏返った結合は結合ではない
        self.merges.retain(|(a, b)| a <= b && (a.row != b.row || a.col != b.col));
    }

    /// この位置に効く入力規則(最初に見つかったもの)。
    pub fn validation_at(&self, p: Pos) -> Option<&Validation> {
        self.validations.iter().find(|v| v.contains(p))
    }

    /// この位置は結合に呑まれているか(左上を除く)。
    pub fn covered_by_merge(&self, p: Pos) -> bool {
        self.merges.iter().any(|(a, b)| {
            p != *a && (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
        })
    }

    /// セルを結合する(家の作法 — アプリの「結合」と同じ。発注者 2026-08-08。
    /// 元は calc/src/input.rs の merge_do にあったが、Python(pysheet)からも
    /// 同じ結果になるよう 2026-08-12 にここへ移した):
    ///
    /// - 重なる既存の結合は先に外す(入れ子の結合は帳票を壊す)
    /// - 左上が空なら、読み順で最初の中身を**書式ごと**左上へ移す
    ///   (「B1 に題があるのに A1 から選んで結合」で題が消えるのを防ぐ)
    /// - 左上以外の中身は消す(書式は残す)— 残すと見えない値が SUM などの
    ///   式に効いて、帳票が静かに嘘をつく(発注者 2026-08-08、2026-09-02 に再確認)
    ///
    /// 返りは「左上へ移したか」(呼び側が黙って動かさず、言葉で言うため)。
    pub fn merge(&mut self, a: Pos, b: Pos) -> bool {
        let (a, b) = (
            Pos::new(a.row.min(b.row), a.col.min(b.col)),
            Pos::new(a.row.max(b.row), a.col.max(b.col)),
        );
        self.unmerge(a, b);
        let empty = |sh: &Sheet, p: Pos| {
            sh.get(p).map(|c| c.formula.is_none() && c.value.is_empty()).unwrap_or(true)
        };
        let mut promoted = false;
        if empty(self, a) {
            let first = (a.row..=b.row)
                .flat_map(|r| (a.col..=b.col).map(move |cc| Pos::new(r, cc)))
                .find(|p| !empty(self, *p));
            if let Some(p) = first {
                // 値だけでなく**書式ごと**移す(「書式は値があった場所の書式」)
                let src = self.get(p).cloned().unwrap_or_default();
                self.set(a, src);
                promoted = true;
            }
        }
        for r in a.row..=b.row {
            for cc in a.col..=b.col {
                let p = Pos::new(r, cc);
                if p == a {
                    continue;
                }
                if let Some(cell) = self.get(p) {
                    if cell.formula.is_some() || !cell.value.is_empty() {
                        let mut cell = cell.clone();
                        cell.formula = None;
                        cell.value = Value::Empty;
                        self.set(p, cell);
                    }
                }
            }
        }
        self.merges.push((a, b));
        promoted
    }

    /// 範囲に掛かる結合を解く。返りは解いた数。
    /// 中身は戻らない(結合のときに消している — それも家の作法のまま)。
    pub fn unmerge(&mut self, a: Pos, b: Pos) -> usize {
        let (a, b) = (
            Pos::new(a.row.min(b.row), a.col.min(b.col)),
            Pos::new(a.row.max(b.row), a.col.max(b.col)),
        );
        let before = self.merges.len();
        self.merges
            .retain(|(x, y)| y.row < a.row || x.row > b.row || y.col < a.col || x.col > b.col);
        before - self.merges.len()
    }

    fn shift(&mut self, pick: impl Fn(&Pos) -> bool, dr: i64, dc: i64) {
        let moved: Vec<(Pos, Cell)> = self
            .cells
            .iter()
            .filter(|(p, _)| pick(p))
            .map(|(p, c)| (*p, c.clone()))
            .collect();
        for (p, _) in &moved {
            self.cells.remove(p);
        }
        for (p, c) in moved {
            let row = (p.row as i64 + dr).max(0) as u32;
            let col = (p.col as i64 + dc).max(0) as u32;
            self.cells.insert(Pos { row, col }, c);
        }
    }
}

impl Sheet {
    /// 指定した列で並べ替える。
    ///
    /// **見出し行は動かさない**(`header` が true のとき先頭行を据え置く)。
    /// 帳票の並べ替えで見出しが混ざるのは事故なので、既定で守る。
    ///
    /// **行はまるごと動かす。** 選んだ列だけ並べ替えると、
    /// 隣の列との対応が壊れて、静かに嘘の表ができる。
    pub fn sort_by_column(&mut self, col: u32, ascending: bool, header: bool) {
        self.sort_by_columns(&[(col, ascending)], header);
    }

    /// 複数の基準で並べ替える(基準は左から順に強い。sort_by は安定)。
    /// (列, 昇順か)の並び。見出し(header)は据え置く
    pub fn sort_by_columns(&mut self, keys: &[(u32, bool)], header: bool) {
        self.sort_with(keys, header, false, false, true);
    }

    /// Sorts the used range with the options of Euro-Office's Sort Options window: `case_sensitive` tells
    /// "a" from "A" (off, text is compared without regard to case, as Excel does), and `by_row`
    /// sorts left to right: the keys are rows then, and whole columns move (the first column
    /// stays when `header`). `phonetic` is Excel's "use the phonetic guide": in a key column that
    /// has readings, texts are ordered by their readings in dictionary order (the cells without a
    /// reading by their own text). The per-cell tables (readings, comments, links) move with their cells.
    pub fn sort_with(
        &mut self,
        keys: &[(u32, bool)],
        header: bool,
        case_sensitive: bool,
        by_row: bool,
        phonetic: bool,
    ) {
        let (rows, cols) = self.extent();
        if rows == 0 || cols == 0 {
            return;
        }
        self.sort_region(Pos::new(0, 0), Pos::new(rows - 1, cols - 1), keys, header, case_sensitive, by_row, phonetic);
    }

    /// [`Sheet::sort_with`] on the cells `a..=b` only. The keys are columns of the sheet (rows of
    /// the sheet when `by_row`). A formula in a row that moves is moved like a copy: the relative
    /// references in it follow the row, the absolute ones and the ones that name another sheet stay,
    /// and the formulas outside the range are not touched (Euro-Office, `Range.sort`).
    pub fn sort_region(
        &mut self,
        a: Pos,
        b: Pos,
        keys: &[(u32, bool)],
        header: bool,
        case_sensitive: bool,
        by_row: bool,
        phonetic: bool,
    ) {
        if keys.is_empty() {
            return;
        }
        if by_row {
            return self.sort_left_to_right(a, b, keys, header, case_sensitive, phonetic);
        }
        let first = a.row + header as u32;
        if b.row < first {
            return;
        }
        // The rows that a filter or the user hides stay where they are (Euro-Office sorts the
        // shown rows only; seen on 2026-12-23: a hidden row keeps its place and the shown ones
        // are ordered around it)
        let rows: Vec<u32> = (first..=b.row).filter(|r| !self.filter_hidden.contains(r) && !self.row_hidden.contains(r)).collect();
        let mut bands: Vec<Band> = rows.iter().map(|r| self.take_row_band(*r, a.col, b.col)).collect();
        index_bands(&mut bands);
        sort_bands(&mut bands, keys, case_sensitive, phonetic);
        let order: Vec<usize> = bands.iter().map(|b| b.idx).collect();
        for (i, band) in bands.into_iter().enumerate() {
            self.put_row_band(rows[i], band);
        }
        // The per-cell tables follow their rows
        let mut to: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        for (i, old) in order.iter().enumerate() {
            to.insert(rows[*old], rows[i]);
        }
        self.remap_cell_tables(|p| {
            if p.col < a.col || p.col > b.col {
                return Some(p);
            }
            match to.get(&p.row) {
                Some(n) => Some(Pos::new(*n, p.col)),
                None => Some(p),
            }
        });
    }

    /// The same sort turned on its side: the columns move, ordered by the values of the key rows.
    fn sort_left_to_right(&mut self, a: Pos, b: Pos, keys: &[(u32, bool)], header: bool, case_sensitive: bool, phonetic: bool) {
        let first = a.col + header as u32;
        if b.col < first {
            return;
        }
        let mut bands: Vec<Band> = (first..=b.col).map(|c| self.take_col_band(c, a.row, b.row)).collect();
        index_bands(&mut bands);
        sort_bands(&mut bands, keys, case_sensitive, phonetic);
        let order: Vec<usize> = bands.iter().map(|b| b.idx).collect();
        let n = bands.len();
        for (i, band) in bands.into_iter().enumerate() {
            self.put_col_band(first + i as u32, band);
        }
        self.remap_bands(first, a.row, b.row, n, false, &order);
    }

    fn cell_is_blank(&self, r: u32, c: u32) -> bool {
        match self.cells.get(&Pos { row: r, col: c }) {
            None => true,
            Some(x) => matches!(&x.value, Value::Empty) || matches!(&x.value, Value::Text(t) if t.is_empty()),
        }
    }

    /// The block of cells around `a..=b` that touches data on every side: the range grows while
    /// the line next to it (the corners too) holds a cell that is not empty, and takes in the merged
    /// cells it meets. This is how Euro-Office finds the table to sort (`autoFilters.expandRange`).
    pub fn current_region(&self, a: Pos, b: Pos) -> (Pos, Pos) {
        let (mut r1, mut c1) = (a.row.min(b.row), a.col.min(b.col));
        let (mut r2, mut c2) = (a.row.max(b.row), a.col.max(b.col));
        loop {
            let mut grew = false;
            let (lo_c, hi_c) = (c1.saturating_sub(1), c2 + 1);
            let (lo_r, hi_r) = (r1.saturating_sub(1), r2 + 1);
            if r1 > 0 && (lo_c..=hi_c).any(|c| !self.cell_is_blank(r1 - 1, c)) {
                r1 -= 1;
                grew = true;
            }
            if (lo_c..=hi_c).any(|c| !self.cell_is_blank(r2 + 1, c)) {
                r2 += 1;
                grew = true;
            }
            if c1 > 0 && (lo_r..=hi_r).any(|r| !self.cell_is_blank(r, c1 - 1)) {
                c1 -= 1;
                grew = true;
            }
            if (lo_r..=hi_r).any(|r| !self.cell_is_blank(r, c2 + 1)) {
                c2 += 1;
                grew = true;
            }
            for (x, y) in &self.merges {
                let touches = x.row <= r2 && y.row >= r1 && x.col <= c2 && y.col >= c1;
                if touches && (x.row < r1 || y.row > r2 || x.col < c1 || y.col > c2) {
                    r1 = r1.min(x.row);
                    c1 = c1.min(x.col);
                    r2 = r2.max(y.row);
                    c2 = c2.max(y.col);
                    grew = true;
                }
            }
            if !grew {
                return (Pos::new(r1, c1), Pos::new(r2, c2));
            }
        }
    }

    /// Whether the first row of `a..=b` is a heading: in some column where the first two rows both
    /// hold something, the first holds another kind of value (number, text, logical, error) than the
    /// second. This is the guess of Euro-Office (`ignoreFirstRowSort`).
    pub fn guess_header(&self, a: Pos, b: Pos) -> bool {
        if a.row >= b.row {
            return false;
        }
        let kind = |r: u32, c: u32| -> Option<u8> {
            match &self.cells.get(&Pos { row: r, col: c })?.value {
                Value::Empty => None,
                Value::Text(t) if t.is_empty() => None,
                Value::Text(_) => Some(1),
                Value::Number(_) | Value::Zoned { .. } => Some(0),
                Value::Bool(_) => Some(2),
                Value::Error(_) => Some(3),
            }
        };
        (a.col..=b.col).any(|c| matches!((kind(a.row, c), kind(a.row + 1, c)), (Some(x), Some(y)) if x != y))
    }

    /// Takes the cells of row `r`, columns `c0..=c1`, out of the sheet; the readings are only copied, to order by them (the per-cell tables move
    /// in [`Sheet::remap_bands`]).
    fn take_row_band(&mut self, r: u32, c0: u32, c1: u32) -> Band {
        let mut band = Band { at: r, ..Band::default() };
        for c in c0..=c1 {
            let p = Pos { row: r, col: c };
            if let Some(cell) = self.cells.remove(&p) {
                band.cells.push((c, cell));
            }
            if let Some(ph) = self.ph_get(p) {
                band.ph.push((c, ph));
            }
        }
        band
    }

    /// Takes the cells of column `c`, rows `r0..=r1`, out of the sheet.
    fn take_col_band(&mut self, c: u32, r0: u32, r1: u32) -> Band {
        let mut band = Band { at: c, ..Band::default() };
        for r in r0..=r1 {
            let p = Pos { row: r, col: c };
            if let Some(cell) = self.cells.remove(&p) {
                band.cells.push((r, cell));
            }
            if let Some(ph) = self.ph_get(p) {
                band.ph.push((r, ph));
            }
        }
        band
    }

    /// Puts a row band back at row `r`. A formula in it is moved like a copy.
    fn put_row_band(&mut self, r: u32, band: Band) {
        let d = r as i64 - band.at as i64;
        for (c, mut cell) in band.cells {
            if d != 0 {
                if let Some(f) = &cell.formula {
                    cell.formula = Some(crate::refs::offset_refs_local(f, d, 0));
                }
            }
            self.cells.insert(Pos { row: r, col: c }, cell);
        }
    }

    fn put_col_band(&mut self, c: u32, band: Band) {
        let d = c as i64 - band.at as i64;
        for (r, mut cell) in band.cells {
            if d != 0 {
                if let Some(f) = &cell.formula {
                    cell.formula = Some(crate::refs::offset_refs_local(f, 0, d));
                }
            }
            self.cells.insert(Pos { row: r, col: c }, cell);
        }
    }

    /// After the bands (rows of columns `c0..=c1`, or columns of rows `c0..=c1` when not `by_row`)
    /// starting at line `first` were put back in a new order, moves the per-cell tables the same
    /// way. `order[i]` is the place in the old order of the band now at place `i`; a band that is
    /// not listed (a removed one) takes its entries away.
    fn remap_bands(&mut self, first: u32, c0: u32, c1: u32, count: usize, by_row: bool, order: &[usize]) {
        let mut to: Vec<Option<u32>> = vec![None; count];
        for (i, old) in order.iter().enumerate() {
            to[*old] = Some(first + i as u32);
        }
        self.remap_cell_tables(|p| {
            let (line, across) = if by_row { (p.row, p.col) } else { (p.col, p.row) };
            if line < first || (line - first) as usize >= count || across < c0 || across > c1 {
                return Some(p);
            }
            to[(line - first) as usize].map(|n| if by_row { Pos::new(n, p.col) } else { Pos::new(p.row, n) })
        });
    }

    /// Moves the entries of every table the sheet keeps per cell, apart from `cells` (which each
    /// operation moves itself): `f` gives the new place of a cell, or None when its entries go
    /// away with it. This is the one place that lists those tables, so a new one is added here
    /// (a test checks the list against the fields of [`Sheet`]).
    pub(crate) fn remap_cell_tables(&mut self, f: impl Fn(Pos) -> Option<Pos>) {
        fn go<V>(m: &mut std::collections::BTreeMap<Pos, V>, f: &impl Fn(Pos) -> Option<Pos>) {
            if m.is_empty() {
                return;
            }
            let old = std::mem::take(m);
            for (p, v) in old {
                if let Some(q) = f(p) {
                    m.insert(q, v);
                }
            }
        }
        go(&mut self.links, &f);
        go(&mut self.link_tips, &f);
        go(&mut self.link_display, &f);
        go(&mut self.comments, &f);
        go(&mut self.comment_keep, &f);
        go(&mut self.comment_vml, &f);
        go(&mut self.rich_runs, &f);
        // An array formula (its first cell and size) moves with its cells; one that is cut in two
        // never gets here (the program refuses)
        go(&mut self.cse, &f);
        go(&mut self.spilled, &f);
        // An array that spills grows and shrinks with the lines inside it until it is calculated again
        for (o, (h, w)) in std::mem::take(&mut self.spills) {
            let Some(q) = f(o) else { continue };
            let size = match f(Pos::new(o.row + h.max(1) - 1, o.col + w.max(1) - 1)) {
                Some(z) if z.row >= q.row && z.col >= q.col => (z.row - q.row + 1, z.col - q.col + 1),
                _ => (h, w),
            };
            self.spills.insert(q, size);
        }
        go(&mut self.file_values, &f);
        go(&mut self.phonetics, &f);
        go(&mut self.phonetic_seg, &f);
        go(&mut self.phonetic_look, &f);
        if !self.phonetic_show.is_empty() {
            self.phonetic_show = std::mem::take(&mut self.phonetic_show).into_iter().filter_map(&f).collect();
        }
    }

    /// Notes the values in the cells that arrays spilled into ([`Sheet::spilled`]). The readers of
    /// files call it too: what a file holds in the places of an array came from the array
    pub fn mark_spills(&mut self) {
        self.spilled.clear();
        for (o, (h, w)) in &self.spills {
            for p in (o.row..o.row + h).flat_map(|r| (o.col..o.col + w).map(move |c| Pos::new(r, c))) {
                if p != *o {
                    self.spilled.insert(p, self.cells.get(&p).map_or(Value::Empty.print(), |c| c.value.print()));
                }
            }
        }
    }

    /// A person entered something into the cell. An array that had spilled into it must not take
    /// it again, also when the value is the one the array had put there.
    pub fn entered(&mut self, p: Pos) {
        if let Some(mark) = self.spilled.get_mut(&p) {
            *mark = 0;
        }
    }

    /// The phonetic guide of a cell (reading, its parts, whether it shows), copied out.
    pub fn ph_get(&self, p: Pos) -> Option<PhData> {
        let reading = self.phonetics.get(&p).cloned();
        let parts = self.phonetic_seg.get(&p).cloned();
        let show = self.phonetic_show.contains(&p);
        let look = self.phonetic_look.get(&p).cloned();
        (reading.is_some() || parts.is_some() || show || look.is_some()).then_some((reading, parts, show, look))
    }

    /// Puts the phonetic guide of a cell, or takes it away (None). What the cell had is replaced.
    pub fn ph_set(&mut self, p: Pos, ph: Option<PhData>) {
        self.ph_take(p);
        if let Some(ph) = ph {
            self.ph_put(p, ph);
        }
    }

    /// Takes the phonetic guide of a cell (reading, its parts, whether it shows) out of the sheet.
    fn ph_take(&mut self, p: Pos) -> Option<PhData> {
        let reading = self.phonetics.remove(&p);
        let parts = self.phonetic_seg.remove(&p);
        let show = self.phonetic_show.remove(&p);
        let look = self.phonetic_look.remove(&p);
        (reading.is_some() || parts.is_some() || show || look.is_some()).then_some((reading, parts, show, look))
    }

    fn ph_put(&mut self, p: Pos, (reading, parts, show, look): PhData) {
        if let Some(l) = look {
            self.phonetic_look.insert(p, l);
        }
        if let Some(r) = reading {
            self.phonetics.insert(p, r);
        }
        if let Some(s) = parts {
            self.phonetic_seg.insert(p, s);
        }
        if show {
            self.phonetic_show.insert(p);
        }
    }

    /// 指定の列の**色**で並べ替える — 目当ての色の行を上に集める。
    /// 本家の「選択したセルの色を上に/フォントの色を上に」。順序は安定
    /// (色が合う行どうし・合わない行どうしの元の並びは変えない)。
    pub fn sort_color_top(&mut self, col: u32, use_fill: bool, target: &str, header: bool) {
        let (rows, cols) = self.extent();
        if rows == 0 || cols == 0 { return }
        self.sort_color_region(Pos::new(0, 0), Pos::new(rows - 1, cols - 1), col, use_fill, target, header);
    }

    /// [`Sheet::sort_color_top`] on the cells `a..=b` only.
    pub fn sort_color_region(&mut self, a: Pos, b: Pos, col: u32, use_fill: bool, target: &str, header: bool) {
        let first = a.row + header as u32;
        if b.row < first { return }
        let mut bands: Vec<Band> = (first..=b.row).map(|r| self.take_row_band(r, a.col, b.col)).collect();
        index_bands(&mut bands);
        bands.sort_by_key(|band| {
            let hit = band.cells.iter().find(|(c, _)| *c == col).map(|(_, x)| {
                let got = if use_fill { x.fmt.fill.as_deref() } else { x.fmt.color.as_deref() };
                got.is_some_and(|v| v.eq_ignore_ascii_case(target))
            });
            if hit.unwrap_or(false) { 0u8 } else { 1 }
        });
        let order: Vec<usize> = bands.iter().map(|b| b.idx).collect();
        let n = bands.len();
        for (i, band) in bands.into_iter().enumerate() {
            self.put_row_band(first + i as u32, band);
        }
        self.remap_bands(first, a.col, b.col, n, true, &order);
    }

    /// Sorts the selected cells and only those (the columns outside stay): Euro-Office's
    /// "Continue with the current selection". The rows beside the range do not follow.
    /// No heading is assumed.
    pub fn sort_range(&mut self, a: Pos, b: Pos, key_col: u32, ascending: bool, phonetic: bool) {
        if a.row >= b.row {
            return; // 1行なら並べ替えるものが無い
        }
        let key_col = key_col.clamp(a.col, b.col);
        let mut bands: Vec<Band> = (a.row..=b.row).map(|r| self.take_row_band(r, a.col, b.col)).collect();
        index_bands(&mut bands);
        sort_bands(&mut bands, &[(key_col, ascending)], true, phonetic);
        let order: Vec<usize> = bands.iter().map(|b| b.idx).collect();
        let n = bands.len();
        for (i, band) in bands.into_iter().enumerate() {
            self.put_row_band(a.row + i as u32, band);
        }
        self.remap_bands(a.row, a.col, b.col, n, true, &order);
    }

    /// 中身が同じ行を落とす。**先に出てきた方を残す。**
    ///
    /// 返すのは落とした行数 — 何件消したかを黙らない。
    pub fn remove_duplicate_rows(&mut self, header: bool) -> usize {
        self.remove_duplicate_rows_in(header, &[])
    }

    /// 中身が同じ行を落とす(比べる列を選べる版。空 = 全列で比べる)。
    /// 行は丸ごと消える — 比べるのが一部の列でも、残すのは先に出てきた行。
    pub fn remove_duplicate_rows_in(&mut self, header: bool, key_cols: &[u32]) -> usize {
        let (rows, cols) = self.extent();
        if rows == 0 { return 0 }
        self.remove_duplicates_in_range(Pos { row: 0, col: 0 }, Pos { row: rows - 1, col: cols.saturating_sub(1) }, header, key_cols)
    }

    /// The same for the cells of `a..=b` only: the rows are compared on the columns of the range
    /// (`key_cols` are sheet columns; empty = all columns of the range). The cells of the range
    /// move up, the cells outside it stay where they are (Euro-Office). `header`: the first row
    /// of the range is a heading and is left out.
    pub fn remove_duplicates_in_range(&mut self, a: Pos, b: Pos, header: bool, key_cols: &[u32]) -> usize {
        let (last_row, first_col, last_col) = (b.row, a.col, b.col);
        let first = a.row + if header { 1 } else { 0 };
        if first > last_row { return 0 }
        let mut seen: Vec<Vec<String>> = Vec::new();
        let mut keep: Vec<Vec<(u32, Cell)>> = Vec::new();
        let mut kept_rows: Vec<usize> = Vec::new();
        let mut dropped = 0usize;
        for r in first..=last_row {
            let cells: Vec<(u32, Cell)> = (first_col..=last_col)
                .filter_map(|c| self.cells.get(&Pos { row: r, col: c }).map(|x| (c, x.clone())))
                .collect();
            let key: Vec<String> = (first_col..=last_col)
                .filter(|c| key_cols.is_empty() || key_cols.contains(c))
                .map(|c| {
                    cells.iter().find(|(cc, _)| *cc == c)
                        .map(|(_, x)| crate::fmt::format_value(&x.value, x.fmt.number_format.as_deref(), false))
                        .unwrap_or_default()
                })
                .collect();
            // Euro-Office (WorksheetView.setRemoveDuplicates) compares the text the cells show
            // (getValueWithFormat), exactly: case and spaces count, a number and a text that
            // look alike are equal, and an empty row equals another empty row
            if seen.contains(&key) {
                dropped += 1;
                continue;
            }
            seen.push(key);
            keep.push(cells);
            kept_rows.push((r - first) as usize);
        }
        for r in first..=last_row {
            for c in first_col..=last_col {
                self.cells.remove(&Pos { row: r, col: c });
            }
        }
        for (i, cells) in keep.into_iter().enumerate() {
            let r = first + i as u32;
            // A row that moves up takes its formulas along like a copy (as a sort does): the
            // relative references follow the row
            let dr = i as i64 - kept_rows[i] as i64;
            for (c, mut cell) in cells {
                if dr != 0 {
                    if let Some(f) = &cell.formula {
                        cell.formula = Some(offset_refs_local(f, dr, 0));
                    }
                }
                self.cells.insert(Pos { row: r, col: c }, cell);
            }
        }
        let (c0, c1) = if first_col == 0 && last_col + 1 >= self.extent().1 { (0, u32::MAX) } else { (first_col, last_col) };
        self.remap_bands(first, c0, c1, (last_row + 1 - first) as usize, true, &kept_rows);
        dropped
    }
}

fn index_bands(bands: &mut [Band]) {
    for (i, b) in bands.iter_mut().enumerate() {
        b.idx = i;
    }
}

/// The phonetic guide of a cell: its reading, the parts of the reading, whether it shows, and its own settings
pub type PhData = (Option<String>, Option<String>, bool, Option<crate::PhoneticLook>);

/// A row (or, sorting left to right, a column) that moves as a whole in a sort: the cells with
/// their place across the band, and the phonetic guides of those cells.
#[derive(Default)]
struct Band {
    /// The row (or column) the band was taken from
    at: u32,
    /// The place of the band before the sort
    idx: usize,
    cells: Vec<(u32, Cell)>,
    ph: Vec<(u32, PhData)>,
}

impl Band {
    fn value(&self, at: u32) -> Option<Value> {
        self.cells.iter().find(|(c, _)| *c == at).map(|(_, x)| x.value.clone())
    }

    /// The reading of a text cell, when it has one
    fn reading(&self, at: u32) -> Option<&str> {
        let text = self.cells.iter().any(|(c, x)| *c == at && matches!(x.value, Value::Text(_)));
        let ph = self.ph.iter().find(|(c, _)| *c == at)?;
        ph.1 .0.as_deref().filter(|r| text && !r.is_empty())
    }
}

/// Sorts bands by `keys` (the place across the band, and whether ascending), the first key the
/// strongest. The order of bands that are equal stays. With `phonetic`, a key that has a reading
/// in any band orders its texts as kana (the reading, else the text) for all the bands.
fn sort_bands(bands: &mut Vec<Band>, keys: &[(u32, bool)], case_sensitive: bool, phonetic: bool) {
    use crate::kana_order::{kana_key, KanaKey};
    let by_reading: Vec<bool> = keys
        .iter()
        .map(|(at, _)| phonetic && bands.iter().any(|b| b.reading(*at).is_some()))
        .collect();
    let values: Vec<Vec<Option<Value>>> = bands.iter().map(|b| keys.iter().map(|(at, _)| b.value(*at)).collect()).collect();
    let kana: Vec<Vec<Option<KanaKey>>> = bands
        .iter()
        .zip(&values)
        .map(|(b, vals)| {
            keys.iter()
                .enumerate()
                .map(|(i, (at, _))| match (&vals[i], by_reading[i]) {
                    (Some(Value::Text(t)), true) => Some(kana_key(b.reading(*at).unwrap_or(t), !case_sensitive)),
                    _ => None,
                })
                .collect()
        })
        .collect();
    let mut order: Vec<usize> = (0..bands.len()).collect();
    order.sort_by(|&x, &y| {
        for (i, (_, asc)) in keys.iter().enumerate() {
            let o = match (&kana[x][i], &kana[y][i]) {
                (Some(p), Some(q)) => p.cmp(q),
                _ => cmp_value_case(&values[x][i], &values[y][i], case_sensitive),
            };
            // An empty cell goes last in either direction (Excel, Euro-Office)
            let blank = |v: &Option<Value>| matches!(v, None | Some(Value::Empty));
            let o = if *asc || blank(&values[x][i]) || blank(&values[y][i]) { o } else { o.reverse() };
            if o != std::cmp::Ordering::Equal {
                return o;
            }
        }
        std::cmp::Ordering::Equal
    });
    let mut taken: Vec<Option<Band>> = std::mem::take(bands).into_iter().map(Some).collect();
    *bands = order.into_iter().filter_map(|i| taken[i].take()).collect();
}

/// 並べ替えの比較。**数は数として、文字は文字として。空は最後。**
/// Text counts with its case when `case_sensitive`, else without regard to case.
pub(super) fn cmp_value_case(a: &Option<Value>, b: &Option<Value>, case_sensitive: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let rank = |v: &Option<Value>| match v {
        None => 3,
        Some(Value::Empty) => 3,
        Some(Value::Number(_)) | Some(Value::Zoned { .. }) => 0,
        Some(Value::Bool(_)) => 1,
        Some(Value::Text(_)) => 2,
        Some(Value::Error(_)) => 4,
    };
    let (ra, rb) = (rank(a), rank(b));
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a, b) {
        (Some(Value::Number(x)), Some(Value::Number(y))) => {
            x.partial_cmp(y).unwrap_or(Ordering::Equal)
        }
        (Some(Value::Text(x)), Some(Value::Text(y))) if case_sensitive => x.cmp(y),
        (Some(Value::Text(x)), Some(Value::Text(y))) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Some(Value::Bool(x)), Some(Value::Bool(y))) => x.cmp(y),
        _ => Ordering::Equal,
    }
}

impl Sheet {
    /// 全部の式の参照を写像で引き直す。
    fn remap_formulas(&mut self, f: impl Fn(Pos) -> MapRef) {
        for c in self.cells.values_mut() {
            if let Some(fla) = &c.formula {
                c.formula = Some(map_refs(fla, &f));
            }
        }
    }

    /// 結合が「動く帯」の境界をまたいでいないか。またぐなら断る(Excel と同じ)。
    fn merges_cross(&self, in_band: impl Fn(Pos) -> bool) -> bool {
        self.merges.iter().any(|(a, b)| {
            let corners = [
                Pos::new(a.row, a.col),
                Pos::new(a.row, b.col),
                Pos::new(b.row, a.col),
                Pos::new(b.row, b.col),
            ];
            let inside = corners.iter().filter(|p| in_band(**p)).count();
            inside != 0 && inside != corners.len()
        })
    }

    /// 部分的な挿入。選んだ範囲の大きさぶん、帯のセルを右(または下)へずらす。
    /// **動いたセルを指す参照も一緒に動く。** 結合が帯をまたぐときは断る。
    pub fn insert_cells(&mut self, a: Pos, b: Pos, right: bool) -> Result<usize, String> {
        self.insert_cells_impl(a, b, right, true)
    }

    /// Like `insert_cells`, but the references in formulas are left to the caller (`Book::insert_cells_at`)
    pub fn insert_cells_keep_refs(&mut self, a: Pos, b: Pos, right: bool) -> Result<usize, String> {
        self.insert_cells_impl(a, b, right, false)
    }

    fn insert_cells_impl(&mut self, a: Pos, b: Pos, right: bool, fix: bool) -> Result<usize, String> {
        let n = if right { b.col - a.col + 1 } else { b.row - a.row + 1 };
        let in_band = |p: Pos| {
            if right {
                (a.row..=b.row).contains(&p.row) && p.col >= a.col
            } else {
                (a.col..=b.col).contains(&p.col) && p.row >= a.row
            }
        };
        if self.merges_cross(in_band) {
            return Err("結合されたセルが範囲をまたいでいるため、シフトできません".into());
        }
        let shift = |p: Pos| {
            if right { Pos::new(p.row, p.col + n) } else { Pos::new(p.row + n, p.col) }
        };
        // 式の参照を先に引き直す(セルを動かす前の位置で判定する)
        if fix {
            self.remap_formulas(|p| if in_band(p) { MapRef::To(shift(p)) } else { MapRef::Keep });
        }
        // セルを動かす
        let moved: Vec<(Pos, Cell)> = self
            .cells
            .iter()
            .filter(|(p, _)| in_band(**p))
            .map(|(p, c)| (*p, c.clone()))
            .collect();
        let count = moved.len();
        for (p, _) in &moved {
            self.cells.remove(p);
        }
        for (p, c) in moved {
            self.cells.insert(shift(p), c);
        }
        self.remap_cell_tables(|p| Some(if in_band(p) { shift(p) } else { p }));
        // 帯の中の結合も一緒に
        for (m1, m2) in self.merges.iter_mut() {
            if in_band(*m1) {
                *m1 = shift(*m1);
                *m2 = shift(*m2);
            }
        }
        Ok(count)
    }

    /// 部分的な削除。選んだ範囲を消し、帯の先のセルを左(または上)へ詰める。
    /// **消えた範囲を指していた参照は #REF! になる。**
    pub fn delete_cells(&mut self, a: Pos, b: Pos, left: bool) -> Result<usize, String> {
        self.delete_cells_impl(a, b, left, true)
    }

    pub fn delete_cells_keep_refs(&mut self, a: Pos, b: Pos, left: bool) -> Result<usize, String> {
        self.delete_cells_impl(a, b, left, false)
    }

    fn delete_cells_impl(&mut self, a: Pos, b: Pos, left: bool, fix: bool) -> Result<usize, String> {
        let n = if left { b.col - a.col + 1 } else { b.row - a.row + 1 };
        let in_range =
            |p: Pos| (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col);
        let beyond = |p: Pos| {
            if left {
                (a.row..=b.row).contains(&p.row) && p.col > b.col
            } else {
                (a.col..=b.col).contains(&p.col) && p.row > b.row
            }
        };
        let in_band = |p: Pos| in_range(p) || beyond(p);
        if self.merges_cross(in_band) {
            return Err("結合されたセルが範囲をまたいでいるため、シフトできません".into());
        }
        let shift_back = |p: Pos| {
            if left { Pos::new(p.row, p.col - n) } else { Pos::new(p.row - n, p.col) }
        };
        if fix {
            self.remap_formulas(|p| {
                if in_range(p) {
                    MapRef::Broken
                } else if beyond(p) {
                    MapRef::To(shift_back(p))
                } else {
                    MapRef::Keep
                }
            });
        }
        let removed = self.cells.iter().filter(|(p, _)| in_range(**p)).count();
        self.cells.retain(|p, _| !in_range(*p));
        let moved: Vec<(Pos, Cell)> = self
            .cells
            .iter()
            .filter(|(p, _)| beyond(**p))
            .map(|(p, c)| (*p, c.clone()))
            .collect();
        for (p, _) in &moved {
            self.cells.remove(p);
        }
        for (p, c) in moved {
            self.cells.insert(shift_back(p), c);
        }
        self.remap_cell_tables(|p| {
            if in_range(p) {
                None
            } else if beyond(p) {
                Some(shift_back(p))
            } else {
                Some(p)
            }
        });
        self.merges.retain(|(m1, _)| !in_range(*m1));
        for (m1, m2) in self.merges.iter_mut() {
            if beyond(*m1) {
                *m1 = shift_back(*m1);
                *m2 = shift_back(*m2);
            }
        }
        Ok(removed)
    }
}

/// The borders two cells have in common: a side stays where both have the same line (an
/// unset side equals an unset side), the others go (`Border.intersect`, sdkjs
/// cell/model/WorkbookElems.js)
fn common_borders(a: Borders, b: Borders) -> Borders {
    let side = |x: Edge, y: Edge| if (!x.on && !y.on) || x == y { x } else { Edge::default() };
    let diag = side(a.diag, b.diag);
    Borders {
        top: side(a.top, b.top),
        bottom: side(a.bottom, b.bottom),
        left: side(a.left, b.left),
        right: side(a.right, b.right),
        diag,
        diag_down: diag.on && a.diag_down && b.diag_down,
        diag_up: diag.on && a.diag_up && b.diag_up,
        themes: {
            let mut t = [None; 5];
            let (sa, sb) = (
                [a.top, a.bottom, a.left, a.right, a.diag],
                [b.top, b.bottom, b.left, b.right, b.diag],
            );
            for i in 0..5 {
                if sa[i] == sb[i] && a.themes[i] == b.themes[i] {
                    t[i] = a.themes[i];
                }
            }
            t
        },
    }
}

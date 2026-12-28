//! **Rows and columns of a table: putting in, taking out, sharing the width.**
//!
//! The places are places of the grid (`w:tblGrid`, ECMA-376 17.4.48), because a row whose cells
//! span several columns has fewer cells than the row next to it. Every operation leaves a table in
//! which all the rows are as wide as before and every vertical merge has its beginning.
//!
//! The choice of the rows and columns is Euro-Office's (sdkjs `CTable`: `AddTableRow`,
//! `RemoveTableRow`, `AddTableColumn`, `RemoveTableColumn`, `DistributeColumns`). Two things differ,
//! so that no words are lost and the columns stay in line: a cell that spans more than the columns
//! that go away becomes narrower and is not removed, and a cell that spans the place of a new
//! column becomes wider.
use crate::doc::{BorderPen, Cellbox, CharFormat, Paragraph, Run, Table, VMerge};

fn span(c: &Cellbox) -> usize {
    c.col_span.max(1) as usize
}

/// A cell that looks like `c` and is empty: its paragraph and its letters keep the look, and what
/// is tied to a place or to the words (bookmarks, notes, fields, pictures) does not come along
fn blank_like(c: &Cellbox) -> Cellbox {
    let first = c.paragraphs.first();
    let run = first.and_then(|p| p.runs.first());
    let para = Paragraph {
        runs: vec![Run {
            text: String::new(),
            size_pt: run.and_then(|r| r.size_pt),
            font: run.and_then(|r| r.font.clone()),
            fmt: run.map(|r| r.fmt.look_only()).unwrap_or_default(),
        }],
        ..first.map(Paragraph::look_only).unwrap_or_default()
    };
    Cellbox {
        paragraphs: vec![para],
        borders: c.borders,
        col_span: c.col_span,
        valign: c.valign,
        valign_explicit: c.valign_explicit,
        shade: c.shade.clone(),
        shade_explicit: c.shade_explicit,
        shade_kept: c.shade_kept.clone(),
        mar_mm: c.mar_mm,
        fit_text: c.fit_text,
        text_dir: c.text_dir,
        hide_mark: c.hide_mark,
        cnf_style: c.cnf_style.clone(),
        no_wrap: c.no_wrap,
        row_pad: c.row_pad,
        tcw: c.tcw,
        ..Default::default()
    }
}

impl CharFormat {
    /// The look of the letters without what belongs to the words themselves: a link, a note, a
    /// field, ruby, a content control, a tracked change
    pub fn look_only(&self) -> CharFormat {
        CharFormat {
            field: None,
            merge: None,
            ruby: None,
            ruby_kept: None,
            footnote: None,
            sdt: None,
            sdt_raw: None,
            link: None,
            link_attrs: None,
            rev: None,
            rpr_change: None,
            sym_font: None,
            fit_text: None,
            east_asian: None,
            ..self.clone()
        }
    }
}

impl Paragraph {
    /// The paragraph's own look without its words and what is tied to them (bookmarks, notes,
    /// pictures, a section break, a nested table)
    pub fn look_only(&self) -> Paragraph {
        Paragraph {
            runs: vec![],
            hidden_head: 0,
            comments: vec![],
            bookmarks: vec![],
            rev: Default::default(),
            fields: vec![],
            anchors: vec![],
            anchor_offs: Default::default(),
            sect: None,
            images: vec![],
            images_new: vec![],
            picture_swaps: vec![],
            page_break_before: false,
            column_break_before: false,
            nested: None,
            sdt_open: vec![],
            sdt_close: 0,
            dropcap: false,
            dropcap_odf: None,
            raw_adoc: None,
            src: None,
            ..self.clone()
        }
    }
}

impl Table {
    /// The number of the grid columns
    pub fn grid_width(&self) -> usize {
        self.rows.iter().map(|r| r.iter().map(span).sum::<usize>()).max().unwrap_or(0).max(self.col_mm.len())
    }

    /// The first grid column of the cell `col` of the row, and the one behind its last
    pub fn grid_of(&self, row: usize, col: usize) -> std::ops::Range<usize> {
        let Some(r) = self.rows.get(row) else { return 0..0 };
        let col = col.min(r.len().saturating_sub(1));
        let a: usize = r[..col].iter().map(span).sum();
        a..a + r.get(col).map_or(1, span)
    }

    /// The cell of the row that covers the grid column (the last cell of a shorter row)
    pub fn cell_at_grid(&self, row: usize, grid: usize) -> usize {
        let Some(r) = self.rows.get(row) else { return 0 };
        let mut at = 0;
        for (i, c) in r.iter().enumerate() {
            at += span(c);
            if grid < at {
                return i;
            }
        }
        r.len().saturating_sub(1)
    }

    /// The first row of the merge that the cell belongs to, and the one behind its last
    pub fn merge_rows(&self, row: usize, col: usize) -> std::ops::Range<usize> {
        let g = self.grid_of(row, col);
        let at = |r: usize| -> Option<VMerge> {
            let c = self.cell_at_grid(r, g.start);
            (self.grid_of(r, c) == g).then(|| self.rows[r][c].v_merge)
        };
        let Some(here) = self.rows.get(row).and_then(|r| r.get(col)).map(|c| c.v_merge) else { return row..row + 1 };
        let mut a = row;
        if here == VMerge::Continue {
            while a > 0 {
                match at(a - 1) {
                    Some(VMerge::Continue) => a -= 1,
                    Some(VMerge::Start) => {
                        a -= 1;
                        break;
                    }
                    _ => break,
                }
            }
        }
        let mut b = row + 1;
        if here != VMerge::None {
            while b < self.rows.len() && at(b) == Some(VMerge::Continue) {
                b += 1;
            }
        }
        a..b
    }

    /// The cells (row, place in the row) of the block of rows `rows` and grid columns `g`: those
    /// that begin in the rows and lie at least partly in the columns, a merged cell with all of its
    /// lower parts (sdkjs `private_UpdateSelectedCellsArray`). The empty grid columns at the ends of
    /// a row are no cells
    pub fn block_cells(&self, rows: std::ops::Range<usize>, g: &std::ops::Range<usize>) -> Vec<(usize, usize)> {
        let mut out = vec![];
        for r in rows.start..rows.end.min(self.rows.len()) {
            let mut at = 0;
            for (c, cell) in self.rows[r].iter().enumerate() {
                let own = at..at + span(cell);
                at = own.end;
                if own.end <= g.start || own.start >= g.end || cell.row_pad.is_some() {
                    continue;
                }
                match cell.v_merge {
                    VMerge::None => out.push((r, c)),
                    VMerge::Start => out.extend(self.merge_rows(r, c).map(|k| (k, self.cell_at_grid(k, own.start)))),
                    // Its beginning brought it along, or stands above the block
                    VMerge::Continue => {
                        let top = self.merge_rows(r, c).start;
                        if self.rows[top][self.cell_at_grid(top, own.start)].v_merge != VMerge::Start {
                            out.push((r, c));
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The lines of a block of cells: for each, the cell, its side (0 top, 1 left, 2 bottom,
    /// 3 right) and whether the line is an outer one of the block
    pub fn block_lines(&self, cells: &[(usize, usize)]) -> Vec<(usize, usize, usize, bool)> {
        let has: std::collections::HashSet<(usize, usize)> = cells.iter().copied().collect();
        let mut out = vec![];
        for &(r, c) in cells {
            let g = self.grid_of(r, c);
            let m = self.merge_rows(r, c);
            // Next to a wide cell the block may lie on a part of the side only: that is an inner line
            let over = |r: usize| g.clone().any(|x| has.contains(&(r, self.cell_at_grid(r, x))));
            if r == m.start {
                out.push((r, c, 0, r == 0 || !over(r - 1)));
            }
            out.push((r, c, 1, c == 0 || !has.contains(&(r, c - 1))));
            if r + 1 == m.end {
                out.push((r, c, 2, m.end >= self.rows.len() || !over(m.end)));
            }
            out.push((r, c, 3, !has.contains(&(r, c + 1))));
        }
        out
    }

    /// What a side of a cell is drawn with now: the cell's own pen, else the edge of the table
    /// (the outer edge on the outside, the inside line between the rows and the columns)
    pub fn pen_of(&self, row: usize, col: usize, side: usize) -> Option<BorderPen> {
        let cell = self.rows.get(row)?.get(col)?;
        match cell.borders.side(side) {
            Some(true) => cell.borders.pens[side].or_else(|| {
                let pt = if cell.borders.pt_of(side) > 0.0 { cell.borders.pt_of(side) } else { 0.5 };
                Some(BorderPen::plain(pt, 0.0, cell.borders.rgb_of(side)))
            }),
            Some(false) => None,
            None => {
                let e = match side {
                    0 if row == 0 => 0,
                    1 if col == 0 => 1,
                    2 if self.merge_rows(row, col).end >= self.rows.len() => 2,
                    3 if col + 1 == self.rows[row].len() => 3,
                    0 | 2 => 4,
                    _ => 5,
                };
                let b = &self.borders;
                b.on(e).then(|| b.pens[e].unwrap_or_else(|| BorderPen::plain(if b.pt[e] > 0.0 { b.pt[e] } else { 0.5 }, 0.0, b.rgb[e])))
            }
        }
    }

    /// Draws the given lines ([`Table::block_lines`]) with the pen, or takes them off. The cell on
    /// the other side of a line says the same, so that the line does not depend on which of the two
    /// is asked. A neighbour that is wider or higher than the lines keeps its own word when a line
    /// is drawn. When lines are taken off, it gives its line up, and the cells beside the rest of
    /// it draw that rest ([`Table::share_line`])
    pub fn put_lines(&mut self, lines: &[(usize, usize, usize, bool)], pen: Option<BorderPen>) {
        // The pieces that are asked for: the row below a level line and its grid column, and the
        // row of an upright line and the grid column behind it
        let mut level: std::collections::HashSet<(usize, usize)> = Default::default();
        let mut upright: std::collections::HashSet<(usize, usize)> = Default::default();
        for &(r, c, side, _) in lines {
            let g = self.grid_of(r, c);
            match side {
                0 | 2 => level.extend(g.map(|x| (r + (side == 2) as usize, x))),
                1 => drop(upright.insert((r, g.start))),
                _ => drop(upright.insert((r, g.end))),
            }
        }
        for &(r, c, side, _) in lines {
            self.rows[r][c].borders.put_side(side, pen);
        }
        for &(r, c, side, _) in lines {
            let g = self.grid_of(r, c);
            match side {
                1 | 3 => {
                    let n = if side == 1 { c.checked_sub(1) } else { Some(c + 1) };
                    let Some(n) = n.filter(|n| *n < self.rows[r].len()) else { continue };
                    let x = if side == 1 { g.start } else { g.end };
                    if self.merge_rows(r, n).all(|k| upright.contains(&(k, x))) {
                        self.rows[r][n].borders.put_side(4 - side, pen);
                    } else if pen.is_none() {
                        self.share_line(r, n, 4 - side, &upright);
                    }
                }
                _ => {
                    let other = if side == 0 { r.checked_sub(1) } else { Some(r + 1) };
                    let Some(o) = other.filter(|o| *o < self.rows.len()) else { continue };
                    let place = r + (side == 2) as usize;
                    let near: std::collections::BTreeSet<usize> = g.map(|x| self.cell_at_grid(o, x)).collect();
                    for n in near {
                        if self.grid_of(o, n).all(|x| level.contains(&(place, x))) {
                            self.rows[o][n].borders.put_side(2 - side, pen);
                        } else if pen.is_none() {
                            self.share_line(o, n, 2 - side, &level);
                        }
                    }
                }
            }
        }
    }

    /// Takes the line on side `side` off the cell (row, col), and gives the pieces of it that are not
    /// in `asked` to the cells on the other side. Nothing changes when such a cell reaches beyond
    /// the line, where it would draw something new
    fn share_line(&mut self, row: usize, col: usize, side: usize, asked: &std::collections::HashSet<(usize, usize)>) {
        type Pieces = std::collections::BTreeSet<(usize, usize)>;
        // The pieces of a side of a cell, named as in `put_lines`
        let pieces = |t: &Table, r: usize, c: usize, side: usize| -> Pieces {
            let (g, m) = (t.grid_of(r, c), t.merge_rows(r, c));
            match side {
                0 => g.map(|x| (m.start, x)).collect(),
                2 => g.map(|x| (m.end, x)).collect(),
                1 => m.map(|k| (k, g.start)).collect(),
                _ => m.map(|k| (k, g.end)).collect(),
            }
        };
        let (g, m) = (self.grid_of(row, col), self.merge_rows(row, col));
        let theirs = if matches!(side, 0 | 2) { 2 - side } else { 4 - side };
        let line = pieces(self, row, col, side);
        let mut take: Vec<(usize, usize, BorderPen)> = vec![];
        for &(r, x) in line.iter().filter(|p| !asked.contains(p)) {
            // The part of the merged cell at this piece, and the place on the other side of it
            let (part, place) = match side {
                0 => (m.start, r.checked_sub(1).map(|o| (o, x))),
                1 => (r, x.checked_sub(1).map(|x| (r, x))),
                2 => (m.end - 1, Some((r, x))),
                _ => (r, Some((r, x))),
            };
            let Some(pen) = self.pen_of(part, self.cell_at_grid(part, g.start), side) else { continue };
            let Some((o, ox)) = place.filter(|p| p.0 < self.rows.len()) else { return };
            let c = self.cell_at_grid(o, ox);
            if !self.grid_of(o, c).contains(&ox) || self.rows[o][c].row_pad.is_some() {
                return;
            }
            if self.rows[o][c].borders.side(theirs) == Some(true) {
                continue;
            }
            if !pieces(self, o, c, theirs).iter().all(|p| line.contains(p) && !asked.contains(p)) {
                return;
            }
            take.push((o, c, pen));
        }
        for (r, c, pen) in take {
            self.rows[r][c].borders.put_side(theirs, Some(pen));
        }
        for r in m {
            let c = self.cell_at_grid(r, g.start);
            self.rows[r][c].borders.put_side(side, None);
        }
    }

    fn row_values(&mut self, f: impl Fn(&mut dyn RowValues)) {
        f(&mut self.row_mm);
        f(&mut self.row_exact);
        f(&mut self.row_keep);
        f(&mut self.row_jc);
        f(&mut self.row_hrule);
        f(&mut self.row_pr_ex);
        f(&mut self.row_pr_raw);
    }

    /// Puts `count` rows above or below the row. They look like it: the same cells, borders and
    /// height, without words. A cell that is merged over the place is merged over the new rows too
    pub fn insert_rows(&mut self, like: usize, below: bool, count: usize) {
        if like >= self.rows.len() {
            return;
        }
        let new: Vec<Cellbox> = (0..self.rows[like].len())
            .map(|c| {
                let m = self.merge_rows(like, c);
                let over = if below { m.end > like + 1 } else { m.start < like };
                Cellbox { v_merge: if over { VMerge::Continue } else { VMerge::None }, ..blank_like(&self.rows[like][c]) }
            })
            .collect();
        let at = if below { like + 1 } else { like };
        for _ in 0..count {
            self.rows.insert(at, new.clone());
            self.marks_row_inserted(at);
            self.row_values(|v| v.copy_row(like, at));
        }
    }

    /// Takes the rows `a..=b` out. A cell that is merged from there over the rows below keeps its
    /// words: they go to the first row that is left. False when no row would be left (the caller
    /// takes the table out)
    pub fn delete_rows(&mut self, a: usize, b: usize) -> bool {
        let b = b.min(self.rows.len().saturating_sub(1));
        if a > b || (a == 0 && b + 1 == self.rows.len()) {
            return false;
        }
        if b + 1 < self.rows.len() {
            for c in 0..self.rows[b + 1].len() {
                let m = self.merge_rows(b + 1, c);
                if self.rows[b + 1][c].v_merge != VMerge::Continue || m.start < a {
                    continue;
                }
                let from = self.cell_at_grid(m.start, self.grid_of(b + 1, c).start);
                let words = std::mem::take(&mut self.rows[m.start][from].paragraphs);
                let cell = &mut self.rows[b + 1][c];
                if !words.is_empty() {
                    cell.paragraphs = words;
                }
                cell.v_merge = if m.end > b + 2 { VMerge::Start } else { VMerge::None };
            }
        }
        for r in (a..=b).rev() {
            self.rows.remove(r);
            self.marks_row_removed(r);
            self.row_values(|v| v.remove_row(r));
        }
        self.mend_merges();
        true
    }

    /// Puts `count` columns before the grid column `at` (behind the last when `at` is the width).
    /// They are as wide as the grid columns `like` together, and each new cell looks like the cell
    /// next to it on the side of `like`
    pub fn insert_cols(&mut self, at: usize, like: std::ops::Range<usize>, count: usize) {
        let width = self.grid_width();
        for r in 0..self.rows.len() {
            let mut g = 0;
            let mut place = self.rows[r].len();
            let mut crossed = None;
            for (i, c) in self.rows[r].iter().enumerate() {
                if g >= at {
                    place = i;
                    break;
                }
                g += span(c);
                if g > at {
                    crossed = Some(i);
                    break;
                }
            }
            if let Some(i) = crossed {
                let c = &mut self.rows[r][i];
                c.col_span = (span(c) + count).min(u8::MAX as usize) as u8;
                c.tcw = None;
                continue;
            }
            if self.rows[r].is_empty() {
                continue;
            }
            let near = self.cell_at_grid(r, like.start.min(width.saturating_sub(1)));
            // The empty grid columns at the ends of a row are not a cell to look like
            let near = if self.rows[r][near].row_pad.is_some() { place.saturating_sub(1).min(self.rows[r].len() - 1) } else { near };
            let old = &self.rows[r][near];
            // Merged downwards like its neighbour is only right when all of the merge gets the cell
            let cell = Cellbox { col_span: 1, v_merge: VMerge::None, row_pad: None, tcw: None, ..blank_like(old) };
            for k in 0..count {
                self.rows[r].insert(place + k, cell.clone());
                self.marks_cell_inserted(r, place + k);
            }
        }
        for w in [&mut self.col_mm, &mut self.col_ratio] {
            if w.is_empty() {
                continue;
            }
            let one: f32 = w.iter().skip(like.start).take(like.len()).sum();
            for _ in 0..count {
                w.insert(at.min(w.len()), one);
            }
        }
    }

    /// Takes the grid columns `g` out. A cell that is wider than them becomes narrower, and a row
    /// that has no cell left goes away. False when no cell of the table would be left
    pub fn delete_cols(&mut self, g: std::ops::Range<usize>) -> bool {
        let left = |r: &Vec<Cellbox>| {
            let mut at = 0;
            r.iter().any(|c| {
                let own = at..at + span(c);
                at = own.end;
                c.row_pad.is_none() && (own.start < g.start || own.end > g.end)
            })
        };
        if !self.rows.iter().any(left) {
            return false;
        }
        for r in 0..self.rows.len() {
            let mut at = self.rows[r].iter().map(span).sum::<usize>();
            for i in (0..self.rows[r].len()).rev() {
                let own = at - span(&self.rows[r][i])..at;
                at = own.start;
                let cut = own.end.min(g.end).saturating_sub(own.start.max(g.start));
                if cut == own.len() {
                    self.rows[r].remove(i);
                    self.marks_cells_removed(r, i, 1);
                } else if cut > 0 {
                    let c = &mut self.rows[r][i];
                    c.col_span = (own.len() - cut) as u8;
                    c.tcw = None;
                }
            }
        }
        for w in [&mut self.col_mm, &mut self.col_ratio] {
            let (a, b) = (g.start.min(w.len()), g.end.min(w.len()));
            w.drain(a..b);
        }
        // A row whose cells all went away, and one that holds nothing but the lower parts of merges
        // while its upper rows are still there, is no row any more
        for r in (0..self.rows.len()).rev() {
            let row = &self.rows[r];
            let empty = row.iter().all(|c| c.row_pad.is_some());
            let only_merged = r > 0 && row.iter().all(|c| c.v_merge == VMerge::Continue || c.row_pad.is_some());
            if empty || only_merged {
                self.rows.remove(r);
                self.marks_row_removed(r);
                self.row_values(|v| v.remove_row(r));
            }
        }
        self.mend_merges();
        true
    }

    /// Puts copied rows in above the row `at` (`at` may be the number of the rows). For a part of a
    /// table that is as wide as this one
    pub fn paste_rows(&mut self, at: usize, from: &Table) {
        let like = at.min(self.rows.len().saturating_sub(1));
        self.insert_rows(like, at > like, from.rows.len());
        for (i, row) in from.rows.iter().enumerate() {
            self.rows[at + i] = row.clone();
            if at + i < self.row_mm.len() {
                self.row_mm[at + i] = from.row_mm.get(i).copied().unwrap_or(0.0);
            }
        }
        self.mend_merges();
    }

    /// Puts the words of copied cells into the cells from (`row`, grid column `g`) on. The cells
    /// keep their look; rows and columns are added at the end when there are too few
    pub fn paste_cells(&mut self, row: usize, g: usize, from: &Table) {
        let (need_r, need_c) = (row + from.rows.len(), g + from.grid_width());
        if need_r > self.rows.len() {
            self.insert_rows(self.rows.len() - 1, true, need_r - self.rows.len());
        }
        let w = self.grid_width();
        if need_c > w {
            self.insert_cols(w, w - 1..w, need_c - w);
        }
        let mut filled = std::collections::HashSet::new();
        for (i, src) in from.rows.iter().enumerate() {
            let mut at = g;
            for c in src {
                let col = self.cell_at_grid(row + i, at);
                at += span(c);
                if c.v_merge == VMerge::Continue || c.row_pad.is_some() {
                    continue;
                }
                let top = self.merge_rows(row + i, col).start;
                let col = self.cell_at_grid(top, self.grid_of(row + i, col).start);
                let cell = &mut self.rows[top][col];
                if filled.insert((top, col)) {
                    cell.paragraphs = c.paragraphs.clone();
                } else {
                    // Two copied cells meet in one wide cell: no words are lost
                    cell.paragraphs.extend(c.paragraphs.iter().cloned());
                }
            }
        }
    }

    /// Every vertical merge has a beginning, and one that is a single cell is none
    pub fn mend_merges(&mut self) {
        for r in 0..self.rows.len() {
            for c in 0..self.rows[r].len() {
                match self.rows[r][c].v_merge {
                    VMerge::Continue => {
                        let m = self.merge_rows(r, c);
                        let top = self.cell_at_grid(m.start, self.grid_of(r, c).start);
                        if self.rows[m.start][top].v_merge != VMerge::Start {
                            self.rows[r][c].v_merge = if m.end > r + 1 { VMerge::Start } else { VMerge::None };
                        }
                    }
                    VMerge::Start if self.merge_rows(r, c).len() == 1 => self.rows[r][c].v_merge = VMerge::None,
                    _ => {}
                }
            }
        }
    }

    /// The rows and the grid columns of the given cells ([`Table::block_cells`]) when they are more
    /// than one cell and make a full rectangle, so that they can become one cell. Cells that are
    /// merged already may be among them, as in Euro-Office
    pub fn merge_range(&self, cells: &[(usize, usize)]) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        if cells.iter().filter(|c| self.rows[c.0][c.1].v_merge != VMerge::Continue).count() < 2 {
            return None;
        }
        let rows = cells.iter().map(|c| c.0).min()?..cells.iter().map(|c| c.0).max()? + 1;
        let mut whole = None;
        for r in rows.clone() {
            let mut g: Option<std::ops::Range<usize>> = None;
            for c in cells.iter().filter(|c| c.0 == r) {
                let own = self.grid_of(r, c.1);
                g = Some(match g {
                    None => own,
                    Some(g) if g.end == own.start => g.start..own.end,
                    _ => return None,
                });
            }
            if *whole.get_or_insert(g.clone()?) != g? {
                return None;
            }
        }
        let g = whole?;
        // The model holds the columns of a cell in a byte
        (g.len() <= u8::MAX as usize).then_some((rows, g))
    }

    /// Makes one cell of a rectangle of cells ([`Table::merge_range`]). It holds the words of all of
    /// them in reading order, and an empty paragraph when there are none
    pub fn merge_cells(&mut self, rows: std::ops::Range<usize>, g: &std::ops::Range<usize>) {
        let mut words: Vec<Paragraph> = vec![];
        for r in rows.clone() {
            let (a, b) = (self.cell_at_grid(r, g.start), self.cell_at_grid(r, g.end - 1));
            for c in a..=b {
                if self.rows[r][c].v_merge != VMerge::Continue {
                    let has = |p: &&Paragraph| p.runs.iter().any(|r| !r.text.is_empty()) || !p.images.is_empty() || !p.anchors.is_empty();
                    words.extend(self.rows[r][c].paragraphs.iter().filter(has).cloned());
                }
            }
            // The right side is the one of the last cell
            let (on, pen) = (self.rows[r][b].borders.side(3), self.pen_of(r, b, 3));
            let first = &mut self.rows[r][a];
            if b > a {
                first.tcw = None;
                if on.is_some() || first.borders.side(3).is_some() {
                    first.borders.put_side(3, pen);
                }
            }
            first.col_span = g.len() as u8;
            first.v_merge = match r {
                _ if rows.len() == 1 => VMerge::None,
                _ if r == rows.start => VMerge::Start,
                _ => VMerge::Continue,
            };
            if r > rows.start {
                first.paragraphs = blank_like(first).paragraphs;
            }
            self.rows[r].drain(a + 1..=b);
            if b > a {
                self.marks_cells_removed(r, a + 1, b - a);
                self.revs_cells_removed(r, a + 1, b - a);
            }
        }
        let first = self.cell_at_grid(rows.start, g.start);
        let first = &mut self.rows[rows.start][first];
        first.paragraphs = if words.is_empty() { blank_like(first).paragraphs } else { words };
    }

    /// The widths of the grid columns, one for each, in mm
    fn widths_in_mm(&mut self, text_w_mm: f32) {
        let n = self.grid_width();
        if self.col_mm.len() != n {
            self.col_mm = match self.col_ratio.len() == n && self.col_ratio.iter().sum::<f32>() > 0.0 {
                true => self.col_ratio.iter().map(|v| v * text_w_mm / self.col_ratio.iter().sum::<f32>()).collect(),
                false => vec![text_w_mm / n.max(1) as f32; n],
            };
        }
    }

    /// Makes the given cells `mm` wide: the grid columns of each keep their proportions
    pub fn set_cell_widths(&mut self, cells: &[(usize, usize)], mm: f32, text_w_mm: f32) {
        self.widths_in_mm(text_w_mm);
        let mut spans: Vec<std::ops::Range<usize>> = cells.iter().map(|&(r, c)| self.grid_of(r, c)).collect();
        // The narrowest cell of a column says which grid columns it has
        spans.sort_by_key(|g| (g.len(), g.start));
        let mut done = vec![false; self.col_mm.len()];
        for g in spans {
            if done[g.clone()].iter().any(|d| *d) {
                continue;
            }
            done[g.clone()].fill(true);
            let was: f32 = self.col_mm[g.clone()].iter().sum();
            for i in g.clone() {
                self.col_mm[i] = if was > 0.0 { self.col_mm[i] * mm / was } else { mm / g.len() as f32 };
            }
        }
        for c in self.rows.iter_mut().flatten() {
            c.tcw = None;
        }
        self.col_ratio.clear();
    }

    /// Moves the edge before the grid column `k` by `dx` mm: the columns on its two sides share the
    /// change, the last edge makes the table wider, and the first one moves its left side. `shown`
    /// are the widths of the columns as they are drawn, when they are known. The widths hold from
    /// then on: a table that fits its columns to the words stops doing so, as in Euro-Office
    pub fn move_col_edge(&mut self, k: usize, dx: f32, shown: Option<Vec<f32>>, text_w_mm: f32) {
        self.widths_in_mm(text_w_mm);
        let n = self.col_mm.len();
        if let Some(w) = shown.filter(|w| w.len() == n) {
            self.col_mm = w;
        }
        if n == 0 || k > n {
            return;
        }
        if k > 0 {
            self.col_mm[k - 1] = (self.col_mm[k - 1] + dx).max(1.0);
        }
        if k < n {
            self.col_mm[k] = (self.col_mm[k] - dx).max(1.0);
        }
        self.fixed_layout = true;
        if k == 0 {
            self.indent_mm += dx;
        }
        if (k == 0 || k == n) && (self.width_pct.take().is_some() || self.width_mm.is_some()) {
            self.width_mm = Some(self.col_mm.iter().sum());
        }
        for c in self.rows.iter_mut().flatten() {
            c.tcw = None;
        }
        self.col_ratio.clear();
    }

    /// The widths of the columns as the proportions that an AsciiDoc file keeps (`cols="20,80"`),
    /// after an edit gave them in mm. The mm stay: they are what the screen shows
    pub fn widths_as_ratio(&mut self) {
        let total: f32 = self.col_mm.iter().sum();
        if self.col_mm.len() != self.grid_width() || total <= 0.0 {
            return;
        }
        self.col_ratio = self.col_mm.iter().map(|w| (w / total * 100.0).round().max(1.0)).collect();
    }

    /// Makes the cells of the grid columns `g` equally wide. The row with the most cells there says
    /// which cells these are; a cell over several grid columns shares its width among them as before
    pub fn distribute_cols(&mut self, g: std::ops::Range<usize>, text_w_mm: f32) {
        self.widths_in_mm(text_w_mm);
        let cells_of = |r: &Vec<Cellbox>| -> Option<Vec<std::ops::Range<usize>>> {
            let mut at = 0;
            let mut v = vec![];
            for c in r {
                let own = at..at + span(c);
                at = own.end;
                if own.end <= g.start || own.start >= g.end {
                    continue;
                }
                if own.start < g.start || own.end > g.end {
                    return None;
                }
                v.push(own);
            }
            (v.last().is_some_and(|l| l.end == g.end) && v[0].start == g.start).then_some(v)
        };
        let Some(cells) = self.rows.iter().filter_map(cells_of).max_by_key(Vec::len) else { return };
        let total: f32 = self.col_mm[g.clone()].iter().sum();
        let each = total / cells.len() as f32;
        for own in cells {
            let was: f32 = self.col_mm[own.clone()].iter().sum();
            for i in own.clone() {
                self.col_mm[i] = if was > 0.0 { self.col_mm[i] * each / was } else { each / own.len() as f32 };
            }
        }
        // The widths the cells state themselves would be read instead of the grid's
        for c in self.rows.iter_mut().flatten() {
            c.tcw = None;
        }
        self.col_ratio.clear();
    }
}

/// The lists of a [`Table`] that hold one value for each row, and are shorter than the rows when
/// the rest have none
trait RowValues {
    fn copy_row(&mut self, from: usize, to: usize);
    fn remove_row(&mut self, at: usize);
}

impl<T: Clone> RowValues for Vec<T> {
    fn copy_row(&mut self, from: usize, to: usize) {
        if let Some(v) = self.get(from).cloned() {
            self.insert(to.min(self.len()), v);
        } else if to < self.len() {
            // Cannot be: `to` is `from` or the row below
            debug_assert!(false);
        }
    }
    fn remove_row(&mut self, at: usize) {
        if at < self.len() {
            self.remove(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_of_a_column_moves() {
        let mut a = t("a b c|d >e");
        a.col_mm = vec![20.0, 30.0, 40.0];
        a.move_col_edge(1, 5.0, None, 160.0);
        assert_eq!(a.col_mm, [25.0, 25.0, 40.0]);
        a.width_pct = Some(50.0);
        a.move_col_edge(3, -10.0, None, 160.0);
        assert_eq!((a.col_mm.clone(), a.width_pct, a.width_mm), (vec![25.0, 25.0, 30.0], None, Some(80.0)));
        a.move_col_edge(0, 5.0, None, 160.0);
        assert_eq!((a.col_mm.clone(), a.indent_mm, a.width_mm), (vec![20.0, 25.0, 30.0], 5.0, Some(75.0)));
        // What is drawn counts more than what the file says
        a.move_col_edge(2, 1.0, Some(vec![10.0, 20.0, 30.0]), 160.0);
        assert_eq!(a.col_mm, [10.0, 21.0, 29.0]);
        a.widths_as_ratio();
        assert_eq!((a.col_ratio.clone(), a.col_mm.len()), (vec![17.0, 35.0, 48.0], 3));
    }

    /// `a b|c d` with `>` for a cell over two columns and `^` for a cell merged with the one above
    fn t(s: &str) -> Table {
        let rows: Vec<Vec<Cellbox>> = s
            .split('|')
            .map(|r| {
                r.split(' ')
                    .map(|w| {
                        let mut c = blank_like(&Cellbox::default());
                        let word = w.trim_start_matches('>');
                        c.col_span = 1 + (w.len() - word.len()) as u8;
                        if word == "^" {
                            c.v_merge = VMerge::Continue;
                        } else {
                            c.paragraphs[0].runs[0].text = word.into();
                        }
                        c
                    })
                    .collect()
            })
            .collect();
        let mut t = Table { rows, ..Default::default() };
        t.col_mm = (0..t.rows[0].iter().map(span).sum()).map(|i| 10.0 * (i + 1) as f32).collect();
        for r in (1..t.rows.len()).rev() {
            for c in 0..t.rows[r].len() {
                if t.rows[r][c].v_merge == VMerge::Continue {
                    let up = t.cell_at_grid(r - 1, t.grid_of(r, c).start);
                    if t.rows[r - 1][up].v_merge == VMerge::None {
                        t.rows[r - 1][up].v_merge = VMerge::Start;
                    }
                }
            }
        }
        t.row_mm = (0..t.rows.len()).map(|i| i as f32 + 1.0).collect();
        t
    }

    fn show(t: &Table) -> String {
        for r in &t.rows {
            assert_eq!(r.iter().map(span).sum::<usize>(), t.grid_width(), "a row is not as wide as the table");
        }
        t.rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| {
                        let text: String = c.paragraphs.iter().flat_map(|p| &p.runs).map(|r| r.text.as_str()).collect();
                        ">".repeat(span(c) - 1) + if c.v_merge == VMerge::Continue { "^" } else if text.is_empty() { "." } else { &text }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn rows_go_in_like_the_row_they_stand_by() {
        let mut a = t(">h c|d e f|^ g i");
        a.insert_rows(0, true, 1);
        assert_eq!(show(&a), ">h c|>. .|d e f|^ g i");
        a.insert_rows(2, true, 2);
        assert_eq!(show(&a), ">h c|>. .|d e f|^ . .|^ . .|^ g i");
        a.insert_rows(2, false, 1);
        assert_eq!(show(&a), ">h c|>. .|. . .|d e f|^ . .|^ . .|^ g i");
        assert_eq!(a.row_mm, [1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 3.0]);
    }

    #[test]
    fn a_merged_cell_keeps_its_words_when_its_first_row_goes() {
        let mut a = t("a b|^ c|^ d|e f");
        assert!(a.delete_rows(0, 0));
        assert_eq!(show(&a), "a c|^ d|e f");
        assert!(a.delete_rows(0, 0));
        assert_eq!(show(&a), "a d|e f");
        assert_eq!(a.rows[0][0].v_merge, VMerge::None);
        assert!(!a.delete_rows(0, 5));
        let mut a = t("a b|^ c|^ d|e f");
        assert!(a.delete_rows(1, 2));
        assert_eq!(show(&a), "a b|e f");
        assert_eq!(a.rows[0][0].v_merge, VMerge::None);
    }

    #[test]
    fn columns_go_in_and_out_of_a_table_with_wide_cells() {
        let mut a = t(">>head|a b c|d >e");
        a.insert_cols(1, 0..1, 1);
        assert_eq!(show(&a), ">>>head|a . b c|d . >e");
        assert_eq!(a.col_mm, [10.0, 10.0, 20.0, 30.0]);
        a.insert_cols(4, 3..4, 1);
        assert_eq!(show(&a), ">>>head .|a . b c .|d . >e .");
        assert!(a.delete_cols(1..2));
        assert_eq!(show(&a), ">>head .|a b c .|d >e .");
        assert!(a.delete_cols(2..4));
        assert_eq!(show(&a), ">head|a b|d e");
        assert_eq!(a.col_mm, [10.0, 20.0]);
        assert!(!a.delete_cols(0..2));
    }

    #[test]
    fn the_lines_of_a_block() {
        let mut a = t(">>head|a b c|d >e");
        for r in &mut a.rows {
            for c in r {
                for i in 0..4 {
                    c.borders.put_side(i, None);
                }
            }
        }
        let cells = a.block_cells(1..3, &(0..2));
        assert_eq!(cells, [(1, 0), (1, 1), (2, 0), (2, 1)]);
        let pen = BorderPen::plain(1.0, 0.0, None);
        let lines: Vec<_> = a.block_lines(&cells).into_iter().filter(|l| l.3).collect();
        a.put_lines(&lines, Some(pen));
        let on = |a: &Table, r: usize, c: usize| -> String { (0..4).map(|i| if a.pen_of(r, c, i).is_some() { '1' } else { '0' }).collect() };
        assert_eq!([on(&a, 1, 0), on(&a, 1, 1), on(&a, 1, 2)], ["1100", "1001", "0100"]);
        // The heading is wider than the block: it keeps its own word
        assert_eq!(on(&a, 0, 0), "0000");
        assert_eq!([on(&a, 2, 0), on(&a, 2, 1)], ["0110", "0011"]);
    }

    /// Lines that are taken off beside a merged cell go for the length of the chosen cells only
    #[test]
    fn a_line_shared_with_a_merged_cell_goes_in_part() {
        let pen = BorderPen::plain(1.0, 0.0, None);
        let boxed = |s: &str| {
            let mut a = t(s);
            a.rows.iter_mut().flatten().for_each(|c| (0..4).for_each(|i| c.borders.put_side(i, Some(pen))));
            a
        };
        let on = |a: &Table, r: usize, c: usize| -> String { (0..4).map(|i| if a.pen_of(r, c, i).is_some() { '1' } else { '0' }).collect() };
        let none = |a: &mut Table, r: usize, c: usize| {
            let lines = a.block_lines(&[(r, c)]);
            a.put_lines(&lines, None);
        };
        // Under a wide heading
        let mut a = boxed(">>head|a b c");
        none(&mut a, 1, 1);
        assert_eq!([on(&a, 0, 0), on(&a, 1, 0), on(&a, 1, 1), on(&a, 1, 2)], ["1101", "1110", "0000", "1011"]);
        // Beside a cell that is merged over three rows
        let mut a = boxed("m a|^ b|^ c");
        none(&mut a, 1, 1);
        assert_eq!([on(&a, 0, 0), on(&a, 1, 0), on(&a, 2, 0)].map(|s| s.ends_with('0')), [true; 3]);
        assert_eq!([on(&a, 0, 1), on(&a, 1, 1), on(&a, 2, 1)], ["1101", "0000", "0111"]);
        // The neighbours have the line from the table only
        let mut a = t(">>head|a b c");
        a.borders = crate::TableBorders::default();
        assert!(a.borders.on(4));
        none(&mut a, 1, 1);
        assert_eq!([on(&a, 0, 0), on(&a, 1, 0), on(&a, 1, 2)], ["1101", "1110", "1011"]);
        // A cell that reaches beyond the line would draw something new: all stays
        let mut a = t(">h i|a >b");
        for c in a.rows.iter_mut().flatten() {
            (0..4).for_each(|i| c.borders.put_side(i, None));
        }
        a.rows[0][0].borders.put_side(2, Some(pen));
        none(&mut a, 1, 0);
        assert_eq!(on(&a, 0, 0), "0010");
    }

    #[test]
    fn a_row_that_loses_all_its_own_cells_goes_with_the_column() {
        let mut a = t("a b|^ c|d e");
        assert!(a.delete_cols(1..2));
        assert_eq!(show(&a), "a|d");
        assert_eq!(a.rows[0][0].v_merge, VMerge::None);
    }

    #[test]
    fn copied_rows_and_cells() {
        let mut a = t("a b|^ c|d e");
        a.paste_rows(1, &t("x y"));
        assert_eq!(show(&a), "a b|x y|. c|d e");
        let mut a = t(">head c|d e f");
        a.paste_cells(0, 1, &t("x y z|u v w"));
        assert_eq!(show(&a), ">x y z|d u v w");
    }

    #[test]
    fn the_width_is_shared_among_the_chosen_columns() {
        let mut a = t("a b c|d >e");
        a.distribute_cols(1..3, 160.0);
        assert_eq!(a.col_mm, [10.0, 25.0, 25.0]);
        a.distribute_cols(0..3, 160.0);
        assert_eq!(a.col_mm, [20.0, 20.0, 20.0]);
    }

    #[test]
    fn a_rectangle_of_cells_becomes_one_cell() {
        let merged = |s: &str, rows: std::ops::Range<usize>, g: std::ops::Range<usize>| {
            let mut t = t(s);
            let cells = t.block_cells(rows, &g);
            let (rows, g) = t.merge_range(&cells)?;
            t.merge_cells(rows, &g);
            Some(show(&t))
        };
        let words = |s: &str| s.chars().filter(|c| c.is_alphabetic()).collect::<String>();
        let one = merged("a b|c d", 0..2, 0..2).unwrap();
        assert_eq!(words(&one), "abcd");
        // Wide cells and cells that are merged already may be in the rectangle
        assert!(merged("a b c|>d e|f g h", 0..2, 0..2).is_some());
        assert_eq!(words(&merged("a b c|^ d e", 0..2, 0..2).unwrap()), "abdce");
        // No rectangle, or one cell alone
        assert!(merged("a >b|c d e", 0..2, 0..2).is_none());
        assert!(merged("a b|^ c", 0..2, 0..1).is_none());
    }
}

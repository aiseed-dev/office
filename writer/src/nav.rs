//! **Moving the caret with the keys through the whole flow**: the body and the table cells are
//! edited as separate texts, and the arrows, PageUp/PageDown and Ctrl+Home/End go from one to
//! the other as in Euro-Office (`CTable.MoveCursorUp/Down/Left/Right`,
//! `CDocumentContent.MoveCursorUp/Down`). The order comes from the blocks of the document, not
//! from the heights on the page, so page breaks and repeated header rows do not matter.
//!
//! A table nested in a cell has no text of its own to edit, so the caret passes over it.

use crate::*;

type Cell3 = (usize, usize, usize);

/// A place in the flow of blocks: a body paragraph or a table
#[derive(Clone, Copy, PartialEq, Debug)]
enum Unit {
    Para(usize),
    Table(usize),
}

impl Writer {
    /// The two ends of the selection, (anchor, head). The head is where the caret is
    fn nav_ends(&self) -> (TextPoint, TextPoint) {
        if let Some(ends) = self.extent {
            return ends;
        }
        let cell = match self.target {
            Target::Body => None,
            Target::Cell { table, row, col } => Some((table, row, col)),
        };
        let head = self.ed.cursor();
        let sel = self.ed.selection();
        let anchor = if head == sel.start { sel.end } else { sel.start };
        (TextPoint { cell, byte: anchor }, TextPoint { cell, byte: head })
    }

    /// Puts the caret at `head` and selects from `anchor` to it. Ends in two texts, or with a
    /// table between them, are a selection across texts ([`Writer::range_of`])
    fn nav_set(&mut self, anchor: TextPoint, head: TextPoint) {
        self.switch_target(match head.cell {
            None => Target::Body,
            Some((table, row, col)) => Target::Cell { table, row, col },
        });
        let len = self.ed.text().len();
        let at = head.byte.min(len);
        self.extent = None;
        self.pressed = None;
        self.find_note = None;
        if anchor != head {
            self.extent = Some((anchor, head));
            if !self.extent_is_mixed() {
                self.extent = None;
            }
        }
        if self.extent.is_none() && anchor.cell == head.cell {
            self.ed.move_to(anchor.byte.min(len), false);
            self.ed.move_to(at, true);
        } else {
            self.ed.move_to(at, false);
        }
        self.follow_caret();
    }

    #[cfg(test)]
    pub(crate) fn nav_set_for_test(&mut self, cell: Option<Cell3>, byte: usize) {
        let to = TextPoint { cell, byte };
        self.nav_set(to, to);
    }

    /// The blocks of the body in order
    fn nav_units(&self) -> Vec<Unit> {
        let (mut p, mut t) = (0, 0);
        self.doc
            .blocks
            .iter()
            .map(|b| match b {
                typeset::Block::Para(_) => {
                    p += 1;
                    Unit::Para(p - 1)
                }
                typeset::Block::Table(_) => {
                    t += 1;
                    Unit::Table(t - 1)
                }
            })
            .collect()
    }

    /// The start and the end of each paragraph in the body text
    fn nav_paras(&self) -> Vec<(usize, usize)> {
        let mut at = 0;
        self.ten_no_text(None)
            .split('\n')
            .map(|s| {
                let r = (at, at + s.len());
                at += s.len() + 1;
                r
            })
            .collect()
    }

    /// The lines of the body, or of one cell, in the order of the text
    fn nav_lines(&self, cell: Option<Cell3>) -> Vec<&typeset::Line> {
        self.page
            .lines
            .iter()
            .filter(|l| match cell {
                None => l.from_body,
                Some(id) => l.cell == Some(id),
            })
            .collect()
    }

    /// The byte of the letter edge nearest to `x` (a place on the paper) in line `i`
    fn nav_place(&self, lines: &[&typeset::Line], i: usize, x: f32) -> usize {
        let ln = lines[i];
        let body = ln.body_cells();
        let base = body.iter().map(|c| c.off).min().unwrap_or(0);
        let left = self.left_at(ln.y_mm);
        for c in body {
            if x < left + c.x_mm + c.w_mm / 2.0 {
                return ln.byte0 + (c.off - base);
            }
        }
        let end = ln.byte_end();
        // A wrapped line with no space at its end: its end is the start of the next line, so
        // the caret stands before the last letter and stays in this line
        match (body.last(), lines.get(i + 1)) {
            (Some(c), Some(next)) if next.byte0 == end => ln.byte0 + (c.off - base),
            _ => end,
        }
    }

    /// The cells of a row with the grid columns each takes (the empty cells that only hold the
    /// place of `w:gridBefore` / `w:gridAfter` left out)
    fn nav_row(&self, t: usize, r: usize) -> Vec<(usize, usize, usize, typeset::VMerge)> {
        let Some(row) = self.doc.tables().nth(t).and_then(|tb| tb.rows.get(r)) else { return Vec::new() };
        let mut at = 0;
        let mut out = Vec::new();
        for (ci, c) in row.iter().enumerate() {
            let span = c.span().max(1);
            if c.row_pad.is_none() {
                out.push((ci, at, at + span, c.v_merge));
            }
            at += span;
        }
        out
    }

    /// The right edge of each grid column of a table as laid out, by the column's number
    fn nav_grid_x(&self, t: usize) -> std::collections::BTreeMap<usize, f32> {
        let mut x = std::collections::BTreeMap::new();
        for b in self.page.cell_boxes.iter().filter(|b| b.table == t) {
            if let Some(&(_, _, end, _)) = self.nav_row(t, b.row).iter().find(|c| c.0 == b.col) {
                x.insert(end, b.x_mm + b.w_mm + self.left_at(b.top_mm));
            }
        }
        x
    }

    /// The cell of row `r` at `x`: the first one whose right edge is not left of it, else the
    /// last one (Euro-Office, `X_grid_end`). A cell merged downwards is the one that starts
    /// the merge
    fn nav_cell_at(&self, t: usize, r: usize, x: f32) -> Option<Cell3> {
        let edges = self.nav_grid_x(t);
        let row = self.nav_row(t, r);
        let found = row
            .iter()
            .find(|c| edges.range(c.2..).next().is_none_or(|(_, &right)| x <= right))
            .or_else(|| row.last())?;
        Some(self.nav_merge_start(t, r, found.0))
    }

    fn nav_merge_start(&self, t: usize, r: usize, c: usize) -> Cell3 {
        let row = self.nav_row(t, r);
        let Some(&(_, at, _, v)) = row.iter().find(|x| x.0 == c) else { return (t, r, c) };
        if v != typeset::VMerge::Continue || r == 0 {
            return (t, r, c);
        }
        match self.nav_row(t, r - 1).iter().find(|x| x.1 == at) {
            Some(above) => self.nav_merge_start(t, r - 1, above.0),
            None => (t, r, c),
        }
    }

    /// The first row below a cell: the rows its downward merge takes are passed
    fn nav_row_below(&self, (t, r, c): Cell3) -> usize {
        let at = self.nav_row(t, r).iter().find(|x| x.0 == c).map_or(0, |x| x.1);
        let mut n = r + 1;
        while self.nav_row(t, n).iter().any(|x| x.1 == at && x.3 == typeset::VMerge::Continue) {
            n += 1;
        }
        n
    }

    /// Enters a cell from above (its first line) or from below (its last line)
    fn nav_enter_cell(&self, cell: Cell3, down: bool, x: f32) -> TextPoint {
        let lines = self.nav_lines(Some(cell));
        let byte = match lines.len() {
            0 => {
                if down {
                    0
                } else {
                    self.ten_no_text(Some(cell)).len()
                }
            }
            n => self.nav_place(&lines, if down { 0 } else { n - 1 }, x),
        };
        TextPoint { cell: Some(cell), byte }
    }

    /// The first block from `i` on (backwards when not `down`) that can hold the caret
    fn nav_enter(&self, i: Option<usize>, down: bool, x: f32) -> Option<TextPoint> {
        let units = self.nav_units();
        let paras = self.nav_paras();
        let body = self.nav_lines(None);
        let mut i = i?;
        loop {
            match *units.get(i)? {
                Unit::Para(p) => {
                    let (s, e) = *paras.get(p)?;
                    let here = |l: &&typeset::Line| l.byte0 >= s && l.byte0 <= e;
                    let line = if down { body.iter().position(here) } else { body.iter().rposition(here) };
                    if let Some(k) = line {
                        return Some(TextPoint { cell: None, byte: self.nav_place(&body, k, x) });
                    }
                }
                Unit::Table(t) => {
                    let rows = self.doc.tables().nth(t).map_or(0, |tb| tb.rows.len());
                    let row = if down { 0 } else { rows.saturating_sub(1) };
                    if let Some(cell) = self.nav_cell_at(t, row, x) {
                        return Some(self.nav_enter_cell(cell, down, x));
                    }
                }
            }
            i = if down { i + 1 } else { i.checked_sub(1)? };
        }
    }

    /// The place of a table or paragraph among the blocks
    fn nav_index(&self, unit: Unit) -> Option<usize> {
        self.nav_units().iter().position(|u| *u == unit)
    }

    /// The block after (before) block `i`
    fn nav_beside(i: Option<usize>, down: bool) -> Option<usize> {
        let i = i?;
        if down {
            Some(i + 1)
        } else {
            i.checked_sub(1)
        }
    }

    /// One row up or down from a cell, or out of the table
    fn nav_step_row(&self, cell: Cell3, down: bool, x: f32) -> Option<TextPoint> {
        let (t, r, _) = cell;
        let rows = self.doc.tables().nth(t).map_or(0, |tb| tb.rows.len());
        let next = if down {
            Some(self.nav_row_below(cell)).filter(|&n| n < rows)
        } else {
            r.checked_sub(1)
        };
        match next.and_then(|n| self.nav_cell_at(t, n, x)) {
            Some(c) => Some(self.nav_enter_cell(c, down, x)),
            None => self.nav_enter(Self::nav_beside(self.nav_index(Unit::Table(t)), down), down, x),
        }
    }

    /// One line up or down from `head`, keeping `x`. None at the end of the document
    fn nav_step(&self, head: TextPoint, down: bool, x: f32) -> Option<TextPoint> {
        let lines = self.nav_lines(head.cell);
        let paras = self.nav_paras();
        let cur = lines.iter().rposition(|l| l.byte0 <= head.byte);
        let next = cur.and_then(|c| if down { Some(c + 1).filter(|&n| n < lines.len()) } else { c.checked_sub(1) });
        match head.cell {
            Some(cell) => match next {
                Some(n) => Some(TextPoint { cell: head.cell, byte: self.nav_place(&lines, n, x) }),
                None => self.nav_step_row(cell, down, x),
            },
            None => {
                let para = paras.iter().position(|&(s, e)| head.byte >= s && head.byte <= e)?;
                let (s, e) = paras[para];
                match next.filter(|&n| lines[n].byte0 >= s && lines[n].byte0 <= e) {
                    Some(n) => Some(TextPoint { cell: None, byte: self.nav_place(&lines, n, x) }),
                    None => self.nav_enter(Self::nav_beside(self.nav_index(Unit::Para(para)), down), down, x),
                }
            }
        }
    }

    /// The first and the last of the two ends, in the order of the document
    fn nav_sorted(&self, a: TextPoint, b: TextPoint) -> (TextPoint, TextPoint) {
        let units = self.nav_units();
        let paras = self.nav_paras();
        let key = |t: &TextPoint| match t.cell {
            None => {
                let p = paras.iter().position(|&(s, e)| t.byte >= s && t.byte <= e).unwrap_or(0);
                (units.iter().position(|u| *u == Unit::Para(p)).unwrap_or(0), 0, 0, t.byte)
            }
            Some((tb, r, c)) => (units.iter().position(|u| *u == Unit::Table(tb)).unwrap_or(0), r, c, t.byte),
        };
        if key(&a) <= key(&b) {
            (a, b)
        } else {
            (b, a)
        }
    }

    /// The x (on the paper) the caret keeps while it goes up and down
    fn nav_x(&mut self, head: TextPoint) -> f32 {
        if let Some((x, at)) = self.goal_x {
            if at == head {
                return x;
            }
        }
        self.switch_target(match head.cell {
            None => Target::Body,
            Some((table, row, col)) => Target::Cell { table, row, col },
        });
        self.ed.move_to(head.byte, false);
        self.caret_xy().0
    }

    /// Up / Down; `extend` (Shift) keeps the other end of the selection
    pub(crate) fn nav_vertical(&mut self, down: bool, extend: bool) {
        if self.hf_edit.is_some() && self.keys_go_to_hf() {
            self.hf_move_line(down, extend);
            return;
        }
        if !self.keys_go_to_body() {
            return;
        }
        self.flush_target();
        let (anchor, mut head) = self.nav_ends();
        // Without Shift a selection is left first: from its start going up, from its end going
        // down
        if !extend && anchor != head {
            let (first, last) = self.nav_sorted(anchor, head);
            head = if down { last } else { first };
            self.nav_set(head, head);
        }
        let x = self.nav_x(head);
        // With a block of cells or of rows selected, Shift+arrow takes a whole row more
        let block = extend && self.extent.is_some() && head.cell.is_some() && anchor.cell != head.cell;
        let next = match head.cell {
            Some(cell) if block => self.nav_step_row(cell, down, x),
            _ => self.nav_step(head, down, x),
        };
        // At the top or the bottom of the document the caret stays; with Shift it goes to the
        // start or the end of its paragraph, as in Euro-Office
        let next = next.or_else(|| {
            let text = self.ten_no_text(head.cell);
            let at = head.byte.min(text.len());
            let byte = if down {
                text[at..].find('\n').map_or(text.len(), |i| at + i)
            } else {
                text[..at].rfind('\n').map_or(0, |i| i + 1)
            };
            extend.then_some(TextPoint { cell: head.cell, byte })
        });
        match next {
            Some(next) => {
                self.nav_set(if extend { anchor } else { next }, next);
                self.goal_x = Some((x, next));
            }
            // Down from the table that ends the document: a paragraph to type in after it
            None if down && !extend && head.cell.is_some_and(|c| Some(c.0) == self.table_at_end()) => self.para_after_last_table(),
            None => self.nav_set(if extend { anchor } else { head }, head),
        }
    }

    /// PageUp / PageDown: line by line until the caret has gone one view (less two lines) of
    /// the page
    pub(crate) fn nav_page(&mut self, down: bool, extend: bool) {
        if !self.keys_go_to_body() {
            return;
        }
        let far = (self.view_h_px / (PX_PER_MM * self.zoom) - 2.0 * LINE_MM).max(LINE_MM);
        let from = self.caret_xy().1;
        for _ in 0..1000 {
            let before = self.nav_ends().1;
            self.nav_vertical(down, extend);
            if self.nav_ends().1 == before || (self.caret_xy().1 - from).abs() >= far {
                break;
            }
        }
    }

    /// Left / Right at the ends of the texts: into and out of the cells. False when the caret
    /// moves inside its own text, which the editor does
    pub(crate) fn nav_horizontal(&mut self, forward: bool, extend: bool) -> bool {
        if !self.keys_go_to_body() {
            return false;
        }
        let across = self.extent.is_some();
        if !across && self.doc.tables().next().is_none() {
            return false;
        }
        self.flush_target();
        let (anchor, head) = self.nav_ends();
        if !extend && across {
            let (first, last) = self.nav_sorted(anchor, head);
            let to = if forward { last } else { first };
            self.nav_set(to, to);
            return true;
        }
        if !extend && anchor != head {
            return false;
        }
        let text = self.ten_no_text(head.cell);
        let at = head.byte.min(text.len());
        let block = extend && across && head.cell.is_some() && anchor.cell != head.cell;
        // With the anchor outside the table, the selection grows by whole rows
        let rows_only = block && anchor.cell.map(|a| a.0) != head.cell.map(|h| h.0);
        let next = match head.cell {
            Some((t, r, _)) if rows_only => {
                let n = if forward { Some(r + 1) } else { r.checked_sub(1) };
                let cell = n.and_then(|n| {
                    let row = self.nav_row(t, n);
                    let c = if forward { row.last() } else { row.first() }?.0;
                    Some(self.nav_merge_start(t, n, c))
                });
                match cell {
                    Some(c) => Some(TextPoint { cell: Some(c), byte: if forward { self.ten_no_text(Some(c)).len() } else { 0 } }),
                    None => Self::nav_beside(self.nav_index(Unit::Table(t)), forward).and_then(|i| self.nav_edge(i, forward)),
                }
            }
            Some((t, r, c)) => {
                if !block && (if forward { at < text.len() } else { at > 0 }) {
                    return false;
                }
                self.nav_next_cell((t, r, c), forward).or_else(|| {
                    let i = Self::nav_beside(self.nav_index(Unit::Table(t)), forward)?;
                    self.nav_edge(i, forward)
                })
            }
            None => {
                // only at the end of a paragraph with a table beside it
                let edge = if forward {
                    at == text.len() || text[at..].starts_with('\n')
                } else {
                    at == 0 || text[..at].ends_with('\n')
                };
                if !edge {
                    return false;
                }
                let para = text[..at].matches('\n').count();
                let beside = Self::nav_beside(self.nav_index(Unit::Para(para)), forward);
                match beside.and_then(|i| self.nav_units().get(i).map(|u| (i, *u))) {
                    Some((i, Unit::Table(_))) => self.nav_edge(i, forward),
                    _ => return false,
                }
            }
        };
        if let Some(next) = next {
            self.nav_set(if extend { anchor } else { next }, next);
        }
        true
    }

    /// The next (previous) cell of the table in reading order, at its start (end)
    fn nav_next_cell(&self, (t, r, c): Cell3, forward: bool) -> Option<TextPoint> {
        let rows = self.doc.tables().nth(t)?.rows.len();
        let cells: Vec<Cell3> = (0..rows)
            .flat_map(|r| {
                self.nav_row(t, r).into_iter().filter(|c| c.3 != typeset::VMerge::Continue).map(move |c| (t, r, c.0))
            })
            .collect();
        let i = cells.iter().position(|&x| x == (t, r, c))?;
        let to = *cells.get(if forward { i + 1 } else { i.checked_sub(1)? })?;
        Some(TextPoint { cell: Some(to), byte: if forward { 0 } else { self.ten_no_text(Some(to)).len() } })
    }

    /// The start of block `i` (its end when not `forward`)
    fn nav_edge(&self, i: usize, forward: bool) -> Option<TextPoint> {
        match *self.nav_units().get(i)? {
            Unit::Para(p) => {
                let (s, e) = *self.nav_paras().get(p)?;
                Some(TextPoint { cell: None, byte: if forward { s } else { e } })
            }
            Unit::Table(t) => {
                let rows = self.doc.tables().nth(t)?.rows.len();
                let (r, c) = if forward {
                    (0, self.nav_row(t, 0).first()?.0)
                } else {
                    (rows.checked_sub(1)?, self.nav_row(t, rows.checked_sub(1)?).last()?.0)
                };
                let cell = self.nav_merge_start(t, r, c);
                Some(TextPoint { cell: Some(cell), byte: if forward { 0 } else { self.ten_no_text(Some(cell)).len() } })
            }
        }
    }

    /// Ctrl+Home / Ctrl+End: the start or the end of the document, in a table when the
    /// document starts or ends with one
    pub(crate) fn nav_doc_edge(&mut self, end: bool, extend: bool) {
        if self.hf_edit.is_some() && self.keys_go_to_hf() {
            let n = if end { self.hf_ed.text().len() } else { 0 };
            self.hf_ed.move_to(n, extend);
            return;
        }
        if !self.keys_go_to_body() {
            return;
        }
        self.flush_target();
        let (anchor, _) = self.nav_ends();
        let i = if end { self.doc.blocks.len().saturating_sub(1) } else { 0 };
        if let Some(to) = self.nav_edge(i, !end) {
            self.nav_set(if extend { anchor } else { to }, to);
        }
    }

    /// Home / End: within the line, in the text the caret is in
    pub(crate) fn nav_line_edge(&mut self, end: bool, extend: bool) {
        if self.hf_edit.is_some() && self.keys_go_to_hf() {
            self.hf_line_edge(end, extend);
            return;
        }
        let (anchor, head) = self.nav_ends();
        let across = self.extent.is_some();
        if !across {
            self.line_home_end_select(end, extend);
            return;
        }
        self.nav_set(head, head);
        self.line_home_end_select(end, false);
        let to = TextPoint { cell: head.cell, byte: self.ed.cursor() };
        self.nav_set(if extend { anchor } else { to }, to);
    }

    /// Whether the keys go to the header or footer being edited on the page
    pub(crate) fn keys_go_to_hf(&self) -> bool {
        std::ptr::eq(self.editor_ref(), &self.hf_ed)
    }

    /// The lines of the page's header or footer, or of the note, that is edited (`y_mm` from the
    /// top of the page `hf_page`)
    pub(crate) fn hf_lines(&self) -> std::borrow::Cow<'_, [typeset::Line]> {
        if let Some(i) = self.note_here() {
            return self.note_lines(i).map_or_else(Vec::new, |(_, l)| l).into();
        }
        let lines = if self.hf_edit == Some(true) { &self.footer_lines } else { &self.header_lines };
        lines.get(self.hf_page).map_or(&[][..], |l| l.as_slice()).into()
    }

    /// Tab and Shift+Tab in a table of the header or footer being edited: the next cell or the one
    /// before, with its text selected. False outside a table; at the ends the caret stays
    pub(crate) fn hf_next_cell(&mut self, back: bool) -> bool {
        let (Some(here), Some(hf)) = (self.hf_cell, self.hf_here()) else { return false };
        let table = hf.blocks.iter().filter_map(|b| match b { typeset::Block::Table(t) => Some(t), _ => None }).nth(here.0);
        let cells: Vec<(usize, usize, usize)> = table.map_or_else(Vec::new, |t| {
            let shown = |c: &typeset::Cellbox| c.v_merge != typeset::VMerge::Continue && c.row_pad.is_none();
            t.rows.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().filter(|(_, c)| shown(c)).map(move |(c, _)| (here.0, r, c))).collect()
        });
        let at = cells.iter().position(|c| *c == here);
        if let Some(to) = at.and_then(|i| if back { i.checked_sub(1) } else { Some(i + 1) }).and_then(|i| cells.get(i)).copied() {
            self.hf_load(self.hf_slot, Some(to));
            self.hf_ed.select_all();
        }
        true
    }

    /// Up / Down inside the header or footer being edited
    pub(crate) fn hf_move_line(&mut self, down: bool, extend: bool) {
        let at = self.hf_ed.cursor();
        let all = self.hf_lines().into_owned();
        let lines: Vec<&typeset::Line> = all.iter().collect();
        let Some(cur) = lines.iter().rposition(|l| l.cell == self.hf_cell && l.byte0 <= at) else { return };
        let line = lines[cur];
        let x = line.x_at(at.saturating_sub(line.byte0));
        // The next line of the same text, else the nearest one above or below: another cell, or the
        // text outside the table (a selection stays in the text it began in)
        let same = if down { lines[cur + 1..].iter().position(|l| l.cell == self.hf_cell).map(|i| cur + 1 + i) } else { lines[..cur].iter().rposition(|l| l.cell == self.hf_cell) };
        let off = |l: &typeset::Line| if down { l.y_mm - line.y_mm } else { line.y_mm - l.y_mm };
        let away = |l: &typeset::Line| {
            let (a, b) = (l.x_at(0), l.x_at(l.byte_end().saturating_sub(l.byte0)));
            off(l) * 4.0 + (a - x).max(x - b).max(0.0)
        };
        let near = (0..lines.len()).filter(|&i| off(lines[i]) > 1.0).min_by(|&a, &b| away(lines[a]).total_cmp(&away(lines[b])));
        // (a line of the text outside the tables can stand on the other side of a table)
        let next = match (same, near) {
            (Some(s), Some(n)) if !extend && off(lines[n]) + 0.5 < off(lines[s]) => Some(n),
            (Some(s), _) => Some(s),
            (None, n) => n.filter(|_| !extend),
        };
        let (to, cell) = match next {
            Some(n) => {
                let body = lines[n].body_cells();
                let base = body.iter().map(|c| c.off).min().unwrap_or(0);
                let to = body.iter()
                    .find(|c| x < c.x_mm + c.w_mm / 2.0)
                    .map_or_else(|| lines[n].byte_end(), |c| lines[n].byte0 + (c.off - base));
                (to, lines[n].cell)
            }
            None if extend => (if down { line.byte_end() } else { line.byte0 }, self.hf_cell),
            None => return,
        };
        if cell != self.hf_cell {
            self.hf_load(self.hf_slot, cell);
        }
        let to = to.min(self.hf_ed.text().len());
        self.hf_ed.move_to(to, extend);
    }

    /// Home / End inside the header or footer being edited
    fn hf_line_edge(&mut self, end: bool, extend: bool) {
        let at = self.hf_ed.cursor();
        let edge = self.hf_lines().iter().rfind(|l| l.cell == self.hf_cell && l.byte0 <= at).map(|l| if end { l.byte_end() } else { l.byte0 });
        let Some(edge) = edge else { return };
        let to = edge.min(self.hf_ed.text().len());
        self.hf_ed.move_to(to, extend);
    }
}

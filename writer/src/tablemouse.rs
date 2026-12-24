//! The mouse on the lines and at the sides of a table, as in Euro-Office
//! (`CTable.private_CheckHitInBorder`): a line between columns or rows is dragged to change the
//! widths or the height, a press at the left of a row or on the top of a column selects it, and a
//! press at the left edge inside a cell selects the cell. A drag from there goes on over the next
//! rows, columns or cells.

use super::*;

/// How near to a line the pointer has to be, in pixels
const NEAR_PX: f32 = 3.0;
/// How far left of a table a press still selects its row, in mm
const SIDE_MM: f32 = 8.0;
/// The narrowest a cell can be made beside its margins, and the lowest row
const LEAST_MM: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Spot {
    /// The line before the grid column `k`
    Col { table: usize, k: usize },
    /// The line under the row
    Row { table: usize, row: usize },
    SelRow { table: usize, row: usize },
    SelCol { table: usize, row: usize, col: usize },
    SelCell { table: usize, row: usize, col: usize },
}

impl Spot {
    pub(crate) fn cursor(self) -> gpui::CursorStyle {
        match self {
            Spot::Col { .. } => gpui::CursorStyle::ResizeColumn,
            Spot::Row { .. } => gpui::CursorStyle::ResizeRow,
            Spot::SelCol { .. } => gpui::CursorStyle::ResizeDown,
            Spot::SelRow { .. } | Spot::SelCell { .. } => gpui::CursorStyle::ResizeRight,
        }
    }
}

/// A press on a [`Spot`] that is held
#[derive(Debug, Clone, Copy)]
pub(crate) struct TableDrag {
    pub spot: Spot,
    /// Where the line was, where it is now, and how far it goes (mm of the pane)
    from: f32,
    pub now: f32,
    least: f32,
    most: f32,
}

impl Writer {
    /// A point of the editing area in the mm that the boxes of the cells are in
    fn table_mm(&self, rel_x: f32, rel_y: f32) -> (f32, f32) {
        let pb = self.page_box();
        let y = pb.mm_y(rel_y);
        (pb.mm_x(rel_x) - self.left_at(y), y)
    }

    /// Whether a shape or a drawing lies at a point: a press there picks it, not the table under it
    pub(crate) fn shape_at(&self, rel_x: f32, rel_y: f32) -> bool {
        let pb = self.page_box();
        let (x, y) = (pb.mm_x(rel_x), pb.mm_y(rel_y));
        // The handles of the picked one stand a little outside it
        if let Some(b) = self.selection_box() {
            let [l, t, w, h] = self.drawing_rect(&b);
            if x >= l - 2.0 && x <= l + w + 2.0 && y >= t - 2.0 && y <= t + h + 2.0 {
                return true;
            }
        }
        self.doc.shapes.iter().any(|sp| {
            let top = sp.y_mm + self.page_offsets.get(sp.page).copied().unwrap_or(sp.page as f32 * self.pg.h_mm);
            x >= sp.x_mm && x <= sp.x_mm + sp.w_mm && y >= top && y <= top + sp.h_mm
        }) || self.drawing_at(x - self.left_at(y), y).is_some()
    }

    /// What of a table lies under a point of the editing area
    pub(crate) fn table_spot(&self, rel_x: f32, rel_y: f32) -> Option<Spot> {
        if self.page.vertical || self.hf_edit.is_some() || self.code.is_some() || self.tool.is_some() || self.shape_draw.is_some() || self.shape_text.is_some() {
            return None;
        }
        let (x, y) = self.table_mm(rel_x, rel_y);
        let near = NEAR_PX / (PX_PER_MM * self.zoom);
        let boxes = &self.page.cell_boxes;
        let inside = |b: &&typeset::CellBox| x >= b.x_mm && x <= b.x_mm + b.w_mm && y >= b.top_mm && y <= b.top_mm + b.h_mm;
        // The cell under the point, else one that the point is just beside
        let b = boxes.iter().find(inside).or_else(|| {
            boxes.iter().filter(|b| y >= b.top_mm - near && y <= b.top_mm + b.h_mm + near && x <= b.x_mm + b.w_mm + near)
                .filter(|b| x >= b.x_mm - if b.col == 0 { SIDE_MM } else { near })
                .min_by(|p, q| (x - p.x_mm).abs().total_cmp(&(x - q.x_mm).abs()))
        })?;
        let t = self.doc.tables().nth(b.table)?;
        let (table, row, col) = (b.table, b.row, b.col);
        let (right, foot) = (b.x_mm + b.w_mm, b.top_mm + b.h_mm);
        if col == 0 && x < b.x_mm - near && y <= foot {
            return Some(Spot::SelRow { table, row });
        }
        if row == 0 && y <= b.top_mm + near && x >= b.x_mm && x <= right {
            return Some(Spot::SelCol { table, row, col });
        }
        let can = !self.view_only && self.prot_mode().is_none() && t.external.is_none() && !self.is_marked_doc();
        let g = t.grid_of(row, col);
        if can {
            // An AsciiDoc file says the proportions of the columns and nothing of the rows
            if !self.native && x >= b.x_mm && x <= right {
                if (y - b.top_mm).abs() <= near && row > 0 {
                    return Some(Spot::Row { table, row: row - 1 });
                }
                if (y - foot).abs() <= near {
                    return Some(Spot::Row { table, row: t.merge_rows(row, col).end - 1 });
                }
            }
            let n = t.grid_width();
            let k = if (x - b.x_mm).abs() <= near {
                Some(g.start)
            } else if (x - right).abs() <= near {
                Some(g.end)
            } else {
                None
            };
            if let Some(k) = k.filter(|k| !self.native || (*k > 0 && *k < n)) {
                return Some(Spot::Col { table, k });
            }
        }
        let left = t.cell_mar_mm.map_or(1.9, |m| m[3]);
        (x >= b.x_mm && x <= b.x_mm + left && y >= b.top_mm && y <= foot).then_some(Spot::SelCell { table, row, col })
    }

    /// The edges of the grid columns of a table as they are drawn, from its left side
    fn table_edges(&self, table: usize) -> Option<Vec<f32>> {
        let t = self.doc.tables().nth(table)?;
        let mut e = vec![None; t.grid_width() + 1];
        for b in self.page.cell_boxes.iter().filter(|b| b.table == table) {
            let g = t.grid_of(b.row, b.col);
            *e.get_mut(g.start)? = Some(b.x_mm);
            *e.get_mut(g.end)? = Some(b.x_mm + b.w_mm);
        }
        e.into_iter().collect()
    }

    /// The top and the bottom of a row as it is drawn
    fn row_span(&self, table: usize, row: usize) -> Option<(f32, f32)> {
        let t = self.doc.tables().nth(table)?;
        let own = self.page.cell_boxes.iter().filter(|b| b.table == table);
        let top = own.clone().find(|b| b.row == row).map(|b| b.top_mm)?;
        let foot = own.clone().find(|b| t.merge_rows(b.row, b.col).end == row + 1).map(|b| b.top_mm + b.h_mm)?;
        Some((top, foot))
    }

    /// A press of the mouse. False when it is not on a line or at a side of a table
    pub(crate) fn table_press(&mut self, rel_x: f32, rel_y: f32) -> bool {
        let Some(spot) = self.table_spot(rel_x, rel_y) else { return false };
        let drag = |from: f32, least: f32, most: f32| TableDrag { spot, from, now: from, least, most };
        let held = match spot {
            Spot::Col { table, k } => {
                let edges = self.table_edges(table);
                let (x, _) = self.table_mm(rel_x, rel_y);
                let Some(e) = edges.or_else(|| {
                    // Not every column has an edge that is drawn: only the ones beside the pointer
                    let mut v = vec![f32::NEG_INFINITY; k];
                    v.push(x);
                    v.push(f32::INFINITY);
                    Some(v)
                }) else { return false };
                let mar = self.doc.tables().nth(table).and_then(|t| t.cell_mar_mm).map_or(3.8, |m| m[1] + m[3]) + LEAST_MM;
                let least = if k == 0 { f32::NEG_INFINITY } else { (e[k - 1] + mar).min(e[k]) };
                let most = e.get(k + 1).map_or(f32::INFINITY, |r| (r - mar).max(e[k]));
                drag(e[k], least, most)
            }
            Spot::Row { table, row } => {
                let Some((top, foot)) = self.row_span(table, row) else { return false };
                drag(foot, top + LEAST_MM, f32::INFINITY)
            }
            _ => drag(0.0, 0.0, 0.0),
        };
        // The press is not on a shape: what was picked is let go, as by a press on the text
        self.shape_sel = None;
        self.shape_pick.clear();
        self.draw_sel = None;
        self.fl_focus = false;
        self.tb_peek = false;
        self.find_note = None;
        self.rp_commit();
        self.rp_combo = None;
        self.table_drag = Some(held);
        self.table_select_to(spot);
        true
    }

    /// The mouse moves while the press is held
    pub(crate) fn table_drag_to(&mut self, rel_x: f32, rel_y: f32) {
        let (x, y) = self.table_mm(rel_x, rel_y);
        let Some(d) = self.table_drag.as_mut() else { return };
        match d.spot {
            Spot::Col { .. } => d.now = x.clamp(d.least, d.most),
            Spot::Row { .. } => d.now = y.clamp(d.least, d.most),
            spot => {
                let (Spot::SelRow { table, .. } | Spot::SelCol { table, .. } | Spot::SelCell { table, .. }) = spot else { return };
                let far = |b: &&typeset::CellBox| (b.x_mm - x).max(x - b.x_mm - b.w_mm).max(0.0) + (b.top_mm - y).max(y - b.top_mm - b.h_mm).max(0.0);
                let Some(b) = self.page.cell_boxes.iter().filter(|b| b.table == table).min_by(|p, q| far(p).total_cmp(&far(q))) else { return };
                let to = match spot {
                    Spot::SelRow { .. } => Spot::SelRow { table, row: b.row },
                    Spot::SelCol { .. } => Spot::SelCol { table, row: b.row, col: b.col },
                    _ => Spot::SelCell { table, row: b.row, col: b.col },
                };
                self.table_select_to(to);
            }
        }
    }

    /// Selects from where the press was to `to`
    fn table_select_to(&mut self, to: Spot) {
        let Some(from) = self.table_drag.map(|d| d.spot) else { return };
        let (a, b, table) = match (from, to) {
            (Spot::SelRow { table, row: r0 }, Spot::SelRow { row: r1, .. }) => {
                let Some(t) = self.doc.tables().nth(table) else { return };
                let last = |r: usize| t.rows.get(r).map_or(0, |r| r.len().saturating_sub(1));
                let (r0, r1) = (r0.min(r1), r0.max(r1));
                ((r0, 0), (r1, last(r1)), table)
            }
            (Spot::SelCol { table, row, col }, Spot::SelCol { row: r1, col: c1, .. }) => {
                let Some(t) = self.doc.tables().nth(table) else { return };
                let (p, q) = (t.grid_of(row, col), t.grid_of(r1, c1));
                let foot = t.rows.len().saturating_sub(1);
                ((0, t.cell_at_grid(0, p.start.min(q.start))), (foot, t.cell_at_grid(foot, p.end.max(q.end) - 1)), table)
            }
            (Spot::SelCell { table, row, col }, Spot::SelCell { row: r1, col: c1, .. }) => ((row, col), (r1, c1), table),
            _ => return,
        };
        self.select_cells(table, a, b);
    }

    /// Selects the block of cells between two cells; one cell is selected as its text
    pub(crate) fn select_cells(&mut self, table: usize, a: (usize, usize), b: (usize, usize)) {
        self.hirosa = None;
        self.oshita = None;
        self.drag_select = false;
        self.switch_target(Target::Cell { table, row: a.0, col: a.1 });
        if a == b {
            self.ed.select_all();
            return;
        }
        let end = self.ten_no_text(Some((table, b.0, b.1))).len();
        self.hirosa = Some((Ten { cell: Some((table, a.0, a.1)), byte: 0 }, Ten { cell: Some((table, b.0, b.1)), byte: end }));
    }

    /// The button is let go: the line stays where it was dragged. One step of Undo
    pub(crate) fn table_drop(&mut self) -> bool {
        let Some(d) = self.table_drag.take() else { return false };
        let by = d.now - d.from;
        if by.abs() < 0.2 {
            return true;
        }
        let text_w = self.rp_text_w_mm();
        match d.spot {
            Spot::Col { table, k } => {
                let shown = self.table_edges(table).map(|e| e.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
                self.table_change(table, move |t| t.move_col_edge(k, by, shown, text_w));
            }
            Spot::Row { table, row } => {
                let Some((top, _)) = self.row_span(table, row) else { return true };
                self.table_change(table, move |t| {
                    if t.row_mm.len() < t.rows.len() {
                        t.row_mm.resize(t.rows.len(), 0.0);
                    }
                    t.row_mm[row] = d.now - top;
                });
            }
            _ => {}
        }
        true
    }

    /// A change of one table, wherever the caret is
    fn table_change(&mut self, table: usize, f: impl FnOnce(&mut typeset::Table)) {
        // A step of its own
        self.acted = false;
        self.checkpoint(false);
        self.acted = false;
        self.flush_target();
        let native = self.native;
        if let Some(t) = self.table_mut(table) {
            f(t);
            if native {
                t.widths_as_ratio();
            }
        }
        self.dirty = true;
        self.relayout_keep();
    }
}

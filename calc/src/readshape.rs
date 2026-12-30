//! Shapes and text boxes that another program put into the file (`Sheet::shapes`): they are
//! selected, moved, resized, deleted and given other text like the shapes made in the app, but a
//! save changes nothing of them except what was changed (the carried drawing is patched, see
//! `xlsx::write::patch_read_shapes`). A shape that stands for a group, a diagram or a chart is
//! left as it is, and the status bar says why.

use crate::*;

impl Calc {
    /// Why the read shape `i` is left alone, or None when it can be changed
    pub(crate) fn rshape_reason(&self, i: usize) -> Option<String> {
        let sh = self.sheet();
        let sp = sh.shapes.get(i)?;
        // A chart of the file is drawn from several shapes that stand for one object: it is
        // moved, resized and deleted whole, like a picture (its text is not edited)
        if sp.chart_part != 0 {
            return Some(ui::t!("read_shape_is_chart").into());
        }
        if sp.read_chart != 0 {
            return None;
        }
        if sp.kept {
            return Some(ui::t!("read_shape_is_group").into());
        }
        // Shapes of one anchor are a group or a diagram
        if sh.shapes.iter().filter(|s| s.z == sp.z).count() > 1 {
            return Some(ui::t!("read_shape_is_group").into());
        }
        None
    }

    /// The first of the shapes a chart of the file is drawn from: the frame of the chart, which
    /// stands for the chart when it is selected
    pub(crate) fn chart_first(&self, n: u32) -> Option<usize> {
        self.sheet().shapes.iter().position(|s| s.read_chart == n)
    }

    /// The place of the read shape `i` on the screen: its own, or the frame of its chart
    pub(crate) fn rshape_rect(&self, i: usize) -> Option<(f32, f32, f32, f32)> {
        let sp = self.sheet().shapes.get(i)?;
        if sp.read_chart != 0 {
            let f = self.chart_first(sp.read_chart)?;
            return self.shape_rect(self.sheet().shapes.get(f)?);
        }
        self.shape_rect(sp)
    }

    /// Redraws the chart `n` (counted from 1) after its frame changed, and returns the number
    /// of its frame among the shapes
    fn redraw_chart(&mut self, n: u32) -> Option<usize> {
        let rc = self.sheet_mut().read_charts.get_mut(n as usize - 1)?;
        rc.shown = 0;
        sheet::xlsx::refresh_read_charts(&mut self.book);
        self.chart_first(n)
    }

    /// Puts the chart `n` at the grid position (nx, ny), keeping its size
    fn place_chart_px(&mut self, n: u32, nx: f32, ny: f32) -> Option<usize> {
        let (_, _, w, h) = self.rshape_rect(self.chart_first(n)?)?;
        let z = self.zoom.max(0.01);
        let c = self.col_at(nx.max(self.head_w()))?;
        let r = self.row_at(ny.max(self.head_h()))?;
        let at = Pos::new(r, c);
        let (cx0, cy0) = self.cell_origin_px(at)?;
        let rc = self.sheet_mut().read_charts.get_mut(n as usize - 1)?;
        rc.at = at;
        rc.off = ((nx - cx0).max(0.0) / z, (ny - cy0).max(0.0) / z);
        rc.size = (w / z, h / z);
        rc.to = None;
        rc.moved = true;
        self.redraw_chart(n)
    }

    /// The read shape under the point (the one drawn last first): (number, its top left, the
    /// grip at its bottom right corner)
    pub(crate) fn rshape_at(&self, x: f32, y: f32) -> Option<(usize, (f32, f32), bool)> {
        let mut order: Vec<(usize, &book::SheetShape)> = self.sheet().shapes.iter().enumerate().collect();
        order.sort_by_key(|(k, s)| (s.z, *k));
        for (i, sp) in order.into_iter().rev() {
            if sp.width_px <= 0.0 || sp.height_px <= 0.0 {
                continue;
            }
            let Some((sx, sy, w, h)) = self.shape_rect(sp) else { continue };
            if x >= sx && x <= sx + w && y >= sy && y <= sy + h {
                // A part of a chart is the chart: its frame is what is selected
                let (i, sx, sy, w, h) = match self.rshape_rect(i) {
                    Some((fx, fy, fw, fh)) if sp.read_chart != 0 => {
                        (self.chart_first(sp.read_chart).unwrap_or(i), fx, fy, fw, fh)
                    }
                    _ => (i, sx, sy, w, h),
                };
                let corner = x >= sx + w - 12.0 && y >= sy + h - 12.0;
                return Some((i, (sx, sy), corner));
            }
        }
        None
    }

    /// A press on a read shape. True when it was taken (the shape is selected, or the status
    /// bar says why it is not)
    pub(crate) fn rshape_press(&mut self, x: f32, y: f32, clicks: usize) -> bool {
        self.rsel = None;
        let Some((i, (sx, sy), corner)) = self.rshape_at(x, y) else { return false };
        if let Some(why) = self.rshape_reason(i) {
            self.status = why.into();
            return false;
        }
        self.commit();
        self.rsel = Some(i);
        self.img_sel = None;
        if clicks >= 2 && self.sheet().shapes.get(i).is_some_and(|s| s.read_chart == 0) && self.begin_shape_text() {
            return true;
        }
        self.grabbed = true;
        self.rdrag = Some((i, (x, y), (sx, sy), corner));
        self.status = if corner {
            ui::t!("drag_bottom_right_corner").into()
        } else {
            ui::t!("shape_selected_drag_move").into()
        };
        true
    }

    /// Puts the read shape at the grid position (nx, ny), as an anchor cell and an offset
    fn place_rshape_px(&mut self, i: usize, nx: f32, ny: f32) -> bool {
        if let (Some(c), Some(r)) = (self.col_at(nx.max(self.head_w())), self.row_at(ny.max(self.head_h()))) {
            let at = Pos::new(r, c);
            let z = self.zoom.max(0.01);
            if let Some((cx0, cy0)) = self.cell_origin_px(at) {
                if let Some(sp) = self.sheet_mut().shapes.get_mut(i) {
                    sp.at = at;
                    sp.dx_px = (nx - cx0).max(0.0) / z;
                    sp.dy_px = (ny - cy0).max(0.0) / z;
                    // The end cell of a two cell anchor is not kept: the size rules from now on
                    sp.to = None;
                    return true;
                }
            }
        }
        false
    }

    /// The drag of a read shape: moves it, or resizes it by the grip at the bottom right
    pub(crate) fn rshape_drag_at(&mut self, x: f32, y: f32, shift: bool) {
        let Some((i, (gx, gy), (ox, oy), resize)) = self.rdrag else { return };
        self.moved_step();
        let chart = self.sheet().shapes.get(i).map_or(0, |s| s.read_chart);
        if chart != 0 {
            let z = self.zoom.max(0.01);
            let new = if resize {
                let Some((_, _, w0, h0)) = self.rshape_rect(i) else { return };
                let ratio = if w0 > 0.0 { h0 / w0 } else { 1.0 };
                let w = ((x - ox) / z).max(40.0);
                let h = if shift { (w * ratio).max(40.0) } else { ((y - oy) / z).max(40.0) };
                if let Some(rc) = self.sheet_mut().read_charts.get_mut(chart as usize - 1) {
                    rc.size = (w, h);
                    rc.to = None;
                    rc.sized = true;
                }
                self.status = ui::tf!("size_px", w, h).into();
                self.redraw_chart(chart)
            } else {
                let (mut mx, mut my) = (x - gx, y - gy);
                if shift {
                    if mx.abs() >= my.abs() {
                        my = 0.0;
                    } else {
                        mx = 0.0;
                    }
                }
                self.place_chart_px(chart, ox + mx, oy + my)
            };
            if let Some(f) = new {
                self.rsel = Some(f);
                self.rdrag = Some((f, (gx, gy), (ox, oy), resize));
                self.dirty = true;
            }
            return;
        }
        if resize {
            let z = self.zoom.max(0.01);
            let Some(sp) = self.sheet_mut().shapes.get_mut(i) else { return };
            let ratio = if sp.width_px > 0.0 { sp.height_px / sp.width_px } else { 1.0 };
            sp.width_px = ((x - ox) / z).max(16.0);
            sp.height_px = if shift { (sp.width_px * ratio).max(16.0) } else { ((y - oy) / z).max(16.0) };
            sp.to = None;
            let (w, h) = (sp.width_px, sp.height_px);
            self.dirty = true;
            self.status = ui::tf!("size_px", w, h).into();
        } else {
            let (mut mx, mut my) = (x - gx, y - gy);
            if shift {
                if mx.abs() >= my.abs() {
                    my = 0.0;
                } else {
                    mx = 0.0;
                }
            }
            if self.place_rshape_px(i, ox + mx, oy + my) {
                self.dirty = true;
                if let Some(sp) = self.sheet().shapes.get(i) {
                    self.status = ui::tf!("shape_anchored", sp.at.a1()).into();
                }
            }
        }
    }

    /// Ctrl+arrow with a read shape selected moves it by one pixel
    pub(crate) fn nudge_rshape(&mut self, dx: f32, dy: f32) -> bool {
        let Some(i) = self.rsel else { return false };
        let Some(sp) = self.sheet().shapes.get(i) else { return false };
        if sp.read_chart != 0 {
            let n = sp.read_chart;
            let Some((x0, y0, _, _)) = self.rshape_rect(i) else { return false };
            self.checkpoint();
            if let Some(f) = self.place_chart_px(n, x0 + dx, y0 + dy) {
                self.rsel = Some(f);
                self.dirty = true;
            }
            return true;
        }
        let (at, ox, oy) = (sp.at, sp.dx_px, sp.dy_px);
        let Some((cx0, cy0)) = self.cell_origin_px(at) else { return false };
        let z = self.zoom;
        self.checkpoint();
        if self.place_rshape_px(i, cx0 + ox * z + dx, cy0 + oy * z + dy) {
            self.dirty = true;
        }
        true
    }

    /// Delete with a read shape selected: it is taken out of the drawing on the next save
    pub(crate) fn delete_rshape(&mut self) -> bool {
        let Some(i) = self.rsel.take() else { return false };
        if i >= self.sheet().shapes.len() {
            return false;
        }
        self.checkpoint();
        let n = self.sheet().shapes[i].read_chart;
        if n != 0 {
            // The chart goes with all the shapes it is drawn from; its anchor leaves the drawing on save
            if let Some(rc) = self.sheet_mut().read_charts.get_mut(n as usize - 1) {
                rc.deleted = true;
            }
            self.sheet_mut().shapes.retain(|s| s.read_chart != n);
            self.dirty = true;
            self.status = ui::t!("shape_deleted_ctrl_z").into();
            return true;
        }
        self.sheet_mut().shapes.remove(i);
        self.dirty = true;
        self.status = ui::t!("shape_deleted_ctrl_z").into();
        true
    }
}

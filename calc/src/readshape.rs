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
        if sp.read_chart != 0 || sp.chart_part != 0 {
            return Some(ui::t!("read_shape_is_chart").into());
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
        if clicks >= 2 && self.begin_shape_text() {
            return true;
        }
        self.checkpoint();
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
        self.sheet_mut().shapes.remove(i);
        self.dirty = true;
        self.status = ui::t!("shape_deleted_ctrl_z").into();
        true
    }
}

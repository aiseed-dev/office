//! **Pictures, charts and shapes follow the lines that are inserted and deleted.**
//!
//! The rules are those of Euro-Office (`DrawingObjects.updateDrawingObject`, sdkjs
//! common/Charts/DrawingObjects.js), checked against the anchors the program saves after the same
//! steps. An object is held by its start cell and its end cell: one that moves and sizes with the
//! cells (`twoCellAnchor`, `editAs="twoCell"`) moves when a line comes in above it and grows or
//! shrinks when the line comes in or goes inside it; one that moves only (`oneCellAnchor`,
//! `editAs="oneCell"`) moves with its start cell and keeps its size; one that does not move
//! (`absoluteAnchor`, `editAs="absolute"`) stays where it is on the sheet. A line that goes
//! leaves a one-cell object on the cell that takes its place (the start cell does not change).

use crate::*;

/// The object a [`LineFollow`] item stands for
#[derive(Debug, Clone, Copy)]
enum Target {
    Shape(usize),
    ShapeNew(usize),
    Image(usize),
    ImageNew(usize),
    Chart(usize),
}

#[derive(Debug, Clone)]
struct Item {
    t: Target,
    kind: AnchorKind,
    /// Where the object starts on the sheet (px) along the line, to keep one that stays
    start_px: f32,
    /// The start and the end cell along the line, with the offset in the cell (px)
    from: (u32, f32),
    to: (u32, f32),
    /// Shapes that share one anchor (a group) move together and are not sized
    shared: bool,
}

/// What the objects of a sheet were before one line came in or went: made by
/// [`Sheet::follow_begin`], used by [`Sheet::follow_end`]
#[derive(Debug, Clone, Default)]
pub struct LineFollow {
    is_row: bool,
    at: u32,
    insert: bool,
    items: Vec<Item>,
}

impl Sheet {
    fn axis_len(&self, is_row: bool, i: u32, basis: &ColBasis) -> f32 {
        if is_row {
            self.row_height.get(&i).copied().or(self.default_row_height).unwrap_or(DEFAULT_ROW_PT) * 96.0 / 72.0
        } else {
            self.col_width_mm(i, basis) * 96.0 / 25.4
        }
    }

    fn axis_start(&self, is_row: bool, i: u32, basis: &ColBasis) -> f32 {
        (0..i).map(|k| self.axis_len(is_row, k, basis)).sum()
    }

    /// The cell that holds the point `px` along the line, and the offset in it
    fn axis_cell(&self, is_row: bool, px: f32, basis: &ColBasis) -> (u32, f32) {
        let (mut i, mut left) = (0u32, px.max(0.0));
        let last = if is_row { 1_048_575 } else { 16_383 };
        while i < last {
            let w = self.axis_len(is_row, i, basis);
            if left < w - 0.001 {
                break;
            }
            left -= w;
            i += 1;
        }
        (i, left.max(0.0))
    }

    fn kind_of(&self, z: u32, has_to: bool) -> AnchorKind {
        self.anchor_kind.get(&z).copied().unwrap_or(if has_to { AnchorKind::Two } else { AnchorKind::One })
    }

    /// The geometry of an object along the line: (start cell, offset, length, end cell if the
    /// object has one, z, kind)
    #[allow(clippy::type_complexity)]
    fn follow_geo(&self, t: Target, is_row: bool) -> Option<(Pos, f32, f32, f32, Option<(Pos, f32, f32)>, u32, bool)> {
        Some(match t {
            Target::Shape(i) | Target::ShapeNew(i) => {
                let s = if matches!(t, Target::Shape(_)) { self.shapes.get(i)? } else { self.shapes_new.get(i)? };
                (s.at, s.dx_px, s.dy_px, if is_row { s.height_px } else { s.width_px }, s.to, s.z, matches!(t, Target::Shape(_)))
            }
            Target::Image(i) | Target::ImageNew(i) => {
                let m = if matches!(t, Target::Image(_)) { self.images.get(i)? } else { self.images_new.get(i)? };
                (m.at, m.dx_px, m.dy_px, if is_row { m.height_px } else { m.width_px }, None, m.z, matches!(t, Target::Image(_)))
            }
            Target::Chart(i) => {
                let c = self.read_charts.get(i)?;
                (c.at, c.off.0, c.off.1, if is_row { c.size.1 } else { c.size.0 }, c.to, c.z, true)
            }
        })
    }

    /// Remembers where the pictures, charts and shapes are before the line `at` is inserted or
    /// deleted (`is_row`: a row, else a column). Call [`Sheet::follow_end`] when the edit is done
    pub fn follow_begin(&self, is_row: bool, at: u32, insert: bool, basis: &ColBasis) -> LineFollow {
        let mut targets: Vec<Target> = Vec::new();
        targets.extend((0..self.shapes.len()).filter(|&i| self.shapes[i].read_chart == 0).map(Target::Shape));
        targets.extend((0..self.shapes_new.len()).map(Target::ShapeNew));
        targets.extend((0..self.images.len()).map(Target::Image));
        targets.extend((0..self.images_new.len()).map(Target::ImageNew));
        targets.extend((0..self.read_charts.len()).filter(|&i| !self.read_charts[i].deleted).map(Target::Chart));
        let mut items = Vec::new();
        for t in targets {
            let Some((p, dx, dy, len, to, z, read)) = self.follow_geo(t, is_row) else { continue };
            let (idx, off) = if is_row { (p.row, dy) } else { (p.col, dx) };
            let shared = false;
            let kind = if read { self.kind_of(z, to.is_some()) } else if to.is_some() { AnchorKind::Two } else { AnchorKind::One };
            let start_px = self.axis_start(is_row, idx, basis) + off;
            let (to_i, to_off) = match to {
                Some((q, tx, ty)) => if is_row { (q.row, ty) } else { (q.col, tx) },
                None => self.axis_cell(is_row, start_px + len, basis),
            };
            items.push(Item { t, kind, start_px, from: (idx, off), to: (to_i, to_off), shared });
        }
        LineFollow { is_row, at, insert, items }
    }

    /// Puts the objects where the edit that [`Sheet::follow_begin`] saw leaves them
    pub fn follow_end(&mut self, f: LineFollow, basis: &ColBasis) {
        let LineFollow { is_row, at, insert, items } = f;
        for it in items {
            let movable = it.kind != AnchorKind::Abs;
            let resize = it.kind == AnchorKind::Two && !it.shared;
            let (mut from, mut to) = (it.from, it.to);
            if insert {
                if at <= from.0 {
                    if movable {
                        from.0 += 1;
                        to.0 += 1;
                    }
                } else if at <= to.0 && resize {
                    to.0 += 1;
                }
            } else if at <= from.0 {
                if at < from.0 {
                    if movable {
                        from.0 -= 1;
                        to.0 = to.0.saturating_sub(1);
                    }
                } else if resize {
                    // The start cell goes: the object starts on the cell that takes its place
                    from.1 = 0.0;
                    let rest = to.0 as i64 - at as i64 - 1;
                    if rest > 0 {
                        to.0 = at + rest as u32;
                    } else {
                        to.0 = at + 1;
                        to.1 = 0.0;
                    }
                } else if it.kind == AnchorKind::Two {
                    // a group: the start cell stays, the end cell comes up
                    to.0 = to.0.saturating_sub(1).max(from.0);
                }
            } else if at <= to.0 && resize {
                if at >= to.0 {
                    to.0 = at;
                    to.1 = 0.0;
                } else {
                    to.0 -= 1;
                }
            }
            if from.0 == to.0 && from.1 > to.1 {
                to.1 = from.1;
            }
            // Where it is on the sheet now
            let (start_i, start_off) = if it.kind == AnchorKind::Abs {
                let now = self.axis_start(is_row, from.0, basis) + from.1;
                if (now - it.start_px).abs() > 0.5 { self.axis_cell(is_row, it.start_px, basis) } else { from }
            } else {
                from
            };
            let len = if it.kind == AnchorKind::Two && !it.shared {
                let a = self.axis_start(is_row, start_i, basis) + start_off;
                let b = self.axis_start(is_row, to.0, basis) + to.1;
                Some((b - a).max(0.0))
            } else {
                None
            };
            let to_cell = |old: Option<(Pos, f32, f32)>| -> Option<(Pos, f32, f32)> {
                let (q, tx, ty) = old?;
                Some(if is_row { (Pos::new(to.0, q.col), tx, to.1) } else { (Pos::new(q.row, to.0), to.1, ty) })
            };
            let set_at = |p: &mut Pos, ox: &mut f32, oy: &mut f32| {
                if is_row {
                    p.row = start_i;
                    *oy = start_off;
                } else {
                    p.col = start_i;
                    *ox = start_off;
                }
            };
            match it.t {
                Target::Shape(i) | Target::ShapeNew(i) => {
                    let list = if matches!(it.t, Target::Shape(_)) { &mut self.shapes } else { &mut self.shapes_new };
                    let s = &mut list[i];
                    set_at(&mut s.at, &mut s.dx_px, &mut s.dy_px);
                    if let Some(l) = len {
                        if is_row { s.height_px = l } else { s.width_px = l }
                    }
                    if s.to.is_some() {
                        s.to = to_cell(s.to);
                    }
                }
                Target::Image(i) | Target::ImageNew(i) => {
                    let list = if matches!(it.t, Target::Image(_)) { &mut self.images } else { &mut self.images_new };
                    let m = &mut list[i];
                    set_at(&mut m.at, &mut m.dx_px, &mut m.dy_px);
                    if let Some(l) = len {
                        if is_row { m.height_px = l } else { m.width_px = l }
                    }
                }
                Target::Chart(i) => {
                    let c = &mut self.read_charts[i];
                    let (mut ox, mut oy) = c.off;
                    set_at(&mut c.at, &mut ox, &mut oy);
                    c.off = (ox, oy);
                    c.moved = true;
                    if let Some(l) = len {
                        c.sized = true;
                        if is_row { c.size.1 = l } else { c.size.0 = l }
                    }
                    if c.to.is_some() {
                        c.to = to_cell(c.to);
                    }
                    // The chart is drawn again from its cells
                    c.shown = 0;
                }
            }
        }
    }
}

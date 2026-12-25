//! **Picking, moving, resizing and deleting with the mouse the drawings that stand on
//! paragraphs** (the pictures, text boxes and shapes of a docx or an odt: `wp:anchor`).
//!
//! Euro-Office does it this way: a click on a drawing selects it, a drag moves it and the anchor
//! goes to the paragraph the drawing is dropped on, a handle of the frame changes its size, and
//! Delete removes it. The change is made on the anchor with the engine's edit API
//! (`Document::edit_drawing`, `move_drawing`, `delete_drawing`), so both writers (docx, odt)
//! write it. One drag is one step of undo.
//!
//! A picture or a drawing that stands in the line (`wp:inline`, a character of the text) is
//! picked in the same way. A drag carries it to where it is dropped in the text and it stands
//! there as a character (`Document::move_inline`); a handle changes its size, and a picture
//! keeps its proportions when a corner is pulled.
//!

use crate::*;

/// What the pointer holds
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DrawGrab {
    /// The drawing is carried
    Move,
    /// A handle of the frame: 0..8 from the top left, clockwise (corners and middles of sides)
    Handle(u8),
}

/// A drawing held by the mouse
#[derive(Debug, Clone)]
pub(crate) struct DrawDrag {
    /// Whether it is a drawing of a paragraph or one in the line, and its number in
    /// `Document::drawings` or `Document::inline_drawings`
    pub kind: paper::BoxKind,
    pub index: usize,
    pub grab: DrawGrab,
    /// Where the pointer took it: x counted as `click_at_ctrl` counts it, y on the roll (mm)
    pub from: (f32, f32),
    /// The pointer now (same units)
    pub now: (f32, f32),
    /// The box when it was taken: x on the paper, y on the roll, size (mm)
    pub start: [f32; 4],
}

/// The pixels each side of a handle's centre that take a press (the frame is drawn 7px wide)
pub(crate) const HANDLE_PX: f32 = 6.0;

impl Writer {
    /// One step of undo before a change of a drawing. The panel of a header or footer takes the
    /// steps of its own text (`checkpoint` does nothing while it is open), but a drawing of the
    /// header is picked with it open, so the step is always taken here
    pub(crate) fn drawing_checkpoint(&mut self) {
        let now = Snapshot::of(self);
        self.push_checkpoint(now, false);
        self.acted = false;
    }

    /// The box of a drawing on the roll: x on the paper, y from the top of the roll, size (mm)
    pub(crate) fn drawing_rect(&self, b: &paper::DrawingBox) -> [f32; 4] {
        // The box of one in the line is the layout's own: x from the text area, y from the roll
        if b.kind == paper::BoxKind::Inline {
            return [self.left_at(b.y_mm) + b.x_mm, b.y_mm, b.w_mm, b.h_mm];
        }
        let oy = self.page_top(b.page);
        [b.x_mm, b.y_mm + oy, b.w_mm, b.h_mm]
    }

    /// The rectangle the held drawing would have where the pointer is
    pub(crate) fn drawing_drag_rect(&self, d: &DrawDrag) -> [f32; 4] {
        let [x, y, w, h] = d.start;
        // (x counts from the left edge of the text, which is another one on a page of another section)
        let dx = d.now.0 + self.left_at(d.now.1) - d.from.0 - self.left_at(d.from.1);
        let dy = d.now.1 - d.from.1;
        let min = 3.0;
        match d.grab {
            DrawGrab::Move => [x + dx, y + dy, w, h],
            DrawGrab::Handle(k) => {
                // The sides the handle moves: left, top, right, bottom
                let (l, t, r, b) = match k {
                    0 => (true, true, false, false),
                    1 => (false, true, false, false),
                    2 => (false, true, true, false),
                    3 => (false, false, true, false),
                    4 => (false, false, true, true),
                    5 => (false, false, false, true),
                    6 => (true, false, false, true),
                    _ => (true, false, false, false),
                };
                let (mut x0, mut y0, mut x1, mut y1) = (x, y, x + w, y + h);
                if l {
                    x0 = (x0 + dx).min(x1 - min);
                }
                if r {
                    x1 = (x1 + dx).max(x0 + min);
                }
                if t {
                    y0 = (y0 + dy).min(y1 - min);
                }
                if b {
                    y1 = (y1 + dy).max(y0 + min);
                }
                // A picture keeps its proportions when a corner is pulled
                if matches!(k, 0 | 2 | 4 | 6) && self.drawing_is_picture(d.kind, d.index) && w > 0.0 && h > 0.0 {
                    let k_w = (x1 - x0) / w;
                    let (nw, nh) = (w * k_w, h * k_w);
                    if l {
                        x0 = x1 - nw;
                    } else {
                        x1 = x0 + nw;
                    }
                    if t {
                        y0 = y1 - nh;
                    } else {
                        y1 = y0 + nh;
                    }
                }
                [x0, y0, x1 - x0, y1 - y0]
            }
        }
    }

    pub(crate) fn drawing_is_picture(&self, kind: paper::BoxKind, index: usize) -> bool {
        match kind {
            paper::BoxKind::Child(_) => false,
            paper::BoxKind::HeadFoot(footer, _) => self.doc.hf_drawings(footer).iter().any(|(i, d)| *i == index && d.kind == "picture"),
            paper::BoxKind::Anchor => self.doc.drawings().get(index).is_some_and(|d| d.kind == "picture"),
            paper::BoxKind::Inline => self.doc.inline_drawings().get(index).is_some_and(|d| d.kind == "picture"),
        }
    }

    /// The centres of the eight handles of a frame (mm), from the top left clockwise
    pub(crate) fn handle_points(r: [f32; 4]) -> [(f32, f32); 8] {
        let [x, y, w, h] = r;
        [
            (x, y),
            (x + w / 2.0, y),
            (x + w, y),
            (x + w, y + h / 2.0),
            (x + w, y + h),
            (x + w / 2.0, y + h),
            (x, y + h),
            (x, y + h / 2.0),
        ]
    }

    /// Whether the point is on a letter of a line (`x_mm` from the text area, `y_mm` from the top
    /// of the roll): the box a line takes from its first to its last letter, and from the top of
    /// its letters to the foot of them
    pub(crate) fn point_in_text(&self, x_mm: f32, y_mm: f32) -> bool {
        self.page.lines.iter().any(|l| {
            let body = l.body_cells();
            let (Some(a), Some(b)) = (body.first(), body.last()) else { return false };
            let pt = l.cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max);
            let em = (if pt > 0.0 { pt } else { crate::SIZE_PT }) * 25.4 / 72.0;
            let base = l.y_mm + l.dip_mm;
            x_mm >= a.x_mm && x_mm <= b.x_mm + b.w_mm && y_mm >= base - em * 0.85 && y_mm <= base + em * 0.25
        })
    }

    /// The drawing under the pointer. `x_mm` is counted from the text area and `y_mm` from the
    /// top of the roll, as `click_at_ctrl` counts them.
    ///
    /// Euro-Office tries the drawings in front of the text first, the one drawn last first. A
    /// drawing that stands behind the text is picked when none of those is hit and the pointer
    /// is not on a letter (`NullState.onMouseDown` and `CDocument.Selection_SetStart` of its
    /// word editor): a click on the text of a line puts the cursor there, as it does over a
    /// watermark
    pub(crate) fn drawing_at(&self, x_mm: f32, y_mm: f32) -> Option<(paper::BoxKind, usize)> {
        let left = self.left_at(y_mm);
        let hit = |b: &&paper::DrawingBox| {
            let [x, y, w, h] = self.drawing_rect(b);
            x_mm >= x - left && x_mm <= x - left + w && y_mm >= y && y_mm <= y + h
        };
        let key = |b: &paper::DrawingBox| (b.kind, b.index);
        // In front of the text, then the ones in the line, then those behind the text
        // (A header or footer is picked only while it is being edited)
        let plain = |b: &&paper::DrawingBox| match b.kind {
            paper::BoxKind::Anchor => true,
            paper::BoxKind::HeadFoot(footer, _) => self.hf_open() == Some(footer),
            _ => false,
        };
        if let Some(b) = self.drawing_boxes.iter().rev().filter(|b| plain(b) && !b.behind).find(hit) {
            return Some(key(b));
        }
        if let Some(b) = self.drawing_boxes.iter().rev().filter(|b| b.kind == paper::BoxKind::Inline).find(hit) {
            return Some(key(b));
        }
        if self.point_in_text(x_mm, y_mm) {
            return None;
        }
        self.drawing_boxes.iter().rev().filter(|b| plain(b) && b.behind).find(hit).map(key)
    }

    /// The shape of the selected group (or the group of the selected shape) under the pointer.
    /// Euro-Office: the first press on a group picks the group, a press on one of its shapes
    /// while it is picked picks that shape
    fn group_child_at(&self, x_mm: f32, y_mm: f32) -> Option<(paper::BoxKind, usize)> {
        let group = match self.draw_sel? {
            (paper::BoxKind::Anchor, g) | (paper::BoxKind::Child(_), g) => g,
            _ => return None,
        };
        let left = self.left_at(y_mm);
        self.drawing_boxes
            .iter()
            .rev()
            .filter(|b| matches!(b.kind, paper::BoxKind::Child(_)) && b.index == group)
            .find(|b| {
                let [x, y, w, h] = self.drawing_rect(b);
                x_mm >= x - left && x_mm <= x - left + w && y_mm >= y && y_mm <= y + h
            })
            .map(|b| (b.kind, b.index))
    }

    pub(crate) fn box_of(&self, k: (paper::BoxKind, usize)) -> Option<&paper::DrawingBox> {
        self.drawing_boxes.iter().find(|b| (b.kind, b.index) == k)
    }

    /// The box the selection has: the drawing's own, or for a picked group of shapes (an odt
    /// group, where each shape has an anchor) the box that holds all of them
    pub(crate) fn selection_box(&self) -> Option<paper::DrawingBox> {
        let k = self.draw_sel?;
        if self.draw_grp.is_empty() {
            return self.box_of(k).cloned();
        }
        let boxes: Vec<&paper::DrawingBox> = self.draw_grp.iter().filter_map(|i| self.box_of((paper::BoxKind::Anchor, *i))).collect();
        let first = *boxes.first()?;
        let oy = self.page_top(first.page);
        let rects: Vec<[f32; 4]> = boxes.iter().map(|b| self.drawing_rect(b)).collect();
        let x0 = rects.iter().map(|r| r[0]).fold(f32::MAX, f32::min);
        let y0 = rects.iter().map(|r| r[1]).fold(f32::MAX, f32::min);
        let x1 = rects.iter().map(|r| r[0] + r[2]).fold(f32::MIN, f32::max);
        let y1 = rects.iter().map(|r| r[1] + r[3]).fold(f32::MIN, f32::max);
        Some(paper::DrawingBox { x_mm: x0, y_mm: y0 - oy, w_mm: x1 - x0, h_mm: y1 - y0, ..first.clone() })
    }

    /// The handle of the selected drawing under the pointer
    fn handle_at(&self, x_mm: f32, y_mm: f32) -> Option<((paper::BoxKind, usize), u8)> {
        let i = self.draw_sel?;
        let b = self.selection_box()?;
        let left = self.left_at(y_mm);
        let r = Self::handle_points(self.drawing_rect(&b));
        let reach = HANDLE_PX / (PX_PER_MM * self.zoom);
        r.iter().position(|(hx, hy)| (x_mm - (hx - left)).abs() <= reach && (y_mm - hy).abs() <= reach).map(|k| (i, k as u8))
    }

    /// A press at `(x_mm, y_mm)` (see [`Self::drawing_at`]). True when it took a drawing or a
    /// handle of the selected one; the text is then left alone
    pub(crate) fn drawing_press(&mut self, x_mm: f32, y_mm: f32) -> bool {
        let grab = match self.handle_at(x_mm, y_mm) {
            Some((i, k)) => Some((i, DrawGrab::Handle(k))),
            None => self.group_child_at(x_mm, y_mm).or_else(|| self.drawing_at(x_mm, y_mm)).map(|i| (i, DrawGrab::Move)),
        };
        let Some(((kind, index), grab)) = grab else { return false };
        // A shape of an odt group: the first press picks the group, a press on a shape while the
        // group or one of its shapes is picked picks that shape alone (as for a docx group). A
        // handle of the picked group keeps the group
        let (mut kind, mut index) = (kind, index);
        if let paper::BoxKind::Anchor = kind {
            let mates = self.doc.drawing_group(index);
            if mates.len() > 1 && !matches!(grab, DrawGrab::Handle(_)) {
                let inside = self.draw_grp == mates || (self.draw_grp.is_empty() && matches!(self.draw_sel, Some((paper::BoxKind::Anchor, i)) if mates.contains(&i)));
                if inside {
                    self.draw_grp.clear();
                } else {
                    self.draw_grp = mates.clone();
                    index = mates[0];
                    kind = paper::BoxKind::Anchor;
                }
            }
        } else {
            self.draw_grp.clear();
        }
        let b = if self.draw_grp.is_empty() {
            self.box_of((kind, index)).cloned()
        } else {
            self.draw_sel = Some((kind, index));
            self.selection_box()
        };
        let Some(b) = b else { return false };
        let start = self.drawing_rect(&b);
        self.shape_sel = None;
        self.shape_pick.clear();
        self.shape_drag = None;
        self.draw_sel = Some((kind, index));
        // A docx shown only: a drawing can be picked, not moved
        self.draw_drag = if self.view_only { None } else { Some(DrawDrag { kind, index, grab, from: (x_mm, y_mm), now: (x_mm, y_mm), start }) };
        self.status = ui::t!("shape_selected_drag_move").into();
        true
    }

    /// The pointer moves while a drawing is held
    pub(crate) fn drawing_move(&mut self, x_mm: f32, y_mm: f32) {
        if let Some(d) = self.draw_drag.as_mut() {
            d.now = (x_mm, y_mm);
        }
    }

    /// The button is let go: the drawing is put where the pointer is. One step of undo. Returns
    /// whether the document changed
    pub(crate) fn drawing_drop(&mut self) -> bool {
        let Some(d) = self.draw_drag.take() else { return false };
        let rect = self.drawing_drag_rect(&d);
        let [sx, sy, sw, sh] = d.start;
        let near = |a: f32, b: f32| (a - b).abs() < 0.3;
        if near(rect[0], sx) && near(rect[1], sy) && near(rect[2], sw) && near(rect[3], sh) {
            return false;
        }
        if d.kind == paper::BoxKind::Inline {
            return self.inline_drop(&d, rect);
        }
        if !self.draw_grp.is_empty() {
            return self.group_drop(&d, rect);
        }
        if let paper::BoxKind::Child(n) = d.kind {
            return self.child_drop(&d, n, rect);
        }
        if let paper::BoxKind::HeadFoot(footer, _) = d.kind {
            return self.hf_drop(&d, footer, rect);
        }
        self.drawing_checkpoint();
        let mut index = d.index;
        // Dropped on another paragraph: the anchor goes there, and the offsets are worked out
        // against the layout the new anchor gives
        if d.grab == DrawGrab::Move {
            if let Some((dest, byte)) = self.drop_place(&d, rect) {
                if self.doc.drawing_dest(index).is_some_and(|home| home != dest) {
                    if let Some(n) = self.doc.move_drawings_to(&[index], dest, byte).and_then(|v| v.first().copied()) {
                        index = n;
                        self.lay();
                    }
                }
            }
        }
        let Some(b) = self.box_of((paper::BoxKind::Anchor, index)).cloned() else {
            self.dirty = true;
            self.lay();
            return true;
        };
        let oy = self.page_top(b.page);
        let mut e = typeset::DrawingEdit {
            x_mm: Some(rect[0] - b.origin_x_mm),
            y_mm: Some(rect[1] - (b.origin_y_mm + oy)),
            ..Default::default()
        };
        if d.grab != DrawGrab::Move {
            e.w_mm = Some(rect[2]);
            e.h_mm = Some(rect[3]);
        }
        self.doc.edit_drawing(index, &e);
        self.draw_sel = Some((paper::BoxKind::Anchor, index));
        self.dirty = true;
        self.lay();
        self.drawing_settle(index, rect, &e);
        if d.grab == DrawGrab::Move {
            self.drawing_keep_page(index, rect, self.page_of_roll(d.now.1).0, &e);
        }
        true
    }

    /// The paragraph a drawing was given can go to another page once the drawing has left its old
    /// place. It would hang from that page, off its edge, and not be printed: it takes another
    /// paragraph of the page it was let go on (`page`). When none stays there the drawing goes
    /// with its paragraph and stands at the same height of that page
    fn drawing_keep_page(&mut self, mut index: usize, rect: [f32; 4], page: usize, e: &typeset::DrawingEdit) {
        let on = |w: &Self, i: usize| w.box_of((paper::BoxKind::Anchor, i)).map_or(page, |b| b.page);
        let mut tried: Vec<typeset::InlineDest> = self.doc.drawing_dest(index).into_iter().collect();
        for _ in 0..6 {
            if on(self, index) == page {
                return;
            }
            let Some(dest) = self.page_homes(page, rect[1]).into_iter().find(|h| !tried.contains(h)) else { break };
            tried.push(dest);
            let Some(n) = self.doc.move_drawings_to(&[index], dest, 0).and_then(|v| v.first().copied()) else { break };
            index = n;
            self.draw_sel = Some((paper::BoxKind::Anchor, index));
            self.lay();
            self.drawing_settle(index, rect, e);
        }
        let there = on(self, index);
        if there != page {
            let y = self.page_top(there) + rect[1] - self.page_top(page);
            self.drawing_settle(index, [rect[0], y, rect[2], rect[3]], e);
        }
    }

    /// The places of a page a drawing can stand on, the best for one whose top is at `y` (on the
    /// roll) first: the paragraphs of the body that begin on the page above `y`, then the other
    /// ones and the cells of its tables by their distance
    fn page_homes(&self, page: usize, y: f32) -> Vec<typeset::InlineDest> {
        let mut starts: std::collections::HashMap<usize, usize> = Default::default();
        let mut at = 0usize;
        for (bi, b) in self.doc.blocks.iter().enumerate() {
            if let typeset::Block::Para(p) = b {
                starts.insert(at, bi);
                at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
            }
        }
        let mut out: Vec<(bool, f32, typeset::InlineDest)> = Vec::new();
        for l in self.page.lines.iter().filter(|l| l.from_body && self.page_of_roll(l.y_mm).0 == page) {
            if let Some(bi) = starts.remove(&l.byte0) {
                out.push((l.y_mm > y, (l.y_mm - y).abs(), typeset::InlineDest::Block(bi)));
            }
        }
        for b in self.page.cell_boxes.iter().filter(|b| self.page_of_roll(b.top_mm + 0.1).0 == page) {
            let far = (b.top_mm - y).max(y - b.top_mm - b.h_mm).max(0.0);
            out.push((true, far, typeset::InlineDest::Cell { table: b.table, row: b.row, col: b.col }));
        }
        out.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap_or(std::cmp::Ordering::Equal));
        out.into_iter().map(|o| o.2).collect()
    }

    /// The text can flow another way round a drawing that was let go, and its paragraph moves with
    /// the text: the offsets are worked out again until the drawing stands where it was let go.
    /// The nearest place found is kept
    fn drawing_settle(&mut self, index: usize, rect: [f32; 4], e: &typeset::DrawingEdit) {
        let off = |w: &Self| {
            w.box_of((paper::BoxKind::Anchor, index)).map(|b| {
                let r = w.drawing_rect(b);
                (rect[0] - r[0], rect[1] - r[1])
            })
        };
        let far = |o: (f32, f32)| o.0.abs().max(o.1.abs());
        let Some(mut now) = off(self) else { return };
        let (mut e, mut best) = (e.clone(), (far(now), e.clone()));
        for _ in 0..4 {
            if far(now) < 0.2 {
                return;
            }
            (e.x_mm, e.y_mm) = (e.x_mm.map(|x| x + now.0), e.y_mm.map(|y| y + now.1));
            self.doc.edit_drawing(index, &e);
            self.lay();
            let Some(o) = off(self) else { break };
            now = o;
            if far(now) < best.0 {
                best = (far(now), e.clone());
            }
        }
        if e != best.1 {
            self.doc.edit_drawing(index, &best.1);
            self.lay();
        }
    }

    /// The paragraph a drawing that is carried goes to, and the byte in it: the cell under the
    /// pointer, or else the paragraph of the body at the top of the drawing (as Word anchors a
    /// drawing to the paragraph nearest its top). The byte only tells the paragraph of a cell
    fn drop_place(&self, d: &DrawDrag, rect: [f32; 4]) -> Option<(typeset::InlineDest, usize)> {
        let pb = self.page_box();
        let (x, y) = d.now;
        // Only a pointer inside the box of a cell is on the cell (a point beside a short line of
        // the body is nearer to the text of a cell than to the line)
        let in_cell = self.page.cell_boxes.iter().any(|b| x >= b.x_mm && x <= b.x_mm + b.w_mm && y >= b.top_mm && y <= b.top_mm + b.h_mm);
        if in_cell {
            if let Some(t) = self.ten_at(pb.px_x(x + self.left_at(y)), pb.px_y(y)) {
                if let Some((table, row, col)) = t.cell {
                    return Some((typeset::InlineDest::Cell { table, row, col }, t.byte));
                }
            }
        }
        // A paragraph of the page the pointer is on; on a page that a paragraph of an earlier one
        // fills, that paragraph
        self.page_homes(self.page_of_roll(y).0, rect[1])
            .first()
            .copied()
            .or_else(|| {
                let (_, para_block) = self.page_head_paras(&self.doc);
                para_block.get(self.para_at_y(rect[1])).map(|b| typeset::InlineDest::Block(*b))
            })
            .map(|dest| (dest, 0))
    }

    /// A picked odt group is let go: every shape of it moves by what the pointer moved, or, with a
    /// handle, takes the new box of the group in the same proportion (its place in the old box
    /// stays its place in the new one). Carried onto another paragraph (or a cell), the shapes
    /// leave their paragraph together and join that one, as a docx drawing does. One step of undo
    fn group_drop(&mut self, d: &DrawDrag, rect: [f32; 4]) -> bool {
        let [sx, sy, sw, sh] = d.start;
        let (kx, ky) = (rect[2] / sw.max(0.001), rect[3] / sh.max(0.001));
        // Where each shape goes on the page, worked out against the layout it has now
        let mut members = self.draw_grp.clone();
        members.sort_unstable();
        let d_members = members.clone();
        let mut goals: Vec<(f32, f32, f32, f32)> = Vec::new();
        for &i in &members {
            let Some(b) = self.box_of((paper::BoxKind::Anchor, i)).cloned() else { continue };
            let [mx, my, mw, mh] = self.drawing_rect(&b);
            goals.push((rect[0] + (mx - sx) * kx, rect[1] + (my - sy) * ky, mw * kx, mh * ky));
        }
        if goals.len() != members.len() {
            return false;
        }
        self.drawing_checkpoint();
        let mut moved = false;
        if d.grab == DrawGrab::Move {
            if let Some((dest, byte)) = self.drop_place(d, rect) {
                if members.first().and_then(|&m| self.doc.drawing_dest(m)).is_some_and(|home| home != dest) {
                    if let Some(now) = self.doc.move_drawings_to(&members, dest, byte) {
                        moved = true;
                        members = now;
                        self.draw_grp = members.clone();
                        self.lay();
                    }
                }
            }
        }
        // The offsets are counted from the paragraph the shape stands on now
        let mut edits = Vec::new();
        for (&i, (nx, ny, nw, nh)) in members.iter().zip(goals) {
            let Some(b) = self.box_of((paper::BoxKind::Anchor, i)).cloned() else { continue };
            let oy = self.page_top(b.page);
            let mut e = typeset::DrawingEdit {
                x_mm: Some(nx - b.origin_x_mm),
                y_mm: Some(ny - (b.origin_y_mm + oy)),
                ..Default::default()
            };
            if d.grab != DrawGrab::Move {
                e.w_mm = Some(nw);
                e.h_mm = Some(nh);
            }
            edits.push((i, e));
        }
        let mut done = moved;
        for (i, e) in edits {
            done |= self.doc.edit_drawing(i, &e);
        }
        if done {
            if moved {
                // The shape that was picked stands under its new number
                if let Some((paper::BoxKind::Anchor, old)) = self.draw_sel {
                    let was = &d_members;
                    if let Some(k) = was.iter().position(|m| *m == old) {
                        self.draw_sel = Some((paper::BoxKind::Anchor, members[k]));
                    }
                }
            }
            self.dirty = true;
            self.lay();
            true
        } else {
            self.undo_stack.pop();
            false
        }
    }

    /// A drawing of the header or the footer is let go. Its offsets are counted from where it
    /// would stand with none, on the page it was let go on; every page changes with it
    fn hf_drop(&mut self, d: &DrawDrag, footer: bool, rect: [f32; 4]) -> bool {
        let Some(b) = self.box_of((d.kind, d.index)).cloned() else { return false };
        let oy = self.page_top(b.page);
        let mut e = typeset::DrawingEdit {
            x_mm: Some(rect[0] - b.origin_x_mm),
            y_mm: Some(rect[1] - (b.origin_y_mm + oy)),
            ..Default::default()
        };
        if d.grab != DrawGrab::Move {
            e.w_mm = Some(rect[2]);
            e.h_mm = Some(rect[3]);
        }
        self.drawing_checkpoint();
        if self.doc.edit_hf_drawing(footer, d.index, &e) {
            self.dirty = true;
            self.lay();
            true
        } else {
            self.undo_stack.pop();
            false
        }
    }

    /// A shape of a group is let go: moved or resized inside its group. The numbers are those of
    /// its group's extent, so what the pointer moved on the page is scaled by the box of the
    /// group against the extent
    fn child_drop(&mut self, d: &DrawDrag, n: usize, rect: [f32; 4]) -> bool {
        let Some(group) = self.box_of((paper::BoxKind::Anchor, d.index)).cloned() else { return false };
        let anchors = self.doc.drawing_anchors();
        let Some(info) = anchors.get(d.index).and_then(|a| typeset::drawing_info(a)) else { return false };
        let Some(c) = anchors.get(d.index).map(|a| typeset::group_children(a)).and_then(|v| v.get(n).cloned()) else { return false };
        let k = if group.w_mm > 0.0 { info.w_mm / group.w_mm } else { 1.0 };
        let ky = if group.h_mm > 0.0 { info.h_mm / group.h_mm } else { 1.0 };
        let [sx, sy, sw, sh] = d.start;
        let mut e = typeset::ChildEdit { dx_mm: Some(c.dx_mm + (rect[0] - sx) * k), dy_mm: Some(c.dy_mm + (rect[1] - sy) * ky), ..Default::default() };
        if d.grab != DrawGrab::Move {
            e.w_mm = Some(c.w_mm * rect[2] / sw.max(0.001));
            e.h_mm = Some(c.h_mm * rect[3] / sh.max(0.001));
        }
        self.drawing_checkpoint();
        if self.doc.edit_drawing_child(d.index, n, &e) {
            self.dirty = true;
            self.lay();
            true
        } else {
            self.undo_stack.pop();
            false
        }
    }

    /// A picture or drawing in the line is let go. A handle changes its size. Carried, it goes
    /// to where the pointer is in the text and stands there as a character: the paragraph (or the
    /// cell) and the byte come from the text under the pointer
    fn inline_drop(&mut self, d: &DrawDrag, rect: [f32; 4]) -> bool {
        if d.grab != DrawGrab::Move {
            self.drawing_checkpoint();
            if self.doc.resize_inline(d.index, rect[2], rect[3]) {
                self.dirty = true;
                self.lay();
                return true;
            }
            self.undo_stack.pop();
            return false;
        }
        let pb = self.page_box();
        let (x, y) = d.now;
        let at = self.ten_at(pb.px_x(x + self.left_at(y)), pb.px_y(y));
        let Some(t) = at else {
            self.status = ui::t!("shape_selected_drag_move").into();
            return false;
        };
        // The place: a paragraph of the body (its block and the byte in it) or a cell (the byte
        // of the cell's text)
        let (dest, off) = match t.cell {
            Some((table, row, col)) => (typeset::InlineDest::Cell { table, row, col }, t.byte),
            None => {
                let (_, para_block) = self.page_head_paras(&self.doc);
                let mut starts: Vec<usize> = Vec::new();
                let mut n = 0usize;
                for p in self.doc.paragraphs() {
                    starts.push(n);
                    n += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
                }
                let Some(pi) = starts.iter().rposition(|s| *s <= t.byte) else { return false };
                let (Some(block), off) = (para_block.get(pi).copied(), t.byte - starts[pi]) else { return false };
                if self.doc.inline_home(d.index) == Some(block) && self.doc.inline_drawings().get(d.index).is_some_and(|i| i.off == off) {
                    return false;
                }
                (typeset::InlineDest::Block(block), off)
            }
        };
        self.drawing_checkpoint();
        match self.doc.move_inline_to(d.index, dest, off) {
            Some(n) => {
                self.draw_sel = Some((paper::BoxKind::Inline, n));
                self.dirty = true;
                self.lay();
                true
            }
            None => {
                self.undo_stack.pop();
                false
            }
        }
    }

    /// Delete the selected drawing (the Delete and Backspace keys). True when there was one
    pub(crate) fn drawing_delete_selected(&mut self) -> bool {
        let Some((kind, i)) = self.draw_sel else { return false };
        if self.view_only {
            self.status = self.protection_message().into();
            return true;
        }
        self.draw_drag = None;
        self.drawing_checkpoint();
        let done = match kind {
            // A picked group goes whole (the last shape first, so the numbers of the others stay)
            paper::BoxKind::Anchor if !self.draw_grp.is_empty() => {
                let mut members = self.draw_grp.clone();
                members.sort_unstable_by(|a, b| b.cmp(a));
                members.into_iter().fold(false, |any, m| self.doc.delete_drawing(m) | any)
            }
            paper::BoxKind::Anchor => self.doc.delete_drawing(i),
            paper::BoxKind::Inline => self.doc.delete_inline(i),
            paper::BoxKind::Child(n) => self.doc.delete_drawing_child(i, n),
            paper::BoxKind::HeadFoot(footer, _) => self.doc.delete_hf_drawing(footer, i),
        };
        self.draw_grp.clear();
        if done {
            self.draw_sel = None;
            self.dirty = true;
            self.lay();
        } else {
            self.undo_stack.pop();
            self.draw_sel = None;
        }
        true
    }

    /// The mouse for the socket's `drag` verb, through the code the real mouse calls: press at
    /// `from`, move to `to`, let go (positions in px of the edit area, as the mouse handlers get
    /// them)
    pub(crate) fn drag_for_check(&mut self, from: (f32, f32), to: (f32, f32)) {
        let at = |w: &Self, p: (f32, f32)| {
            let pb = w.page_box();
            let y = pb.mm_y(p.1);
            (pb.mm_x(p.0) - w.left_at(y), y)
        };
        self.click_at_ctrl(from.0, from.1, false, false);
        let (x, y) = at(self, to);
        self.drawing_move(x, y);
        self.drawing_drop();
    }
}

/// The boxes of the shapes of the groups among the boxes of the drawings: each stands inside
/// the box of its group, placed by the group's own extent against the box
pub(crate) fn child_boxes(anchors: &[String], boxes: &[paper::DrawingBox]) -> Vec<paper::DrawingBox> {
    let mut out = Vec::new();
    for b in boxes.iter().filter(|b| b.kind == paper::BoxKind::Anchor) {
        let Some(a) = anchors.get(b.index) else { continue };
        let Some(info) = typeset::drawing_info(a) else { continue };
        if info.w_mm <= 0.0 || info.h_mm <= 0.0 {
            continue;
        }
        let (kx, ky) = (b.w_mm / info.w_mm, b.h_mm / info.h_mm);
        for (n, c) in typeset::group_children(a).iter().enumerate() {
            out.push(paper::DrawingBox {
                kind: paper::BoxKind::Child(n),
                index: b.index,
                page: b.page,
                x_mm: b.x_mm + c.dx_mm * kx,
                y_mm: b.y_mm + c.dy_mm * ky,
                w_mm: c.w_mm * kx,
                h_mm: c.h_mm * ky,
                origin_x_mm: 0.0,
                origin_y_mm: 0.0,
                behind: false,
            });
        }
    }
    out
}

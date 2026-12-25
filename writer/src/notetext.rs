//! Typing in the text of a footnote or an endnote where it stands on the page, as Word and
//! Euro-Office do. The keys go the way of the header being edited (`hf_edit`, `hf_ed`);
//! `note_slot` says that the text is a note and which one.

use crate::*;

impl Writer {
    /// The note being typed in, as its index in `Document::footnotes`
    pub(crate) fn note_here(&self) -> Option<usize> {
        self.hf_edit.and(self.note_slot)
    }

    /// The header (false) or the footer (true) being edited; `None` while a note is
    pub(crate) fn hf_open(&self) -> Option<bool> {
        self.hf_edit.filter(|_| self.note_slot.is_none())
    }

    /// The footnotes printed on page `k`: the index in the layout (`Sheet::notes`) and the top of
    /// each from the top of the page (mm). They stand on the bottom margin
    pub(crate) fn note_tops(&self, k: usize) -> Vec<(usize, f32)> {
        let Some(idx) = self.page_notes.get(k) else { return Vec::new() };
        let q = self.page_corner(k).2;
        let bottom = q.height_mm - q.bottom_mm;
        self.page.note_places(idx).notes.into_iter().map(|(i, up)| (i, bottom - up)).collect()
    }

    /// The page the note `i` stands on and its lines, `y_mm` from the top of that page
    pub(crate) fn note_lines(&self, i: usize) -> Option<(usize, Vec<typeset::Line>)> {
        let lines = |ls: &[typeset::Line], dy: f32| ls.iter().map(|l| typeset::Line { y_mm: l.y_mm + dy, ..l.clone() }).collect();
        if let Some((_, r)) = self.page.end_notes.iter().find(|(n, _)| *n == i) {
            let ls = self.page.lines.get(r.clone())?;
            let k = self.page_of_roll(ls.first()?.y_mm).0;
            return Some((k, lines(ls, -self.page_top(k))));
        }
        (0..self.page_notes.len()).find_map(|k| {
            let (b, top) = self.note_tops(k).into_iter().find(|(b, _)| self.page.notes.get(*b).is_some_and(|n| n.no == i))?;
            let n = &self.page.notes[b];
            let mut ls: Vec<typeset::Line> = lines(&n.lines, top);
            // (a note of a column stands under it)
            for c in ls.iter_mut().flat_map(|l| &mut l.cells) {
                c.x_mm += n.x_mm;
            }
            Some((k, ls))
        })
    }

    /// The note under a point of the roll
    fn note_at(&self, x_mm: f32, y_mm: f32) -> Option<usize> {
        let (k, y) = self.page_of_roll(y_mm);
        let under = self.note_tops(k).into_iter().map(|(b, top)| (&self.page.notes[b], top)).find(|(n, top)| {
            // (the notes of columns stand beside each other)
            let across = n.col.is_none() || (x_mm >= n.x_mm - 1.0 && x_mm <= n.x_mm + n.w_mm + 1.0);
            across && y >= *top && y <= top + n.h_mm + 1.0
        });
        if let Some((n, _)) = under {
            return Some(n.no);
        }
        self.page.end_notes.iter().find(|(_, r)| {
            let Some(ls) = self.page.lines.get(r.clone()) else { return false };
            ls.iter().any(|l| y_mm <= l.y_mm + 1.5 && y_mm >= l.y_mm - 4.0)
        }).map(|(n, _)| *n)
    }

    /// The keys go to the text of the note `i`, with the caret at its end
    pub(crate) fn note_open(&mut self, i: usize) -> bool {
        let Some((page, _)) = self.note_lines(i) else { return false };
        self.switch_target(Target::Body);
        self.hirosa = None;
        self.hf_edit = Some(true);
        self.note_slot = Some(i);
        self.hf_page = page;
        self.hf_load(self.hf_slot, None);
        let end = self.hf_ed.text().len();
        self.hf_ed.move_to(end, false);
        self.refresh_hf_boxes();
        self.note_follow();
        true
    }

    /// The note being edited was laid out again: it can stand on another page now, and its caret
    /// is brought into view
    pub(crate) fn note_follow(&mut self) {
        let Some((page, _)) = self.note_here().and_then(|i| self.note_lines(i)) else { return };
        self.hf_page = page;
        if let Some((_, y, _)) = self.hf_caret() {
            self.scroll_to_show(y);
        }
    }

    /// A press on the roll (`x_mm` from the left of the text area) on the text of a note: the
    /// caret goes to the letter there. Returns whether it was
    pub(crate) fn note_press(&mut self, x_mm: f32, y_mm: f32) -> bool {
        if self.view_only || self.code.is_some() {
            return false;
        }
        let Some(i) = self.note_at(x_mm, y_mm) else { return false };
        if self.note_here() != Some(i) && !self.note_open(i) {
            return false;
        }
        self.status = "".into();
        self.hf_point_to(x_mm, y_mm, false);
        true
    }

    /// The caret of the header, the footer or the note being edited goes to the letter nearest a
    /// point of the roll; with `extend` the selection goes there
    pub(crate) fn hf_point_to(&mut self, x_mm: f32, y_mm: f32, extend: bool) {
        let y = y_mm - self.page_top(self.hf_page);
        let cell = self.hf_cell;
        let at = {
            let lines = self.hf_lines();
            // (the middle of a line's letters is a little over a millimetre above its baseline)
            let away = |l: &typeset::Line| (l.y_mm + l.dip_mm - 1.3 - y).abs();
            let Some(l) = lines.iter().filter(|l| l.cell == cell).min_by(|a, b| away(a).total_cmp(&away(b))) else { return };
            let base = l.body_cells().iter().map(|c| c.off).min().unwrap_or(0);
            // The first letter whose middle is right of the press, else the end of the line
            l.body_cells().iter().find(|c| c.x_mm + c.w_mm / 2.0 >= x_mm)
                .map_or_else(|| l.byte_end(), |c| l.byte0 + (c.off - base))
        };
        self.hf_ed.move_to(at.min(self.hf_ed.text().len()), extend);
    }
}

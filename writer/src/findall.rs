//! **Find and Replace in every text of the document**: the body and its table cells, the text
//! boxes and shapes, the headers and footers, and the footnotes and endnotes, in that order, as
//! Euro-Office 9.3.8 was seen to go through them. A match is shown
//! where it is: the header or footer is opened for editing, the caret goes into the shape.

use crate::search::find_all;
use crate::*;

/// One text of the document that is searched
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    Body,
    Cell(usize, usize, usize),
    /// A text box of a file: whether it stands on a paragraph or in the line, and its number
    /// among those drawings
    Box(paper::BoxKind, usize),
    /// A shape of the page
    Shape(usize),
    /// A footnote or an endnote, by its place among `Document::footnotes`
    Note(usize),
    HeadFoot { key: Option<usize>, part: typeset::HfPart, footer: bool, cell: HfCell },
}

/// Where a match or the caret stands in the order of the search: the region (body, headers,
/// footers, footnotes, endnotes), the block, the text within the block and the byte
type Order = (u8, usize, usize, usize);

#[derive(Debug, Clone)]
pub(crate) struct Hit {
    pub place: Place,
    pub start: usize,
    pub end: usize,
    order: Order,
}

impl Writer {
    /// The text of a place as it stands now (what is being typed in it included)
    pub(crate) fn place_text(&self, place: &Place) -> String {
        match *place {
            Place::Body => self.ten_no_text(None),
            Place::Cell(t, r, c) => self.ten_no_text(Some((t, r, c))),
            Place::Box(kind, i) => {
                if self.typing_in_box(kind, i) {
                    return self.shape_ed.text().to_string();
                }
                self.box_xml(kind, i).and_then(|a| typeset::text_box_lines(&a)).map_or_else(String::new, |l| l.join("\n"))
            }
            Place::Shape(i) => {
                if self.shape_text == Some(i) && !self.box_text {
                    return self.shape_ed.text().to_string();
                }
                self.doc.shapes.get(i).and_then(|s| s.look.text.clone()).unwrap_or_default()
            }
            Place::Note(i) => self.doc.footnotes.get(i).map_or_else(String::new, |n| typeset::paras_text(&n.paragraphs)),
            Place::HeadFoot { key, part, footer, cell } => {
                if self.hf_open() == Some(footer) && self.hf_slot == (key, part) && self.hf_cell == cell {
                    return self.hf_ed.text().to_string();
                }
                self.hf_part(key, part, footer).map_or_else(String::new, |h| typeset::paras_text(h.paras_at(cell)))
            }
        }
    }

    pub(crate) fn hf_part(&self, key: Option<usize>, part: typeset::HfPart, footer: bool) -> Option<&typeset::HeadFoot> {
        use typeset::HfPart::{Default, Even, First};
        let d = &self.doc;
        let (h, f, fh, ff, eh, ef) = match key.and_then(|k| d.sect_hf.get(&k)) {
            Some(s) => (&s.header, &s.footer, &s.first_header, &s.first_footer, &s.even_header, &s.even_footer),
            None => (&d.header, &d.footer, &d.first_header, &d.first_footer, &d.even_header, &d.even_footer),
        };
        match (part, footer) {
            (Default, false) => Some(h),
            (Default, true) => Some(f),
            (First, false) => fh.as_ref(),
            (First, true) => ff.as_ref(),
            (Even, false) => eh.as_ref(),
            (Even, true) => ef.as_ref(),
        }
    }

    /// The order of byte `at` of a place
    fn order_of(&self, place: &Place, at: usize) -> Order {
        match *place {
            Place::Body => {
                let text = self.ten_no_text(None);
                let para = text[..at.min(text.len())].matches('\n').count();
                let block = self
                    .doc
                    .blocks
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
                    .nth(para)
                    .map_or(0, |(i, _)| i);
                (0, block, 0, at)
            }
            Place::Cell(t, r, c) => {
                let block = self
                    .doc
                    .blocks
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| matches!(b, typeset::Block::Table(_)))
                    .nth(t)
                    .map_or(0, |(i, _)| i);
                (0, block, r * 1000 + c + 1, at)
            }
            Place::Box(paper::BoxKind::Inline, i) => (0, self.doc.inline_block(i).unwrap_or(0), 1_000_000 + i, at),
            Place::Box(_, i) => (0, self.doc.drawing_block(i).unwrap_or(0), 2_000_000 + i, at),
            Place::Shape(i) => (0, usize::MAX, i, at),
            Place::Note(i) => (if self.doc.footnotes.get(i).is_some_and(|n| n.endnote) { 4 } else { 3 }, i, 0, at),
            Place::HeadFoot { footer, .. } => {
                let slot = self.hf_slots().iter().position(|p| p == place).unwrap_or(0);
                (if footer { 2 } else { 1 }, slot, 0, at)
            }
        }
    }

    /// The headers and footers that some page shows, headers first
    fn hf_slots(&self) -> Vec<Place> {
        let mut out: Vec<Place> = Vec::new();
        for footer in [false, true] {
            for k in &self.hf_kinds {
                let p = |cell| Place::HeadFoot { key: k.key, part: k.part, footer, cell };
                let Some(h) = self.hf_part(k.key, k.part, footer).filter(|h| !h.paragraphs.is_empty()) else { continue };
                if out.contains(&p(None)) {
                    continue;
                }
                out.push(p(None));
                for (t, table) in h.blocks.iter().filter_map(|b| match b { typeset::Block::Table(t) => Some(t), _ => None }).enumerate() {
                    for (r, row) in table.rows.iter().enumerate() {
                        out.extend((0..row.len()).map(|c| p(Some((t, r, c)))));
                    }
                }
            }
        }
        out
    }

    /// Every text that is searched
    fn places(&self) -> Vec<Place> {
        let mut out = vec![Place::Body];
        for (t, tb) in self.doc.tables().enumerate() {
            for (r, row) in tb.rows.iter().enumerate() {
                out.extend((0..row.len()).map(|c| Place::Cell(t, r, c)));
            }
        }
        out.extend((0..self.doc.drawing_anchors().len()).map(|i| Place::Box(paper::BoxKind::Anchor, i)));
        out.extend((0..self.doc.inline_drawings().len()).map(|i| Place::Box(paper::BoxKind::Inline, i)));
        out.extend((0..self.doc.shapes.len()).map(Place::Shape));
        out.extend((0..self.doc.footnotes.len()).map(Place::Note));
        out.extend(self.hf_slots());
        out
    }

    /// Every match of the search term, in the order of the search
    pub(crate) fn find_hits(&self) -> Vec<Hit> {
        let term = self.find_ed.text().to_string();
        if term.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for place in self.places() {
            let text = self.place_text(&place);
            for (start, end) in find_all(&text, &term, self.find_case, self.find_whole) {
                let order = self.order_of(&place, start);
                out.push(Hit { place: place.clone(), start, end, order });
            }
        }
        out.sort_by_key(|h| h.order);
        out
    }

    /// The text that has the caret, and the selection in it
    fn find_here(&self) -> (Place, std::ops::Range<usize>) {
        if let Some(n) = &self.find_note {
            return (n.0.clone(), n.1..n.2);
        }
        if let Some(i) = self.note_here() {
            return (Place::Note(i), self.hf_ed.selection());
        }
        if let Some(footer) = self.hf_edit {
            let (key, part) = self.hf_slot;
            return (Place::HeadFoot { key, part, footer, cell: self.hf_cell }, self.hf_ed.selection());
        }
        if let Some(i) = self.shape_text {
            return (if self.box_text { Place::Box(self.box_kind, i) } else { Place::Shape(i) }, self.shape_ed.selection());
        }
        let place = match self.target {
            Target::Body => Place::Body,
            Target::Cell { table, row, col } => Place::Cell(table, row, col),
        };
        (place, self.ed.selection())
    }

    /// The number (from 0) of the match that is selected
    pub(crate) fn find_current(&self, hits: &[Hit]) -> Option<usize> {
        let (place, sel) = self.find_here();
        hits.iter().position(|h| h.place == place && h.start == sel.start && h.end == sel.end)
    }

    /// The first match at or after (`forward`) the byte, else the last one before it, going
    /// round the document
    pub(crate) fn find_step(&self, hits: &[Hit], forward: bool, from_selection_start: bool) -> Option<usize> {
        if hits.is_empty() {
            return None;
        }
        let (place, sel) = self.find_here();
        if forward {
            let at = self.order_of(&place, if from_selection_start { sel.start } else { sel.end });
            Some(hits.iter().position(|h| h.order >= at).unwrap_or(0))
        } else {
            let at = self.order_of(&place, sel.start);
            Some(hits.iter().rposition(|h| h.order < at).unwrap_or(hits.len() - 1))
        }
    }

    /// Selects a match and brings it into view; the keyboard stays where it is
    pub(crate) fn find_show(&mut self, hit: &Hit) {
        let (s, e) = (hit.start, hit.end);
        self.hirosa = None;
        self.find_note = None;
        let hf = matches!(hit.place, Place::HeadFoot { .. });
        if !hf && self.hf_edit.is_some() {
            self.hf_edit = None;
            self.refresh_hf_boxes();
        }
        let typing_here = match hit.place {
            Place::Box(kind, i) => self.typing_in_box(kind, i),
            Place::Shape(i) => !self.box_text && self.shape_text == Some(i),
            _ => false,
        };
        if !typing_here && self.shape_text.take().is_some() {
            self.shape_sel = None;
            self.shape_pick.clear();
            self.draw_sel = None;
        }
        match hit.place {
            Place::Body | Place::Cell(..) => {
                self.switch_target(match hit.place {
                    Place::Cell(table, row, col) => Target::Cell { table, row, col },
                    _ => Target::Body,
                });
                self.ed.move_to(s, false);
                self.ed.move_to(e, true);
                self.follow_caret();
            }
            Place::Shape(i) => {
                self.switch_target(Target::Body);
                if !self.shape_text_begin(i) {
                    return;
                }
                self.shape_sel = Some(i);
                self.shape_pick = vec![i];
                self.shape_ed.move_to(s, false);
                self.shape_ed.move_to(e, true);
                if let Some(sp) = self.doc.shapes.get(i) {
                    let top = self.page_tops.get(sp.page).copied().unwrap_or(0.0);
                    self.scroll_to_show(top + sp.y_mm);
                }
            }
            Place::Box(kind, i) => {
                self.switch_target(Target::Body);
                if !self.box_text_begin(kind, i) {
                    return;
                }
                self.draw_sel = Some((kind, i));
                self.shape_ed.move_to(s, false);
                self.shape_ed.move_to(e, true);
                if let Some(b) = self.box_of((kind, i)).cloned() {
                    let y = self.drawing_rect(&b)[1];
                    self.scroll_to_show(y);
                }
            }
            Place::Note(i) => {
                // A note is not edited on the page: its page is shown and the match is marked
                self.find_note = Some((hit.place.clone(), s, e));
                if let Some(k) = self.note_page(i) {
                    let top = self.page_tops.get(k).copied().unwrap_or(0.0);
                    let h = self.page_papers.get(k).map_or(self.pg.h_mm, |q| q.height_mm);
                    self.scroll_to_show(top + h * 0.8);
                }
            }
            Place::HeadFoot { key, part, footer, cell } => {
                let kinds = &self.hf_kinds;
                let shows = |k: &paper::HfKind| (k.key, k.part) == (key, part);
                let here = self.hf_page;
                let page = if self.hf_edit.is_some() && kinds.get(here).is_some_and(shows) {
                    here
                } else {
                    let Some(k) = kinds.iter().position(shows) else { return };
                    k
                };
                if self.hf_open() != Some(footer) || self.hf_slot != (key, part) || self.hf_cell != cell {
                    self.switch_target(Target::Body);
                    self.hf_edit = Some(footer);
                    self.note_slot = None;
                    self.hf_load((key, part), cell);
                }
                self.hf_page = page;
                self.hf_ed.move_to(s, false);
                self.hf_ed.move_to(e, true);
                self.show_hf(page, footer);
                self.refresh_hf_boxes();
                self.hf_status(footer);
            }
        }
    }

    /// Scrolls so that the height `y` of the roll is in the view
    pub(crate) fn scroll_to_show(&mut self, y: f32) {
        let view = (self.view_h_px / (PX_PER_MM * self.zoom)).max(20.0);
        if y < self.scroll_mm + 5.0 || y > self.scroll_mm + view - 10.0 {
            self.scroll_mm = (y - view * 0.4).max(0.0);
            self.fix_view();
        }
    }

    /// The place among the laid notes (`Sheet::notes`) of the footnote at `i`
    pub(crate) fn note_block(&self, i: usize) -> Option<usize> {
        let n = self.doc.footnotes.get(i).filter(|n| !n.endnote)?;
        self.doc
            .paragraphs()
            .flat_map(|p| p.runs.iter())
            .filter_map(|r| r.fmt.footnote.as_ref())
            .filter(|f| !f.endnote)
            .position(|f| f.id == n.id)
    }

    /// The page a note is printed on
    fn note_page(&self, i: usize) -> Option<usize> {
        if self.doc.footnotes.get(i)?.endnote {
            return self.page_tops.len().checked_sub(1);
        }
        let at = self.page.notes.get(self.note_block(i)?)?.at_y;
        Some(self.page_starts.iter().rposition(|s| at >= *s - 0.01).unwrap_or(0))
    }

    /// Puts `repl` in place of one match. False when the text cannot be changed
    fn replace_hit(&mut self, hit: &Hit, repl: &str) -> bool {
        let (s, e) = (hit.start, hit.end);
        match hit.place {
            Place::Body | Place::Cell(..) => {
                if let Place::Cell(t, ..) = hit.place {
                    if crate::exttable::is_external(&self.doc, t) {
                        return false;
                    }
                }
                self.switch_target(match hit.place {
                    Place::Cell(table, row, col) => Target::Cell { table, row, col },
                    _ => Target::Body,
                });
                self.ed.move_to(s, false);
                self.ed.move_to(e, true);
                self.ed.insert(repl);
                // Written to the document after each replacement, so that the formats between
                // two matches are not evened out
                self.flush_target();
            }
            Place::Box(kind, i) => {
                let mut text = self.place_text(&hit.place);
                text.replace_range(s..e, repl);
                if !self.box_edit(kind, i, &typeset::DrawingEdit { text: Some(text.clone()), ..Default::default() }) {
                    return false;
                }
                if self.typing_in_box(kind, i) {
                    self.shape_ed = Editor::new(&text);
                    self.shape_ed.move_to(s + repl.len(), false);
                }
            }
            Place::Shape(i) => {
                let mut text = self.place_text(&hit.place);
                text.replace_range(s..e, repl);
                let typing = (self.shape_text, self.box_text);
                let keep = std::mem::replace(&mut self.shape_ed, Editor::new(&text));
                (self.shape_text, self.box_text) = (Some(i), false);
                self.shape_text_edited(i);
                (self.shape_text, self.box_text) = typing;
                if typing == (Some(i), false) {
                    self.shape_ed.move_to(s + repl.len(), false);
                } else {
                    self.shape_ed = keep;
                }
            }
            Place::Note(i) => {
                let Some(n) = self.doc.footnotes.get_mut(i) else { return false };
                let mut text = typeset::paras_text(&n.paragraphs);
                text.replace_range(s..e, repl);
                typeset::set_paras_text(&mut n.paragraphs, &text);
                n.edited = true;
                self.find_note = None;
                if self.note_here() == Some(i) {
                    self.hf_ed = Editor::new(&text);
                    self.hf_ed.move_to(s + repl.len(), false);
                }
            }
            Place::HeadFoot { key, part, footer, cell } => {
                let mut text = self.place_text(&hit.place);
                text.replace_range(s..e, repl);
                let was = (self.hf_slot, self.hf_cell);
                (self.hf_slot, self.hf_cell) = ((key, part), cell);
                self.hf_edit_paras(footer, None, |paras| typeset::set_paras_text(paras, &text));
                (self.hf_slot, self.hf_cell) = was;
                if self.hf_open() == Some(footer) && self.hf_slot == (key, part) && self.hf_cell == cell {
                    self.hf_ed = Editor::new(&text);
                    self.hf_ed.move_to(s + repl.len(), false);
                }
            }
        }
        true
    }

    /// Records the changes (Track Changes), lays the pages again and keeps the copies of the
    /// headers the pages are made from
    fn replaced(&mut self) {
        self.dirty = true;
        self.record_now();
        self.relayout_keep();
    }

    /// Replaces the match that is selected, in one step of Undo, and goes to the next one; with
    /// no match selected it only goes to the next one
    pub(crate) fn replace_selected(&mut self) {
        let hits = self.find_hits();
        if let Some(i) = self.find_current(&hits) {
            let repl = self.repl_ed.text().to_string();
            self.checkpoint_always();
            if self.replace_hit(&hits[i], &repl) {
                self.replaced();
            } else {
                self.status = ui::tf!("replacements_made", 0).into();
                let after = hits.get(i + 1).or_else(|| hits.first()).cloned();
                if let Some(h) = after {
                    self.find_show(&h);
                }
                return;
            }
        }
        self.find_next();
    }

    /// Replaces every match in one step of Undo, and says how many were replaced
    pub(crate) fn replace_every(&mut self) {
        let term = self.find_ed.text().to_string();
        let repl = self.repl_ed.text().to_string();
        if term.is_empty() {
            return;
        }
        let hits = self.find_hits();
        let mut n = 0usize;
        if !hits.is_empty() {
            self.flush_target();
            self.checkpoint_always();
            let home = self.target;
            let caret = self.ed.cursor();
            // From the last match to the first, so that the places of the ones before stay
            for hit in hits.iter().rev() {
                n += usize::from(self.replace_hit(hit, &repl));
            }
            self.switch_target(home);
            let len = self.ed.text().len();
            self.ed.move_to(caret.min(len), false);
            self.replaced();
        }
        self.find_replaced = Some((term, n));
        self.status = ui::tf!("replacements_made", n).into();
    }
}

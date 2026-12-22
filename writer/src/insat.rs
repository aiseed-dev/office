//! Things put in at the caret: a table, a text box, a page break, a blank page, a section
//! break. The paragraph is split where the caret stands, as in Euro-Office, and the new
//! block goes between the two halves. A paragraph always follows a table.

use crate::*;

impl Writer {
    /// The place of the paragraph with the number `pi` (counting paragraphs only) in
    /// `doc.blocks`
    pub(crate) fn para_block_index(&self, pi: usize) -> Option<usize> {
        let mut seen = 0usize;
        for (i, b) in self.doc.blocks.iter().enumerate() {
            if let typeset::Block::Para(_) = b {
                if seen == pi {
                    return Some(i);
                }
                seen += 1;
            }
        }
        None
    }

    /// The selection is dropped and the caret goes to its start (a block that is put in does
    /// not replace the selected text)
    /// Whether the document is an .adoc, which cannot hold a page number field, a column break or
    /// a picture put in at the caret (they would be lost at saving): the status says so
    pub(crate) fn is_adoc(&self) -> bool {
        self.path.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()).is_some_and(crate::doc::is_native_ext)
    }

    /// Whether a picture of this document must stand in a paragraph of its own: an .adoc and
    /// an .md write a picture as a block, and lose it when the paragraph has text
    pub(crate) fn block_pictures(&self) -> bool {
        self.is_adoc() || self.path.as_ref().and_then(|p| p.extension()).and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
    }

    pub(crate) fn adoc_cannot_hold(&mut self) -> bool {
        let adoc = self.is_adoc();
        if adoc {
            self.status = ui::t!("code_view_not_here").into();
        }
        adoc
    }

    /// Makes an empty plain paragraph at the caret (the paragraph is split there) and puts the
    /// caret in it. A picture of an .adoc stands in such a paragraph, as a block of its own
    pub(crate) fn make_empty_para_at_caret(&mut self) {
        if self.target != Target::Body {
            return;
        }
        self.caret_to_selection_start();
        let (pi, b0) = self.cursor_para();
        let len = self.doc.paragraphs().nth(pi).map_or(0, |p| p.runs.iter().map(|r| r.text.len()).sum::<usize>());
        let c = self.ed.cursor();
        let target = if len == 0 {
            pi
        } else if c == b0 {
            self.ed.insert("\n");
            self.on_edited();
            self.ed.move_to(b0, false);
            pi
        } else if c == b0 + len {
            self.ed.insert("\n");
            self.on_edited();
            pi + 1
        } else {
            self.ed.insert("\n\n");
            self.on_edited();
            self.ed.move_to(c + 1, false);
            pi + 1
        };
        if let Some(p) = self.doc.paragraphs_mut().nth(target) {
            let runs = std::mem::take(&mut p.runs);
            *p = typeset::Paragraph { runs, ..Default::default() };
        }
        self.dirty = true;
    }

    fn caret_to_selection_start(&mut self) {
        let s = self.ed.selection();
        self.ed.move_to(s.start, false);
    }

    /// Splits the body paragraph at the caret: the caret is then at the start of the second
    /// paragraph, whose number is returned. Not in the body: None
    pub(crate) fn split_para_at_caret(&mut self) -> Option<usize> {
        if self.target != Target::Body {
            return None;
        }
        self.caret_to_selection_start();
        let (pi, _) = self.cursor_para();
        self.ed.insert("\n");
        self.on_edited();
        Some(pi + 1)
    }

    /// Puts `block` in at the caret. In the body the paragraph is split where the caret is (at
    /// its start nothing is split, the block goes before it); in a cell the block goes after
    /// the table. Returns the number of the table when it is one. A paragraph follows it.
    pub(crate) fn insert_block_at_caret(&mut self, block: typeset::Block) -> Option<usize> {
        let slot = match self.target {
            Target::Body => {
                self.caret_to_selection_start();
                let (pi, b0) = self.cursor_para();
                let next = if self.ed.cursor() == b0 { pi } else { self.split_para_at_caret()? };
                self.para_block_index(next).unwrap_or(self.doc.blocks.len())
            }
            Target::Cell { table, .. } => {
                self.flush_target();
                let at = self
                    .doc
                    .blocks
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| matches!(b, typeset::Block::Table(_)))
                    .nth(table)
                    .map_or(self.doc.blocks.len(), |(i, _)| i + 1);
                if !matches!(self.doc.blocks.get(at), Some(typeset::Block::Para(_))) {
                    self.doc.blocks.insert(at, typeset::Block::Para(Default::default()));
                }
                at
            }
        };
        let is_table = matches!(block, typeset::Block::Table(_));
        let slot = slot.min(self.doc.blocks.len());
        self.doc.blocks.insert(slot, block);
        if !matches!(self.doc.blocks.get(slot + 1), Some(typeset::Block::Para(_))) {
            self.doc.blocks.insert(slot + 1, typeset::Block::Para(Default::default()));
        }
        let table = is_table.then(|| self.doc.blocks[..slot].iter().filter(|b| matches!(b, typeset::Block::Table(_))).count());
        self.dirty = true;
        table
    }

    /// A table of `rows` x `cols` at the caret, as wide as the text, and the caret in its first cell
    pub(crate) fn insert_table_at_caret(&mut self, rows: usize, cols: usize) {
        let cols = cols.max(1);
        let empty = || typeset::Cellbox {
            paragraphs: vec![typeset::Paragraph {
                runs: vec![typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let (pi, _) = self.cursor_para();
        let width = if self.target == Target::Body { self.section_page_of(pi).measure_mm() } else { self.pg.measure_mm() };
        let t = typeset::Table {
            col_mm: vec![width / cols as f32; cols],
            rows: (0..rows.max(1)).map(|_| (0..cols).map(|_| empty()).collect()).collect(),
            ..Default::default()
        };
        self.flush_target();
        if let Some(ti) = self.insert_block_at_caret(typeset::Block::Table(t)) {
            self.retarget_fresh(Target::Cell { table: ti, row: 0, col: 0 });
        }
        self.relayout_keep();
    }

    /// A page break at the caret: the paragraph is split and its second half starts a new page
    /// (`pageBreakBefore`)
    pub(crate) fn page_break_at_caret(&mut self) {
        self.break_at_caret(false);
    }

    /// A column break at the caret: the second half of the paragraph starts in the next column
    /// (a new page in a one-column section, as in Word)
    pub(crate) fn column_break_at_caret(&mut self) {
        self.break_at_caret(true);
    }

    fn break_at_caret(&mut self, column: bool) {
        // At the start of a paragraph that has one before it, that paragraph starts the page
        if self.target == Target::Body {
            self.caret_to_selection_start();
            let (pi, b0) = self.cursor_para();
            if pi > 0 && self.ed.cursor() == b0 {
                if let Some(p) = self.doc.paragraphs_mut().nth(pi) {
                    if column { p.column_break_before = true } else { p.page_break_before = true }
                }
                self.dirty = true;
                self.relayout_keep();
                return;
            }
        }
        let Some(pi) = self.split_para_at_caret() else {
            // In a cell there is no break; the paragraph of the table that follows starts the page
            self.insert_block_at_caret(typeset::Block::Para(typeset::Paragraph { page_break_before: !column, column_break_before: column, ..Default::default() }));
            self.relayout_keep();
            return;
        };
        if let Some(p) = self.doc.paragraphs_mut().nth(pi) {
            if column { p.column_break_before = true } else { p.page_break_before = true }
        }
        self.dirty = true;
        self.relayout_keep();
    }

    /// A blank page at the caret, with the caret on it (Euro-Office's `AddBlankPage`)
    pub(crate) fn blank_page_at_caret(&mut self) {
        if self.target != Target::Body {
            // In a cell: the blank page is a paragraph after the table, with the caret in it
            let Target::Cell { table, .. } = self.target else { return };
            self.flush_target();
            let after = self.doc.blocks.iter().enumerate().filter(|(_, b)| matches!(b, typeset::Block::Table(_))).nth(table).map(|(i, _)| i + 1);
            self.insert_block_at_caret(typeset::Block::Para(typeset::Paragraph { page_break_before: true, ..Default::default() }));
            let pi = after.map_or(0, |i| self.doc.blocks[..i].iter().filter(|b| matches!(b, typeset::Block::Para(_))).count());
            let at: usize = self.doc.paragraphs().take(pi).map(|p| p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1).sum();
            self.retarget_fresh(Target::Body);
            self.ed.move_to(at.min(self.ed.text().len()), false);
            self.relayout_keep();
            return;
        }
        self.caret_to_selection_start();
        let (pi, b0) = self.cursor_para();
        let at_start = self.ed.cursor() == b0;
        let at_end = self.doc.paragraphs().nth(pi).is_some_and(|p| b0 + p.runs.iter().map(|r| r.text.len()).sum::<usize>() == self.ed.cursor());
        if at_start {
            // An empty paragraph in front stays on this page, the text goes to the next
            self.ed.insert("\n");
            self.on_edited();
            if let Some(p) = self.doc.paragraphs_mut().nth(pi + 1) {
                p.page_break_before = true;
            }
            self.ed.move_to(b0, false);
        } else if at_end {
            // The blank page is the new paragraph after the text
            self.ed.insert("\n");
            self.on_edited();
            if let Some(p) = self.doc.paragraphs_mut().nth(pi + 1) {
                p.page_break_before = true;
            }
        } else {
            // text | blank page | the rest on the next page
            self.ed.insert("\n\n");
            self.on_edited();
            let blank = self.ed.cursor() - 1;
            if let Some(p) = self.doc.paragraphs_mut().nth(pi + 1) {
                p.page_break_before = true;
            }
            if let Some(p) = self.doc.paragraphs_mut().nth(pi + 2) {
                p.page_break_before = true;
            }
            self.ed.move_to(blank, false);
        }
        self.dirty = true;
        self.relayout_keep();
    }
}

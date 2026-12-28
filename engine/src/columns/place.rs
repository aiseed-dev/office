//! Moves everything on the sheet from the strip to its column and page.
use super::fold::{Folded, Sections, Strip};
use super::*;

/// Where the heights of the strip stand on the pages. The pages stand one below the other
pub(super) struct Places<'a> {
    sects: &'a Sections,
    folded: &'a Folded,
    /// The height where each page begins
    base: Vec<f32>,
}

impl<'a> Places<'a> {
    pub(super) fn new(sects: &'a Sections, folded: &'a Folded) -> Places<'a> {
        let mut at = 0.0f32;
        let base = folded.pages.iter().map(|p| {
            let base = at;
            at += p.height;
            base
        });
        let base = base.collect();
        Places { sects, folded, base }
    }

    fn strips(&self) -> &'a [Strip] {
        &self.folded.strips
    }

    /// The height `y` of the strip once it stands in column `k`
    fn y(&self, y: f32, k: usize) -> f32 {
        let st = &self.strips()[k];
        self.base[st.page] + st.top + (y - st.y0)
    }

    /// How far to the right column `k` stands
    fn dx(&self, k: usize) -> f32 {
        let st = &self.strips()[k];
        self.sects.page(st.sec).column_x(st.col)
    }

    /// The column of a height that is measured as the y of a line is
    fn column_of_line(&self, y: f32) -> usize {
        self.strips().partition_point(|st| st.y0 <= y + 0.5).max(1) - 1
    }

    /// The column of an edge of a box
    fn column_of_edge(&self, y: f32) -> usize {
        self.strips().partition_point(|st| st.y0 - BASE_UP_MM <= y + 0.05).max(1) - 1
    }

    /// Where column `k` begins in the strip, as an edge of a box
    fn edge(&self, k: usize) -> f32 {
        self.strips().get(k).map_or(f32::MAX, |st| st.y0 - BASE_UP_MM)
    }

    /// The stretch of a box from `a` down to `b`, cut where the columns end: the column and the
    /// two heights of each piece
    fn pieces(&self, a: f32, b: f32) -> Vec<(usize, f32, f32)> {
        let mut k = self.column_of_edge(a);
        let mut out = vec![(k, a, b.min(self.edge(k + 1).max(a)))];
        while b > self.edge(k + 1) + 0.3 {
            k += 1;
            out.push((k, self.edge(k), b.min(self.edge(k + 1))));
        }
        out
    }

    /// Moves everything that stands on the sheet. `marks` are the lines of the note marks
    pub(super) fn move_all(&self, sheet: &mut Sheet, atoms: &[Atom], rows: &Rows, marks: &[Option<usize>]) {
        let mut line_column: Vec<usize> = vec![0; sheet.lines.len()];
        for (a, &k) in atoms.iter().zip(&self.folded.atom_strip) {
            for &i in &a.lines {
                line_column[i] = k;
            }
        }
        self.move_lines(sheet, &line_column, marks);
        self.move_rules(sheet, atoms, rows);
        self.move_boxes(sheet);
        self.move_sections(sheet);
        sheet.breaks = self.folded.pages.iter().zip(&self.base).skip(1).map(|(p, base)| base + p.top).collect();
        let cut = self.folded.pages.iter().zip(&self.base).filter(|(p, _)| p.cut > 0.0);
        sheet.folded_pages = cut.map(|(p, base)| (*base, base + p.cut)).collect();
        for s in 0..self.sects.len() {
            self.lines_between_columns(sheet, &line_column, s);
        }
    }

    fn move_lines(&self, sheet: &mut Sheet, line_column: &[usize], marks: &[Option<usize>]) {
        for (line, &k) in sheet.lines.iter_mut().zip(line_column) {
            line.y_mm = self.y(line.y_mm, k);
            line.x0_mm += self.dx(k);
            for c in &mut line.cells {
                c.x_mm += self.dx(k);
            }
        }
        for (note, at) in sheet.notes.iter_mut().zip(marks) {
            let Some(at) = *at else { continue };
            let k = line_column[at];
            note.at_y = sheet.lines[at].y_mm;
            let st = &self.strips()[k];
            if self.sects.page(st.sec).cols() > 1 {
                note.col = Some(st.col);
                note.x_mm = self.dx(k);
            }
        }
    }

    fn move_rules(&self, sheet: &mut Sheet, atoms: &[Atom], rows: &Rows) {
        // The column begins with a row that is not the first one of its table
        let within_table = |k: usize| {
            let row = atoms.get(self.strips()[k].first).and_then(|a| a.row);
            row.is_some_and(|key| key.1 > 0 && (rows[&key].0 - self.edge(k)).abs() < 0.05)
        };
        let mut out = Vec::with_capacity(sheet.rules.len());
        for r in std::mem::take(&mut sheet.rules) {
            let [x1, y1, x2, y2] = r.at;
            let mut put = |k: usize, y1: f32, y2: f32| {
                out.push(Rule { at: [x1 + self.dx(k), self.y(y1, k), x2 + self.dx(k), self.y(y2, k)], ..r });
            };
            if (y1 - y2).abs() < 0.01 {
                let k = self.column_of_edge(y1);
                put(k, y1, y2);
                // The rule between two rows closes the table in the column before, too
                if k > 0 && (self.edge(k) - y1).abs() < 1.0 && within_table(k) {
                    put(k - 1, y1, y2);
                }
            } else if (x1 - x2).abs() < 0.01 {
                for (k, a, b) in self.pieces(y1.min(y2), y1.max(y2)) {
                    put(k, a, b);
                }
            } else {
                put(self.column_of_edge(y1.min(y2)), y1, y2);
            }
        }
        sheet.rules = out;
    }

    /// The fills, the pictures and shapes in the text, the anchors and the boxes of the cells
    fn move_boxes(&self, sheet: &mut Sheet) {
        let mut fills = Vec::with_capacity(sheet.fills.len());
        for ([x, y, w, h], c) in std::mem::take(&mut sheet.fills) {
            for (k, a, b) in self.pieces(y, y + h) {
                fills.push(([x + self.dx(k), self.y(a, k), w, b - a], c.clone()));
            }
        }
        sheet.fills = fills;
        for rect in sheet.images.iter_mut().map(|i| &mut i.1).chain(sheet.inline_shapes.iter_mut().map(|i| &mut i.1)) {
            let k = self.column_of_edge(rect[1]);
            rect[1] = self.y(rect[1], k);
            rect[0] += self.dx(k);
        }
        for (_, x, y) in &mut sheet.anchors_at {
            let k = self.column_of_line(*y);
            *y = self.y(*y, k);
            *x += self.dx(k);
        }
        for b in &mut sheet.cell_boxes {
            let k = self.column_of_edge(b.top_mm);
            b.top_mm = self.y(b.top_mm, k);
            b.x_mm += self.dx(k);
        }
    }

    /// The sections start where their first column does (a section with no text: where the next
    /// one does)
    fn move_sections(&self, sheet: &mut Sheet) {
        if sheet.num_sects.len() < 2 {
            return;
        }
        let mut at = vec![f32::MAX; self.sects.len()];
        for s in (0..at.len()).rev() {
            at[s] = match self.strips().iter().find(|st| st.sec == s) {
                Some(st) => self.base[st.page] + st.top - BASE_UP_MM,
                None => at.get(s + 1).copied().unwrap_or(f32::MAX),
            };
        }
        at[0] = 0.0;
        for (y, _) in &mut sheet.sect_pages {
            if let Some(s) = self.sects.starts.iter().position(|x| (x - *y).abs() < 0.01) {
                *y = at[s];
            }
        }
        for (sect, at) in sheet.num_sects.iter_mut().zip(at) {
            sect.at = at;
        }
    }

    /// The line between the columns of section `s` (`w:sep`): in the middle of the space between
    /// two columns, as high as the text of the columns of each page
    fn lines_between_columns(&self, sheet: &mut Sheet, line_column: &[usize], s: usize) {
        let page = self.sects.page(s);
        if !page.col_spec.sep || page.cols() < 2 {
            return;
        }
        let of_section = || self.strips().iter().filter(|st| st.sec == s);
        let mut pages: Vec<usize> = of_section().map(|st| st.page).collect();
        pages.dedup();
        for &p in &pages {
            // (the lines hold the y of their baseline; the line between the columns runs from the
            // top of the first line to the foot of the last one, `BASE_UP_MM` above and 2 mm
            // below it)
            let top = of_section().find(|st| st.page == p).map_or(0.0, |st| self.base[p] + st.top - BASE_UP_MM);
            let foot = top + self.sects.height(s) + BASE_UP_MM;
            let mut lines: Vec<Rule> = Vec::new();
            for j in 0..page.cols() - 1 {
                // The line stands where a column to the right has text
                let to_the_right = |k: &usize| {
                    let st = &self.strips()[*k];
                    st.sec == s && st.page == p && st.col > j
                };
                let right = sheet.lines.iter().zip(line_column).filter(|(_, k)| to_the_right(k));
                let Some(bottom) = right.map(|(l, _)| l.y_mm).reduce(f32::max) else { continue };
                let bottom = match self.folded.region_end[s] {
                    _ if Some(&p) != pages.last() => foot,
                    Some((last, end)) if last == p => self.base[p] + end - BASE_UP_MM,
                    _ => bottom + 2.0,
                };
                let x = page.column_x(j) + page.column_measure_at(j) + page.column_gap_after(j) / 2.0;
                lines.push(Rule { at: [x, top, x, bottom.min(foot)], pt: 0.5, rgb: None, dash: 0 });
            }
            sheet.rules.extend(lines);
        }
    }
}

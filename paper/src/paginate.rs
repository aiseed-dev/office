//! Divides the continuous sheet of a document into pages.
//!
//! [`paginate_full`] walks over the lines from top to bottom ([`Pager`]). Each line stays on the
//! page that is being filled, or it begins a new one: at a page break of the document, or when it
//! does not fit any more. The lines that may not stay behind (widows, `w:keepNext`, a table row
//! that moves whole) go to the new page with it.
use crate::{Pagination, Paper, LINE_GUESS_MM, NOTE_GAP_MM};
use std::collections::{BTreeSet, HashMap};
use typeset::{Line, Sheet, BASE_UP_MM};

/// The tables inside a cell are numbered from here; the tables of the body stand below it
const INNER_TABLES: usize = usize::MAX / 2;

/// The paper of one page: its own first-page or even-page margins when the section gives
/// that page its own header and footer (`first` is the first page of a section, `number` the
/// number the page carries; the first page counts in the odd and even sequence all the same)
fn paper_of_page(p: Paper, first: bool, number: i32) -> Paper {
    if first && (p.first_top_mm.is_some() || p.first_bottom_mm.is_some()) {
        Paper { top_mm: p.first_top_mm.unwrap_or(p.top_mm), bottom_mm: p.first_bottom_mm.unwrap_or(p.bottom_mm), ..p }
    } else if number.rem_euclid(2) == 0 && (p.even_top_mm.is_some() || p.even_bottom_mm.is_some()) {
        Paper { top_mm: p.even_top_mm.unwrap_or(p.top_mm), bottom_mm: p.even_bottom_mm.unwrap_or(p.bottom_mm), ..p }
    } else {
        p
    }
}

/// Breaks the pages as [`crate::paginate`] does, and also gives the paper and the cut of each page.
///
/// A document whose sections differ has pages of different sizes (a landscape section after a
/// portrait one). With one section (`sheet.sect_pages` is empty) every page is `paper`.
pub fn paginate_full(sheet: &Sheet, paper: Paper) -> Pagination {
    let mut pager = Pager::new(sheet, paper);
    for i in 0..pager.order.len() {
        pager.place(i);
    }
    let roll = pager.starts.clone();
    let Pager { pages, offsets, papers, starts, notes, header_h, .. } = pager;
    Pagination { pages, offsets, papers, starts, roll, notes, header_h }
}

/// The rows of the tables: where each one begins and ends.
///
/// **The rows are broken at the foot of the page** (as Word does). The lines stand in the sheet
/// cell by cell, so they are given to the pages in the order of `y`: in the order of the sheet,
/// the first cells of a row would stay on one page and the last ones go to the next, while the
/// rules are drawn where the row is.
///
/// **A row that fits on a page goes to the next page whole.** Word only breaks a row across pages
/// when the row cannot fit on a page of its own; one that fits and does not reach the bottom
/// margin moves. The business plan e22e6b47 has a 160pt row under its "Interior" heading and
/// 156pt left on the page, and Word carries both to the next page (2026-09-22). A row taller than
/// the page is broken as before, which is what the large fill-in boxes of the Japanese forms need
/// (2026-09-09; `w:cantSplit`, ECMA-376 17.4.6, says so outright and is already in `keep_rows`).
struct Rows {
    /// (top, bottom) of each row (table, row), from the boxes of its cells. The lines of text do
    /// not tell the bottom of a row that is higher than its text (a box to fill in)
    boxes: HashMap<(usize, usize), (f32, f32)>,
    /// How far down the text of the rows of [`typeset::Sheet::roomy_rows`] reaches, tables inside
    /// them too
    text_foot: HashMap<(usize, usize), f32>,
}

impl Rows {
    fn new(sheet: &Sheet) -> Rows {
        let mut boxes: HashMap<(usize, usize), (f32, f32)> = Default::default();
        for cb in &sheet.cell_boxes {
            let e = boxes.entry((cb.table, cb.row)).or_insert((cb.top_mm, cb.top_mm + cb.h_mm));
            e.0 = e.0.min(cb.top_mm);
            e.1 = e.1.max(cb.top_mm + cb.h_mm);
        }
        // The box of a merged cell reaches over the rows below. The pages break between those rows
        // too, so a row ends where the next one begins
        let tops: HashMap<(usize, usize), f32> = boxes.iter().map(|(k, v)| (*k, v.0)).collect();
        for ((t, r), v) in &mut boxes {
            if let Some(&next) = tops.get(&(*t, r + 1)) {
                v.1 = v.1.min(next.max(v.0));
            }
        }
        let text_foot = sheet
            .roomy_rows
            .iter()
            .filter_map(|k| {
                let (a, b) = *boxes.get(k)?;
                let inside = |l: &&Line| l.cell.is_some_and(|c| (c.0, c.1) == *k || c.0 >= INNER_TABLES && l.y_mm > a && l.y_mm < b);
                Some((*k, sheet.lines.iter().filter(inside).map(|l| l.y_mm + typeset::foot_mm(sheet, l)).fold(a, f32::max)))
            })
            .collect();
        Rows { boxes, text_foot }
    }

    /// The row a line stands in: a line of a merged cell may stand beside a row further down
    fn row_at(&self, line: &Line) -> Option<(usize, usize)> {
        let (t, ri, _) = line.cell?;
        let top = line.y_mm - BASE_UP_MM;
        let mut r = ri;
        while self.boxes.get(&(t, r)).is_some_and(|b| top >= b.1 - 0.01) && self.boxes.contains_key(&(t, r + 1)) {
            r += 1;
        }
        Some((t, r))
    }

    /// The row of the body that holds the row inside a cell from `a` to `b`, or that row itself
    fn outer(&self, a: f32, b: f32) -> (f32, f32) {
        self.boxes
            .iter()
            .filter(|(k, &(oa, ob))| k.0 < INNER_TABLES && oa <= a + 0.01 && ob >= b - 0.01)
            .map(|(_, &r)| r)
            .fold((a, b), |m, r| if r.0 < m.0 { r } else { m })
    }
}

/// The room of the page that is being filled, for one line
struct Room {
    paper: Paper,
    /// Where the page ends for the text, less the footnotes and the repeated heading
    foot: f32,
    /// The same less the foot of the line's letters: the lowest place for its `y`
    floor: f32,
    /// What the letters of the line need below its `y`
    asc_foot: f32,
}

/// A line that begins a new page, and why
struct Break<'a> {
    /// Its place in [`Pager::order`], and in `sheet.lines`
    at: usize,
    li: usize,
    line: &'a Line,
    /// How many page breaks of the document stand before it, and the last of them. 0 when the
    /// page is full
    breaks: usize,
    last_break: Option<f32>,
    /// The page was cut by the fold into columns (`typeset::fold_columns_at`)
    folded: bool,
    foot: f32,
    /// The box that moves with the line: its table row or its picture
    row: Option<(f32, f32)>,
    /// The top of a row that is taller than a page and begins one
    tall_top: Option<f32>,
}

impl Break<'_> {
    fn forced(&self) -> bool {
        self.breaks > 0
    }
}

/// Where the text of a new page begins
struct Head {
    /// The `y` of its first line
    y: f32,
    /// The space above it that the page keeps
    before: f32,
    /// The top of the table row that begins there
    row_top: Option<f32>,
}

struct Pager<'a> {
    sheet: &'a Sheet,
    /// The paper of a document of one section
    paper: Paper,
    rows: Rows,
    /// The lines from top to bottom
    order: Vec<usize>,
    /// (bottom, top) of every picture, in sheet mm
    pictures: Vec<(f32, f32)>,
    /// The page breaks of the document that are not used yet
    breaks: std::iter::Peekable<std::iter::Copied<std::slice::Iter<'a, f32>>>,

    // The answer; see `Pagination`
    pages: Vec<usize>,
    offsets: Vec<f32>,
    papers: Vec<Paper>,
    header_h: Vec<f32>,
    notes: Vec<Vec<usize>>,
    starts: Vec<f32>,

    /// The height of the footnotes of this page. The more there are, the higher the text ends
    note_h: f32,
    sect_now: usize,
    /// **The number each page carries**, worked out page by page as the pages are made: the
    /// even pages of a section that differs its odd and even pages have a body of their own
    /// (`Paper::even_top_mm`), and Word and LibreOffice decide odd and even by the printed
    /// number of the page, as `hf_part_of` does for the header that is shown
    num_now: i32,
    num_sect_now: Option<usize>,
}

/// Which section the height `y` is in, counted for the first-page margins
fn sect_no(sheet: &Sheet, y: f32) -> usize {
    sheet.sect_pages.iter().filter(|(at, _)| y >= *at - 0.01).count()
}

/// Which section the height `y` is in, for the page numbers
fn num_sect_of(sheet: &Sheet, y: f32) -> Option<usize> {
    sheet.num_sects.iter().rposition(|s| s.at <= y + 0.01)
}

/// The number that section begins with, when it states one
fn start_of(sheet: &Sheet, sect: Option<usize>) -> Option<i32> {
    match sect {
        Some(i) => sheet.num_sects[i].start,
        None => sheet.page_start,
    }
}

/// The paper at that height: `paper` in a document of one section
fn paper_at(sheet: &Sheet, paper: Paper, y: f32) -> Paper {
    match sheet.setup_at(y) {
        Some(pg) => Paper::from_page(&pg),
        None => paper,
    }
}

impl<'a> Pager<'a> {
    fn new(sheet: &'a Sheet, paper: Paper) -> Pager<'a> {
        let mut order: Vec<usize> = (0..sheet.lines.len()).collect();
        order.sort_by(|&a, &b| {
            sheet.lines[a].y_mm.partial_cmp(&sheet.lines[b].y_mm).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b))
        });
        let num_sect_now = num_sect_of(sheet, 0.0);
        let num_now = start_of(sheet, num_sect_now).unwrap_or(1);
        // The first page of a section under `w:titlePg` has its own header and
        // footer heights: Word's memo template has none there, and its body runs
        // to the bottom margin on page 1 while page 2 keeps room for the page
        // number (2026-09-19)
        let first = paper_of_page(paper_at(sheet, paper, 0.0), true, num_now);
        // An empty line that carries a picture (the picture's bottom sits on
        // its baseline) is as tall as the picture and breaks pages like text.
        // Word puts a pie chart that does not fit on the next page; we drew it
        // over the bottom margin (2026-09-20, sample/事業のご報告.docx)
        let pictures = sheet
            .images
            .iter()
            .map(|(_, r, _)| (r[1] + r[3], r[1]))
            .chain(sheet.inline_shapes.iter().map(|(_, r, _)| (r[1] + r[3], r[1])))
            .collect();
        Pager {
            sheet,
            paper,
            rows: Rows::new(sheet),
            order,
            pictures,
            breaks: sheet.breaks.iter().copied().peekable(),
            pages: vec![0; sheet.lines.len()],
            // **The first page uses the first page's top margin.**
            //
            // The layout puts the body at the section's plain top margin, so a
            // first page whose own header pushes further down starts too high.
            // A page's origin is `offsets[k]`, and the body of that page sits
            // `top_mm` below it, so moving the origin up by the difference moves
            // the body down by the same amount. The page break below then sees
            // the shorter page.
            //
            // Word's ticket template has `w:titlePg` and only a `first` header
            // (`w:headerReference w:type="first"`, header33.xml in the Header
            // style, `w:sz w:val="22"`), with `w:pgMar w:header="144"`. Word
            // starts the body 20.1pt down; we started at the plain 7.2pt margin
            // and the whole of page 1 sat 2.1pt high (2026-09-20, ECMA-376
            // 17.6.11)
            offsets: vec![paper_at(sheet, paper, 0.0).top_mm - first.top_mm],
            papers: vec![first],
            header_h: vec![0.0],
            notes: vec![Vec::new()],
            // The first page begins at the head of the sheet
            starts: vec![f32::NEG_INFINITY],
            note_h: 0.0,
            sect_now: sect_no(sheet, 0.0),
            num_now,
            num_sect_now,
        }
    }

    /// The origin of the page that is being filled
    fn offset(&self) -> f32 {
        *self.offsets.last().unwrap()
    }

    fn in_row(&self, j: usize, (t, r): (usize, usize)) -> bool {
        matches!(self.sheet.lines[j].cell, Some((tt, rr, _)) if tt == t && rr == r)
    }

    /// The line that stands for a page break of an odt
    fn break_line(&self, j: usize) -> bool {
        let line = &self.sheet.lines[j];
        self.sheet.odf_source && line.cells.is_empty() && line.foot_mm.is_some_and(|f| f < 0.0)
    }

    fn in_columns(&self, y: f32) -> bool {
        match self.sheet.num_sects.iter().rfind(|s| s.at <= y + 0.01) {
            Some(s) => s.page.cols() > 1,
            None => !self.sheet.folded_pages.is_empty(),
        }
    }

    /// The height of the heading row that a table repeats on its next pages
    fn heading_h(&self, t: usize) -> f32 {
        let sheet = self.sheet;
        let ys: Vec<f32> = sheet.lines.iter().filter(|l| matches!(l.cell, Some((tn, 0, _)) if tn == t)).map(|l| l.y_mm).collect();
        // LibreOffice repeats the row as it is, so it takes the height of its box
        if sheet.odf_source {
            let edges = |row: usize| sheet.cell_boxes.iter().filter(move |b| b.table == t && b.row == row);
            let top = edges(0).map(|b| b.top_mm).reduce(f32::min);
            let next = edges(1).map(|b| b.top_mm).reduce(f32::min).or_else(|| edges(0).map(|b| b.top_mm + b.h_mm).reduce(f32::max));
            if let (Some(a), Some(b)) = (top, next) {
                return b - a;
            }
        }
        match (ys.iter().cloned().fold(f32::MAX, f32::min), ys.iter().cloned().fold(0.0, f32::max)) {
            (lo, hi) if lo <= hi => hi - lo + LINE_GUESS_MM,
            _ => 0.0,
        }
    }

    /// (top, bottom) of the pictures that stand in this line: their top is the top of the line's
    /// box, `BASE_UP_MM` above its `y`
    fn picture_box(&self, line: &Line) -> Option<(f32, f32)> {
        self.pictures.iter().filter(|(_, t)| (t - (line.y_mm - BASE_UP_MM)).abs() < 0.6).fold(
            None,
            |m: Option<(f32, f32)>, (b, t)| Some(m.map_or((*t, *b), |(mt, mb)| (mt.min(*t), mb.max(*b)))),
        )
    }

    /// Gives line `at` of the order its page
    fn place(&mut self, at: usize) {
        let sheet = self.sheet;
        let li = self.order[at];
        let line = &sheet.lines[li];
        // **An empty line with a page break is the first line of the new page** (Word): when it
        // stayed behind, the heading after an empty paragraph with `w:pageBreakBefore` stood one
        // line too high
        let breaks_here = self.breaks.peek().is_some_and(|&b| line.y_mm >= b - 0.01);
        let picture = self.picture_box(line);
        // An empty line in a table cell is judged by its row's box like any
        // other: a row that moves to the next page whole goes with all its
        // cells. The empty cells of the first row of a table in Word's event
        // brochure stayed on page 1 while the rest of the row moved, and the
        // `w:keepNext` paragraph before the table stayed with them, taking
        // the page 2 background it anchors to page 1 (2026-10-16)
        //
        // An empty paragraph of the body takes a line on its page like any other: many documents
        // send a text to the next page with empty paragraphs, and those that do not fit stand at
        // the top of the next page (Word, LibreOffice). Only an empty line that is no paragraph
        // of the body (in a frame, say) stays where it is
        if line.cells.is_empty() && !breaks_here && picture.is_none() && line.cell.is_none() && line.para0 == usize::MAX {
            self.pages[li] = self.offsets.len();
            return;
        }
        let (breaks, last_break) = self.take_breaks(line.y_mm);
        let forced = breaks > 0;
        // The footnotes of this line that this page does not count yet
        let mine: Vec<usize> = sheet
            .notes
            .iter()
            .enumerate()
            .filter(|(i, n)| (n.at_y - line.y_mm).abs() < 0.01 && !self.notes.last().unwrap().contains(i))
            .map(|(i, _)| i)
            .collect();
        // (The fold into columns has kept the room of the notes that stand in a column)
        let add: f32 = mine.iter().map(|i| &sheet.notes[*i]).filter(|n| n.col.is_none()).map(|n| n.h_mm).sum();
        let room = self.room(line, add);
        let row = self.box_of(line, forced, &room, picture);
        let tall_top = self.tall_row_top(at, line, forced, &room);
        // The bottom of a box does not count the foot of the letters, so it is taken off here to
        // compare both with the same floor
        let bottom = match row {
            Some((_, b)) => b - self.offset() - room.asc_foot,
            None => line.y_mm - self.offset(),
        };
        // The pages of columns were cut by the fold (`typeset::fold_columns_at`)
        let folded = sheet.folded_pages.iter().any(|(a, b)| line.y_mm >= a - 0.01 && line.y_mm < b - 0.01);
        if forced || (!folded && (tall_top.is_some() || bottom > room.floor)) {
            self.new_page(&Break { at, li, line, breaks, last_break, folded, foot: room.foot, row, tall_top }, &mine, add);
        } else {
            self.notes.last_mut().unwrap().extend(mine.iter().copied());
            self.note_h += add;
        }
        self.pages[li] = self.offsets.len();
    }

    /// Takes the page breaks of the document up to `y`: how many, and the last one. As many pages
    /// are made, because Word gives two pages for two breaks that follow each other (an empty
    /// paragraph with one, the next paragraph with another)
    fn take_breaks(&mut self, y: f32) -> (usize, Option<f32>) {
        let mut n = 0;
        let mut last = None;
        while self.breaks.peek().is_some_and(|&b| y >= b - 0.01) {
            last = self.breaks.next();
            n += 1;
        }
        (n, last)
    }

    /// The room on this page for `line`, whose footnotes take `add`
    fn room(&self, line: &Line, add: f32) -> Room {
        // The paper of the page that is being filled: a portrait and a landscape section hold a
        // different number of lines
        let paper = *self.papers.last().unwrap();
        // The footnotes raise the foot of the text (and the gap of their rule), and so does the
        // heading that is repeated on this page
        let reserve = if self.note_h + add > 0.0 { self.note_h + add + NOTE_GAP_MM } else { 0.0 };
        let hh = *self.header_h.last().unwrap();
        // A line stays when its whole box fits: with the baseline alone, the feet of the letters
        // reached into the margin. The foot goes with the size of the letters
        let asc_foot = typeset::foot_mm(self.sheet, line);
        let foot = paper.height_mm - paper.bottom_mm - reserve - hh;
        Room { paper, foot, floor: foot - asc_foot, asc_foot }
    }

    /// (top, bottom) of what moves to the next page together with the line: its table row or its
    /// picture, when that fits on a page
    fn box_of(&mut self, line: &Line, forced: bool, room: &Room, picture: Option<(f32, f32)>) -> Option<(f32, f32)> {
        let sheet = self.sheet;
        let offset = self.offset();
        let rows = &self.rows;
        let found = rows
            .row_at(line)
            // An ODF row breaks between the lines of its cells (LibreOffice's "allow row to
            // break across pages"), so its lines are judged one by one, unless the row stays
            // whole (`keep_rows`). After a hard page break the row is placed by its box as before
            .filter(|k| {
                forced
                    || !sheet.odf_source
                    || sheet.keep_rows.contains(k)
                    || rows.text_foot.get(k).is_some_and(|f| f - offset <= room.floor + room.asc_foot)
            })
            .and_then(|k| rows.boxes.get(&k))
            .copied()
            // A hard page break before a table whose first line to be placed is in a table inside
            // a cell (a cell centred in its row, say): the page starts at the top of the outer row
            // that holds it, not at the top of the row inside (LibreOffice 25.2)
            .map(|(a, b)| {
                if forced && sheet.odf_source && line.cell.is_some_and(|c| c.0 >= INNER_TABLES) {
                    rows.outer(a, b)
                } else {
                    (a, b)
                }
            })
            // (An ODF line in a table cell is judged by its own bottom, and a line of a picture
            // by its y, which is the picture's bottom; the box of a picture in a neighbouring
            // cell must not take a line of this cell with it)
            .or(if sheet.odf_source && line.cell.is_some() { None } else { picture })
            .filter(|(a, b)| b - a < room.floor - room.paper.top_mm);
        // A page break that falls inside this row's box (the table starts a page of its own)
        // is the next line's to take: the row is then judged on the page it will have
        let next_break = self.breaks.peek().copied();
        found.filter(|(_, b)| !next_break.is_some_and(|bk| bk > line.y_mm && bk <= *b))
    }

    /// An ODF row that stays whole (`fo:keep-together` "always") and is taller than a page
    /// starts a page of its own when the page already holds something, and is broken from
    /// there (LibreOffice 25.2.3.2: the row begins at the top of the next page). Its top, then
    fn tall_row_top(&self, at: usize, line: &Line, forced: bool, room: &Room) -> Option<f32> {
        let sheet = self.sheet;
        // (Only the tables of the body start pages)
        let (t, ri, _) = line.cell.filter(|c| sheet.odf_source && !forced && c.0 < INNER_TABLES && sheet.keep_rows.contains(&(c.0, c.1)))?;
        let &(a, b) = self.rows.boxes.get(&(t, ri))?;
        let before = &self.order[..at];
        let starts = b - a >= room.floor - room.paper.top_mm
            && !before.iter().any(|&j| self.in_row(j, (t, ri)))
            // A row with a table inside it breaks between that table's rows
            && !sheet.lines.iter().any(|k| k.cell.is_some_and(|c| c.0 >= INNER_TABLES) && k.y_mm > a && k.y_mm < b)
            && before.iter().any(|&j| self.pages[j] == self.offsets.len() && sheet.lines[j].y_mm < a && !self.break_line(j));
        starts.then_some(a)
    }

    /// Begins a page with the line of `br`. `mine` are its footnotes and `add` their height
    fn new_page(&mut self, br: &Break, mine: &[usize], add: f32) {
        let sheet = self.sheet;
        let line = br.line;
        // The height of the line on the paper goes on as it is (less the margins)
        let sect = sect_no(sheet, line.y_mm);
        let first_here = sect != self.sect_now;
        self.sect_now = sect;
        let plain = paper_at(sheet, self.paper, line.y_mm);
        // In the middle of a table that repeats its heading, the heading pushes the page down;
        // it would lie over the next row otherwise
        let repeat = match line.cell {
            // (not above a page of columns: the heading would push all of them down)
            Some((t, ri, _)) if ri > 0 && sheet.header_tables.contains(&t) && !(br.folded && self.in_columns(line.y_mm)) => self.heading_h(t),
            _ => 0.0,
        };
        let moved = self.lines_that_follow(br);
        let head = self.head_of_page(br, &moved);
        self.push_pages(br, plain, first_here, repeat, &head);
        // **The page starts at the highest thing that moved to it**, not
        // at the line that ran over. A heading pulled down by
        // `w:keepNext` (ECMA-376 17.3.1.15) and the top of a table row
        // that moves whole both sit above that line, and everything that
        // finds its page by `starts` (the screen's pages, the pictures,
        // the rules) put them on the page before. The business plan
        // e22e6b47 drew "Company ownership/legal entity" and the arrow of
        // the row under it below the footer of the page before
        // (2026-09-23)
        let mut cut = line.y_mm;
        if let Some(a) = br.row.map(|(a, _)| a).or(br.tall_top).or(head.row_top) {
            cut = cut.min(a);
        }
        for &j in &moved {
            cut = cut.min(sheet.lines[j].y_mm);
        }
        self.starts.push(cut);
        self.move_notes(&moved, mine, add);
        for j in moved {
            self.pages[j] = self.offsets.len();
        }
    }

    /// The lines of this page that go to the next one with the line of `br`
    fn lines_that_follow(&self, br: &Break) -> Vec<usize> {
        let mut moved = Vec::new();
        if !br.forced() && br.line.para0 != usize::MAX {
            // The lines of this page from the last one up, those in table cells too: the business
            // plan e22e6b47 has nearly all its text in tables, a heading and the next paragraph
            // in the same cell
            let above: Vec<usize> = self.order[..br.at]
                .iter()
                .rev()
                .copied()
                .take_while(|&j| self.pages[j] == self.offsets.len() && self.sheet.lines[j].para0 != usize::MAX)
                .collect();
            self.keep_paragraph(br, &above, &mut moved);
            self.keep_next(&above, &mut moved);
        }
        if self.sheet.odf_source && !br.forced() {
            self.keep_odf_row(br, &mut moved);
        }
        moved
    }

    /// No single line is left at the foot of a page or at the head of the next one
    /// (`w:widowControl`, ECMA-376 17.3.1.44, on by default in Word), and a paragraph with
    /// `w:keepLines` stays in one piece
    fn keep_paragraph(&self, br: &Break, above: &[usize], moved: &mut Vec<usize>) {
        let sheet = self.sheet;
        let line = br.line;
        // The same number in another cell is another paragraph
        let same = |j: usize| sheet.lines[j].para0 == line.para0 && sheet.lines[j].cell == line.cell;
        let here = above.iter().take_while(|&&j| same(j)).count();
        // Only the first line of the paragraph is left at the foot
        if line.widow && here == 1 {
            moved.push(above[0]);
        }
        // Only its last line comes to the next page
        let after = self.order[br.at + 1..].iter().take_while(|&&j| same(j)).count();
        if line.widow && after == 0 && moved.is_empty() && here >= 2 {
            moved.push(above[0]);
            // **Taking one line down must not leave the first line
            // alone** at the foot of the page, which is the other
            // half of the same rule (ECMA-376 17.3.1.44). With two
            // lines of the paragraph here, both go. The business
            // plan e22e6b47 had "Long-term Liabilities—Notes,
            // contract" alone at the foot of a page and its other
            // two lines on the next, where Word sends the whole
            // paragraph (2026-09-23). A page holding nothing else
            // keeps them, or it would be left empty
            if here == 2 && above.len() > 2 {
                moved.push(above[1]);
            }
        }
        // `w:keepLines` (ECMA-376 17.3.1.14) — all the lines of the paragraph
        // that breaks here go to the next page together, unless they
        // are all the page holds
        if line.keep_lines && here > 0 && here < above.len() {
            for &j in &above[..here] {
                if !moved.contains(&j) {
                    moved.push(j);
                }
            }
        }
    }

    /// `w:keepNext` (ECMA-376 17.3.1.15): the paragraph before the break stays with the next one.
    ///
    /// Word's business plan 8989d4b5 has a heading EXECUTIVE SUMMARY (`Heading1` with
    /// `w:keepNext`) that would stand at the foot of page 3 with one line of the next paragraph;
    /// Word sends both to page 4 (2026-09-21)
    fn keep_next(&self, above: &[usize], moved: &mut Vec<usize>) {
        let sheet = self.sheet;
        for _ in 0..8 {
            // (the line that stands for a page break of an odt is nothing on the page)
            let left: Vec<usize> = above.iter().copied().filter(|&j| !moved.contains(&j) && !self.break_line(j)).collect();
            let Some(&last) = left.first() else { break };
            // In a table of an odt it is the last row that keeps with the next one, not the
            // lowest line: a merged cell of an earlier row may reach further down
            let row_of = |j: usize| sheet.lines[j].cell.filter(|c| sheet.odf_source && c.0 < INNER_TABLES).map(|c| (c.0, c.1));
            let last = match row_of(last) {
                Some((t, _)) => {
                    left.iter().copied().filter(|&j| row_of(j).is_some_and(|r| r.0 == t)).max_by_key(|&j| row_of(j)).unwrap_or(last)
                }
                None => last,
            };
            let last = &sheet.lines[last];
            if !last.keep_next {
                break;
            }
            let group: Vec<usize> = match last.cell.filter(|_| sheet.odf_source) {
                // (a row of an odt goes with all its cells)
                Some((t, r, _)) => left.iter().copied().filter(|&j| self.in_row(j, (t, r))).collect(),
                None => {
                    left.iter().copied().take_while(|&j| sheet.lines[j].para0 == last.para0 && sheet.lines[j].cell == last.cell).collect()
                }
            };
            // The page is not left empty
            if group.len() >= left.len() {
                break;
            }
            moved.extend(group);
        }
    }

    /// **An ODF row moves to the next page whole when the first line of any of its
    /// cells does not fit** (LibreOffice, "allow row to break across pages", checked on
    /// small odt files: a cell whose first line is too tall for the page's foot takes the
    /// lines that the other cells already put there with it, whatever the order in which
    /// the cells' lines come). A row that has this page to itself is broken as it is.
    fn keep_odf_row(&self, br: &Break, moved: &mut Vec<usize>) {
        let sheet = self.sheet;
        let Some((t, ri, _)) = br.line.cell else { return };
        let col_of = |j: usize| sheet.lines[j].cell.map(|c| c.2);
        let page_lines: Vec<usize> = self.order[..br.at].iter().copied().filter(|&j| self.pages[j] == self.offsets.len()).collect();
        let placed: Vec<usize> = page_lines.iter().copied().filter(|&j| self.in_row(j, (t, ri))).collect();
        if placed.is_empty() || placed.len() == page_lines.len() {
            return;
        }
        // Does the line stand below the page's foot, as [`Pager::place`] asks
        // of the line being placed? (The y of a line of a picture alone is the
        // bottom of the picture, which stands on the baseline.)
        let over = |j: usize| {
            let l = &sheet.lines[j];
            l.y_mm + typeset::foot_mm(sheet, l) > br.foot + self.offset()
        };
        // The first line of each cell that has none on this page: the one of its first
        // paragraph (a picture alone in its line is a line like the others, and it
        // stands lower than the text that follows it in `y`, so `order` is not the
        // order of the cell)
        let mut seen: BTreeSet<_> = placed.iter().map(|&j| col_of(j)).collect();
        let mut firsts = Vec::new();
        for c in self.order.iter().filter(|&&j| self.in_row(j, (t, ri))).map(|&j| col_of(j)) {
            if !seen.insert(c) {
                continue;
            }
            let first = (0..sheet.lines.len()).filter(|&j| self.in_row(j, (t, ri)) && col_of(j) == c).min_by(|&x, &y| {
                let (a, b) = (&sheet.lines[x], &sheet.lines[y]);
                (a.para0, a.byte0).cmp(&(b.para0, b.byte0)).then(a.y_mm.total_cmp(&b.y_mm))
            });
            // (An empty paragraph has to fit too: MEASURED on LibreOffice 26.8.3.1,
            // 2026-12-26, with one of 70pt beside eight lines of text)
            firsts.extend(first.filter(|&j| {
                let l = &sheet.lines[j];
                !l.cells.is_empty() || l.para0 != usize::MAX || typeset::picture_alone(sheet, l)
            }));
        }
        if firsts.into_iter().any(over) {
            for j in placed {
                if !moved.contains(&j) {
                    moved.push(j);
                }
            }
        }
    }

    /// Where the text of the new page begins: at the top of the row or the picture that moves
    /// (the `y` of a line is its baseline), or at the highest line that moves.
    ///
    /// **A page keeps the space the paragraph at its top asks for**
    /// (`w:spacing w:before`, ECMA-376 17.3.1.33), whether the page
    /// was broken by hand or filled up by itself. Word's business
    /// plan e22e6b47 prints the 8pt above the `Heading 1` that opens
    /// its body section and the 6pt above every `Heading 2` that
    /// opens a page of its own; without them our text sat 8pt and
    /// 6pt high (2026-09-22)
    fn head_of_page(&self, br: &Break, moved: &[usize]) -> Head {
        let sheet = self.sheet;
        let mut y = br.row.map(|(a, _)| a).or(br.tall_top).map(|a| a + BASE_UP_MM).unwrap_or(br.line.y_mm);
        // **The space belongs to the paragraph that starts the page**,
        // which is the line pulled down to keep a paragraph whole when
        // there is one, not the line whose overflow broke the page
        // (the lines of table cells carry it for a row that goes on, below)
        let space = |l: &Line| if l.cell.is_some() { 0.0 } else { l.before_mm };
        let mut before = space(br.line);
        for &j in moved {
            if sheet.lines[j].y_mm < y {
                y = sheet.lines[j].y_mm;
                before = space(&sheet.lines[j]);
            }
        }
        // LibreOffice keeps that space only after a break the file states (`HasParaSpaceAtPages`):
        // a page that was full begins with the text itself
        if sheet.odf_source && !br.forced() {
            before = 0.0;
        }
        // The page begins with the top of the row when the row begins there, and with the line
        // above the row and the padding of the cell when the row goes on from the page before
        // (MEASURED on LibreOffice 26.8.3.1, 2026-12-26, with lines of 0.5pt to 3pt and
        // paddings of 0pt and 1.5pt)
        let mut row_top = None;
        if sheet.odf_source && !br.forced() && br.row.is_none() && br.tall_top.is_none() {
            let top = moved.iter().copied().fold(br.li, |a, j| if sheet.lines[j].y_mm < sheet.lines[a].y_mm { j } else { a });
            let top = &sheet.lines[top];
            if let Some((t, ri, _)) = top.cell.filter(|c| c.0 < INNER_TABLES) {
                if self.order[..br.at].iter().any(|&j| self.in_row(j, (t, ri)) && !moved.contains(&j)) {
                    // The room above the text of the cell (its padding, and the line above its row)
                    y -= sheet.cell_boxes.iter().find(|b| Some((b.table, b.row, b.col)) == top.cell).map_or(0.0, |b| b.pad_above_mm);
                    // (and with the space above the paragraph, also when the paragraph itself
                    // goes on from the page before)
                    before = top.before_mm;
                } else if let Some(&(a, _)) = self.rows.boxes.get(&(t, ri)) {
                    row_top = Some(a);
                    y = a + BASE_UP_MM;
                }
            }
        }
        // A page that the fold into columns made starts where the fold put its top, whichever
        // column holds the highest line
        if let (true, true, Some(b)) = (br.folded, br.forced(), br.last_break) {
            y = b;
            before = 0.0;
        }
        Head { y, before, row_top }
    }

    /// Adds the page of `head`, and an empty one before it for every further page break. `plain`
    /// is the paper of the section, `first_here` tells that the section begins here
    fn push_pages(&mut self, br: &Break, plain: Paper, first_here: bool, repeat: f32, head: &Head) {
        let sheet = self.sheet;
        let usable = (plain.height_mm - plain.top_mm - plain.bottom_mm).max(1.0);
        // The number of the first page made here: a section that restarts the numbering
        // starts it again; the others go on
        let page_sect = num_sect_of(sheet, head.y.min(br.line.y_mm));
        let first_number = if page_sect != self.num_sect_now {
            start_of(sheet, page_sect).unwrap_or(self.num_now + 1)
        } else {
            self.num_now + 1
        };
        self.num_sect_now = page_sect;
        let n = br.breaks.max(1);
        let mut next = plain;
        for (j, number) in (first_number..).enumerate().take(n) {
            next = paper_of_page(plain, first_here && j == 0, number);
            self.num_now = number;
            if j + 1 < n {
                let up = usable * (n - 1 - j) as f32;
                self.offsets.push(head.y - next.top_mm - BASE_UP_MM - up);
                self.header_h.push(0.0);
                self.papers.push(next);
                self.starts.push(head.y - up);
                self.notes.push(Vec::new());
            }
        }
        // The text begins at the top margin, at the height where the layout puts the first line
        // of page 1 (`top_mm + BASE_UP_MM`)
        self.offsets.push(head.y - next.top_mm - BASE_UP_MM - repeat - head.before);
        self.header_h.push(repeat);
        self.papers.push(next);
    }

    /// The footnotes go with the lines that carry them
    fn move_notes(&mut self, moved: &[usize], mine: &[usize], add: f32) {
        let sheet = self.sheet;
        let mut here = Vec::new();
        for &j in moved {
            let y = sheet.lines[j].y_mm;
            self.notes.last_mut().unwrap().retain(|&i| {
                let goes = (sheet.notes[i].at_y - y).abs() < 0.01;
                if goes {
                    here.push(i);
                }
                !goes
            });
        }
        here.sort_unstable();
        self.note_h = add + here.iter().map(|&i| &sheet.notes[i]).filter(|n| n.col.is_none()).map(|n| n.h_mm).sum::<f32>();
        here.extend(mine.iter().copied());
        self.notes.push(here);
    }
}

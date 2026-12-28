//! Folding the text into columns (`w:cols`, ECMA-376 17.6.4).
//!
//! The layout sets the text as one long strip. Here the strip is cut into columns, with the rules
//! a page has at its foot: a table row stays whole when a column can hold it, a paragraph leaves no
//! single line behind (`w:widowControl`), a heading stays with what follows (`w:keepNext`), and
//! the lines of a `w:keepLines` paragraph stay together. The pages that hold columns are decided
//! here, and the pagination takes them as they are ([`Sheet::folded_pages`]).

use crate::*;

/// The line that holds the mark of each note (the index in `Sheet::lines`), found by its height
/// before the lines are moved: a fold moves the notes with these lines
pub(crate) fn mark_lines(sheet: &Sheet) -> Vec<Option<usize>> {
    sheet
        .notes
        .iter()
        .map(|n| {
            sheet.lines.iter().position(|l| (l.y_mm - n.at_y).abs() < 0.01 && l.cells.iter().any(|c| c.fmt.footnote.is_some()))
        })
        .collect()
}

/// The room (mm) the notes of each line need at the foot of the text
fn note_room(sheet: &Sheet, marks: &[Option<usize>]) -> Vec<f32> {
    let mut out = vec![0.0f32; sheet.lines.len()];
    for (n, at) in sheet.notes.iter().zip(marks) {
        if let Some(at) = at {
            out[*at] += n.h_mm;
        }
    }
    out
}

/// An ODF line that holds a picture and no text, with the picture's bottom on the line's y (the
/// picture stands on the baseline). Where a picture is placed another way (its top on the baseline,
/// say) the layout does not give the line's bottom, and this is false
pub fn picture_alone(sheet: &Sheet, line: &Line) -> bool {
    sheet.odf_source
        && line.cells.is_empty()
        && sheet
            .images
            .iter()
            .map(|(_, r, _)| r[1] + r[3])
            .chain(sheet.inline_shapes.iter().map(|(_, r, _)| r[1] + r[3]))
            .any(|b| (b - line.y_mm).abs() < 0.05)
}

/// How far below `y_mm` a line needs room on the page (mm). A docx line keeps 0.28 em of its
/// largest size, a line with no glyph the size of a line box. An odt line is measured by the
/// face (see the body)
pub fn foot_mm(sheet: &Sheet, line: &Line) -> f32 {
    let pad_of = |line: &Line| {
        line.cell
            .and_then(|(t, r, c)| sheet.cell_boxes.iter().find(|b| b.table == t && b.row == r && b.col == c))
            .map_or(0.0, |b| b.pad_below_mm)
    };
    if let Some(foot) = line.foot_mm {
        return if line.cells.is_empty() { foot } else { foot + pad_of(line) };
    }
    let glyph = line.cells.max_size_pt();
    // A line of a picture alone ends at the picture's bottom, which stands on the baseline (its
    // y): LibreOffice 25.2.3.2 gives such a line the height of the picture and no descent, so the
    // picture fits where its bottom plus the cell's padding is inside the page
    if picture_alone(sheet, line) {
        return pad_of(line);
    }
    if !sheet.odf_source || glyph <= 0.0 {
        return if glyph > 0.0 { glyph * 0.28 * 25.4 / 72.0 } else { empty_foot_mm(sheet.odf_source && line.cell.is_some()) };
    }
    // An ODF line is judged by the bottom of its box, as LibreOffice does
    // (sw/source/core/text/widorp.cxx, SwTextFrameBreak::IsInside: the line's top plus its
    // height must lie inside the space left). The box ends the face's descent below the baseline
    // (sw/source/core/text/itrform2.cxx: the line height is the largest ascent plus the largest
    // descent of its portions), and a line in a table cell also leaves the cell's padding below
    // free, because the print area of a cell excludes it (sw/source/core/layout/tabfrm.cxx,
    // SwTabFrame::Split cuts the row at the deadline and the cells' lowers end above it)
    let below = line
        .cells
        .iter()
        .map(|c| {
            let face = c.font.as_deref().or(sheet.base_font.as_deref());
            let em = crate::font::line_foot_em(face).unwrap_or(0.28);
            em * c.size_pt * 25.4 / 72.0
        })
        .fold(0.0f32, f32::max);
    let pad = pad_of(line);
    line.dip_mm + below + pad
}

/// How far below its baseline an empty line of a table cell needs room. An empty line of a
/// table cell of an odt needs only what a 12pt line does below its baseline (LibreOffice 25.2
/// keeps a row on a page when its text fits, whatever the empty paragraphs of the other cells,
/// whose baseline stands lower: `tdf103025`)
pub fn empty_foot_mm(odf_cell: bool) -> f32 {
    if odf_cell {
        12.0 * 0.28 * 25.4 / 72.0
    } else {
        LINE_MM - BASE_UP_MM
    }
}

/// The room at the foot of a column whose notes are `h` mm high
fn foot_room(h: f32) -> f32 {
    if h > 0.0 { h + NOTE_GAP_MM } else { 0.0 }
}

/// The byte positions (as [`Line::para0`] counts them) of the body paragraphs that start in the
/// next column: those with [`Paragraph::column_break_before`]
pub fn column_break_paras(doc: &Document) -> Vec<usize> {
    let mut at = 0usize;
    let mut out = Vec::new();
    for b in &doc.blocks {
        if let Block::Para(p) = b {
            if p.column_break_before {
                out.push(at);
            }
            at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
        }
    }
    out
}

/// What is not divided between two columns: a line, or a table row that a column can hold
struct Atom {
    lines: Vec<usize>,
    /// The scroll's height that stands at the top of the column when the column starts here (the
    /// y of a first line: [`BASE_UP_MM`] below the top of the box)
    head: f32,
    /// How far down the column has to reach
    bottom: f32,
    /// The height of the notes of the lines
    room: f32,
    /// The paragraph of the line; `None` for a table row
    para: Option<usize>,
    keep_next: bool,
    keep_lines: bool,
    widow: bool,
    /// How many page breaks stand before it
    pages: usize,
    /// A column break stands before it
    column: bool,
    /// The table row the atom is, or is a part of
    row: Option<(usize, usize)>,
}

/// The top and the bottom of each table row of the body. The box of a merged cell reaches over
/// the rows below, so a row ends where the next one begins
fn table_rows(sheet: &Sheet) -> std::collections::BTreeMap<(usize, usize), (f32, f32)> {
    let mut m: std::collections::BTreeMap<(usize, usize), (f32, f32)> = Default::default();
    // (a table inside a cell is numbered from `usize::MAX / 2`)
    for b in sheet.cell_boxes.iter().filter(|b| b.table < usize::MAX / 2) {
        let e = m.entry((b.table, b.row)).or_insert((b.top_mm, b.top_mm + b.h_mm));
        e.0 = e.0.min(b.top_mm);
        e.1 = e.1.max(b.top_mm + b.h_mm);
    }
    let tops: Vec<((usize, usize), f32)> = m.iter().map(|(k, v)| (*k, v.0)).collect();
    for ((t, r), top) in tops {
        if let Some(v) = r.checked_sub(1).and_then(|r| m.get_mut(&(t, r))) {
            v.1 = v.1.min(top.max(v.0));
        }
    }
    m
}

/// The atoms of the sheet from the top down. `tallest` gives the height of a full column at a
/// height of the scroll
fn atoms(sheet: &Sheet, rows: &std::collections::BTreeMap<(usize, usize), (f32, f32)>, room: &[f32], starts_column: &dyn Fn(usize) -> bool, tallest: &dyn Fn(f32) -> f32) -> Vec<Atom> {
    let mut order: Vec<usize> = (0..sheet.lines.len()).collect();
    order.sort_by(|&a, &b| sheet.lines[a].y_mm.total_cmp(&sheet.lines[b].y_mm));
    let mut by_y: Vec<((usize, usize), (f32, f32))> = rows.iter().map(|(k, v)| (*k, *v)).collect();
    by_y.sort_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
    // The row a line stands in: a line of a merged cell may stand beside a row further down, and
    // a line of a table inside a cell stands in the row of the outer table
    let row_of = |l: &Line| -> Option<(usize, usize)> {
        let (t, _, _) = l.cell?;
        let top = l.y_mm - BASE_UP_MM;
        let upto = by_y.partition_point(|(_, b)| b.0 <= top + 0.05);
        by_y[..upto].iter().rev().find(|((bt, _), b)| (t == *bt || t >= usize::MAX / 2) && top < b.1 + 0.05).map(|(k, _)| *k)
            .or_else(|| l.cell.map(|(t, r, _)| (t, r)).filter(|k| rows.contains_key(k)))
    };
    let pictures: Vec<(f32, f32)> = sheet.images.iter().map(|(_, r, _)| (r[1], r[1] + r[3])).chain(sheet.inline_shapes.iter().map(|(_, r, _)| (r[1], r[1] + r[3]))).collect();
    let mut breaks: Vec<f32> = sheet.breaks.clone();
    breaks.sort_by(|a, b| a.total_cmp(b));
    let mut next_break = 0usize;
    let mut out: Vec<Atom> = Vec::new();
    let mut whole: std::collections::HashMap<(usize, usize), usize> = Default::default();
    for li in order {
        let l = &sheet.lines[li];
        let row = row_of(l);
        if let Some(&at) = row.as_ref().and_then(|r| whole.get(r)) {
            let a = &mut out[at];
            a.lines.push(li);
            a.room += room[li];
            a.keep_next = l.keep_next;
            continue;
        }
        let was = next_break;
        while next_break < breaks.len() && breaks[next_break] <= l.y_mm + 0.01 {
            next_break += 1;
        }
        let tall = tallest(l.y_mm);
        let foot = foot_mm(sheet, l);
        let mut atom = Atom {
            lines: vec![li],
            head: l.y_mm - if l.cell.is_some() { 0.0 } else { l.before_mm },
            bottom: l.y_mm + foot,
            room: room[li],
            para: (l.para0 != usize::MAX && l.cell.is_none()).then_some(l.para0),
            keep_next: l.keep_next,
            keep_lines: l.keep_lines,
            widow: l.widow,
            pages: next_break - was,
            column: starts_column(li),
            row,
        };
        if let Some(key) = row {
            let (top, bottom) = rows[&key];
            // (a row of an odt breaks between its lines, unless it is told to stay whole)
            if bottom - top < tall && (!sheet.odf_source || sheet.keep_rows.contains(&key) || sheet.roomy_rows.contains(&key)) {
                atom.head = top + BASE_UP_MM;
                atom.bottom = bottom;
                atom.para = None;
                whole.insert(key, out.len());
            } else if !out.iter().rev().take_while(|a| a.row.is_some_and(|r| r.0 == key.0)).any(|a| a.row == Some(key)) {
                // the first line of a row that is divided takes the row's top edge with it
                atom.head = top + BASE_UP_MM;
            }
        } else if picture_alone(sheet, l) {
            // (the y of the line is the bottom of the picture)
            if let Some(top) = pictures.iter().filter(|p| (p.1 - l.y_mm).abs() < 0.05).map(|p| p.0).reduce(f32::min) {
                atom.head = top + BASE_UP_MM - l.before_mm;
            }
        } else if let Some(low) = pictures.iter().filter(|p| (p.0 - (l.y_mm - BASE_UP_MM)).abs() < 0.6).map(|p| p.1).reduce(f32::max) {
            if low - (l.y_mm - BASE_UP_MM) < tall {
                atom.bottom = atom.bottom.max(low);
            }
        }
        // (lines of the cells of a divided row that stand side by side stay side by side)
        match out.last_mut() {
            Some(a) if row.is_some() && a.row == row && atom.pages == 0 && (sheet.lines[a.lines[0]].y_mm - l.y_mm).abs() < 0.01 => {
                a.lines.push(li);
                a.room += room[li];
                a.bottom = a.bottom.max(atom.bottom);
            }
            _ => out.push(atom),
        }
    }
    out
}

/// Where the column that starts with atom `from` ends: the atom that starts the next one, at most
/// `to`. `over(atom, notes)` tells that the atom ends below the column's foot when the column
/// holds `notes` mm of notes. A column takes one atom at least, unless `shy` says that it is not
/// a whole one and the next may hold more
fn column_end(atoms: &[Atom], from: usize, to: usize, shy: bool, over: &dyn Fn(usize, f32) -> bool) -> usize {
    let mut notes = 0.0f32;
    let mut at = from;
    while at < to {
        let a = &atoms[at];
        if at > from && (a.pages > 0 || a.column) {
            return at;
        }
        notes += a.room;
        if over(at, notes) && (at > from || shy) {
            break;
        }
        at += 1;
    }
    if at == to || at == from {
        return at;
    }
    // The lines of the paragraph of `k` that stand right before `k` in the column
    let before = |k: usize, para: usize| atoms[from..k].iter().rev().take_while(|a| a.para == Some(para)).count();
    let may_leave = |k: usize| k > from || shy;
    let mut cut = at;
    if let Some(para) = atoms[at].para {
        let here = before(at, para);
        let more = atoms[at + 1..].iter().next().is_some_and(|a| a.para == Some(para));
        if atoms[at].widow && here > 0 {
            if here == 1 {
                // the first line would stay behind alone
                cut = at - 1;
            } else if !more {
                // the last line would go on alone; with two lines here, both go with it
                cut = if here == 2 { at - 2 } else { at - 1 };
            }
        }
        if atoms[at].keep_lines && here > 0 {
            cut = at - here;
        }
        if !may_leave(cut) {
            cut = if at - from > 1 && here > 1 && !atoms[at].keep_lines { at - 1 } else { at };
        }
    }
    // What stays with the next paragraph goes with it
    let mut k = cut;
    for _ in 0..16 {
        if k == from || !atoms[k - 1].keep_next {
            break;
        }
        let step = match atoms[k - 1].para {
            Some(para) => before(k, para),
            None => 1,
        };
        k -= step;
    }
    if may_leave(k) {
        cut = k;
    }
    cut
}

/// One column of a page, from the scroll's height `y0` on
struct Strip {
    page: usize,
    col: usize,
    /// The scroll's height where the strip begins (as [`Atom::head`])
    y0: f32,
    /// The page's height (in the page) where the strip begins
    top: f32,
    sec: usize,
    /// The first atom of the strip
    first: usize,
}

pub fn fold_columns(sheet: &mut Sheet, pg: &PageSetup, y0_mm: f32) {
    fold_columns_at(sheet, pg, y0_mm, &[]);
}

/// **Folds the scroll into the columns of each section** (`w:cols` of each `w:sectPr`,
/// ECMA-376 17.6.4). A section that starts a page begins at its top; a continuous section
/// (17.6.22) begins in the same page below the section before it, and the columns of a section
/// that a continuous break ends are balanced, each as high as the text needs (the last page of
/// the section is balanced, the pages before are full). Each section has the number, widths and
/// gaps of columns of its own, and the line between them (`w:sep`) is drawn for that section only.
///
/// A paragraph in `col_breaks` starts in the next column (the next page after the last column);
/// with one column it starts a new page, as in Word. A document without columns stays one scroll,
/// and so does a stretch of one column that no section with columns follows on the same page: the
/// pagination cuts those.
pub fn fold_columns_at(sheet: &mut Sheet, pg0: &PageSetup, y0_mm: f32, col_breaks: &[usize]) {
    // The first line of each paragraph that starts in a new column
    let col_starts: Vec<bool> = (0..sheet.lines.len())
        .map(|i| {
            let l = &sheet.lines[i];
            l.from_body && l.para0 != usize::MAX && col_breaks.contains(&l.para0) && (i == 0 || sheet.lines[i - 1].para0 != l.para0)
        })
        .collect();
    let many = sheet.num_sects.len() >= 2;
    if pg0.cols() <= 1 && !(many && sheet.num_sects.iter().any(|s| s.page.cols() > 1)) {
        for (l, _) in sheet.lines.iter().zip(&col_starts).skip(1).filter(|(_, c)| **c) {
            if !sheet.breaks.iter().any(|b| (l.y_mm - b).abs() < 0.01) {
                sheet.breaks.push(l.y_mm);
            }
        }
        sheet.breaks.sort_by(|a, b| a.total_cmp(b));
        return;
    }
    // The geometry of each section; the first one carries the pushes of the header and the footer
    let raw0 = if many { sheet.num_sects[0].page } else { *pg0 };
    let mut pgs: Vec<PageSetup> = if many { sheet.num_sects.iter().map(|s| s.page).collect() } else { vec![*pg0] };
    pgs[0] = *pg0;
    let starts: Vec<f32> = if many { sheet.num_sects.iter().map(|s| s.at).collect() } else { vec![0.0] };
    let new_page: Vec<bool> = if many { sheet.num_sects.iter().map(|s| s.new_page).collect() } else { vec![true] };
    let nsec = pgs.len();
    let push_bot = pg0.bottom_mm - raw0.bottom_mm;
    let y0_of = |s: usize| if s == 0 { y0_mm } else { y0_mm + (pgs[s].top_mm - raw0.top_mm) };
    let span_of = |s: usize| (pgs[s].h_mm - (pgs[s].bottom_mm + if s == 0 { 0.0 } else { push_bot }) - y0_of(s)).max(10.0);
    let sec_of = |y: f32| -> usize { (0..nsec).rev().find(|&i| starts[i] <= y + 0.01).unwrap_or(0) };
    // Whether the pages of the section are cut here: it has columns, or a section with columns
    // follows it on its last page
    let cuts: Vec<bool> = (0..nsec).map(|s| pgs[s].cols() > 1 || (s + 1..nsec).take_while(|&t| !new_page[t]).any(|t| pgs[t].cols() > 1)).collect();
    let marks = mark_lines(sheet);
    let room = note_room(sheet, &marks);
    let rows = table_rows(sheet);
    // (the box of a row starts `BASE_UP_MM` above the y a strip starts with)
    let atoms = atoms(sheet, &rows, &room, &|i| col_starts[i], &|y| span_of(sec_of(y)) + BASE_UP_MM);
    let sec_of_atom: Vec<usize> = atoms.iter().map(|a| sec_of(sheet.lines[a.lines[0]].y_mm)).collect();
    // The height of a heading row that is repeated on the next page (the pagination draws it)
    let repeated = |a: &Atom| match a.row {
        Some((t, r)) if r > 0 && sheet.header_tables.contains(&t) => rows.get(&(t, 0)).map_or(0.0, |b| b.1 - b.0),
        _ => 0.0,
    };
    let na = atoms.len();
    let mut strips: Vec<Strip> = Vec::new();
    let mut atom_strip: Vec<usize> = vec![0; na];
    // The height of each page (its paper), where the body of each starts in it, and how far down
    // its text was cut into columns
    let mut made: Vec<(f32, f32, f32)> = vec![(pgs[0].h_mm, y0_of(0), 0.0)];
    let mut top = y0_of(0);
    // Where the columns of a section end in their last page, when a continuous break ends it
    let mut region_end: Vec<Option<(usize, f32)>> = vec![None; nsec];
    let mut ai = 0usize;
    for s in 0..nsec {
        let from = ai;
        while ai < na && sec_of_atom[ai] == s {
            ai += 1;
        }
        let to = ai;
        if from == to {
            // no text: the section only passes on where the next one starts
            continue;
        }
        let (n, span, y0s) = (pgs[s].cols(), span_of(s), y0_of(s));
        let new_pages = |count: usize, made: &mut Vec<(f32, f32, f32)>| made.extend(std::iter::repeat_n((pgs[s].h_mm, y0s, 0.0), count));
        // Where the section begins
        if from > 0 && (new_page[s] || atoms[from].pages > 0) {
            new_pages(atoms[from].pages.max(1), &mut made);
            top = y0s;
        }
        let first_y = if s == 0 { y0_mm } else { starts[s].min(atoms[from].head) };
        let (sec_page, sec_strip) = (made.len() - 1, strips.len());
        if !cuts[s] {
            // (the pagination cuts from here on)
            let p = &mut made[sec_page];
            p.2 = p.2.min(top - BASE_UP_MM);
        }
        // The height of the notes the sections before this one put on the page it begins in
        let shared: f32 = (0..from).filter(|&i| strips[atom_strip[i]].page == sec_page).map(|i| atoms[i].room).sum();
        let mut col = 0usize;
        let mut at = from;
        while at < to {
            let y0 = if at == from { first_y } else { atoms[at].head };
            let page = made.len() - 1;
            let shared = if page == sec_page { shared } else { 0.0 };
            let cap = span - (top - y0s) - if n == 1 { repeated(&atoms[at]) } else { 0.0 };
            let end = if cuts[s] {
                let shy = shared > 0.0 || top > y0s + 0.01;
                column_end(&atoms, at, to, shy, &|k, notes| atoms[k].bottom - y0 > cap - foot_room(shared + notes) + 0.01)
            } else {
                (at + 1..to).find(|&k| atoms[k].pages > 0 || atoms[k].column).unwrap_or(to)
            };
            if end > at {
                strips.push(Strip { page, col, y0, top, sec: s, first: at });
                for k in &mut atom_strip[at..end] {
                    *k = strips.len() - 1;
                }
            }
            if !cuts[s] {
                // the pagination makes the pages of this stretch: it gets all the height it needs
                let low = atoms[at..end].iter().map(|a| a.bottom).fold(y0, f32::max);
                let h = &mut made.last_mut().unwrap().0;
                *h = h.max(top + low - y0 + 2.0 * LINE_MM);
            }
            at = end;
            if at == to {
                break;
            }
            if end > from && atoms[at].pages > 0 {
                new_pages(atoms[at].pages, &mut made);
                (col, top) = (0, y0s);
            } else if col + 1 < n {
                col += 1;
            } else {
                new_pages(1, &mut made);
                (col, top) = (0, y0s);
            }
        }
        if cuts[s] {
            for p in &mut made[sec_page..] {
                p.2 = p.0;
            }
        }
        // Balance the columns of the last page of a section that a continuous break ends
        let ends = s + 1 < nsec && !new_page[s + 1];
        let end_y = if s + 1 < nsec { starts[s + 1] } else { f32::MAX };
        let last_page = strips.last().unwrap().page;
        let lp_first = (sec_strip..strips.len()).find(|&k| strips[k].page == last_page).unwrap_or(sec_strip);
        if ends && n > 1 {
            let (gtop, gy0, g0) = (strips[lp_first].top, strips[lp_first].y0, strips[lp_first].first);
            let end_of = |k: usize| -> f32 { if k + 1 < to { atoms[k + 1].head } else { end_y } };
            let cap_max = span - (gtop - y0s) - foot_room(atoms[g0..to].iter().map(|a| a.room).sum::<f32>());
            let mut cap = ((end_y - gy0).max(0.0) / n as f32).max(1.0);
            // The first atom of each column when the columns are `cap` high
            let assign = |cap: f32| -> Vec<usize> {
                let mut out = Vec::new();
                let mut at = g0;
                while at < to {
                    out.push(at);
                    let y0 = if at == g0 { gy0 } else { atoms[at].head };
                    at = column_end(&atoms, at, to, false, &|k, _| end_of(k) - y0 > cap + 0.01);
                }
                out
            };
            let mut got = assign(cap);
            while got.len() > n && cap < cap_max {
                cap += 0.25;
                got = assign(cap);
            }
            if got.len() <= n {
                strips.truncate(lp_first);
                for (col, &a) in got.iter().enumerate() {
                    strips.push(Strip { page: last_page, col, y0: if a == g0 { gy0 } else { atoms[a].head }, top: gtop, sec: s, first: a });
                    let end = got.get(col + 1).copied().unwrap_or(to);
                    for k in &mut atom_strip[a..end] {
                        *k = strips.len() - 1;
                    }
                }
            }
            // The next section goes on below the tallest column
            let region = (lp_first..strips.len()).map(|k| strips.get(k + 1).map_or(end_y, |x| x.y0) - strips[k].y0).fold(0.0f32, f32::max);
            top = gtop + region;
            region_end[s] = Some((last_page, top));
        } else if ends {
            // one column: the next section goes on below the text
            let st = strips.last().unwrap();
            top = st.top + (end_y - st.y0);
        }
    }
    if strips.is_empty() {
        return;
    }
    // From the scroll's height to the page
    let mut base = vec![0.0f32; made.len()];
    for p in 1..made.len() {
        base[p] = base[p - 1] + made[p - 1].0;
    }
    let place = |y: f32, k: usize| -> f32 { base[strips[k].page] + strips[k].top + (y - strips[k].y0) };
    let dx = |k: usize| -> f32 { pgs[strips[k].sec].column_x(strips[k].col) };
    // The strip of a height that is measured as the y of a line is, and of an edge of a box
    let strip_of = |y: f32| strips.partition_point(|st| st.y0 <= y + 0.5).max(1) - 1;
    let box_strip = |y: f32| strips.partition_point(|st| st.y0 - BASE_UP_MM <= y + 0.05).max(1) - 1;
    // Where a strip ends, as an edge of a box
    let strip_end = |k: usize| strips.get(k + 1).map_or(f32::MAX, |st| st.y0 - BASE_UP_MM);
    // The stretch of a box from `a` down to `b`, cut where the strips end
    let pieces = |a: f32, b: f32| -> Vec<(usize, f32, f32)> {
        let mut k = box_strip(a);
        let mut out = vec![(k, a, b.min(strip_end(k).max(a)))];
        while b > strip_end(k) + 0.3 {
            k += 1;
            out.push((k, strips[k].y0 - BASE_UP_MM, b.min(strip_end(k))));
        }
        out
    };
    let mut line_strip: Vec<usize> = vec![0; sheet.lines.len()];
    for (a, &k) in atoms.iter().zip(&atom_strip) {
        for &li in &a.lines {
            line_strip[li] = k;
        }
    }
    for (line, &k) in sheet.lines.iter_mut().zip(&line_strip) {
        line.y_mm = place(line.y_mm, k);
        line.x0_mm += dx(k);
        for c in &mut line.cells {
            c.x_mm += dx(k);
        }
    }
    for (note, at) in sheet.notes.iter_mut().zip(&marks) {
        let Some(at) = *at else { continue };
        let k = line_strip[at];
        note.at_y = sheet.lines[at].y_mm;
        if pgs[strips[k].sec].cols() > 1 {
            note.col = Some(strips[k].col);
            note.x_mm = dx(k);
        }
    }
    let mut rules = Vec::with_capacity(sheet.rules.len());
    for r in std::mem::take(&mut sheet.rules) {
        let mut put = |k: usize, y1: f32, y2: f32| {
            rules.push(Rule { at: [r.at[0] + dx(k), place(y1, k), r.at[2] + dx(k), place(y2, k)], ..r });
        };
        let (y1, y2) = (r.at[1], r.at[3]);
        if (y1 - y2).abs() < 0.01 {
            let k = box_strip(y1);
            put(k, y1, y2);
            // The rule between two rows closes the table in the column before, too
            if k > 0 && (strips[k].y0 - BASE_UP_MM - y1).abs() < 1.0 {
                let between = atoms.get(strips[k].first).and_then(|a| a.row).is_some_and(|(t, r)| r > 0 && (rows[&(t, r)].0 - (strips[k].y0 - BASE_UP_MM)).abs() < 0.05);
                if between {
                    put(k - 1, y1, y2);
                }
            }
        } else if (r.at[0] - r.at[2]).abs() < 0.01 {
            for (k, a, b) in pieces(y1.min(y2), y1.max(y2)) {
                put(k, a, b);
            }
        } else {
            put(box_strip(y1.min(y2)), y1, y2);
        }
    }
    sheet.rules = rules;
    let mut fills = Vec::with_capacity(sheet.fills.len());
    for (at, c) in std::mem::take(&mut sheet.fills) {
        for (k, a, b) in pieces(at[1], at[1] + at[3]) {
            fills.push(([at[0] + dx(k), place(a, k), at[2], b - a], c.clone()));
        }
    }
    sheet.fills = fills;
    for rect in sheet.images.iter_mut().map(|i| &mut i.1).chain(sheet.inline_shapes.iter_mut().map(|i| &mut i.1)) {
        let k = box_strip(rect[1]);
        rect[1] = place(rect[1], k);
        rect[0] += dx(k);
    }
    for (_, x, y) in &mut sheet.anchors_at {
        let k = strip_of(*y);
        *y = place(*y, k);
        *x += dx(k);
    }
    for b in &mut sheet.cell_boxes {
        let k = box_strip(b.top_mm);
        b.top_mm = place(b.top_mm, k);
        b.x_mm += dx(k);
    }
    // The sections start where their first strip does (a section with no text: where the next does)
    let mut section_at = vec![f32::MAX; nsec];
    for s in (0..nsec).rev() {
        section_at[s] = match strips.iter().find(|st| st.sec == s) {
            Some(st) => base[st.page] + st.top - BASE_UP_MM,
            None => section_at.get(s + 1).copied().unwrap_or(f32::MAX),
        };
    }
    section_at[0] = 0.0;
    if many {
        for (at, _) in &mut sheet.sect_pages {
            if let Some(s) = starts.iter().position(|x| (x - *at).abs() < 0.01) {
                *at = section_at[s];
            }
        }
        for (ns, at) in sheet.num_sects.iter_mut().zip(&section_at) {
            ns.at = *at;
        }
    }
    sheet.breaks = (1..made.len()).map(|p| base[p] + made[p].1).collect();
    sheet.folded_pages = made.iter().zip(&base).filter(|(p, _)| p.2 > 0.0).map(|(p, b)| (*b, b + p.2)).collect();
    // The line between the columns of each section and page (`w:sep`): in the middle of the space
    // between two columns, as high as the text of the columns of that page
    for s in 0..nsec {
        if !(pgs[s].col_spec.sep && pgs[s].cols() > 1) {
            continue;
        }
        let n = pgs[s].cols();
        let span = span_of(s);
        let mut pages_of: Vec<usize> = strips.iter().filter(|st| st.sec == s).map(|st| st.page).collect();
        pages_of.dedup();
        for (pi, &pgn) in pages_of.iter().enumerate() {
            let in_page: Vec<(usize, f32)> = sheet.lines.iter().zip(&line_strip).filter(|(_, k)| strips[**k].sec == s && strips[**k].page == pgn).map(|(l, k)| (strips[*k].col, l.y_mm)).collect();
            // (the lines hold the y of their baseline; the line between the columns runs from the top
            // of the first line to the foot of the last one, `BASE_UP_MM` above and 2 mm below it)
            let top = strips.iter().find(|st| st.sec == s && st.page == pgn).map(|st| base[pgn] + st.top - BASE_UP_MM).unwrap_or(0.0);
            for j in 0..n - 1 {
                // The line stands where the column to the right has text
                let Some(bottom) = in_page.iter().filter(|(c, _)| *c > j).map(|(_, y)| *y).reduce(f32::max) else { continue };
                let x = pgs[s].column_x(j) + pgs[s].column_measure_at(j) + pgs[s].column_gap_after(j) / 2.0;
                let full = match region_end[s] {
                    _ if pi + 1 < pages_of.len() => top + span + BASE_UP_MM,
                    Some((rp, end)) if rp == pgn => base[pgn] + end - BASE_UP_MM,
                    _ => bottom + 2.0,
                };
                sheet.rules.push(Rule { at: [x, top, x, full.min(top + span + BASE_UP_MM)], pt: 0.5, rgb: None, dash: 0 });
            }
        }
    }
}

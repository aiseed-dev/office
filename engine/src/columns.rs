//! Folding the text into columns (`w:cols`, ECMA-376 17.6.4).
//!
//! The layout sets the text as one long strip. Here the strip is cut into columns, with the rules
//! a page has at its foot: a table row stays whole when a column can hold it, a paragraph leaves no
//! single line behind (`w:widowControl`), a heading stays with what follows (`w:keepNext`), and
//! the lines of a `w:keepLines` paragraph stay together. The pages that hold columns are decided
//! here, and the pagination takes them as they are ([`Sheet::folded_pages`]).

use crate::*;

mod fold;
mod place;

use fold::{fold, Sections};
use place::Places;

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
    /// The strip's height that stands at the top of the column when the column starts here (the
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
    /// The height of the heading row that is repeated above it when it begins a page (the
    /// pagination draws the row)
    heading_above: f32,
}

/// The top and the bottom of each table row: (the table, the row)
type Rows = std::collections::BTreeMap<(usize, usize), (f32, f32)>;

/// The top and the bottom of each table row of the body. The box of a merged cell reaches over
/// the rows below, so a row ends where the next one begins
fn table_rows(sheet: &Sheet) -> Rows {
    let mut m = Rows::default();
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
/// height of the strip
fn atoms(sheet: &Sheet, rows: &Rows, room: &[f32], starts_column: &dyn Fn(usize) -> bool, tallest: &dyn Fn(f32) -> f32) -> Vec<Atom> {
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
            heading_above: match row {
                Some((t, r)) if r > 0 && sheet.header_tables.contains(&t) => rows.get(&(t, 0)).map_or(0.0, |b| b.1 - b.0),
                _ => 0.0,
            },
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

pub fn fold_columns(sheet: &mut Sheet, pg: &PageSetup, y0_mm: f32) {
    fold_columns_at(sheet, pg, y0_mm, &[]);
}

/// **Folds the strip into the columns of each section** (`w:cols` of each `w:sectPr`,
/// ECMA-376 17.6.4). A section that starts a page begins at its top; a continuous section
/// (17.6.22) begins in the same page below the section before it, and the columns of a section
/// that a continuous break ends are balanced, each as high as the text needs (the last page of
/// the section is balanced, the pages before are full). Each section has the number, widths and
/// gaps of columns of its own, and the line between them (`w:sep`) is drawn for that section only.
///
/// A paragraph in `col_breaks` starts in the next column (the next page after the last column);
/// with one column it starts a new page, as in Word. A document without columns stays one strip,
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
    let sects = Sections::new(sheet, pg0, y0_mm);
    let marks = mark_lines(sheet);
    let room = note_room(sheet, &marks);
    let rows = table_rows(sheet);
    // (the box of a row starts `BASE_UP_MM` above the y a strip starts with)
    let atoms = atoms(sheet, &rows, &room, &|i| col_starts[i], &|y| sects.height(sects.at(y)) + BASE_UP_MM);
    let folded = fold(&sects, &atoms, &|a| sects.at(sheet.lines[a.lines[0]].y_mm));
    if !folded.strips.is_empty() {
        Places::new(&sects, &folded).move_all(sheet, &atoms, &rows, &marks);
    }
}

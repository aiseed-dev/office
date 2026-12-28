//! Reuse of the lines of the blocks that were not edited.
//!
//! The layout (`layout_pass`) walks the blocks in order, carrying a few numbers from one block
//! to the next (the height, the numbering of lists and notes, the offset in the body text).
//! What a block adds to the sheet depends on the block and on those numbers only, and its
//! heights are counted from where it starts. So when a block and the numbers it starts with are
//! the same as in an earlier layout, the lines that layout made for it can be put in again,
//! moved down by the difference of the heights and along by the difference of the offsets.
//! That is what a key in a long document needs: only the blocks around the edit are set again.
//!
//! The reuse is by data: a block is taken from the earlier layout only when the caller says it
//! is equal to the block that was laid out there, and the numbers carried in are equal to the
//! ones it was laid out with. Anything this does not know how to move (floating drawings,
//! sections, a vertical page, ...) makes the block not reusable, and it is laid out again.

use crate::doc::*;
use crate::layout::NoteCount;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The numbers the layout carries from block to block (everything but the height and the
/// offset in the body)
#[derive(Clone, PartialEq)]
pub(crate) struct Carry {
    pub counters: Vec<usize>,
    pub outline_counts: [u32; 10],
    pub last_list_id: Option<u32>,
    pub parked: BTreeMap<u32, (Vec<usize>, Vec<ListKind>)>,
    pub list_interrupted: bool,
    pub list_counts: crate::layout::CellCounts,
    pub kinds: Vec<ListKind>,
    pub table_no: usize,
    pub note_no: NoteCount,
    pub first_para_of_doc: bool,
    pub prev_after: f32,
}

/// What a block can see of what was laid out before it, besides [`Carry`]
#[derive(Clone)]
pub(crate) struct Env {
    pub carry: Carry,
    pub lines_empty: bool,
    /// The height above the last page break
    pub brk_rel: Option<f32>,
    /// The height below the last line of the body
    pub body_rel: Option<f32>,
}

fn near(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a - b).abs() < 0.002,
        _ => false,
    }
}

impl Env {
    /// Whether what is not in [`Carry`] is the same
    pub fn rest_same(&self, lines_empty: bool, brk_rel: Option<f32>, body_rel: Option<f32>) -> bool {
        self.lines_empty == lines_empty && near(self.brk_rel, brk_rel) && near(self.body_rel, body_rel)
    }
}

/// The lengths of the lists of a sheet, taken before a block
#[derive(Clone, Copy)]
pub(crate) struct Marks {
    lines: usize,
    breaks: usize,
    rules: usize,
    fills: usize,
    header_tables: usize,
    keep_rows: usize,
    cell_boxes: usize,
    images: usize,
    inline_shapes: usize,
    /// The lists a block that can be reused does not touch
    other: [usize; 13],
}

impl Marks {
    pub fn of(s: &Sheet) -> Marks {
        // Every field is named, so that a field added to `Sheet` has to be decided here
        let Sheet {
            lines, vertical: _, vert_x, vert_w, vert_lh, breaks, folded_pages: _, rules, fills, header_tables, keep_rows,
            roomy_rows: _, odf_source: _, base_font: _, cell_boxes, images, inline_shapes, float_images, anchors_at,
            anchor_keep, anchor_line_h, anchor_para_h, box_sizes: _, covers: _, notes, end_notes: _, sect_pages, sect_hfs, sect_hf_keys,
            num_sects, page_start: _,
        } = s;
        Marks {
            lines: lines.len(),
            breaks: breaks.len(),
            rules: rules.len(),
            fills: fills.len(),
            header_tables: header_tables.len(),
            keep_rows: keep_rows.len(),
            cell_boxes: cell_boxes.len(),
            images: images.len(),
            inline_shapes: inline_shapes.len(),
            other: [
                vert_x.len(), vert_w.len(), vert_lh.len(), float_images.len(), anchors_at.len(), anchor_keep.len(),
                anchor_line_h.len(), anchor_para_h.len(), notes.len(), sect_pages.len(), sect_hfs.len(),
                sect_hf_keys.len(), num_sects.len(),
            ],
        }
    }

    /// Whether a block that was laid out between `self` and `now` left the lists it does not
    /// know alone
    pub fn untouched(&self, now: &Marks) -> bool {
        self.other == now.other
            && now.lines >= self.lines
            && now.breaks >= self.breaks
            && now.rules >= self.rules
            && now.fills >= self.fills
            && now.header_tables >= self.header_tables
            && now.keep_rows >= self.keep_rows
            && now.cell_boxes >= self.cell_boxes
            && now.images >= self.images
            && now.inline_shapes >= self.inline_shapes
    }
}

/// What a block added to the sheet
#[derive(Clone, Default)]
pub(crate) struct Delta {
    lines: Vec<Line>,
    breaks: Vec<f32>,
    rules: Vec<Rule>,
    fills: Vec<([f32; 4], String)>,
    header_tables: Vec<usize>,
    keep_rows: Vec<(usize, usize)>,
    cell_boxes: Vec<CellBox>,
    images: Vec<(Arc<Vec<u8>>, [f32; 4], Option<[f32; 4]>)>,
    inline_shapes: Vec<crate::InlineShape>,
}

impl Delta {
    pub fn since(s: &Sheet, m: &Marks) -> Delta {
        Delta {
            lines: s.lines[m.lines..].to_vec(),
            breaks: s.breaks[m.breaks..].to_vec(),
            rules: s.rules[m.rules..].to_vec(),
            fills: s.fills[m.fills..].to_vec(),
            header_tables: s.header_tables[m.header_tables..].to_vec(),
            keep_rows: s.keep_rows[m.keep_rows..].to_vec(),
            cell_boxes: s.cell_boxes[m.cell_boxes..].to_vec(),
            images: s.images[m.images..].to_vec(),
            inline_shapes: s.inline_shapes[m.inline_shapes..].to_vec(),
        }
    }

    /// Put the lines in again, `dy` mm lower and `dbyte` bytes further into the body
    pub fn apply(&self, s: &mut Sheet, dy: f32, dbyte: isize) {
        let shift = |v: usize| (v as isize + dbyte) as usize;
        for l in &self.lines {
            let mut l = l.clone();
            l.y_mm += dy;
            if l.cell.is_none() {
                l.byte0 = shift(l.byte0);
                if l.para0 != usize::MAX {
                    l.para0 = shift(l.para0);
                }
            }
            s.lines.push(l);
        }
        s.breaks.extend(self.breaks.iter().map(|b| b + dy));
        s.rules.extend(self.rules.iter().map(|r| {
            let mut r = *r;
            r.at[1] += dy;
            r.at[3] += dy;
            r
        }));
        s.fills.extend(self.fills.iter().map(|(at, c)| {
            let mut at = *at;
            at[1] += dy;
            (at, c.clone())
        }));
        s.header_tables.extend(self.header_tables.iter().copied());
        s.keep_rows.extend(self.keep_rows.iter().copied());
        s.cell_boxes.extend(self.cell_boxes.iter().map(|b| {
            let mut b = *b;
            b.top_mm += dy;
            b
        }));
        s.images.extend(self.images.iter().map(|(d, r, f)| {
            let mut r = *r;
            r[1] += dy;
            let f = f.map(|mut f| {
                f[1] += dy;
                f
            });
            (d.clone(), r, f)
        }));
        s.inline_shapes.extend(self.inline_shapes.iter().map(|(x, r, parts)| {
            let mut r = *r;
            r[1] += dy;
            (x.clone(), r, parts.clone())
        }));
    }
}

/// One block as it was laid out: what it started with, what it carried on, what it added
pub struct BlockRec {
    pub(crate) env: Env,
    pub(crate) after: Carry,
    pub(crate) y_before: f32,
    pub(crate) dy: f32,
    pub(crate) byte_before: usize,
    pub(crate) dbyte: usize,
    pub(crate) delta: Delta,
}

/// The blocks of a layout that can be put in again, by block number
#[derive(Default)]
pub struct LayoutMemo {
    pub(crate) recs: Vec<Option<Arc<BlockRec>>>,
    /// How many blocks of this layout were put in again from the earlier one
    pub replayed: usize,
    /// The scripts the text of each block needs a face for ([`crate::font::script_mask`]), by
    /// block number: the next layout takes them for the blocks it keeps
    pub scripts: Vec<u8>,
}

impl LayoutMemo {
    /// How many blocks have lines to reuse
    pub fn reusable(&self) -> usize {
        self.recs.iter().filter(|r| r.is_some()).count()
    }
}

/// Which blocks of this layout are the blocks of the earlier one
#[derive(Clone, Copy)]
pub struct Reuse<'a> {
    pub memo: &'a LayoutMemo,
    /// Blocks `0..head` are the earlier layout's blocks `0..head`
    pub head: usize,
    /// Blocks `new_tail..` are the earlier layout's blocks `old_tail..`
    pub new_tail: usize,
    pub old_tail: usize,
}

impl Reuse<'_> {
    pub fn old_index(&self, bi: usize) -> Option<usize> {
        if bi < self.head {
            Some(bi)
        } else if bi >= self.new_tail {
            Some(bi - self.new_tail + self.old_tail)
        } else {
            None
        }
    }
}

/// What `layout_pass` needs to reuse blocks and to keep the records of its own run
pub(crate) struct MemoRun<'a> {
    pub reuse: Option<Reuse<'a>>,
    pub out: Vec<Option<Arc<BlockRec>>>,
    pub replayed: usize,
}

/// Whether the blocks of this document can be put in again from an earlier layout at all
pub fn reusable_document(doc: &Document) -> bool {
    if doc.vertical || doc.odf_source {
        return false;
    }
    // A line grid, a character grid or a section changes what a height means
    let grid = |p: &PageSetup| p.line_pitch_pt > 0.0 || p.char_grid;
    if doc.page.as_ref().is_some_and(grid) {
        return false;
    }
    let mut anchors = false;
    for b in &doc.blocks {
        match b {
            Block::Para(p) => {
                if p.sect.is_some() || !p.anchors.is_empty() || !p.images_new.is_empty() || p.dropcap || p.dropcap_odf.is_some() {
                    return false;
                }
            }
            Block::Table(t) => {
                if t.float_y_mm.is_some() {
                    return false;
                }
                for p in t.all_paragraphs() {
                    if !p.anchors.is_empty() || !p.images_new.is_empty() {
                        anchors = true;
                    }
                }
            }
        }
    }
    !anchors
}

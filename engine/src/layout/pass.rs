//! One run over the blocks of a document that sets them in lines ([`super::layout`]).
//!
//! [`Pass`] holds what goes from block to block: the sheet that is made, the height it has come to,
//! the numbers of the lists and notes, and the drawings the text goes around. A paragraph is set
//! in three steps: what it looks like and how wide it is ([`Pass::para`]), its text broken into
//! lines ([`Pass::break_lines`]), and each line put in its place ([`Pass::line`]).
use super::*;
use crate::layout_memo::{BlockRec, Carry, Delta, Env, Marks, MemoRun};
use crate::wrap::{self, Ctx, Float, Hints, Slot, WrapPlan};
use std::borrow::Cow;

/// One run of [`layout`]. `hint` holds the floating drawings of an earlier run, `seen` collects
/// the ones of this run
pub(super) fn layout_pass(doc: &Document, m: &Metrics, frame: &Frame, hint: &Hints, seen: &mut Hints, memo: Option<&mut MemoRun>) -> Sheet {
    let _rules = crate::font::line_rules(doc);
    let box_sizes = wrap::text_box_sizes(doc, m);
    let mut pass = Pass::new(doc, m, frame, hint, seen, &box_sizes);
    let mut records = memo.map(|run| {
        run.out = vec![None; doc.blocks.len()];
        Records { run, open: None }
    });
    for (bi, block) in doc.blocks.iter().enumerate() {
        if records.as_mut().is_some_and(|r| r.put_in_again(&mut pass, bi)) {
            continue;
        }
        if let Some(title) = title_above(block) {
            pass.block(bi, &title);
        }
        pass.block(bi, block);
    }
    if let Some(r) = &mut records {
        r.close(&pass);
    }
    layout_notes(doc, m, frame, &mut pass.sheet);
    pass.sheet
}

/// **The title of a table is laid out as a paragraph above it** (`.題` before
/// `|===` or `table::`, kept in `Table::title`). The paragraph has the style of a
/// block title (`ブロックの題`) and stays with the table's first row. It shares the block
/// number of its table, adds nothing to the byte offsets and its lines are not body
/// lines, so the caret and the numbering of the blocks and cells do not move.
/// A floating table keeps no title above it (docx tables have none)
fn title_above(block: &Block) -> Option<Block> {
    let Block::Table(t) = block else { return None };
    let title = t.title.as_deref().filter(|s| t.float_y_mm.is_none() && !s.trim().is_empty())?;
    Some(Block::Para(match &t.title_para {
        Some(p) if p.runs.iter().map(|r| r.text.as_str()).collect::<String>() == title => (**p).clone(),
        _ => Paragraph::for_table_title(title),
    }))
}

/// Blocks that were laid out before are put in again ([`crate::layout_memo`]), and each block that
/// is laid out now gets a record for the next time. The record is taken when the next block starts
struct Records<'a, 'r> {
    run: &'a mut MemoRun<'r>,
    open: Option<Open>,
}

/// The block that is being laid out, and how things stood when it began
struct Open {
    bi: usize,
    env: Env,
    trivial: bool,
    marks: Marks,
    y: f32,
    byte: usize,
}

impl Records<'_, '_> {
    /// Puts block `bi` in again when it is the same as in the earlier layout. If not, its record begins
    fn put_in_again(&mut self, pass: &mut Pass<'_>, bi: usize) -> bool {
        self.close(pass);
        let sheet = &pass.sheet;
        let (lines_empty, brk_rel) = (sheet.lines.is_empty(), sheet.breaks.last().map(|b| pass.y - b));
        let body_rel = sheet.lines.iter().rev().find(|l| l.from_body).map(|l| pass.y - l.y_mm);
        let trivial = pass.trivial();
        let rec = self.run.reuse.filter(|_| trivial).and_then(|r| r.old_index(bi).and_then(|o| r.memo.recs.get(o).cloned().flatten()));
        if let Some(rec) = rec.filter(|rec| pass.carries(&rec.env.carry) && rec.env.rest_same(lines_empty, brk_rel, body_rel)) {
            rec.delta.apply(&mut pass.sheet, pass.y - rec.y_before, pass.byte as isize - rec.byte_before as isize);
            pass.take_up(&rec.after);
            pass.y += rec.dy;
            pass.byte += rec.dbyte;
            self.run.out[bi] = Some(rec);
            self.run.replayed += 1;
            return true;
        }
        let env = Env { carry: pass.carry(), lines_empty, brk_rel, body_rel };
        self.open = Some(Open { bi, env, trivial, marks: Marks::of(&pass.sheet), y: pass.y, byte: pass.byte });
        false
    }

    /// Takes the record of the block that was laid out last
    fn close(&mut self, pass: &Pass<'_>) {
        let Some(o) = self.open.take() else { return };
        if o.trivial && pass.trivial() && o.marks.untouched(&Marks::of(&pass.sheet)) {
            self.run.out[o.bi] = Some(std::sync::Arc::new(BlockRec {
                env: o.env,
                after: pass.carry(),
                y_before: o.y,
                dy: pass.y - o.y,
                byte_before: o.byte,
                dbyte: pass.byte - o.byte,
                delta: Delta::since(&pass.sheet, &o.marks),
            }));
        }
    }
}

/// The run: what it reads, and what goes from block to block
struct Pass<'a> {
    doc: &'a Document,
    m: &'a Metrics<'a>,
    frame: &'a Frame,
    hint: &'a Hints,
    seen: &'a mut Hints,
    box_sizes: &'a std::collections::HashMap<String, wrap::BoxSize>,
    /// The size of a run that states none
    base: f32,
    /// The paper of each block's section. Empty when the document has one section: the width of
    /// the lines is the frame's then
    sect_geo: Vec<PageSetup>,
    uneven_any: bool,

    sheet: Sheet,
    /// Where the next line goes (mm down the continuous sheet)
    y: f32,
    /// The offset of the next paragraph in the body text (the paragraphs joined by `\n`)
    byte: usize,
    nums: Numbers,
    /// Notes are numbered **in the order they stand in the document**, those in tables too
    notes: NoteCount,
    table_no: usize,
    uneven: Uneven,
    first_para: bool,
    /// The space after the paragraph above (mm), kept so that the next
    /// paragraph's space before overlaps it instead of adding to it
    /// ([`space_between_mm`])
    space_after: f32,
    /// The block above is a floating table: an empty paragraph after it takes no room
    after_float: bool,
    /// **A floating table the text goes beside**: its foot, its left and its right edge.
    /// Paragraphs above that foot are set in the width that is left
    beside: Option<(f32, f32, f32)>,
    /// The band (top, bottom) a wide floating table takes on the page. Text
    /// goes on above it and moves below it, not beside it
    band: Option<(f32, f32)>,
    /// The floating drawings text wraps around (see [`crate::wrap`])
    floats: Vec<Float>,
    /// To compute the floats of a drawing that counts from its own line (first run only)
    late: Option<Ctx<'a>>,
}

/// The page a block stands on
#[derive(Clone, Copy)]
struct Place {
    bi: usize,
    pg: Option<PageSetup>,
    /// The width of its column
    width: f32,
    /// The pitch of the line grid (pt), 0 without one
    pitch: f32,
    /// What the character grid adds to each letter (mm)
    char_gap: f32,
    uneven: Option<UnevenAt>,
}

/// Columns of different widths (ECMA-376 17.6.4): the column the paragraph begins in, the height
/// the columns are counted from, and the room of this column and of the next ones
type UnevenAt = (PageSetup, usize, f32, f32, f32);

/// A paragraph about to be set, with its measures (mm)
struct ParaAt<'p> {
    place: Place,
    look: ParaLook<'p>,
    /// The space above it that is laid, and what is left of it at the head of a page
    above: f32,
    page_head: f32,
    left: f32,
    right: f32,
    /// The width of its lines, and the least there can be
    measure: f32,
    em: f32,
}

/// The dropped capital, all 0 without one: the bytes of its letters, how far it moves the text
/// beside it, and the lines it covers (0 when the file does not say)
#[derive(Clone, Copy, Default)]
struct Cap {
    len: usize,
    shift: f32,
    lines: usize,
}

/// A paragraph broken into lines
struct Broken {
    measure: f32,
    cap: Cap,
    /// The paragraph without its dropped capital
    rest: Option<Paragraph>,
    /// The stretches beside floating drawings, one for each line
    slots: Option<Vec<Slot>>,
    first_indent: f32,
    /// How far the lines above its drawings moved them down
    anchor_shift: f32,
    /// The top of the page body the paragraph's first line stands on
    page_top: f32,
}

/// The lines of a paragraph while they are put in place
struct Lines<'l> {
    p: &'l ParaAt<'l>,
    b: &'l Broken,
    /// The paragraph, without its dropped capital
    text: &'l Paragraph,
    n: usize,
    /// The pictures that stand in each line
    pics: Vec<Vec<(usize, usize)>>,
    /// The drawings counted from a line of their own (not the first): anchor index and line number
    late: Vec<(usize, usize)>,
    /// The row the last line stands in
    row_y: f32,
    /// How far the first line moved down under a drawing, and what the page keeps of it above its top
    pushed: f32,
    page_push: f32,
    /// What an odt's line spacing adds to the line above
    extra: Option<f32>,
}

/// One line and its measures (mm)
struct LineAt<'l> {
    no: usize,
    /// The paragraph as this line sees it (see [`line_alone`])
    look: ParaLook<'l>,
    left: f32,
    /// Of the first line
    indent: f32,
    measure: f32,
    cap_shift: f32,
    /// The height of a line of text, and what its text has above and below the baseline
    lh: f32,
    up: f32,
    down: f32,
    /// The height of its pictures above the baseline, and what they add below the text
    pic: f32,
    pic_below: f32,
    /// A picture and nothing else
    lone: bool,
    /// A line of an odt with a spacing under 100%: it does go over the line above
    squeezed: bool,
    /// The height of the text's face
    natural: f32,
    /// Of a picture alone: the line's height and the picture's top in it
    lone_line: Option<(f32, f32)>,
    /// Of a picture beside text: the line's height and how far its content moves down
    mixed_line: Option<(f32, f32)>,
    /// What the text of such a line stands higher than on a grid line of its own
    rise: f32,
}

impl ParaLook<'_> {
    /// The height of its lines
    fn lh(&self) -> f32 {
        lh_of(self.para, self.frame, self.base, self.pfont, self.pitch)
    }

    /// The same without the line grid
    fn lh_off_grid(&self) -> f32 {
        lh_of(self.para, self.frame, self.base, self.pfont, 0.0)
    }

    /// From one line of the body to the next
    fn step(&self, doc: &Document) -> f32 {
        lh_body(doc, self.para, self.frame, self.base, self.pfont, self.pitch)
    }

    fn dip(&self, size_pt: f32) -> f32 {
        dip_of(self.para, self.frame, self.base, self.pfont, size_pt, self.pitch)
    }

    /// The largest letter of a line (pt)
    fn size_of(&self, cells: &[Cell]) -> f32 {
        let size = largest(cells);
        if size > 0.0 { size } else { self.base * para_scale(self.para) }
    }

    /// What the text has below its baseline
    fn descent(&self) -> f32 {
        crate::font::line_foot_em(self.pfont).map(|e| e * self.base * PT_TO_MM).unwrap_or(self.base * 0.2 * PT_TO_MM)
    }

    /// The largest letter there can be, in mm
    fn em_max(&self) -> f32 {
        self.para.runs.iter().filter_map(|r| r.size_pt).fold(self.base, f32::max) * PT_TO_MM
    }
}

fn largest(cells: &[Cell]) -> f32 {
    cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max)
}

fn pictures(p: &Paragraph) -> impl Iterator<Item = &InlineImage> {
    p.images.iter().chain(p.images_new.iter())
}

fn is_blank(p: &Paragraph) -> bool {
    p.runs.iter().all(|r| r.text.trim().is_empty())
}

/// **A paragraph that only ends a section draws no borders.** One that holds a `w:sectPr` and no
/// text is the mark of the section's end: Word and LibreOffice make no line of it. Checked with
/// five small docx files:
///
///   empty + borders                        → drawn
///   empty + borders + end of a section     → **not drawn**
///   text + borders                         → drawn
///   text + borders + end of a section      → drawn
///   empty + borders + continuous section   → **not drawn**
fn only_ends_section(p: &Paragraph) -> bool {
    p.sect.is_some() && is_blank(p)
}

/// A floating drawing that stands in the middle of its paragraph and counts its vertical
/// position from the line that holds it
fn is_late_anchor(para: &Paragraph, a: &str) -> bool {
    para.anchor_offs.get(a).is_some_and(|o| *o > 0) && wrap::from_line(a)
}

/// The numbers from block to block
impl<'a> Pass<'a> {
    fn new(
        doc: &'a Document, m: &'a Metrics<'a>, frame: &'a Frame, hint: &'a Hints, seen: &'a mut Hints,
        box_sizes: &'a std::collections::HashMap<String, wrap::BoxSize>,
    ) -> Pass<'a> {
        let sect_geo = section_geometry(doc);
        let mut sheet = Sheet {
            box_sizes: box_sizes.clone(),
            covers: hint.covers.clone(),
            odf_source: doc.odf_source,
            base_font: doc.font.clone(),
            page_start: doc.page_start,
            ..Sheet::default()
        };
        if let Some(first) = sect_geo.first() {
            // It stands **at 0**, not at the top margin: what asks for the paper above the margin
            // would find no section, and the first page got the paper of the last one
            sheet.sect_pages.push((0.0, *first));
            sheet.sect_hfs.push(section_hf_at(doc, 0));
            sheet.sect_hf_keys.push(section_hf_key_at(doc, 0));
            sheet.num_sects.push(NumSect {
                at: 0.0,
                start: section_hf_at(doc, 0).and_then(|h| h.page_start),
                fmt: first.page_fmt,
                new_page: true,
                page: *first,
            });
        }
        // A block set at the width of the column it falls in cannot be put in again at another y
        let uneven_any = sect_geo.iter().any(|g| g.uneven_columns()) || doc.page.is_some_and(|p| p.uneven_columns());
        Pass {
            doc, m, frame, hint, seen, box_sizes,
            base: doc.base_pt(),
            sect_geo, uneven_any, sheet,
            y: frame.y0_mm,
            byte: 0,
            nums: Numbers::default(),
            notes: NoteCount::of(doc),
            table_no: 0,
            uneven: Uneven::default(),
            first_para: true,
            space_after: 0.0,
            after_float: false,
            beside: None,
            band: None,
            floats: Vec::new(),
            late: None,
        }
    }

    fn carry(&self) -> Carry {
        let n = &self.nums;
        Carry {
            counters: n.counters.clone(),
            outline_counts: n.outline_counts,
            last_list_id: n.last_list_id,
            parked: n.parked.clone(),
            list_interrupted: n.list_interrupted,
            list_counts: n.list_counts.clone(),
            kinds: n.kinds.clone(),
            table_no: self.table_no,
            note_no: self.notes,
            first_para_of_doc: self.first_para,
            prev_after: self.space_after,
        }
    }

    /// Whether [`Pass::carry`] is `c`, without a copy of the numbers
    fn carries(&self, c: &Carry) -> bool {
        let n = &self.nums;
        c.counters == n.counters
            && c.outline_counts == n.outline_counts
            && c.last_list_id == n.last_list_id
            && c.parked == n.parked
            && c.list_interrupted == n.list_interrupted
            && c.list_counts == n.list_counts
            && c.kinds == n.kinds
            && c.table_no == self.table_no
            && c.note_no == self.notes
            && c.first_para_of_doc == self.first_para
            && c.prev_after == self.space_after
    }

    fn take_up(&mut self, c: &Carry) {
        let n = &mut self.nums;
        n.counters = c.counters.clone();
        n.outline_counts = c.outline_counts;
        n.last_list_id = c.last_list_id;
        n.parked = c.parked.clone();
        n.list_interrupted = c.list_interrupted;
        n.list_counts = c.list_counts.clone();
        n.kinds = c.kinds.clone();
        self.table_no = c.table_no;
        self.notes = c.note_no;
        self.first_para = c.first_para_of_doc;
        self.space_after = c.prev_after;
    }

    /// Nothing but the numbers goes on to the next block
    fn trivial(&self) -> bool {
        !self.uneven_any && !self.after_float && self.beside.is_none() && self.band.is_none() && self.floats.is_empty() && self.late.is_none()
    }

    fn block(&mut self, bi: usize, block: &Block) {
        let place = self.place(bi, block);
        match block {
            Block::Para(p) => self.para(&place, p),
            Block::Table(t) => self.table(&place, t),
        }
    }

    /// The page of a block. A section can have another paper and other margins, so the text is
    /// broken anew for its width
    fn place(&mut self, bi: usize, block: &Block) -> Place {
        let of_section = self.sect_geo.get(bi).copied();
        let mut uneven = None;
        let width = match of_section.or(self.doc.page.filter(|p| p.uneven_columns())) {
            // Columns of different widths: the paragraph starts at the width of the column its
            // first line falls in (the columns are counted from the last break of a page); the
            // lines after the end of a column are set again at the width of the next one
            Some(pg) if pg.uneven_columns() => {
                let (k, y0, cap, span) = self.uneven.column(&self.sheet, self.doc, block, &pg, (self.frame.y0_mm, self.y, self.base), self.byte);
                uneven = Some((pg, k, y0, cap, span));
                pg.column_measure_at(k)
            }
            Some(pg) => pg.column_measure_mm(),
            None => self.frame.measure_mm,
        };
        let pg = of_section.or(self.doc.page);
        // **A character grid adds the same room to each letter**: `w:charSpace` / 4096 pt
        // (measured in PDFs of Word). Letters of 10.5pt step 10.6pt, 40 to a line, and those of
        // 12pt step 12.1pt; it is negative in a court's form, 11.95pt
        let char_gap = match pg {
            Some(pg) if pg.char_grid => pg.char_space_pt * PT_TO_MM,
            _ => 0.0,
        };
        Place { bi, pg, width, pitch: pg.map_or(0.0, |pg| pg.line_pitch_pt), char_gap, uneven }
    }

    fn table(&mut self, at: &Place, table: &Table) {
        let doc = self.doc;
        if doc.odf_source {
            cover_pages(&mut self.sheet, self.frame, at.pg);
        }
        // The overlap is measured between paragraphs, so a table
        // ends the run and the next paragraph keeps its own space
        self.space_after = 0.0;
        // It stands below a floating table that had text beside it
        if let Some((foot, _, _)) = self.beside.take() {
            self.y = self.y.max(foot);
        }
        if let Some((_, foot)) = self.band.take() {
            self.y = self.y.max(foot);
        }
        // A floating table is moved by its `w:tblpY` (up when it is negative)
        let top = self.y + table.float_y_mm.unwrap_or(0.0);
        let own: f32 = table.col_mm.iter().sum();
        let narrow = table.float_y_mm.is_some() && own > 0.5 && own < at.width * 0.85;
        // **The table is as wide as its own section's text area.**
        // A section can set its own margins (`w:pgMar`, ECMA-376
        // 17.6.11), and a table given a width in percent
        // (`w:tblW w:type="pct"`, 17.4.64) is measured against
        // them. Passing the document's frame here made the body
        // tables of the business plan e22e6b47 7% too wide,
        // because its first section has 54pt margins and the
        // body sections 72pt (2026-09-22)
        let frame = Frame {
            measure_mm: if narrow { own } else { at.width },
            line_height_mm: self.frame.line_height_mm,
            y0_mm: if narrow { 0.0 } else { self.frame.y0_mm },
        };
        // **A narrow floating table has text beside it.** It is set by itself and moved to its
        // place across (`w:tblpXSpec`). The height does not go on: the paragraphs after it stand
        // beside it, and `beside` tells them where it ends
        let mut apart = Sheet::default();
        let sheet = if narrow { &mut apart } else { &mut self.sheet };
        let foot = layout_table(table, self.m, &frame, top, sheet, self.table_no, doc.hyphenate,
                                &mut self.notes, self.base, doc, at.pitch, doc.compress_punct, at.char_gap,
                                &mut self.nums.list_counts);
        if narrow {
            let room = at.width - own;
            let dx = match table.float_x {
                Some(FloatX::Right) => room,
                Some(FloatX::Center) => room / 2.0,
                Some(FloatX::At(x)) => x.min(room),
                _ => 0.0,
            }
            .max(0.0);
            copy_onto(apart, dx, 0.0, &mut self.sheet);
            self.beside = Some((foot - BASE_UP_MM, dx, dx + own));
        } else if table.float_y_mm.is_some_and(|d| d > 0.5) {
            // A floating table set down from where it is anchored
            // (`w:tblpY`) takes no room in the flow; the text after it
            // goes on from here and moves below it when it reaches it
            self.band = Some((top, foot));
        } else {
            self.y = foot;
        }
        self.after_float = table.float_y_mm.is_some();
        self.table_no += 1;
    }
}

/// A paragraph: its look, its measures, and what stands around its lines
impl<'a> Pass<'a> {
    fn para(&mut self, at: &Place, para: &Paragraph) {
        let doc = self.doc;
        if std::mem::take(&mut self.after_float) && !doc.odf_source && takes_no_room(para) {
            // It is a line all the same, for the offsets and the caret
            let line = self.body_line(para, Vec::new(), 0.0);
            self.sheet.lines.push(line);
            self.byte += para.text_len() + 1;
            return;
        }
        // The paragraph style states the size and the face of the runs that state none
        let base = doc.style_pt(para.style_id.as_deref()).unwrap_or(self.base);
        let pfont = doc.style_font(para.style_id.as_deref()).or_else(|| doc.font.clone());
        self.page_break_before(para);
        let (above, page_head) = self.space_above(at, para, base);
        let top = self.y;
        // Paragraphs that follow each other with the same borders and indents are one
        // box: the top rule is above the first only, the bottom rule below the last
        let near = |k: Option<usize>| match k.and_then(|k| doc.blocks.get(k)) {
            Some(Block::Para(q)) => Some(q),
            _ => None,
        };
        let (prev, next) = (near(at.bi.checked_sub(1)), near(Some(at.bi + 1)));
        let box_prev = prev.is_some_and(|q| boxed_together(q, para));
        let box_next = next.is_some_and(|q| boxed_together(para, q));
        // The top rule stands above the text with its `w:space` between them
        // (ECMA-376 17.3.1.7, 17.3.4): the first line starts below both
        if para.border.present() && !box_prev && !only_ends_section(para) {
            self.y += para.border.top_pt() * PT_TO_MM;
        }
        let covered = self.covered(at, &ParaLook { para, frame: self.frame, base, pfont: pfont.as_deref(), pitch: at.pitch });
        let para = &*dressed(doc, covered.as_ref().unwrap_or(para), base, pfont.as_deref());
        let first_line = self.sheet.lines.len();

        let em = para.runs.first().and_then(|r| r.size_pt).unwrap_or(base) * 25.4 / 72.0;
        // **A negative right indent takes the lines out into the margin** (measured in a PDF of
        // Word: a form with `w:right="-1394"` goes 70pt into it)
        let (mut left, mut right) = (left_mm(para, em), (para.right_twips as f32) * 25.4 / 1440.0);
        self.around_tables(at, &mut left, &mut right);
        // A paragraph of columns of different widths is set at the widest one; the narrower
        // columns hold the text back (see `column_floats`)
        let widest = at.uneven.map_or(at.width, |(pg, ..)| (0..pg.cols()).map(|k| pg.column_measure_at(k)).fold(at.width, f32::max));
        let measure = (widest - left - right).max(em);
        if self.hidden(para) {
            return;
        }
        let marker = self.nums.mark(doc, para);
        let look = ParaLook { para, frame: self.frame, base, pfont: pfont.as_deref(), pitch: at.pitch };
        let p = ParaAt { place: *at, look, above, page_head, left, right, measure, em };
        let (lines, broken) = self.break_lines(&p, marker.as_deref());
        let marker_len = marker_cells(para, self.m, marker.as_deref(), base);
        let text = broken.rest.as_ref().unwrap_or(para);
        let in_lines = self.put_lines(&p, &broken, lines, marker_len);

        if para.has_revisions() && !doc.vertical {
            change_bars(&mut self.sheet, para, first_line, look.lh());
        }
        let ruled = !only_ends_section(para);
        let around = ParaBox { indent_mm: left, measure: broken.measure, shade_top: top, gap_top: top - above, space_above_mm: above, box_prev, box_next };
        if para.border.present() && ruled {
            self.y = para_rules(&mut self.sheet, &look, &around, self.y);
        }
        let shaded = |q: Option<&Paragraph>| q.is_some_and(|q| q.shade.is_some());
        para_shade(&mut self.sheet, &look, &around, self.y, (box_prev && shaded(prev), box_next && shaded(next)), ruled);
        // The height of an ODF paragraph after its text wrapped, for a drawing aligned on it
        if doc.odf_source && !para.anchors.is_empty() {
            self.seen.para_h.insert(at.bi, (self.y - top).max(0.0));
        }
        self.space_after = space_after_mm(para, base);
        self.y += self.space_after;
        self.images_below(&p, broken.measure, text, &in_lines);
        self.count_bytes(para, first_line);
        // The section ends with this paragraph, so the next one begins on a new page. The pager
        // divides at `breaks` and takes the paper from `sect_pages`
        if let (Some(sb), Some(next)) = (&para.sect, self.sect_geo.get(at.bi + 1).copied()) {
            let geo = (self.sect_geo[at.bi], next);
            self.y = section_end(&mut self.sheet, doc, (at.bi, sb.continuous), geo, self.y, &mut self.band);
        }
    }

    /// A line of the paragraph that is being set, at the height of now
    fn body_line(&self, para: &Paragraph, cells: Vec<Cell>, x0_mm: f32) -> Line {
        Line {
            cells: cells.into(), y_mm: self.y, from_body: true, x0_mm,
            para0: self.byte, keep_next: para.keep_next == Some(true), keep_lines: para.keep_lines == Some(true), widow: para.widow_control != Some(false),
            byte0: self.byte, cell: None, dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0,
        }
    }

    /// `w:pageBreakBefore`. (A column break of a vertical page, which has one column, starts a new
    /// page, as a column break does on a horizontal page with one column)
    fn page_break_before(&mut self, para: &Paragraph) {
        if !(para.page_break_before || (self.doc.vertical && para.column_break_before)) || self.sheet.lines.is_empty() {
            return;
        }
        // A floating table still open stays on the page it is on
        if let Some((_, foot)) = self.band.take() {
            self.y = self.y.max(foot);
        }
        // **A page break on the first line of a page makes no
        // new page.** The last paragraph of a section often holds
        // the `w:br w:type="page"` itself, and the section break
        // that ends the paragraph has already started the next
        // page; Word's non-fiction template has a blank sheet
        // between its front matter and its first chapter in our
        // print, and none in Word's (2026-10-17)
        if !self.sheet.breaks.last().is_some_and(|b| (self.y - b).abs() < 0.01) {
            self.sheet.breaks.push(self.y);
        }
    }

    /// Goes down by **the space above the paragraph**: what the document states, or for a heading
    /// that states none a default. The first paragraph of the document has it too, as in Word.
    /// Where a page ends by itself the pager drops it, as Word does.
    ///
    /// Returns it, and what is left of it at the head of a page that a break of the file starts
    fn space_above(&mut self, at: &Place, para: &Paragraph, base: f32) -> (f32, f32) {
        let doc = self.doc;
        let own = space_before_mm(para, base);
        let low = std::mem::take(&mut self.space_after);
        let mut above = space_between_mm(low, own, !doc.no_html_auto_space);
        let page_head = if !doc.space_at_page_start() {
            0.0
        } else if doc.odf_collapses_page_heads() {
            // (of a new master page the part that the space below the paragraph before
            // does not cover: MEASURED on LibreOffice 26.8.3.1, 2026-12-26)
            let new_master = at.bi > 0 && matches!(doc.blocks.get(at.bi - 1), Some(Block::Para(q)) if q.sect.as_ref().is_some_and(|s| !s.continuous));
            if new_master { (own - low).max(0.0) } else { 0.0 }
        } else {
            own
        };
        // `AddParaTableSpacingAtStart` false: the space before the first paragraph of a
        // page is not added, the first page's too (LibreOffice 25.2.3.2: a paragraph
        // with 12pt before sits at the top margin plus its line, 67.5pt instead of 79.9pt)
        if std::mem::take(&mut self.first_para) && !doc.space_at_page_start() {
            above = 0.0;
        }
        self.y += above;
        if on_odf_grid(para, at.pitch) && crate::font::odf_grid_squared() {
            let top = self.sheet.breaks.last().copied().unwrap_or(self.frame.y0_mm);
            self.y = top + odf_grid_start(self.y - top, at.pitch);
        }
        (above, page_head)
    }

    /// An empty paragraph of an odt that stands under a drawing, as LibreOffice formats it
    fn covered(&mut self, at: &Place, look: &ParaLook) -> Option<Paragraph> {
        let para = look.para;
        if !self.doc.odf_source {
            return None;
        }
        // (the page break before the paragraph is in the sheet now)
        cover_pages(&mut self.sheet, self.frame, at.pg);
        if !odf_bare(para) {
            return None;
        }
        let (top, right) = (self.y - BASE_UP_MM, at.width - para.right_twips as f32 * 25.4 / 1440.0);
        let place = [left_mm(para, look.base * PT_TO_MM), right, top, self.y - BASE_UP_MM + look.lh()];
        self.sheet.covers.over(place).then(|| odf_formatted(para))
    }

    /// Goes past the floating tables, or beside them.
    ///
    /// **A paragraph that would run into a wide floating table
    /// goes below it**; one above it stays where it is. Word puts
    /// the floating cover table of its business report 56.6mm
    /// below the paragraph after it (`w:tblpY`), and that
    /// paragraph at the top of the page (2026-10-16).
    /// Beside a narrow one it is set in the width that is left, until the foot of the table
    fn around_tables(&mut self, at: &Place, left: &mut f32, right: &mut f32) {
        if let Some((top, foot)) = self.band {
            if self.y >= foot - 0.01 {
                self.band = None;
            } else if self.y + self.frame.line_height_mm > top {
                self.y = foot;
                self.band = None;
            }
        }
        let Some((foot, x0, x1)) = self.beside else { return };
        if self.y >= foot {
            self.beside = None;
            return;
        }
        let gap = 2.5; // `w:leftFromText` and `w:rightFromText` of 142 twips
        if x0 > at.width - x1 {
            *right = right.max(at.width - x0 + gap);
        } else {
            *left = left.max(x1 + gap);
        }
    }

    /// **The marks of a block are not printed**: `[source,python]` and `----` tell where a block
    /// begins and ends, and comments (`//`, `////`) are not for the reader either. A little room is
    /// left above and below the block instead
    fn hidden(&mut self, para: &Paragraph) -> bool {
        let style = para.style_id.as_deref();
        if !matches!(style, Some("ブロックの区切り") | Some("指定の行") | Some("一覧の続き")) && !style.is_some_and(crate::adoc::is_hidden_block) {
            return false;
        }
        if style == Some("ブロックの区切り") {
            self.y += self.frame.line_height_mm * 0.4;
        }
        self.byte += para.text_len() + 1;
        true
    }

    /// The pictures that stand below the paragraph, made smaller when they are wider than it
    fn images_below(&mut self, p: &ParaAt, measure: f32, text: &Paragraph, in_lines: &[bool]) {
        for (k, im) in pictures(p.look.para).enumerate() {
            // The head pictures are in the first line already (floating ones,
            // off == usize::MAX, are placed by the paper side); the
            // ones in the middle of the text stand in their lines. With
            // a dropped capital the paragraph laid is the rest of it, whose
            // pictures have moved back by the capital
            let head_of_rest = pictures(text).nth(k).is_some_and(|e| e.off == 0);
            if im.off == 0 || im.off == usize::MAX || head_of_rest || in_lines.get(k).copied().unwrap_or(false) {
                continue;
            }
            let scale = if im.w_mm > measure { measure / im.w_mm } else { 1.0 };
            let (w, h) = (im.w_mm * scale, im.h_mm * scale);
            put_picture(&mut self.sheet, im, [p.left, self.y - p.look.lh() * 0.6, w, h]);
            self.y += h + self.frame.line_height_mm * 0.4;
        }
    }

    /// Goes on in the body text by the paragraph and its line end
    fn count_bytes(&mut self, para: &Paragraph, first_line: usize) {
        if para.hidden_head > 0 {
            for l in self.sheet.lines[first_line..].iter_mut().filter(|l| l.from_body) {
                let mut cells = std::mem::take(&mut l.cells).into_vec();
                cells.iter_mut().filter(|c| c.off > 0).for_each(|c| c.off += para.hidden_head);
                l.byte0 = self.byte + cells.iter().map(|c| c.off).min().unwrap_or(0);
                l.cells = cells.into();
            }
        }
        if para.is_table_title() {
            // Not text of the document: no offset, and the caret never enters. The
            // lines keep a `para0` of their own (not `usize::MAX`, which the pager
            // reads as "no paragraph"), so that `keep_next` holds them with the table
            for l in &mut self.sheet.lines[first_line..] {
                l.from_body = false;
                l.para0 = usize::MAX - 1;
            }
        } else {
            self.byte += para.text_len() + para.hidden_head + 1;
        }
    }
}

/// **An empty paragraph right after a floating table takes no room** (Word puts it beside the
/// table; LibreOffice gives it a line, under the table when there is no room beside it).
/// (The mark of a note is something to show, though it is no letter)
fn takes_no_room(para: &Paragraph) -> bool {
    para.runs.iter().all(|r| r.text.trim().is_empty() && r.fmt.footnote.is_none())
        && para.images.is_empty()
        && para.images_new.is_empty()
        && para.anchors.is_empty()
        && !para.page_break_before
        && para.sect.is_none()
}

/// The paragraph as it is printed
fn dressed<'p>(doc: &Document, para: &'p Paragraph, base: f32, pfont: Option<&str>) -> Cow<'p, Paragraph> {
    let mut p = Cow::Borrowed(para);
    // An item of a check list (`* [ ] text`) has the box ☐ or ☑ in the place of its brackets
    if para.style_id.as_deref() == Some("チェック") {
        let mut c = para.clone();
        if let Some(mark) = take_task_mark(&mut c) {
            if let Some(r) = c.runs.first_mut() {
                r.text.insert_str(0, mark);
            }
            p = Cow::Owned(c);
        }
    }
    // A multilevel preset of the gallery gives the mark's face and the indent of the level
    if let Some(v) = p.list_preset_view() {
        p = Cow::Owned(v);
    }
    // Code is set in a fixed-width face, when there is one here
    if p.style_id.as_deref().is_some_and(crate::adoc::is_mono_block) {
        if let Some(f) = crate::font::monospace() {
            for r in p.to_mut().runs.iter_mut().filter(|r| r.font.is_none()) {
                r.font = Some(f.name.clone());
            }
        }
    }
    // Bold Yu Mincho in a vertical section (see `font::vertical_bold_shrink_em`)
    if let Some(v) = doc.vertical.then(|| vertical_bold(&p, pfont, base)).flatten() {
        p = Cow::Owned(v);
    }
    p
}

/// The text of a paragraph broken into lines, around the drawings and in uneven columns
impl<'a> Pass<'a> {
    /// The paragraph is broken again when the number of its lines changes how it is set: at the end
    /// of a column, and under a dropped capital that is higher than the text
    fn break_lines(&mut self, p: &ParaAt, marker: Option<&str>) -> (Vec<Vec<Cell>>, Broken) {
        let doc = self.doc;
        let ParaLook { para, base, .. } = p.look;
        let mut uneven = p.place.uneven;
        // The lines the drop cap of an odt covers. A paragraph with fewer lines gets a
        // capital that covers the lines there are: of one line it is only set apart
        // (LibreOffice 25.2 does the same: checked with a paragraph of one and of two
        // lines under a drop cap of three and of four lines)
        let mut cap_rows: Option<u8> = None;
        let mut column_known = false;
        let mut anchor_shift: Option<f32> = None;
        loop {
            let (lines_before, notes_before) = (self.sheet.lines.len(), self.notes);
            // **A dropped capital** is a large line of its own, put before the others, which are
            // set in what it leaves of the width. In a docx the whole paragraph is narrower (Word
            // only sets a few lines beside it). A `style:drop-cap` of an odt has its lines, its
            // letters and its distance (`dropcap_odf`): the capital stands on the baseline of the
            // last of those lines, and only they are narrower. Its size comes from what was
            // measured in PDFs of LibreOffice 25.2:
            // `((N - 1) × line height + 0.88 × size of the text) / 0.66`
            let cap = if para.dropcap && cap_rows != Some(0) { drop_cap(self.m, &p.look, cap_rows, [p.left, self.y], self.byte) } else { None };
            let (cap, rest) = match cap {
                Some(c) => {
                    self.sheet.lines.push(c.line);
                    (Cap { len: c.len, shift: c.shift, lines: c.rows }, Some(c.rest))
                }
                None => (Cap::default(), None),
            };
            let measure = (p.measure - cap.shift).max(p.em);
            if cap.lines == 0 {
                self.go_with_drawing(p);
            }
            let top = self.y - BASE_UP_MM;
            let page_top = self.page_top(top, body_height(&p.place));
            let shift = *anchor_shift.get_or_insert_with(|| self.hang_floats(p, top, page_top));

            // **Text wraps around the floating drawings** anchored in this paragraph and
            // the ones above it (Word 16.0 build 20625, 2026-12-11; [`crate::wrap`])
            let lh = p.look.lh();
            let whole = cap.lines == 0 && !doc.vertical;
            let more = self.floats_ahead(p, page_top, uneven.filter(|_| whole), lh);
            let all: Cow<'_, [Float]> = if more.is_empty() { Cow::Borrowed(&self.floats[..]) } else { self.floats.iter().cloned().chain(more).collect::<Vec<_>>().into() };
            let mut plan = (whole && all.iter().any(|f| f.bottom() >= self.y - BASE_UP_MM))
                .then(|| WrapPlan::new(&all, p.left, p.left + p.measure, self.y - BASE_UP_MM, lh, p.look.lh_off_grid()));
            let text = rest.as_ref().unwrap_or(para);
            let lines = break_para_with(text, self.m, if cap.lines > 0 { p.measure } else { measure }, marker,
                                        doc.hyphenate, &mut self.notes, base, doc.compress_punct, p.place.char_gap,
                                        doc.wrap_trail_spaces, &doc.kinsoku_rules,
                                        (cap.lines > 0).then_some((cap.lines, cap.shift)), plan.as_mut());
            let first = first_line_mm(text, base);
            let (slots, first_indent) = match plan {
                Some(mut plan) => {
                    if let Some(last) = lines.len().checked_sub(1) {
                        plan.width(last);
                    }
                    let first = plan.first_indent(0, first);
                    (Some(plan.slots), first)
                }
                None => (None, first),
            };

            if let Some(at) = uneven.filter(|_| whole && !std::mem::replace(&mut column_known, true)) {
                if let Some(next) = self.cut_at_column(p, at, lines.len(), lh) {
                    self.uneven.cuts.push(self.sheet.lines.len() + next.0);
                    uneven = Some(next.1);
                    self.sheet.lines.truncate(lines_before);
                    self.notes = notes_before;
                    continue;
                }
            }
            if para.dropcap_odf.is_some() && cap.lines > lines.len() {
                self.sheet.lines.truncate(lines_before);
                self.notes = notes_before;
                cap_rows = Some(lines.len().min(u8::MAX as usize) as u8);
                continue;
            }
            return (lines, Broken { measure, cap, rest, slots, first_indent, anchor_shift: shift, page_top });
        }
    }

    /// The top of the body of the page that `top` stands on. (A break holds the y of the line's
    /// baseline, as `y` does)
    fn page_top(&self, top: f32, body: f32) -> f32 {
        let from = self.sheet.breaks.iter().map(|b| b - BASE_UP_MM).filter(|b| *b <= top + 0.01).fold(self.frame.y0_mm - BASE_UP_MM, f32::max);
        from + ((top - from) / body).floor().max(0.0) * body
    }

    /// Where the drawings anchored in the paragraph count from
    fn anchor_ctx(&self, p: &ParaAt, top: f32, page_top: f32) -> Ctx<'a> {
        let (pg, odf) = (p.place.pg.unwrap_or_default(), self.doc.odf_source);
        Ctx {
            para_top: top - p.above, line_top: top,
            // Word counts `column` and `margin` from the column's edge, whatever the indent
            indent: if odf { p.left } else { 0.0 }, col_w: p.place.width,
            page_left: pg.left_mm, page_w: pg.w_mm, page_h: pg.h_mm,
            margin_top: page_top, top_mm: pg.top_mm, body_h: body_height(&p.place),
            line_h: p.look.lh(), odf,
            para_h: self.hint.para_h.get(&p.place.bi).copied(),
            box_sizes: Some(self.box_sizes),
        }
    }

    /// **A wrapped drawing counted from its paragraph that does not fit above the
    /// bottom margin takes the paragraph to the next page** (Word 16.0 build 20625,
    /// 2026-12-11, `bottom3_*`: a 70 pt picture at the paragraph's offset 0 stays
    /// where it is, an 80 pt one starts the next page together with its paragraph)
    fn go_with_drawing(&mut self, p: &ParaAt) {
        let anchors = &p.look.para.anchors;
        if anchors.is_empty() || self.doc.vertical || self.doc.odf_source {
            return;
        }
        let (top, body) = (self.y - BASE_UP_MM, body_height(&p.place));
        let page_top = self.page_top(top, body);
        if top <= page_top + 1.0 {
            return;
        }
        let ctx = Ctx { para_h: None, box_sizes: None, ..self.anchor_ctx(p, top, page_top) };
        let too_low = anchors.iter().filter(|a| wrap::counts_from_paragraph(a)).flat_map(|a| wrap::parse_floats(a, &ctx))
            .any(|f| f.ext[2] >= top - 0.02 && match f.kind {
                // The paragraph's first line goes under a top-and-bottom drawing; Word moved a 60 pt one whose
                // line would end 0.3 pt above the margin, so the line's foot counts (one measured point)
                wrap::FloatKind::TopBottom => f.bottom() + ctx.line_h > page_top + body - 0.2,
                _ => f.ext[3] > page_top + body + 0.05,
            });
        if too_low {
            self.y = page_top + body + BASE_UP_MM;
            self.sheet.breaks.push(self.y);
        }
    }

    /// Takes up the floating drawings anchored in the paragraph, once for each paragraph. Returns
    /// how far they stand above where the paragraph is now
    fn hang_floats(&mut self, p: &ParaAt, top: f32, page_top: f32) -> f32 {
        let (bi, para, odf) = (p.place.bi, p.look.para, self.doc.odf_source);
        self.seen.set_page(bi, page_top);
        // The drawings of the pages above do not reach this page
        self.floats.retain(|f| (f.page - page_top).abs() < 0.05);
        self.late = None;
        if para.anchors.is_empty() {
            return 0.0;
        }
        let ctx = self.anchor_ctx(p, top, page_top);
        if odf {
            for at in para.anchors.iter().flat_map(|a| wrap::drawing_boxes(a, &ctx)) {
                self.sheet.covers.add(top, at);
            }
        }
        // In an ODF document a drawing aligned on its paragraph is placed from the paragraph's
        // height of the run before, every run (the other floats are kept from the first run)
        let on_height = |a: &String| odf && wrap::aligned_on_paragraph(a);
        let again: Vec<Float> = para.anchors.iter().filter(|a| on_height(a)).flat_map(|a| wrap::parse_floats(a, &ctx)).collect();
        if !again.is_empty() {
            self.seen.dynamic = true;
            if let Some(h) = ctx.para_h {
                for a in para.anchors.iter().filter(|a| on_height(a)) {
                    self.sheet.anchor_para_h.insert(a.clone(), h);
                }
            }
        }
        for a in para.anchors.iter().filter(|a| wrap::aligned_on_line(a) && !odf) {
            self.seen.line_box.insert((bi, a.clone()), (top - page_top, ctx.line_h));
        }
        let mut shift = 0.0;
        let mine: Vec<Float> = match (self.hint.floats.iter().find(|h| h.0 == bi), self.hint.page(bi)) {
            // The drawing stays where the first run put it when the lines above it moved
            // down the page; it moves with its page
            (Some((_, was_top, fl)), Some(was_page)) => {
                shift = ((top - page_top) - (was_top - was_page)).max(0.0);
                fl.iter().map(|f| f.shifted(page_top - was_page)).collect()
            }
            _ => {
                self.late = Some(ctx);
                para.anchors.iter().filter(|a| !is_late_anchor(para, a) && !on_height(a)).flat_map(|a| wrap::parse_floats(a, &ctx)).collect()
            }
        };
        if mine.iter().any(|f| f.y_range().0 < top - 0.02) {
            self.seen.reach_up = true;
        }
        self.seen.floats.push((bi, top, mine.clone()));
        self.floats.extend(mine);
        self.floats.extend(again);
        shift
    }

    /// What holds the text back besides the drawings met so far: drawings of paragraphs below this
    /// one on its page that reach up over it (known from the run before), and the narrower columns
    fn floats_ahead(&self, p: &ParaAt, page_top: f32, uneven: Option<UnevenAt>, lh: f32) -> Vec<Float> {
        let (bi, hint) = (p.place.bi, self.hint);
        let mut out: Vec<Float> = match hint.page(bi) {
            Some(was_page) => hint.floats.iter().filter(|h| h.0 > bi && hint.page(h.0).is_some_and(|p| (p - was_page).abs() < 0.01))
                .flat_map(|h| h.2.iter()).map(|f| f.shifted(page_top - was_page)).collect(),
            None => Vec::new(),
        };
        if let Some((pg, k, y0, cap, span)) = uneven {
            // At most this many lines: every letter a full em, twice over for the
            // room left at the ends of lines, in the narrowest column
            let em = p.look.em_max();
            let narrow = (0..pg.cols()).map(|j| pg.column_measure_at(j)).fold(f32::MAX, f32::min);
            let per_line = ((narrow - p.left - p.right) / em.max(0.1)).max(1.0);
            let (chars, ends) = p.look.para.runs.iter().fold((0usize, 0usize), |(c, e), r| (c + r.text.chars().count(), e + r.text.matches('\n').count()));
            let lines = chars as f32 * 2.0 / per_line + ends as f32 + 1.0;
            // (the last line of a column needs its foot inside it, `foot_mm`)
            let foot = 0.28 * em;
            out.extend(column_floats(&pg, k, y0, cap - foot, span - foot, self.y, lh, p.right, p.look.lh_off_grid(), lines));
        }
        out
    }

    /// A paragraph that would leave a single line at the end of a column, or take a
    /// single one to the next, is cut a line earlier or moves whole
    /// (`w:widowControl`, 17.3.1.44; see `fold_columns_at`), and its lines are
    /// set again at the width of the column they come to.
    /// Returns the lines that stay and the columns to set it in, when it is cut
    fn cut_at_column(&self, p: &ParaAt, (pg, k, y0, cap, span): UnevenAt, n: usize, lh: f32) -> Option<(usize, UnevenAt)> {
        let (para, y, foot) = (p.look.para, self.y, 0.28 * p.look.em_max());
        let room = cap - foot;
        let here = (0..n).take_while(|&i| y + i as f32 * lh - y0 <= room).count();
        let stay = match n - here {
            0 => here,
            _ if para.keep_lines.unwrap_or(false) => 0,
            _ if para.widow_control.unwrap_or(true) && here == 1 => 0,
            1 if para.widow_control.unwrap_or(true) => if here <= 2 { 0 } else { here - 1 },
            _ => here,
        };
        if stay >= here || y <= y0 + 0.01 {
            return None;
        }
        Some((stay, if stay > 0 {
            (pg, k, y0, y + (stay as f32 - 0.5) * lh - y0 + foot, span)
        } else if k + 1 >= pg.cols() {
            (pg, 0, y, span, span)
        } else {
            (pg, k + 1, y, cap, span)
        }))
    }
}

/// The height of the text area of the page
fn body_height(at: &Place) -> f32 {
    let pg = at.pg.unwrap_or_default();
    (pg.h_mm - pg.top_mm - pg.bottom_mm).max(1.0)
}

/// The lines put in their places
impl<'a> Pass<'a> {
    /// Returns which pictures of the paragraph stand in its lines
    fn put_lines(&mut self, p: &ParaAt, b: &Broken, lines: Vec<Vec<Cell>>, marker_len: usize) -> Vec<bool> {
        let para = p.look.para;
        let text = b.rest.as_ref().unwrap_or(para);
        let n = lines.len();
        let pics = mid_images_by_line(text, &lines);
        let mut in_lines = vec![false; text.images.len() + text.images_new.len()];
        for &(k, _) in pics.iter().flatten() {
            in_lines[k] = true;
        }
        let late = para.anchors.iter().enumerate().filter(|(_, a)| is_late_anchor(para, a)).filter_map(|(k, a)| {
            let o = *para.anchor_offs.get(a)?;
            let n = lines.iter().rposition(|l| l.first().is_some_and(|c| c.off + b.cap.len <= o))?;
            Some((k, n))
        }).collect();
        let mut s = Lines { p, b, text, n, pics, late, row_y: self.y, pushed: 0.0, page_push: 0.0, extra: None };
        for (no, cells) in lines.into_iter().enumerate() {
            self.line(&mut s, no, cells, marker_len);
        }
        // A paragraph with fewer lines than its drop cap covers is as high as the cap:
        // the capital hangs down the lines the text does not fill (LibreOffice pads the
        // paragraph, so the paragraph after it starts below the capital)
        if b.cap.lines > n {
            self.y += (b.cap.lines - n) as f32 * p.look.step(self.doc);
        }
        in_lines
    }

    fn line(&mut self, s: &mut Lines<'_>, no: usize, mut cells: Vec<Cell>, marker_len: usize) {
        let (p, b, doc) = (s.p, s.b, self.doc);
        // **The stretch beside floating drawings** this line is set in: its left edge
        // and width, and the row it stands in (a row holds one line, or several
        // stretches of one line when a drawing stands in the middle)
        let slot = b.slots.as_ref().map(|v| &v[no]).filter(|_| !cells.is_empty());
        if let Some(slot) = slot {
            self.stand_in_row(s, no, slot);
        }
        // (the offsets count from the start of the paragraph, before its dropped capital)
        for c in &mut cells {
            c.off += b.cap.len;
        }
        let alone = line_alone(doc, p.look.para, &cells, no);
        let look = ParaLook { para: alone.as_ref().unwrap_or(p.look.para), ..p.look };
        let extra = odf_extra_mm(doc, look.para, look.frame, look.base, look.pfont, look.pitch);
        self.y += s.extra.replace(extra).map_or(0.0, |before| extra - before);
        let at = line_at(doc, s, look, no, slot, &cells);
        self.make_room(s, &at);
        if cells.is_empty() {
            self.empty_line(s, &at);
        } else {
            self.text_line(s, &at, cells, marker_len);
        }
    }

    /// Goes to the row of a stretch beside a drawing
    fn stand_in_row(&mut self, s: &mut Lines<'_>, no: usize, slot: &Slot) {
        if !slot.new_row {
            self.y = s.row_y;
            return;
        }
        let d = slot.top - (self.y - BASE_UP_MM);
        if d > 0.001 {
            // The first line of a page that a hard break started stays pushed
            // under the drawing: the page keeps the push above its top (Word
            // 16.0, `en_pic_tb_mid`: the line above the anchor paragraph)
            if no == 0 && self.sheet.breaks.last().is_some_and(|b| self.y - b <= s.p.above + 0.05) {
                s.page_push = d;
            }
            self.y += d;
            if no == 0 {
                s.pushed = d;
            }
        }
        s.row_y = self.y;
    }

    /// Goes down for the pictures of the line: they stand on the baseline and grow up
    fn make_room(&mut self, s: &Lines<'_>, l: &LineAt<'_>) {
        // The picture stands on the baseline and its top is the
        // line box's top, so the baseline moves down by what the
        // picture exceeds the text's ascent, not the whole line
        // height. With the line height the picture began at the
        // previous baseline, 7pt above Word's (2026-09-20,
        // sample/事業のご報告.docx).
        // A line of a picture alone is a box of the picture's
        // height starting at the box top; only a picture beside
        // text moves the baseline (Word's PDF of the sample
        // report: the text after each chart starts at the
        // picture's bottom, 2026-09-20)
        if !l.lone && l.pic > l.up {
            self.y += l.pic - l.up;
        }
        // **A picture does not stand over the foot of the line above.** The room made here counts
        // with the line spacing of this paragraph, but the room up to this baseline comes from the
        // one above: a formula in a paragraph of 1.5 lines went 3mm into a line of 1.0
        if l.pic > 0.0 && !l.squeezed {
            if let Some(before) = self.sheet.lines.iter().rev().find(|l| l.from_body).map(|l| l.y_mm) {
                // (a picture-only line starts at its box top,
                // BASE_UP_MM above y; a picture beside text ends
                // on the baseline y)
                let least = before + l.look.descent() + if l.lone { BASE_UP_MM } else { l.pic };
                if self.y < least {
                    self.y = least;
                }
            }
        }
        if l.lone {
            self.below_floats(s, l);
        }
        if let Some((_, shift)) = l.mixed_line {
            self.y += shift;
        }
    }

    /// A drawing that stands alone in its line does not go beside a floating
    /// drawing when it does not fit beside it: the line moves down below it
    /// (Word 16.0 build 20625, 2026-12-11; ECMA-376 20.4.2.17)
    fn below_floats(&mut self, s: &Lines<'_>, l: &LineAt<'_>) {
        let w = leading_pictures_mm(s.text);
        let left = l.lone_left(s.text);
        for _ in 0..self.floats.len() + 1 {
            let top = self.y - BASE_UP_MM;
            let hit = self.floats.iter().find(|f| {
                f.hits(top, top + l.pic) && {
                    let (xa, xb) = f.x_span(top, top + l.pic);
                    left < xb && left + w > xa
                }
            });
            match hit {
                Some(f) => self.y = f.bottom() + wrap::BELOW_MM + BASE_UP_MM,
                None => break,
            }
        }
    }

    /// **An empty paragraph is a line too**: without it the offsets of the lines after it, and with
    /// them the caret, would be one off for each
    fn empty_line(&mut self, s: &Lines<'_>, l: &LineAt<'_>) {
        let (doc, para, odf) = (self.doc, l.look.para, self.doc.odf_source);
        // The caret stands where this line's text would
        // start, so an empty centred paragraph keeps it in
        // the middle and an indented one at the indent
        let room = (l.measure - l.indent).max(0.0);
        // The line is recorded at the drawing's top, which the pager looks for
        // (a drawing above the line, in an `exact` line, stays where it is)
        let pic_top = l.lone_line.map_or(0.0, |(_, t)| t);
        let y_line = self.y + pic_top.max(0.0);
        let foot = (l.pic <= 0.0).then(|| {
            let below = l.lh - BASE_UP_MM;
            if closes_page(doc, s.p.place.bi) {
                f32::MIN / 4.0
            } else if odf {
                // LibreOffice wants room for the whole line (MEASURED on 26.8.3.1,
                // 2026-12-26: 17.4pt lines, the last 1 to 2pt too low, made a page)
                below
            } else {
                below.min(0.28 * l.look.base * PT_TO_MM)
            }
        });
        let line = Line {
            y_mm: y_line,
            byte0: self.byte + if l.no > 0 { s.p.look.para.text_len() } else { s.b.cap.len },
            foot_mm: foot,
            ..self.body_line(para, Vec::new(), l.left + l.cap_shift + l.indent + aligned(para.align, room))
        };
        self.sheet.lines.push(line);
        // A paragraph of pictures only
        if l.no == 0 && l.pic > 0.0 {
            let up = if odf && para.line_pt.is_none() { odf_picture_shift_mm(l.pic, para.spacing()) } else { 0.0 };
            let mut x = l.lone_left(s.text);
            for im in pictures(s.text).filter(|im| im.off == 0) {
                put_picture(&mut self.sheet, im, [x, y_line - BASE_UP_MM + (pic_top - pic_top.max(0.0)) + im.valign.margins_mm().0 - up, im.w_mm, im.h_mm]);
                x += im.w_mm;
            }
        }
        if l.no == 0 {
            self.hang_drawings(s, l, s.p.left);
        }
        self.y += match l.lone_line {
            Some((h, _)) => h,
            None if !l.lone => l.lh,
            // A line of an object alone in an ODF paragraph with a proportional
            // line spacing under 100% is the object's height times the factor
            // (LibreOffice 25.2: 28.35pt, 22.65pt and 14.15pt for 100%, 80% and
            // 50% with a 1.0cm picture, and the same ratios with 1.224cm and
            // 2.0cm pictures; checked in its PDFs on 2026-11-11). Over 100% it adds
            // a part that depends on the face, which is not done here
            None if odf && para.line_pt.is_none() => {
                odf_picture_line_mm(l.pic.max(odf_object_floor(doc, l.natural)), odf_spacing_mm(para, l.look.base, l.lh), para.spacing())
            }
            None => l.pic.max(l.lh),
        };
    }

    fn text_line(&mut self, s: &Lines<'_>, l: &LineAt<'_>, mut cells: Vec<Cell>, marker_len: usize) {
        let (doc, look, para) = (self.doc, &l.look, l.look.para);
        // A line that is too long gets narrower punctuation first (as Word does)
        let avail = l.measure - l.indent;
        let w = squeeze_line(&mut cells, avail, doc.compress_punct);
        // Spaces that end a wrapped line are not part of the line when it is centred
        // or set flush right (Word 16.0, 2026-12-11: English lines in a stretch of
        // 165 pt start 1.4 pt (half a space) further left than ours did)
        let trail: f32 = cells.iter().rev().take_while(|c| c.ch == ' ').map(|c| c.w_mm).sum();
        let x = l.left + l.cap_shift + l.indent + aligned(para.align, (avail - (w - trail)).max(0.0));
        if l.no == 0 {
            self.head_images(s, l, &cells, x);
            // (from the paragraph's own left edge, not where the stretch beside a drawing starts)
            self.hang_drawings(s, l, x - (l.left - s.p.left));
        }
        self.hang_late(s, l, x - (l.left - s.p.left));
        self.spread(s, l, &mut cells, x, w);
        let size = look.size_of(&cells);
        // The pictures that stand in this line, on its baseline
        // (The text is drawn `dip` below `y`, and the picture stands on that baseline)
        if !s.pics[l.no].is_empty() {
            put_mid_images(&mut self.sheet, s.text, &cells, &s.pics[l.no], self.y + (look.dip(size) - l.rise), l.up, l.down);
        }
        ruby_lines(&mut self.sheet, self.m, &cells, [x, self.y - self.frame.line_height_mm * 0.45], self.byte);
        // **An ODF line stands on the baseline of its tallest ascent**, taken from the
        // faces the characters are set in, not from the face of the paragraph style.
        // LibreOffice 25.2 sets "TITLE" of a style that names the missing Century
        // Gothic in DejaVu Serif, whose ascent is 0.928em, and puts the first baseline
        // 44.55pt below the top at 48pt (0.928em), where the Noto Sans CJK JP that the
        // name finds here gave 1.16em and a baseline 10.7pt lower (checked in its PDFs
        // on 2026-11-11)
        let mut dip = if doc.odf_source {
            let own = look.pfont.map(str::to_string);
            let (size, font) = tallest_face(para, &cells, &own).unwrap_or((size, own));
            ParaLook { pfont: font.as_deref(), ..*look }.dip(size) - l.rise
        } else {
            look.dip(size) - l.rise
        };
        if doc.odf_source && para.line_pt.is_none() {
            dip += cells.iter().filter_map(|c| c.fmt.border()).map(|b| (b.w_pt + b.pad_pt) * PT_TO_MM).fold(0.0, f32::max);
        }
        // Where the line begins in the body text. (The mark of a list has the offset 0, so the
        // least offset is right for the first line and for the others)
        let byte0 = self.byte + cells.iter().map(|c| c.off).min().unwrap_or(0);
        let line = Line {
            byte0,
            dip_mm: dip,
            // (An empty line of 1pt stands for the page break before a table of an odt)
            foot_mm: para.line_pt.filter(|l| doc.odf_source && *l == (1.0, true)).map(|_| PT_TO_MM - BASE_UP_MM),
            // **What this paragraph asks for above itself**, not
            // what was left after the paragraph above laid its own
            // space. At a page boundary the space above belongs to
            // the page before, and Word puts this paragraph's own
            // space on the new page
            // (an odt with `AddParaTableSpacingAtStart` false keeps no space at the top of a page)
            before_mm: if l.no == 0 { s.p.page_head + s.page_push } else { 0.0 },
            head: if l.no == 0 { marker_len } else { 0 },
            ..self.body_line(para, cells, x)
        };
        self.sheet.lines.push(line);
        if doc.vertical {
            // the height of this line becomes the width of its column
            self.sheet.vert_lh.push((self.y, look.step(doc)));
        }
        self.y += match l.mixed_line {
            Some((h, shift)) => h - (l.pic - l.up) - shift,
            None => {
                let less = if l.no + 1 == s.n { odf_last_line_less(para, look.frame, look.base, look.pfont, look.pitch, false) } else { 0.0 };
                look.step(doc) + l.pic_below - less
            }
        };
    }

    /// Puts the letters side by side from `x`, spread over the line when it is justified.
    ///
    /// `Distribute` spreads every line, **`Justify` (`w:jc="both"`) not the last one**. `w` is the
    /// width of the letters
    fn spread(&self, s: &Lines<'_>, l: &LineAt<'_>, cells: &mut [Cell], x: f32, w: f32) {
        let (doc, para, avail) = (self.doc, l.look.para, l.measure - l.indent);
        let at_break = cells.last().is_some_and(|c| c.ch == '\n');
        let last = l.no + 1 == s.n;
        let full = para.align == Align::Distribute
            || (para.align == Align::Justify && !last && (doc.kinsoku_rules.spread_at_break || !at_break));
        let blank: f32 = cells.iter().rev().take_while(|c| matches!(c.ch, ' ' | '\u{3000}' | '\n')).map(|c| c.w_mm).sum();
        let too_long = para.align == Align::Justify && !on_char_grid(para, s.p.place.char_gap) && crate::font::odf_shrinks() && w - blank > avail + FIT_EPS_MM;
        if doc.odf_source && (full || too_long) {
            odf_spread(cells, x, avail, too_long, &doc.kinsoku_rules);
            return;
        }
        // **The spaces that end a justified line hang past its edge**: the text before them
        // is spread over the line's width (Word 16.0, 2026-12-11: English lines in the
        // stretch beside a picture end at the stretch's edge)
        let end = cells.iter().rposition(|c| !matches!(c.ch, ' ' | '\n')).map_or(cells.len(), |i| i + 1);
        let gap = if full && end >= 2 {
            (avail - cells[..end].iter().map(|c| c.w_mm).sum::<f32>()).max(0.0) / (end - 1) as f32
        } else {
            0.0
        };
        line_up(cells, x, gap);
    }

    /// **The pictures at the head of the paragraph stand left of its first letter**, their foot on
    /// the baseline as in Word (the first line is indented by their width)
    fn head_images(&mut self, s: &Lines<'_>, l: &LineAt<'_>, cells: &[Cell], x: f32) {
        let mut x = x - leading_pictures_mm(s.text);
        let base = if l.mixed_line.is_some() { self.y + l.look.dip(largest(cells).max(1.0)) - l.rise } else { self.y };
        for im in pictures(s.text).filter(|im| im.off == 0) {
            put_picture(&mut self.sheet, im, [x, base - im.h_mm - im.valign.margins_mm().1, im.w_mm, im.h_mm]);
            x += im.w_mm;
        }
    }

    /// The floating drawings that hang from the paragraph. `x` is its left edge (of an odt)
    fn hang_drawings(&mut self, s: &Lines<'_>, l: &LineAt<'_>, x: f32) {
        for (k, a) in l.look.para.anchors.iter().enumerate() {
            if s.late.iter().any(|(late, _)| *late == k) {
                continue;
            }
            if s.b.anchor_shift > 0.001 {
                self.sheet.anchor_keep.insert(a.clone(), s.b.anchor_shift);
            }
            self.hang(s, l, a, x, s.pushed);
        }
    }

    /// A drawing counted from the line that holds it hangs from this line
    fn hang_late(&mut self, s: &Lines<'_>, l: &LineAt<'_>, x: f32) {
        let bi = s.p.place.bi;
        for &(k, _) in s.late.iter().filter(|(_, n)| *n == l.no) {
            let a = &l.look.para.anchors[k];
            if let Some(c) = self.late {
                // first run: the floats are computed from this line's top and the
                // next run takes them from the hints
                let top = self.y - BASE_UP_MM;
                let floats = wrap::parse_floats(a, &Ctx { line_top: top, line_h: l.lh, ..c });
                if !floats.is_empty() {
                    if let Some(e) = self.seen.floats.iter_mut().rev().find(|e| e.0 == bi) {
                        e.2.extend(floats);
                    }
                    self.seen.reach_up = true;
                }
                if wrap::aligned_on_line(a) && !self.doc.odf_source {
                    self.seen.line_box.insert((bi, a.clone()), (top - c.margin_top, l.lh));
                }
            }
            self.hang(s, l, a, x, 0.0);
        }
    }

    fn hang(&mut self, s: &Lines<'_>, l: &LineAt<'_>, a: &str, x: f32, pushed: f32) {
        let odf = self.doc.odf_source;
        let y = if odf { None } else { line_anchor_y(s.p.place.bi, a, self.hint, &mut self.sheet, s.b.page_top, l.lh) };
        let y = y.unwrap_or(self.y - pushed - wrap::space_above(a, s.p.above));
        self.sheet.anchors_at.push((a.to_string(), if odf { x } else { 0.0 }, y));
    }
}

/// For a drawing aligned on its line (docx): the y the paper side counts the line from, which is
/// where the line stood in the first run, before the text wrapped. The line's height goes to the
/// sheet; without the first run's numbers the caller's own y stands (None)
fn line_anchor_y(bi: usize, a: &str, hint: &crate::wrap::Hints, sheet: &mut Sheet, margin_top: f32, line_h: f32) -> Option<f32> {
    if !crate::wrap::aligned_on_line(a) {
        return None;
    }
    match hint.line_box.get(&(bi, a.to_string())) {
        Some(&(rel, h)) => {
            sheet.anchor_line_h.insert(a.to_string(), h);
            sheet.anchor_keep.remove(a);
            Some(margin_top + rel + BASE_UP_MM)
        }
        None => {
            sheet.anchor_line_h.insert(a.to_string(), line_h);
            None
        }
    }
}

/// Where a line stands in `room` that it does not fill
fn aligned(align: Align, room: f32) -> f32 {
    match align {
        Align::Center => room / 2.0,
        Align::Right => room,
        Align::Left | Align::Justify | Align::Distribute => 0.0,
    }
}

impl LineAt<'_> {
    /// The left edge of the pictures of a line without text
    fn lone_left(&self, text: &Paragraph) -> f32 {
        self.left + self.cap_shift + aligned(self.look.para.align, (self.measure - leading_pictures_mm(text)).max(0.0))
    }
}

/// The measures of line `no`
fn line_at<'l>(doc: &Document, s: &Lines<'_>, look: ParaLook<'l>, no: usize, slot: Option<&Slot>, cells: &[Cell]) -> LineAt<'l> {
    let (p, b, para, text) = (s.p, s.b, look.para, s.text);
    // Past the lines the drop cap stands beside, the text has the whole width
    let (measure, cap_shift) = if b.cap.lines > 0 && no >= b.cap.lines { (p.measure, 0.0) } else { (b.measure, b.cap.shift) };
    let lh = look.lh();
    // What the text of the line has above and below its baseline,
    // for a picture that is aligned to the line
    let up = crate::font::line_ascent_em(look.pfont).map(|e| e * look.base * PT_TO_MM).filter(|v| *v > 0.0 && *v <= lh).unwrap_or(lh * 0.8);
    let down = look.descent();
    let all: Vec<&InlineImage> = pictures(text).collect();
    let (pic_up, pic_down) = mid_extent(&all, &s.pics[no], up, down);
    let pic = (if no == 0 { leading_pictures_height(text) } else { 0.0 }).max(pic_up);
    let lone = cells.is_empty() && no == 0 && pic > 0.0;
    let mut l = LineAt {
        no, look,
        left: slot.map_or(p.left, |s| s.x0),
        // Only the first line is indented (its measure is already shorter)
        indent: if no == 0 { b.first_indent } else { 0.0 },
        measure: slot.map_or(measure, |s| s.width),
        cap_shift, lh, up, down, pic,
        // A picture that hangs below the baseline lengthens the line
        pic_below: (pic_down - down).max(0.0),
        lone,
        squeezed: doc.odf_source && !lone && pic > up && para.line_pt.is_none() && para.spacing() < 1.0,
        natural: face_line_height_mm(para, look.base, look.pfont).unwrap_or(look.frame.line_height_mm * para_scale(para)),
        lone_line: None,
        mixed_line: None,
        rise: 0.0,
    };
    // **Lines that hold a drawing on a document grid** (Word 16.0 build 20625,
    // 2026-12-11, [`picture_line`] and [`picture_text_line`]). A drawing alone
    // makes the line the grid-rounded height with the drawing centred; a
    // drawing beside text rounds the whole line up to the pitch and centres
    // its content. Text-only lines are as before
    if lone && !doc.odf_source {
        // The extent a drawing asks for above and below (`wp:effectExtent`) counts in
        // its line, but not in an `exact` one (the drawing's own height rules there)
        let (h, top) = if matches!(para.line_pt, Some((_, true))) {
            (pic, 0.0)
        } else {
            all.iter().filter(|im| im.off == 0)
                .map(|im| { let (t, b) = im.valign.effect_mm(); (im.h_mm + t + b, t) })
                .fold((pic, 0.0f32), |a, b| if b.0 > a.0 { b } else { a })
        };
        l.lone_line = picture_line(para, h, l.natural, look.pitch).map(|(line, t)| (line, t + top));
    }
    if l.squeezed {
        // As a picture alone ([`odf_picture_line_mm`], [`odf_picture_shift_mm`]): the
        // whole line, picture and descent, times the factor, and the baseline at
        // 80% of it
        let size = look.size_of(cells);
        let ascent = crate::font::line_ascent_em(look.pfont).map_or(l.natural * 0.8, |e| e * size * PT_TO_MM);
        let line = (pic + (l.natural - ascent).max(0.0) + l.pic_below) * para.spacing();
        l.mixed_line = Some((line, line * 0.8 - BASE_UP_MM - look.dip(size) - (pic - up)));
    } else if !lone && pic > up && !doc.odf_source && para.line_pt.is_none() && look.pitch > 0.0 && para.snaps_to_grid() {
        l.mixed_line = Some(picture_text_line(para, (pic - up) + l.natural + l.pic_below, look.pitch));
        // The text of such a line is centred with the drawing, not in a grid
        // line of its own
        l.rise = (grid_up(l.natural, look.pitch) - l.natural) / 2.0;
    }
    l
}

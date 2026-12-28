//! **What the character buttons act on, and what the ribbon shows for it.**
//!
//! Euro-Office's rules (sdkjs `Paragraph.Add` for `para_TextPr`):
//!
//! * with a selection, the selected characters (in a table, the characters of that cell; with
//!   several cells selected, everything in them);
//! * with the caret in the middle of a word (both neighbours are text and not punctuation), the
//!   word: the run of text characters around the caret that are all punctuation or all not
//!   punctuation, up to a space, a tab or a line break;
//! * with the caret anywhere else (end or start of a word, empty paragraph), nothing in the text
//!   changes. What is typed next gets the look ([`PendingFmt`]).
//!
//! The ribbon shows the values of the selected text, empty when they differ, and the values
//! at the caret when nothing is selected.

use crate::*;
use std::ops::Range;
use typeset::{CharFormat, Run};

/// A look the next typed text gets (the caret was not in a word when a character button was
/// pressed). It holds while the caret and the text stay as they were.
pub(crate) struct PendingFmt {
    pub target: Target,
    /// The text is the header or the footer that is edited
    pub hf: bool,
    pub pos: usize,
    pub len0: usize,
    /// The run the caret takes its look from, with what was pressed applied to it
    pub tpl: Run,
}

enum Part {
    Body(Range<usize>),
    /// A cell of a table; `None` is every paragraph of the cell
    Cell { t: usize, r: usize, c: usize, range: Option<Range<usize>> },
    /// The header or the footer that is edited
    Hf(Range<usize>),
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Read,
    Word,
    Paragraph,
}

enum Scope {
    Parts(Vec<Part>),
    Caret(usize),
}

/// The kind of list the paragraph is in: its own, or the one its style brings, none when it
/// takes the style's numbering away (`w:numId` 0)
pub(crate) fn eff_list(p: &typeset::Paragraph, styles: &std::collections::HashMap<String, typeset::ListKind>) -> typeset::ListKind {
    if p.list_off {
        return typeset::ListKind::None;
    }
    if p.list != typeset::ListKind::None {
        return p.list;
    }
    p.style_id.as_ref().and_then(|i| styles.get(i)).copied().unwrap_or(typeset::ListKind::None)
}

use eff_list as eff_list_kind;

/// The left indent (twips) Euro-Office moves a paragraph to: the next multiple of 12.5 mm
/// (709 twips) above or below the one it has
pub(crate) fn eo_indent_step(left_tw: i32, up: bool) -> i32 {
    if left_tw < 0 {
        return 0;
    }
    let mut units = left_tw as f64 * 25.4 / 1440.0 / 12.5;
    if (units - units.round()).abs() < 0.01 {
        units = units.round();
    }
    let new = if up { units.floor() + 1.0 } else { (units.ceil() - 1.0).max(0.0) };
    (new * 12.5 * 1440.0 / 25.4).round() as i32
}

/// Euro-Office's table of punctuation (`AscCommon.g_aPunctuation`, as ranges)
const PUNCTUATION: &[(u32, u32)] = &[(0x0021,0x002F),(0x003A,0x0040),(0x005B,0x0060),(0x007B,0x007E),(0x00A1,0x00B1),(0x00B4,0x00B4),(0x00B6,0x00B8),(0x00BA,0x00BB),(0x00BF,0x00BF),(0x0609,0x060A),(0x060C,0x060D),(0x061B,0x061B),(0x061E,0x061F),(0x066A,0x066D),(0x06D4,0x06D4),(0x2010,0x2027),(0x2030,0x205E),(0x2103,0x2103),(0x2420,0x2426),(0x3001,0x301F),(0x309B,0x309E),(0x30FB,0x30FB),(0x30FD,0x30FE),(0xFF01,0xFF0F),(0xFF1A,0xFF20),(0xFF3B,0xFF40),(0xFF5B,0xFF65),(0xFF9E,0xFF9F),(0xFFE0,0xFFE6),(0xFFE8,0xFFEE)];

pub(crate) fn is_punctuation(c: char) -> bool {
    let u = c as u32;
    PUNCTUATION.iter().any(|&(a, b)| u >= a && u <= b)
}

/// The word Euro-Office takes for a character button with the caret at `pos`, or `None` when
/// the caret is not inside a word
pub(crate) fn eo_word(text: &str, pos: usize) -> Option<Range<usize>> {
    let pos = pos.min(text.len());
    if !text.is_char_boundary(pos) {
        return None;
    }
    let text_char = |c: char| !c.is_whitespace() && c != '\n';
    let (l, r) = (text[..pos].chars().next_back()?, text[pos..].chars().next()?);
    if !text_char(l) || !text_char(r) || is_punctuation(l) || is_punctuation(r) {
        return None;
    }
    let same = |c: char| text_char(c) && !is_punctuation(c);
    let start = text[..pos].char_indices().rev().take_while(|(_, c)| same(*c)).last().map_or(pos, |(i, _)| i);
    let end = text[pos..].char_indices().find(|(_, c)| !same(*c)).map_or(text.len(), |(i, _)| pos + i);
    Some(start..end)
}

impl Writer {
    pub(crate) fn cell_ref(&self, t: usize, r: usize, c: usize) -> Option<&typeset::Cellbox> {
        self.doc.tables().nth(t)?.rows.get(r)?.get(c)
    }

    /// The editor of the text the format commands work on: the header or the footer while one is
    /// edited, else the body or the cell
    pub(crate) fn scope_ed(&self) -> &Editor {
        if self.hf_edit.is_some() { &self.hf_ed } else { &self.ed }
    }

    /// The header or the footer that is edited
    pub(crate) fn hf_here(&self) -> Option<&typeset::HeadFoot> {
        self.hf_part(self.hf_slot.0, self.hf_slot.1, self.hf_open()?)
    }

    /// The paragraphs of the header or the footer that are edited: those of a cell, or those
    /// outside the tables
    pub(crate) fn hf_paras(&self) -> &[typeset::Paragraph] {
        if let Some(i) = self.note_here() {
            return self.doc.footnotes.get(i).map_or(&[], |n| &n.paragraphs);
        }
        self.hf_here().map_or(&[], |h| h.paras_at(self.hf_cell))
    }

    /// Changes them. What the page is made of and the sections that show the same part follow
    pub(crate) fn hf_edit_paras(&mut self, footer: bool, at: Option<usize>, f: impl FnOnce(&mut Vec<typeset::Paragraph>)) {
        if let Some(i) = self.note_here() {
            if let Some(n) = self.doc.footnotes.get_mut(i) {
                f(&mut n.paragraphs);
                n.edited = true;
            }
            return;
        }
        let (key, part) = self.hf_slot;
        let hf = self.doc.hf_part_mut(key, part, footer);
        hf.edit_paras(self.hf_cell, at, f);
        // The pages are laid out from the copy `lay` made of the parts, so it takes the edit too
        let edited = hf.clone();
        self.doc.share_hf(key, part, footer);
        *self.hf_source.hf_part_mut(key, part, footer) = edited;
        self.hf_source.share_hf(key, part, footer);
    }

    /// The keys go to the text of this part, or of this cell of it
    pub(crate) fn hf_load(&mut self, slot: (Option<usize>, typeset::HfPart), cell: HfCell) {
        (self.hf_slot, self.hf_cell) = (slot, cell);
        self.hf_ed = Editor::new(&typeset::paras_text(self.hf_paras()));
        self.hf_stepped = false;
        self.pending_fmt = None;
    }

    /// The link the selection or the caret is in, whole: the letters around it with the same target
    pub(crate) fn link_range_here(&self) -> Option<(Range<usize>, CharFormat)> {
        let sel = self.scope_ed().selection();
        let of = |paras: &mut dyn Iterator<Item = &typeset::Paragraph>| {
            let mut at = 0usize;
            for p in paras {
                let end = at + p.text_len();
                if sel.start > end {
                    at = end + 1;
                    continue;
                }
                let mut found: Option<(Range<usize>, CharFormat)> = None;
                for r in &p.runs {
                    let next = at + r.text.len();
                    let target = |f: &CharFormat| (f.link.clone(), f.link_attrs.as_ref().and_then(|a| a.anchor.clone()));
                    let here = target(&r.fmt);
                    match &mut found {
                        Some((range, f)) if target(f) == here => range.end = next,
                        _ => {
                            // The link before this run is the one, when the selection lies in it
                            if found.as_ref().is_some_and(|(g, _)| g.start <= sel.start && sel.end <= g.end) {
                                break;
                            }
                            found = (here != (None, None)).then(|| (at..next, r.fmt.clone()));
                        }
                    }
                    at = next;
                }
                return found.filter(|(g, _)| g.start <= sel.start && sel.end <= g.end && g.start < g.end);
            }
            None
        };
        if self.hf_edit.is_some() {
            return of(&mut self.hf_paras().iter());
        }
        match self.target {
            Target::Body => of(&mut self.doc.paragraphs()),
            Target::Cell { table, row, col } => of(&mut self.cell_ref(table, row, col)?.paragraphs.iter()),
        }
    }

    /// Changes the runs of a range of the text the format commands work on
    pub(crate) fn fmt_apply_range(&mut self, range: Range<usize>, f: &dyn Fn(&mut Run)) {
        let part = match self.target {
            _ if self.hf_edit.is_some() => Part::Hf(range),
            Target::Body => Part::Body(range),
            Target::Cell { table, row, col } => Part::Cell { t: table, r: row, c: col, range: Some(range) },
        };
        self.apply_parts(&[part], f);
        self.dirty = true;
        self.relayout_keep();
    }

    /// Changes the paragraphs of the header or the footer that is edited, and lays the pages out
    pub(crate) fn hf_change(&mut self, f: impl FnOnce(&mut [typeset::Paragraph])) {
        let Some(footer) = self.hf_edit else { return };
        self.hf_edit_paras(footer, None, |paras| {
            if paras.is_empty() {
                paras.push(Default::default());
            }
            f(paras);
        });
        self.dirty = true;
        self.relayout_keep();
    }

    /// Changes the paragraphs of the header or the footer that its selection or caret touches
    pub(crate) fn hf_para(&mut self, f: impl Fn(&mut typeset::Paragraph)) {
        let sel = self.hf_ed.selection();
        let mut at = 0usize;
        self.hf_change(|paras| {
            for p in paras {
                let end = at + p.text_len();
                if sel.start <= end && sel.end >= at {
                    f(p);
                }
                at = end + 1;
            }
        });
    }

    /// The pending look, when it still belongs to where the caret is
    pub(crate) fn pending_here(&self) -> Option<&PendingFmt> {
        let p = self.pending_fmt.as_ref()?;
        let ed = self.scope_ed();
        (p.target == self.target
            && p.hf == self.hf_edit.is_some()
            && !ed.has_selection()
            && p.pos == ed.cursor()
            && p.len0 == ed.text().len())
        .then_some(p)
    }

    fn fmt_scope(&self, mode: Mode) -> Scope {
        if self.hf_edit.is_none() && self.extent_is_mixed() {
            if let Some(h) = self.range_of() {
                let mut parts = Vec::new();
                if h.body.start < h.body.end {
                    parts.push(Part::Body(h.body.clone()));
                }
                for (t, tb) in self.doc.tables().enumerate() {
                    for (r, row) in tb.rows.iter().enumerate() {
                        for c in 0..row.len() {
                            if h.covers(t, r, c) {
                                parts.push(Part::Cell { t, r, c, range: None });
                            }
                        }
                    }
                }
                return Scope::Parts(parts);
            }
        }
        let ed = self.scope_ed();
        let sel = ed.selection();
        let part = |range: Range<usize>| match self.target {
            _ if self.hf_edit.is_some() => Part::Hf(range),
            Target::Body => Part::Body(range),
            Target::Cell { table, row, col } => Part::Cell { t: table, r: row, c: col, range: Some(range) },
        };
        if mode == Mode::Paragraph {
            // Whole paragraphs (what a paragraph style puts on the text)
            let text = ed.text();
            let a = text[..sel.start.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
            let b = text[sel.end.min(text.len())..].find('\n').map_or(text.len(), |i| sel.end + i);
            return Scope::Parts(vec![part(a..b)]);
        }
        if sel.start < sel.end {
            return Scope::Parts(vec![part(sel)]);
        }
        if mode == Mode::Word {
            if let Some(w) = eo_word(ed.text(), sel.start) {
                return Scope::Parts(vec![part(w)]);
            }
        }
        Scope::Caret(sel.start)
    }

    /// The run the caret takes its look from, with a pending look put on it
    fn caret_run(&self, pos: usize) -> Option<Run> {
        if let Some(p) = self.pending_here() {
            return Some(p.tpl.clone());
        }
        if self.hf_edit.is_some() {
            // An empty header has no run yet: the plain look
            return Some(typeset::run_at_in(self.hf_paras().iter(), pos).cloned()
                .unwrap_or_else(|| Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }));
        }
        match self.target {
            Target::Body => self.doc.run_at_pos(pos).cloned(),
            Target::Cell { table, row, col } => {
                typeset::run_at_in(self.cell_ref(table, row, col)?.paragraphs.iter(), pos).cloned()
            }
        }
    }

    /// Calls `f` for the runs the ribbon takes its values from: the selected text, or the run
    /// at the caret
    pub(crate) fn fmt_visit(&self, f: &mut dyn FnMut(&Run)) {
        self.fmt_visit_p(&mut |r, _, _| f(r));
    }

    /// [`Self::fmt_visit`] with the style of the paragraph each run is in (cells of a selection
    /// have their own paragraphs) and whether the run is the one at the caret
    pub(crate) fn fmt_visit_p(&self, f: &mut dyn FnMut(&Run, Option<&str>, bool)) {
        if self.shape_text.is_some() {
            if let Some(r) = self.shape_run() {
                f(&r, None, true);
            }
            return;
        }
        let mut seen = 0usize;
        if let Scope::Parts(parts) = self.fmt_scope(Mode::Read) {
            let mut count = |p: &typeset::Paragraph, r: &Run| {
                seen += 1;
                f(r, p.style_id.as_deref(), false)
            };
            for part in &parts {
                match part {
                    Part::Body(r) => self.doc.visit_runs_p(r.clone(), &mut count),
                    Part::Hf(r) => {
                        typeset::visit_paras_runs_in(self.hf_paras().iter(), r.clone(), &mut count);
                    }
                    Part::Cell { t, r, c, range } => {
                        let Some(cell) = self.cell_ref(*t, *r, *c) else { continue };
                        let range = range.clone().unwrap_or(0..usize::MAX);
                        typeset::visit_paras_runs_in(cell.paragraphs.iter(), range, &mut count);
                    }
                }
            }
        }
        if seen == 0 {
            if let Some(r) = self.caret_run(self.scope_ed().selection().start) {
                f(&r, self.para_here().and_then(|p| p.style_id.as_deref()), true);
            }
        }
    }

    /// The kind of list each paragraph style of the document brings (a style with numbering,
    /// such as List Bullet, gives its paragraphs a list without a `w:numPr` in the paragraph)
    pub(crate) fn style_lists(&self) -> std::collections::HashMap<String, typeset::ListKind> {
        self.doc
            .styles
            .iter()
            .chain(self.doc.styles_new.iter())
            .filter_map(|s| {
                let k = self.doc.style_chain(&s.id)?.1.list?;
                (k != typeset::ListKind::None).then(|| (s.id.clone(), k))
            })
            .collect()
    }

    /// The list (`w:numId`) and the level that each paragraph style gives its paragraphs
    fn style_numbering(&self) -> std::collections::HashMap<String, (u32, u8)> {
        let styles = self.doc.styles.iter().chain(self.doc.styles_new.iter());
        styles
            .filter_map(|s| {
                let c = self.doc.style_chain(&s.id)?.1;
                Some((s.id.clone(), (c.list_id?, c.list_level.unwrap_or(0))))
            })
            .collect()
    }

    /// The bytes of the whole list when the caret (nothing selected) is in an item of the body:
    /// the paragraphs around it that are in the same list. Euro-Office changes the numbering of
    /// the whole list when a list button is pressed at the caret
    pub(crate) fn list_range_at_caret(&mut self) -> Option<Range<usize>> {
        self.list_range_info().map(|(r, _)| r)
    }

    /// [`Self::list_range_at_caret`], and whether the caret is in the first item of the list
    pub(crate) fn list_range_info(&mut self) -> Option<(Range<usize>, bool)> {
        if self.hf_edit.is_some() || self.target != Target::Body || self.ed.has_selection() || self.extent_is_mixed() {
            return None;
        }
        self.flush_target();
        let lists = self.style_lists();
        let from_style = self.style_numbering();
        let pos = self.ed.selection().start;
        let mut at = 0usize;
        let mut items: Vec<(Range<usize>, typeset::ListKind, (Option<u32>, Option<String>))> = Vec::new();
        let mut here = None;
        for p in self.doc.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            let r = at..at + len;
            if here.is_none() && pos >= r.start && pos <= r.end {
                here = Some(items.len());
            }
            let k = eff_list(p, &lists);
            // One list: the same kind, the same numbering (the style's for an item that has none of
            // its own) and, when nothing names a numbering, the same style
            let of_style = || p.style_id.as_ref().and_then(|i| from_style.get(i)).map(|(id, _)| *id);
            let id = if p.list == typeset::ListKind::None { p.list_id.or_else(of_style) } else { p.list_id };
            let key = (id, if id.is_none() { p.style_id.clone() } else { None });
            items.push((r, k, key));
            at += len + 1;
        }
        let i = here?;
        if items[i].1 == typeset::ListKind::None {
            return None;
        }
        let same = |j: usize| items[j].1 == items[i].1 && items[j].2 == items[i].2;
        let (mut a, mut b) = (i, i);
        while a > 0 && same(a - 1) {
            a -= 1;
        }
        while b + 1 < items.len() && same(b + 1) {
            b += 1;
        }
        Some((items[a].0.start..items[b].0.end, a == i))
    }

    /// The Increase and Decrease Indent buttons, as Euro-Office does them (sdkjs
    /// `Paragraph.IncreaseDecreaseIndent`): a paragraph outside a list moves its left indent to
    /// the next (previous) multiple of 12.5 mm, 709 twips, counted from the indent it has now,
    /// the style's included. In a list, the caret in the first item of the first level moves the
    /// whole list by 709 twips; any other item, and a selection, change the level by one
    pub(crate) fn indent_button(&mut self, up: bool) {
        let lists = self.style_lists();
        let style_left: std::collections::HashMap<String, i32> = self
            .doc
            .styles
            .iter()
            .chain(self.doc.styles_new.iter())
            .filter_map(|s| {
                let c = self.doc.style_chain(&s.id)?.1;
                Some((s.id.clone(), c.left_twips.or(c.list_left_twips)?))
            })
            .collect();
        let step = move |p: &typeset::Paragraph| -> i32 {
            let now = if p.left_twips != 0 {
                p.left_twips
            } else if p.indent > 0 {
                p.indent as i32 * 420
            } else if !p.ind_open(0) {
                0
            } else {
                p.style_id.as_ref().and_then(|i| style_left.get(i)).copied().unwrap_or(0)
            };
            eo_indent_step(now, up)
        };
        // The lists of the styles, and what the file says of the lists: an item takes the mark and
        // the indents of its new level
        let from_style = self.style_numbering();
        let level_of = |p: &typeset::Paragraph| match p.style_id.as_ref().and_then(|i| from_style.get(i)) {
            Some((_, l)) if p.list == typeset::ListKind::None => *l as usize,
            _ => p.level(),
        };
        // The caret in the first item of a list at the first level: the whole list moves
        let whole = match self.list_range_info() {
            Some((r, true)) if self.doc.para_at(self.ed.selection()).is_some_and(|p| level_of(p) == 0) => Some(r),
            _ => None,
        };
        if let Some(r) = whole {
            // What an item has from its style: the left indent and that of the first line
            let of_style: std::collections::HashMap<String, (i32, i32)> = lists
                .keys()
                .filter_map(|i| {
                    let c = self.doc.style_chain(i)?.1;
                    let left = c.left_twips.or(c.list_left_twips)?;
                    Some((i.clone(), (left, c.first_line_twips.or(c.list_first_twips).unwrap_or(0))))
                })
                .collect();
            self.para_ranged(Some(r), move |p| {
                if !p.indent_explicit && p.left_twips == 0 && p.first_line_twips == 0 && p.list == typeset::ListKind::None {
                    if let Some((left, first)) = p.style_id.as_ref().and_then(|i| of_style.get(i)) {
                        (p.left_twips, p.first_line_twips) = (*left, *first);
                    }
                }
                let now = if p.left_twips != 0 { p.left_twips } else { p.indent as i32 * 420 + 420 };
                // The hanging of the list item is kept as the first line's, so that the mark stays at the left edge
                if p.first_line_twips == 0 && p.first_line_chars.is_none() && p.left_twips == 0 {
                    p.first_line_twips = -420;
                }
                let hang = (-p.first_line_twips).max(0);
                let new = (now + if up { 709 } else { -709 }).max(hang).max(0);
                p.left_twips = new;
                p.state_indent(&[0, 2]);
            });
            return;
        }
        let defs = self.doc.list_defs.clone();
        self.para(move |p| {
            if eff_list_kind(p, &lists) != typeset::ListKind::None {
                let own = p.list != typeset::ListKind::None;
                let of_style = p.style_id.as_ref().and_then(|i| from_style.get(i)).copied();
                let id = if own { p.list_id } else { of_style.map(|(id, _)| id) };
                if let Some((id, def)) = id.and_then(|id| Some((id, defs.get(&id)?))) {
                    let now = if own { p.level() } else { of_style.map_or(0, |(_, l)| l as usize) };
                    let l = if up { (now + 1).min(8) } else { now.saturating_sub(1) };
                    if l != now && def.levels[l] != typeset::ListLevelDef::default() {
                        p.set_docx_level(id, def, l);
                        return;
                    }
                    if l == now {
                        return;
                    }
                    // A list that states nothing of that level: the item keeps its mark and moves
                    // its indent
                    p.left_twips = (p.left_twips + if up { 420 } else { -420 }).max((-p.first_line_twips).max(0));
                    p.state_indent(&[0, 2]);
                    return;
                }
                // Another level of the list; an item with an indent of its own moves with it
                let l = if up { (p.indent + 1).min(8) } else { p.indent.saturating_sub(1) };
                if p.left_twips != 0 && l != p.indent {
                    p.left_twips = (p.left_twips + if up { 720 } else { -720 }).max(0);
                }
                p.indent = l;
                return;
            }
            p.left_twips = step(p);
            p.indent = 0;
            p.state_indent(&[0]);
        });
    }

    /// The Clear Formatting button, as Euro-Office does it (`ClearParagraphFormatting(true, true)`):
    /// the characters lose their own look, size and font (the highlight and the language stay;
    /// links, fields and the like stay as they are), the same scope as the character buttons. A
    /// paragraph also loses its style and its own format (a heading or a list item becomes a
    /// plain paragraph) when the caret is in it, when the selection takes in a whole paragraph
    /// or when it reaches over more than one paragraph. Part of one paragraph keeps the
    /// paragraph as it is
    pub(crate) fn clear_formatting(&mut self) {
        if self.refuse_external_table() {
            return;
        }
        let paragraph_too = if self.hf_edit.is_none() && self.extent_is_mixed() {
            true
        } else {
            let sel = self.scope_ed().selection();
            let text = self.scope_ed().text();
            let at = sel.start.min(text.len());
            let a = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let b = text[at..].find('\n').map_or(text.len(), |i| at + i);
            sel.start == sel.end || sel.end > b || (sel.start <= a && sel.end >= b)
        };
        if paragraph_too {
            let id = self.doc.role_style(typeset::ParaStyle::Body);
            self.para(|p| {
                p.style = typeset::ParaStyle::Body;
                p.style_id = id.clone();
                p.reset_direct_format();
            });
        }
        self.fmt_apply(&|r: &mut Run| {
            let old = std::mem::take(&mut r.fmt);
            r.size_pt = None;
            r.font = None;
            r.fmt.highlight = old.highlight;
            r.fmt.lang = old.lang;
            r.fmt.lang_kept = old.lang_kept;
            r.fmt.field = old.field;
            r.fmt.merge = old.merge;
            r.fmt.ruby = old.ruby;
            r.fmt.ruby_kept = old.ruby_kept;
            r.fmt.footnote = old.footnote;
            r.fmt.sdt = old.sdt;
            r.fmt.sdt_raw = old.sdt_raw;
            r.fmt.link = old.link;
            r.fmt.link_attrs = old.link_attrs;
            if r.fmt.link.is_some() || r.fmt.link_attrs.is_some() {
                r.fmt.style_id = old.style_id;
            }
            r.fmt.rev = old.rev;
            r.fmt.rpr_change = old.rpr_change;
        });
    }

    /// The bytes of the paragraphs that stand joined with the caret's paragraph in one box: those
    /// next to it that have the same border and the same left and right indent. Euro-Office puts
    /// the border of the button on all of them when nothing is selected (sdkjs
    /// `controller_SetParagraphBorders`). `None` with a selection or outside the body
    pub(crate) fn joined_range_at_caret(&mut self) -> Option<Range<usize>> {
        if self.hf_edit.is_some() || self.target != Target::Body || self.ed.has_selection() || self.extent_is_mixed() {
            return None;
        }
        self.flush_target();
        let pos = self.ed.selection().start;
        let mut at = 0usize;
        let mut items: Vec<(Range<usize>, _)> = Vec::new();
        let mut here = None;
        for p in self.doc.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            let r = at..at + len;
            if here.is_none() && pos >= r.start && pos <= r.end {
                here = Some(items.len());
            }
            items.push((r, (p.border, p.boxed, p.left_twips, p.right_twips)));
            at += len + 1;
        }
        let i = here?;
        let (mut a, mut b) = (i, i);
        while a > 0 && items[a - 1].1 == items[i].1 {
            a -= 1;
        }
        while b + 1 < items.len() && items[b + 1].1 == items[i].1 {
            b += 1;
        }
        Some(items[a].0.start..items[b].0.end)
    }

    /// [`Self::para`] on all paragraphs joined with the caret's one (see [`Self::joined_range_at_caret`])
    pub(crate) fn border_para(&mut self, f: impl Fn(&mut typeset::Paragraph)) {
        let over = self.joined_range_at_caret();
        self.para_ranged(over, f);
    }

    /// [`Self::para`] on the whole list when the caret is in one (see [`Self::list_range_at_caret`])
    pub(crate) fn list_para(&mut self, f: impl Fn(&mut typeset::Paragraph)) {
        let over = self.list_range_at_caret();
        self.para_ranged(over, f);
    }

    /// The id of the style List Paragraph, which Euro-Office gives the items of a new list
    pub(crate) fn list_paragraph_id(&self) -> Option<String> {
        self.doc
            .styles
            .iter()
            .chain(self.doc.styles_new.iter())
            .find(|s| s.kind == "paragraph" && s.name.to_lowercase().replace(' ', "") == "listparagraph")
            .map(|s| s.id.clone())
    }

    /// The Bullets and Numbering buttons (and "None" of their lists). Pressed where the paragraph
    /// has that list: the list goes, also the one a style such as List Bullet brings (the paragraph
    /// then says `w:numId` 0). Otherwise the paragraph gets the list; a plain paragraph takes the
    /// style List Paragraph, as in Euro-Office. At the caret in a list the items of the caret's level
    /// change (sdkjs `NumberingApplicator.GetParagraphs`), the ones below them stay
    pub(crate) fn list_button(&mut self, kind: typeset::ListKind) {
        let on = !self.look_pressed(if kind == typeset::ListKind::Bullet { "markers" } else { "numbering" });
        let lists = self.style_lists();
        let list_par = self.list_paragraph_id();
        let level = |p: &typeset::Paragraph| p.list_level.map_or(p.indent as usize, |l| l.level as usize);
        let here = self.list_range_at_caret().and_then(|_| self.para_here().map(level));
        self.list_para(move |p| {
            if here.is_some_and(|l| l != level(p)) {
                return;
            }
            let from_style = p.style_id.as_ref().is_some_and(|i| lists.contains_key(i));
            if on {
                // The button applies the first tile of its gallery (Euro-Office: the round bullet,
                // `1.` in decimal), so that the page and the file state the same mark at every
                // level. The style's own mark must not show through
                let first = if kind == typeset::ListKind::Bullet {
                    typeset::presets_of(typeset::PresetKind::Bullet).next()
                } else {
                    typeset::presets_of(typeset::PresetKind::Number).find(|q| q.levels[0].fmt == typeset::ListNumFmt::Decimal && q.levels[0].text == "%1.")
                };
                crate::listgallery::clear_list_mark(p);
                if let Some(first) = first {
                    crate::listgallery::set_preset_mark(p, first);
                }
                p.list = kind;
                if p.style_id.is_none() && p.style == typeset::ParaStyle::Body {
                    p.style_id = list_par.clone();
                }
            } else {
                Self::take_list_off(p, from_style, list_par.as_deref());
            }
        });
    }

    /// Takes the list off a paragraph, with the indent the list gave it
    pub(crate) fn take_list_off(p: &mut typeset::Paragraph, from_style: bool, list_par: Option<&str>) {
        let own = p.list != typeset::ListKind::None;
        crate::listgallery::clear_list_mark(p);
        p.list = typeset::ListKind::None;
        // The style's list is taken away with `w:numId` 0
        p.list_off = from_style;
        if own {
            p.indent = 0;
            p.left_twips = 0;
            p.first_line_twips = 0;
            p.first_line_chars = None;
        }
        if list_par.is_some() && p.style_id.as_deref() == list_par {
            p.style_id = None;
        }
        if own {
            // The 0 is said only where a style could have an indent
            p.indent_explicit = p.style_id.is_some();
            p.ind_chars = None;
        }
    }

    /// The paragraphs the paragraph buttons and the ribbon's paragraph values look at: those of
    /// the selected cells, or those the selection or the caret touches
    pub(crate) fn scope_paras(&self) -> Vec<&typeset::Paragraph> {
        fn touched<'a>(paras: impl Iterator<Item = &'a typeset::Paragraph>, range: &Range<usize>) -> Vec<&'a typeset::Paragraph> {
            let mut at = 0usize;
            let mut v = Vec::new();
            for p in paras {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                let (ps, pe) = (at, at + len);
                at = pe + 1;
                if range.start <= pe && range.end >= ps {
                    v.push(p);
                }
            }
            v
        }
        let Scope::Parts(parts) = self.fmt_scope(Mode::Paragraph) else {
            return self.para_here().into_iter().collect();
        };
        let mut out = Vec::new();
        for part in &parts {
            match part {
                Part::Body(r) => out.extend(touched(self.doc.paragraphs(), r)),
                Part::Hf(r) => out.extend(touched(self.hf_paras().iter(), r)),
                Part::Cell { t, r, c, range } => {
                    let Some(cell) = self.cell_ref(*t, *r, *c) else { continue };
                    match range {
                        None => out.extend(cell.paragraphs.iter()),
                        Some(range) => out.extend(touched(cell.paragraphs.iter(), range)),
                    }
                }
            }
        }
        if out.is_empty() {
            out.extend(self.para_here());
        }
        out
    }

    /// The character look the ribbon shows: the first run's, where a value that differs
    /// between runs counts as not set (as Euro-Office shows a mixed bold as not pressed)
    pub(crate) fn fmt_now(&self) -> CharFormat {
        let mut first: Option<CharFormat> = None;
        let mut mixed = [false; 8];
        self.fmt_visit(&mut |r| match &first {
            None => first = Some(r.fmt.clone()),
            Some(f) => {
                let g = &r.fmt;
                mixed[0] |= f.bold != g.bold;
                mixed[1] |= f.italic != g.italic;
                mixed[2] |= f.underline != g.underline;
                mixed[3] |= f.strike != g.strike;
                mixed[4] |= f.superscript != g.superscript;
                mixed[5] |= f.subscript != g.subscript;
                mixed[6] |= f.color != g.color;
                mixed[7] |= f.highlight != g.highlight;
            }
        });
        let mut f = first.unwrap_or_default();
        if mixed[0] { f.bold = false }
        if mixed[1] { f.italic = false }
        if mixed[2] { f.underline = false }
        if mixed[3] { f.strike = false }
        if mixed[4] { f.superscript = false }
        if mixed[5] { f.subscript = false }
        if mixed[6] { f.color = None }
        if mixed[7] { f.highlight = None }
        f
    }

    /// Changes the runs a character button acts on (see the module text)
    pub(crate) fn fmt_apply(&mut self, f: &dyn Fn(&mut Run)) {
        self.fmt_apply_in(Mode::Word, f);
    }

    /// [`Self::fmt_apply`] on the whole paragraphs of the selection or caret
    pub(crate) fn fmt_apply_para(&mut self, f: &dyn Fn(&mut Run)) {
        self.fmt_apply_in(Mode::Paragraph, f);
    }

    fn fmt_apply_in(&mut self, mode: Mode, f: &dyn Fn(&mut Run)) {
        if self.shape_text.is_some() {
            self.shape_fmt_apply(f);
            return;
        }
        if self.refuse_external_table() {
            return;
        }
        let scope = self.fmt_scope(mode);
        if let Scope::Caret(pos) = scope {
            // Nothing in the text changes: the next typed text gets the look
            let Some(mut tpl) = self.caret_run(pos) else { return };
            f(&mut tpl);
            // At the end of a paragraph (or in an empty one) the paragraph mark takes the look too,
            // so that the next paragraph continues in it, as in Euro-Office
            let text = self.scope_ed().text();
            let pos_c = pos.min(text.len());
            if !text[pos_c..].starts_with('\n') && pos_c < text.len() {
                // not at the end of a paragraph
            } else {
                let mark = tpl.clone();
                self.para(move |p| {
                    let mut m = mark.clone();
                    m.text.clear();
                    if p.runs.iter().all(|r| r.text.is_empty()) {
                        // An empty paragraph keeps its mark in its one empty run
                        p.runs = vec![m];
                    } else {
                        p.mark = Some(Box::new(m));
                    }
                    p.rev.mark_rpr = None;
                });
            }
            self.pending_fmt = Some(PendingFmt { target: self.target, hf: self.hf_edit.is_some(), pos, len0: self.scope_ed().text().len(), tpl });
            return;
        }
        let Scope::Parts(parts) = scope else { return };
        // A look is put on the document itself, so plain text undo does not bring it back
        self.checkpoint(false);
        self.flush_target();
        self.apply_parts(&parts, f);
        self.dirty = true;
        self.relayout_keep();
    }

    fn apply_parts(&mut self, parts: &[Part], f: &dyn Fn(&mut Run)) {
        for part in parts {
            match part {
                Part::Body(r) => self.doc.apply_run_range(r.clone(), |run| f(run)),
                Part::Hf(r) => self.hf_change(|paras| typeset::apply_runs_in(paras.iter_mut(), r.clone(), f)),
                Part::Cell { t, r, c, range } => {
                    let Some(tb) = self.table_mut(*t) else { continue };
                    let Some(cell) = tb.rows.get_mut(*r).and_then(|row| row.get_mut(*c)) else { continue };
                    match range {
                        None => {
                            for p in &mut cell.paragraphs {
                                for run in &mut p.runs {
                                    f(run);
                                }
                            }
                        }
                        Some(range) => {
                            let text = typeset::paras_text(&cell.paragraphs);
                            let mut a = range.start.min(text.len());
                            while a > 0 && !text.is_char_boundary(a) {
                                a -= 1;
                            }
                            let mut b = range.end.min(text.len());
                            while b < text.len() && !text.is_char_boundary(b) {
                                b += 1;
                            }
                            typeset::apply_runs_in(cell.paragraphs.iter_mut(), a..b, f);
                        }
                    }
                }
            }
        }
    }

    /// Text was typed where a character button had been pressed with the caret outside a word:
    /// the new text takes the pending look. Called when the text of the editor has changed
    pub(crate) fn apply_pending_fmt(&mut self) {
        let Some(p) = self.pending_fmt.take() else { return };
        let ed = self.scope_ed();
        let (cur, len) = (ed.cursor(), ed.text().len());
        if p.target != self.target || p.hf != self.hf_edit.is_some() || ed.has_selection() || len <= p.len0 || cur != p.pos + (len - p.len0) {
            return;
        }
        self.flush_target();
        let tpl = p.tpl;
        // Enter typed at the end of a paragraph whose mark has the look: the paragraph that
        // starts there continues in it. The text alone cannot say whether Enter was pressed at the end
        // of one paragraph or at the start of the next, so it is done here, where the caret is known
        if !p.hf && p.target == Target::Body && self.ed.text()[p.pos..cur] == *"\n" {
            let k = self.ed.text()[..cur].matches('\n').count();
            let mut look = tpl.clone();
            self.doc.end_link(&mut look.fmt);
            if let Some(np) = self.doc.paragraphs_mut().nth(k).filter(|np| np.runs.iter().all(|r| r.text.is_empty())) {
                let mut m = look;
                m.text.clear();
                np.runs = vec![m];
            }
        }
        let put = move |r: &mut Run| {
            r.size_pt = tpl.size_pt;
            r.font = tpl.font.clone();
            let keep = (r.fmt.field.take(), r.fmt.ruby.take(), r.fmt.rpr_change.take());
            r.fmt = tpl.fmt.clone();
            (r.fmt.field, r.fmt.ruby, r.fmt.rpr_change) = keep;
        };
        let part = match self.target {
            _ if p.hf => Part::Hf(p.pos..cur),
            Target::Body => Part::Body(p.pos..cur),
            Target::Cell { table, row, col } => Part::Cell { t: table, r: row, c: col, range: Some(p.pos..cur) },
        };
        self.apply_parts(&[part], &put);
    }

    /// Select all (Ctrl+A, the Select All button): the whole document, tables included. With a
    /// table in the document it is a selection across texts ([`Self::range_of`]), so that a
    /// character button reaches the cells, Delete takes the tables out and Copy takes them.
    pub(crate) fn select_all_doc(&mut self) {
        let main = std::ptr::eq::<Editor>(self.editor_ref(), &self.ed);
        if !main || self.doc.tables().next().is_none() || self.code.is_some() {
            self.editor().select_all();
            return;
        }
        self.flush_target();
        let cell_end = |t: usize, r: usize, c: usize, this: &Self| TextPoint { cell: Some((t, r, c)), byte: this.ten_no_text(Some((t, r, c))).len() };
        let first = match self.doc.blocks.first() {
            Some(typeset::Block::Table(_)) => TextPoint { cell: Some((0, 0, 0)), byte: 0 },
            _ => TextPoint { cell: None, byte: 0 },
        };
        let last = match self.doc.blocks.last() {
            Some(typeset::Block::Table(tb)) => {
                let t = self.doc.tables().count() - 1;
                let r = tb.rows.len().saturating_sub(1);
                let c = tb.rows.get(r).map_or(0, |row| row.len().saturating_sub(1));
                cell_end(t, r, c, self)
            }
            _ => TextPoint { cell: None, byte: self.doc.body_text().len() },
        };
        self.extent = Some((first, last));
        if self.range_of().is_none() {
            self.extent = None;
            self.ed.select_all();
        }
    }

    /// Whether something is selected for a look that is not put on the word at the caret
    pub(crate) fn has_fmt_selection(&self) -> bool {
        (self.hf_edit.is_none() && self.extent_is_mixed()) || self.scope_ed().has_selection()
    }

    /// The paragraph the caret (or the start of the selection) is in
    fn para_here(&self) -> Option<&typeset::Paragraph> {
        if self.hf_edit.is_some() {
            let start = self.hf_ed.selection().start.min(self.hf_ed.text().len());
            return self.hf_paras().get(self.hf_ed.text()[..start].matches('\n').count());
        }
        match self.target {
            Target::Body => self.doc.para_at(self.ed.selection()),
            Target::Cell { table, row, col } => {
                let start = self.ed.selection().start.min(self.ed.text().len());
                let k = self.ed.text()[..start].matches('\n').count();
                self.cell_ref(table, row, col)?.paragraphs.get(k)
            }
        }
    }

    /// Whether a character or paragraph button looks pressed for the selection or caret:
    /// the look is set on the text itself or comes from the style of its paragraph
    pub(crate) fn look_pressed(&self, id: &str) -> bool {
        let style = |get: fn(&typeset::StyleLook) -> Option<bool>| -> bool {
            self.scope_paras()
                .first()
                .and_then(|p| self.doc.para_chain(p))
                .is_some_and(|(lk, _)| get(&lk) == Some(true))
        };
        if self.shape_text.is_some() && id.starts_with("align-") {
            return self.shape_align().is_some_and(|a| {
                matches!((id, a), ("align-left", Align::Left) | ("align-center", Align::Center) | ("align-right", Align::Right))
            });
        }
        match id {
            "bold" => self.fmt_now().bold || style(|l| l.bold),
            "italic" => self.fmt_now().italic || style(|l| l.italic),
            "underline" => self.fmt_now().underline || style(|l| l.underline),
            "strikeout" => self.fmt_now().strike || style(|l| l.strike),
            "superscript" => self.fmt_now().superscript,
            "subscript" => self.fmt_now().subscript,
            "align-left" | "align-center" | "align-right" | "align-just" | "align-dist" => {
                let want = match id {
                    "align-left" => typeset::Align::Left,
                    "align-center" => typeset::Align::Center,
                    "align-right" => typeset::Align::Right,
                    "align-just" => typeset::Align::Justify,
                    _ => typeset::Align::Distribute,
                };
                let ps = self.scope_paras();
                !ps.is_empty() && ps.iter().all(|p| p.align == want)
            }
            "markers" | "numbering" => {
                let want = if id == "markers" { typeset::ListKind::Bullet } else { typeset::ListKind::Number };
                let lists = self.style_lists();
                let ps = self.scope_paras();
                !ps.is_empty() && ps.iter().all(|p| eff_list(p, &lists) == want)
            }
            _ => false,
        }
    }

    /// The selected text as a fragment with its looks, for Copy and Cut. `None` when the
    /// selection is not one text of the document (a selection across texts, a panel)
    pub(crate) fn selection_fragment(&self) -> Option<(String, typeset::Fragment)> {
        if self.shape_text.is_some() && self.extent.is_none() && std::ptr::eq::<Editor>(self.editor_ref(), &self.shape_ed) {
            return self.shape_selection_fragment();
        }
        if self.extent.is_some() || !std::ptr::eq::<Editor>(self.editor_ref(), &self.ed) {
            return None;
        }
        let sel = self.ed.selection();
        let text = self.ed.text().get(sel.clone())?.to_string();
        let frag = match self.target {
            Target::Body => self.doc.fragment(sel),
            Target::Cell { table, row, col } => {
                typeset::fragment_in(self.cell_ref(table, row, col)?.paragraphs.iter(), sel)
            }
        };
        (frag.text() == text).then_some((text, frag))
    }

    /// The blocks a selection across texts covers, for Copy: the paragraphs of the body part cut to
    /// the selection, and the selected rows or cells of each table as a table of its own
    pub(crate) fn extent_blocks(&self) -> Vec<typeset::Block> {
        let Some(h) = self.range_of() else { return Vec::new() };
        let mut out = Vec::new();
        let (mut at, mut ti) = (0usize, 0usize);
        for b in &self.doc.blocks {
            match b {
                typeset::Block::Para(p) => {
                    let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                    let (a, z) = (at.max(h.body.start), (at + len).min(h.body.end));
                    let whole = at >= h.body.start && at + len <= h.body.end && h.body.start < h.body.end;
                    // (a selection that ends at the start of a paragraph holds the end of the one
                    // before it, so what it is pasted in front of stays a paragraph of its own)
                    let end = at == h.body.end && h.body.start < at;
                    if a < z || whole || end {
                        let f = typeset::fragment_in([p], a.saturating_sub(at)..z.max(a).saturating_sub(at));
                        out.extend(f.paras.into_iter().map(typeset::Block::Para));
                    }
                    at += len + 1;
                }
                typeset::Block::Table(tb) => {
                    if let Some((_, r0, r1, ..)) = h.cells.filter(|c| c.0 == ti) {
                        // Whole rows go as rows, however wide the widths of the columns say the table is
                        let whole = (r0..r1 + 1).all(|r| (0..tb.rows[r].len()).all(|c| { let g = tb.grid_of(r, c); g.start >= h.grid.start && g.end <= h.grid.end }));
                        out.push(typeset::Block::Table(tb.copy_part(r0..r1 + 1, (!whole).then(|| h.grid.clone()))));
                    } else {
                        for &(t, r0, r1) in h.rows.iter().filter(|r| r.0 == ti) {
                            let _ = t;
                            out.push(typeset::Block::Table(tb.copy_part(r0..r1 + 1, None)));
                        }
                    }
                    ti += 1;
                }
            }
        }
        out
    }

    /// Keeps the looks of what was just copied, to put them back when it is pasted here
    pub(crate) fn remember_copied(&self) {
        if self.extent.is_some() {
            // A selection across texts: the paragraphs and the tables it covers
            let blocks = self.extent_blocks();
            let styles = self.styles_of(&blocks);
            let (notes, note_styles) = self.notes_of(&blocks);
            keep_clip(Clip { text: self.extent_text(), frag: Default::default(), blocks, from: self.doc_no, styles: [styles, note_styles].concat(), notes, lists: self.doc.list_defs.clone() });
        } else if let Some((text, frag)) = self.selection_fragment() {
            let paras: Vec<_> = frag.paras.iter().cloned().map(typeset::Block::Para).collect();
            let (notes, note_styles) = self.notes_of(&paras);
            keep_clip(Clip { text, frag, blocks: Vec::new(), from: self.doc_no, styles: [self.styles_of(&paras), note_styles].concat(), notes, lists: self.doc.list_defs.clone() });
        }
    }

    /// The looks kept for `text` when it was copied in this program. They are used only while
    /// the text on the clipboard is the text that was copied
    pub(crate) fn copied_fragment(&mut self, text: &str) -> Option<typeset::Fragment> {
        let (mut frag, from, styles, notes, lists) = RICH_CLIP
            .with(|g| g.borrow().as_ref().filter(|c| c.text == text && !c.frag.paras.is_empty()).map(|c| (c.frag.clone(), c.from, c.styles.clone(), c.notes.clone(), c.lists.clone())))?;
        let names = self.adopt_styles(&styles, from);
        let marks = self.adopt_notes(notes, from, &names);
        for p in &mut frag.paras {
            self.adopt_list(p, from);
            rename_styles(p, &names);
            rename_notes(p, &marks);
            if from != self.doc_no {
                p.forget_theme_colours();
            }
        }
        self.adopt_defs(&lists, from);
        Some(frag)
    }

    /// The styles that `blocks` name, each with the ones it is based on, to go with a copy
    fn styles_of(&self, blocks: &[typeset::Block]) -> Vec<typeset::StyleInfo> {
        let mut ids: Vec<String> = Vec::new();
        typeset::each_paragraph(blocks, &mut |p| {
            for id in p.style_id.iter().chain(p.runs.iter().filter_map(|r| r.fmt.style_id.as_ref())) {
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        });
        let mut out: Vec<typeset::StyleInfo> = Vec::new();
        while let Some(id) = ids.pop() {
            if out.iter().any(|s| s.id == id) {
                continue;
            }
            if let Some(s) = self.doc.styles.iter().chain(&self.doc.styles_new).find(|s| s.id == id) {
                ids.extend(s.based_on.clone());
                let mut s = s.clone();
                // The faces as they are here: a face of the theme can be another one there, and
                // a style that names only the East Asian face takes the Latin one from below
                if s.look.font.is_some() && s.look.font_latin.is_none() {
                    s.look.font_latin = self.doc.style_font_latin(Some(&id)).or_else(|| self.doc.font_latin.clone());
                }
                (s.look.font_theme, s.look.font_theme_ea) = (None, None);
                out.push(s);
            }
        }
        out
    }

    /// The footnotes and endnotes whose marks stand in `blocks`, to go with a copy, and the styles
    /// they name
    fn notes_of(&self, blocks: &[typeset::Block]) -> (Vec<typeset::Footnote>, Vec<typeset::StyleInfo>) {
        let mut notes: Vec<typeset::Footnote> = Vec::new();
        typeset::each_paragraph(blocks, &mut |p| {
            for f in p.runs.iter().filter_map(|r| r.fmt.footnote.as_ref()) {
                notes.extend(self.doc.footnotes.iter().find(|n| n.id == f.id && n.endnote == f.endnote).cloned());
            }
        });
        let paras: Vec<typeset::Block> = notes.iter().flat_map(|n| n.paragraphs.iter().cloned().map(typeset::Block::Para)).collect();
        (notes, self.styles_of(&paras))
    }

    /// A pasted mark of a footnote has a note of its own with the text of the one copied. A mark
    /// that was cut out of this document has its note here still and takes it back. A header, a
    /// footer and a box take no notes (ECMA-376 17.11.14 gives them to the main text), so the
    /// marks go. What each mark becomes
    fn adopt_notes(&mut self, notes: Vec<typeset::Footnote>, from: u64, names: &std::collections::HashMap<String, String>) -> NoteMarks {
        if !std::ptr::eq::<Editor>(self.editor_ref(), &self.ed) || !matches!(self.target, Target::Body | Target::Cell { .. }) {
            return None;
        }
        let mut used = std::collections::HashSet::new();
        typeset::each_paragraph(&self.doc.blocks, &mut |p| {
            used.extend(p.runs.iter().filter_map(|r| r.fmt.footnote.as_ref()).map(|f| (f.id.clone(), f.endnote)));
        });
        let mut marks = std::collections::HashMap::new();
        for mut n in notes {
            let old = (n.id, n.endnote);
            let here = from == self.doc_no && !used.contains(&old) && self.doc.footnotes.iter().any(|f| f.id == old.0 && f.endnote == old.1);
            let new = if here {
                typeset::FootnoteRef { id: old.0.clone(), endnote: old.1 }
            } else {
                for p in &mut n.paragraphs {
                    // (the bytes of the file have the number of the note and pictures of that file)
                    p.src = None;
                    p.anchors.clear();
                    p.images.clear();
                    p.images_new.clear();
                    if from != self.doc_no {
                        self.adopt_list(p, from);
                        p.forget_theme_colours();
                    }
                    rename_styles(p, names);
                }
                self.doc.add_footnote(n.endnote, n.paragraphs)
            };
            marks.insert(old, new);
        }
        Some(marks)
    }

    /// Text copied in another document keeps its styles: a style that this document has by name
    /// is the one of this document, and one that it does not have is added (Euro-Office
    /// `tryAddStyle`). The ids that are others here
    fn adopt_styles(&mut self, styles: &[typeset::StyleInfo], from: u64) -> std::collections::HashMap<String, String> {
        let mut names = std::collections::HashMap::new();
        // (a text document has no definitions of styles; its looks are the template's)
        if from == self.doc_no || self.native {
            return names;
        }
        let mut new = Vec::new();
        for s in styles {
            let here = || self.doc.styles.iter().chain(&self.doc.styles_new);
            if let Some(d) = here().find(|d| d.kind == s.kind && d.name.eq_ignore_ascii_case(&s.name)) {
                names.insert(s.id.clone(), d.id.clone());
                continue;
            }
            let free = |id: &str| here().all(|d| d.id != id) && new.iter().all(|d: &typeset::StyleInfo| d.id != id);
            let id = (0..).map(|n| if n == 0 { s.id.clone() } else { format!("{}{n}", s.id) }).find(|id| free(id)).unwrap_or_default();
            names.insert(s.id.clone(), id.clone());
            new.push(typeset::StyleInfo { id, default: false, odf: None, ..s.clone() });
        }
        for s in &mut new {
            s.para.list_id = s.para.list_id.map(|old| self.adopted_list(old, from));
            for id in [&mut s.based_on, &mut s.next] {
                *id = id.take().and_then(|x| names.get(&x).cloned());
            }
        }
        self.doc.styles_new.extend(new);
        names
    }

    /// The number of a list (`list_id`) means nothing outside its document: an item copied in the
    /// document `from` joins a list of its own here, and the items of one list stay together, also
    /// when they are pasted one after the other
    fn adopt_list(&self, p: &mut typeset::Paragraph, from: u64) {
        if let Some(old) = p.list_id.filter(|_| from != self.doc_no) {
            p.list_id = Some(self.adopted_list(old, from));
        }
    }

    /// The number here of the list `old` of the document `from`
    fn adopted_list(&self, old: u32, from: u64) -> u32 {
        LISTS_PASTED.with(|m| {
            *m.borrow_mut().entry((from, self.doc_no, old)).or_insert_with(|| match typeset::preset_of_list_id(old) {
                Some((preset, _)) => typeset::preset_list_id(preset.id, self.next_preset_instance()),
                None => typeset::new_list_id(),
            })
        })
    }

    /// The lists that came along keep the numbers of their levels: how each counts goes with it.
    /// Lists that counted together there do so here
    fn adopt_defs(&mut self, lists: &std::collections::BTreeMap<u32, typeset::ListDef>, from: u64) {
        if from == self.doc_no {
            return;
        }
        // (the numbers of the definitions are other numbers than those of the lists)
        const SHARED: u32 = 0x1000_0000;
        for (old, def) in lists {
            let Some(new) = LISTS_PASTED.with(|m| m.borrow().get(&(from, self.doc_no, *old)).copied()) else { continue };
            if !self.doc.list_defs.contains_key(&new) {
                let shared = self.adopted_list(def.shared | SHARED, from);
                self.doc.list_defs.insert(new, typeset::ListDef { shared, ..def.clone() });
            }
        }
    }

    /// The blocks kept for `text` when a selection with a table in it was copied in this program
    pub(crate) fn copied_blocks(&mut self, text: &str) -> Option<Vec<typeset::Block>> {
        let (mut blocks, from, styles, notes, lists) = RICH_CLIP.with(|g| {
            g.borrow()
                .as_ref()
                .filter(|c| c.text == text && c.blocks.iter().any(|b| matches!(b, typeset::Block::Table(_))))
                .map(|c| (c.blocks.clone(), c.from, c.styles.clone(), c.notes.clone(), c.lists.clone()))
        })?;
        let names = self.adopt_styles(&styles, from);
        let marks = self.adopt_notes(notes, from, &names);
        typeset::each_paragraph_mut(&mut blocks, &mut |p| {
            self.adopt_list(p, from);
            rename_styles(p, &names);
            rename_notes(p, &marks);
        });
        if from != self.doc_no {
            for b in &mut blocks {
                match b {
                    typeset::Block::Para(p) => p.forget_theme_colours(),
                    typeset::Block::Table(t) => t.forget_theme_colours(),
                }
            }
        }
        self.adopt_defs(&lists, from);
        Some(blocks)
    }

    /// Pastes a selection across texts that was copied in this program: a stretch of the body goes
    /// into the text, cells into the cells from the caret on (whole rows of a table as wide as
    /// this one go in as rows). What is selected goes first. False when it cannot be pasted so
    pub(crate) fn paste_copied(&mut self, blocks: &[typeset::Block]) -> bool {
        if !std::ptr::eq::<Editor>(self.editor_ref(), &self.ed) {
            return false;
        }
        let only_table = match blocks {
            [typeset::Block::Table(t)] => Some(t),
            _ => None,
        };
        if let Target::Cell { table, row, col } = self.target {
            // Into the selected cells, or from the cell with the caret on
            let (table, row, g) = match self.table_block() {
                Some(b) if b.cells.len() > 1 => (b.table, b.r0, b.grid.start),
                _ => (table, row, self.doc.tables().nth(table).map_or(0, |t| t.grid_of(row, col).start)),
            };
            let Some(from) = only_table.filter(|_| !crate::exttable::is_external(&self.doc, table)) else { return false };
            let selected = self.extent.take().is_some();
            self.flush_target();
            let Some(t) = self.table_mut(table) else { return false };
            let (row, g) = if !selected && from.grid_width() == t.grid_width() {
                t.paste_rows(row, from);
                (row, 0)
            } else {
                t.paste_cells(row, g, from);
                (row, g)
            };
            let col = t.cell_at_grid(row, g);
            self.retarget_fresh(Target::Cell { table, row, col });
        } else {
            if self.extent.is_some() {
                let all = self.all_selected();
                self.extent_remove();
                self.plain_after_all(all);
            }
            if self.target != Target::Body {
                return self.paste_copied(blocks);
            }
            self.flush_target();
            if self.ed.has_selection() {
                self.ed.insert("");
                self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
            }
            let at = self.ed.cursor();
            let Some(caret) = self.doc.paste_range(at, blocks) else { return false };
            self.retarget_fresh(Target::Body);
            self.ed.move_to(caret.min(self.ed.text().len()), false);
        }
        self.dirty = true;
        self.relayout_keep();
        true
    }

    /// Puts blocks (pasted Markdown) in the body at the caret; the selection goes. False when the
    /// caret is not in the body
    pub(crate) fn paste_blocks(&mut self, blocks: &[typeset::Block]) -> bool {
        if self.target != Target::Body || self.extent.is_some() || !std::ptr::eq::<Editor>(self.editor_ref(), &self.ed) {
            return false;
        }
        self.flush_target();
        if self.ed.has_selection() {
            self.ed.insert("");
            self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        }
        let at = self.ed.cursor();
        let Some(caret) = self.doc.paste_blocks(at, blocks) else { return false };
        self.retarget_fresh(Target::Body);
        self.ed.move_to(caret.min(self.ed.text().len()), false);
        self.dirty = true;
        self.relayout_keep();
        true
    }

    /// Where a paste will put its text, and whether the paragraph there is empty
    pub(crate) fn paste_spot(&self) -> (usize, bool) {
        let ed = self.editor_ref();
        let text = ed.text();
        let at = ed.selection().start.min(text.len());
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        (at, line_start == line_end && !ed.has_selection())
    }

    /// Puts the looks of a copied fragment on the text that was just pasted at `at`
    pub(crate) fn paste_looks(&mut self, at: usize, frag: &typeset::Fragment, into_empty: bool) {
        if self.shape_text.is_some() && self.extent.is_none() && std::ptr::eq::<Editor>(self.editor_ref(), &self.shape_ed) {
            self.shape_paste_looks(at, frag, into_empty);
            return;
        }
        if self.extent.is_some() || !std::ptr::eq::<Editor>(self.editor_ref(), &self.ed) {
            return;
        }
        self.flush_target();
        match self.target {
            Target::Body => self.doc.join_line_breaks(at, frag),
            Target::Cell { table, row, col } => {
                if let Some(c) = self.table_mut(table).and_then(|t| t.rows.get_mut(row)).and_then(|r| r.get_mut(col)) {
                    typeset::join_line_breaks(&mut c.paragraphs, at, frag);
                }
            }
        }
        // A text document (.adoc) cannot hold the looks of the paragraphs; the pictures it can
        if self.native {
            if let Target::Body = self.target {
                self.doc.paste_pictures(at, frag);
                self.dirty = true;
                self.relayout_keep();
            }
            return;
        }
        self.put_fragment(at, frag, into_empty);
    }

    /// Puts the runs and the paragraph formats of `frag` on its text at `at` of the body or the cell
    pub(crate) fn put_fragment(&mut self, at: usize, frag: &typeset::Fragment, into_empty: bool) {
        match self.target {
            Target::Body => self.doc.paste_fragment(at, frag, into_empty),
            Target::Cell { table, row, col } => {
                let Some(cell) = self.table_mut(table).and_then(|t| t.rows.get_mut(row)).and_then(|r| r.get_mut(col)) else { return };
                let mut paras: Vec<&mut typeset::Paragraph> = cell.paragraphs.iter_mut().collect();
                typeset::paste_fragment_in(&mut paras, at, frag, into_empty);
            }
        }
        self.dirty = true;
        self.relayout_keep();
    }
}

/// What was copied in this program: the text it put on the clipboard, the looks of the
/// paragraphs, and, for a selection with tables in it, the blocks
struct Clip {
    text: String,
    frag: typeset::Fragment,
    blocks: Vec<typeset::Block>,
    /// The document it was copied in (`Writer::doc_no`)
    from: u64,
    /// The styles it names, from that document
    styles: Vec<typeset::StyleInfo>,
    /// The footnotes and endnotes whose marks are in it
    notes: Vec<typeset::Footnote>,
    /// The definitions of the lists of that document
    lists: std::collections::BTreeMap<u32, typeset::ListDef>,
}

/// The mark that each copied mark of a note becomes; `None` where notes cannot stand
type NoteMarks = Option<std::collections::HashMap<(String, bool), typeset::FootnoteRef>>;

/// Gives the marks of notes in `p` their notes; a mark without one goes
fn rename_notes(p: &mut typeset::Paragraph, marks: &NoteMarks) {
    for r in &mut p.runs {
        if let Some(f) = r.fmt.footnote.take() {
            r.fmt.footnote = marks.as_ref().and_then(|m| m.get(&(f.id, f.endnote)).cloned());
        }
    }
}

fn rename_styles(p: &mut typeset::Paragraph, names: &std::collections::HashMap<String, String>) {
    for id in p.style_id.iter_mut().chain(p.runs.iter_mut().filter_map(|r| r.fmt.style_id.as_mut())) {
        if let Some(n) = names.get(id) {
            id.clone_from(n);
        }
    }
}

/// A number for a document that is opened
pub(crate) fn next_doc_no() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

thread_local! {
    /// The last copy made in this program (the interface runs on one thread; tests that run
    /// side by side each have their own)
    static RICH_CLIP: std::cell::RefCell<Option<Clip>> = const { std::cell::RefCell::new(None) };
    /// The lists that came with pasted text: the document they were copied in, the one they were
    /// pasted into and their number there, with the number they got
    static LISTS_PASTED: std::cell::RefCell<std::collections::HashMap<(u64, u64, u32), u32>> = std::cell::RefCell::new(Default::default());
}

fn keep_clip(c: Clip) {
    RICH_CLIP.with(|g| *g.borrow_mut() = Some(c));
}

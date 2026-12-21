//! **A key in a long document lays out the blocks around the edit, not the whole document.**
//!
//! `Writer::lay` composes the document with the template, resolves the faces of the runs, lays
//! the blocks out and keeps the result. Doing all of that for every character typed made a key
//! cost as much as the document is long (130 ms in a report of 58,000 characters, 320 ms in the
//! design document). Here the work of the last layout is kept ([`LayCache`]) and only the blocks
//! that changed are done again:
//!
//! - the blocks of the source that differ from the ones of the last layout are found by
//!   comparing them (the model derives `PartialEq`), so an edit made in any way is found,
//! - those blocks, with one block either side, are composed and their faces resolved on a
//!   small document that has the same settings as the whole one,
//! - the layout puts in again the lines of the blocks that did not change
//!   (`typeset::layout_memo`), and the pages are stacked and made from the result as they are
//!   after any layout.
//!
//! The result is the one a layout of the whole document gives; `tests::...` compares the two.
//! Whatever this does not know how to do (a form, a formula in a table, an ODF document, the
//! split view of an .adoc, a change of the settings or of more than a few blocks at once) is
//! left to the full layout.

use crate::*;
use typeset::{Block, Document};

/// What the last layout was made with. A key that finds any of it different lays out in full
#[derive(Clone, PartialEq)]
pub(crate) struct LayKey {
    native: bool,
    tmpl: typeset::theme::Theme,
    pg: typeset::PageSetup,
    setting: typeset::theme::Setting,
    view_w_px: u32,
    font_name: String,
}

/// What a layout leaves for the next one
pub(crate) struct LayCache {
    pub key: LayKey,
    /// The source document without its blocks, as the last layout saw it
    pub src_nb: Document,
    /// The blocks of the source, as the last layout saw them
    pub src: Vec<Block>,
    /// The lines each block was laid out into
    pub memo: typeset::LayoutMemo,
}

/// What an incremental attempt hands the rest of `lay`
pub(crate) struct Inc {
    pub composed: Document,
    pub run_fonts: Vec<(String, Vec<u8>)>,
    pub cache: LayCache,
    /// The blocks of the source that changed: old `from..old_to`, new `from..new_to`
    pub from: usize,
    pub old_to: usize,
    pub new_to: usize,
    /// The blocks of the composed document that were made again: they are the ones
    /// the layout cannot take from the last one
    pub reuse_head: usize,
    pub reuse_new_tail: usize,
    pub reuse_old_tail: usize,
}

/// The document without its blocks and the text of the file they were read from
pub(crate) fn bare(d: &mut Document) -> Document {
    let blocks = std::mem::take(&mut d.blocks);
    let keep = d.keep.take();
    let html_keep = d.html_keep.take();
    let out = d.clone();
    d.blocks = blocks;
    d.keep = keep;
    d.html_keep = html_keep;
    out
}

/// How many blocks may change at once for the incremental way (an Enter, a typed character,
/// a paste of a few paragraphs). More goes to the full layout
const MAX_CHANGED: usize = 48;

/// How many blocks `old` and `new` have in common at their heads and at their tails (the tail
/// does not reach into the head). The comparison reads every block, which makes a key as long as
/// the document, so a long document is compared on several threads
fn same_ends(old: &[Block], new: &[Block]) -> (usize, usize) {
    use rayon::prelude::*;
    let common = old.len().min(new.len());
    if common < 256 {
        let mut h = 0;
        while h < common && old[h] == new[h] {
            h += 1;
        }
        let mut t = 0;
        while t < common - h && old[old.len() - 1 - t] == new[new.len() - 1 - t] {
            t += 1;
        }
        return (h, t);
    }
    let head = (0..common).into_par_iter().find_first(|&k| old[k] != new[k]).unwrap_or(common);
    let room = common - head;
    let tail = (0..room)
        .into_par_iter()
        .find_first(|&k| old[old.len() - 1 - k] != new[new.len() - 1 - k])
        .unwrap_or(room);
    (head, tail)
}

impl Writer {
    pub(crate) fn lay_key(&self) -> LayKey {
        LayKey {
            native: self.native,
            tmpl: self.tmpl.clone(),
            pg: self.pg,
            setting: self.setting(),
            view_w_px: self.view_w_px.to_bits(),
            font_name: self.font_name.to_string(),
        }
    }

    /// Whether the last layout may be built on at all
    pub(crate) fn lay_incremental_ok(&self) -> bool {
        self.code.is_none() && !self.setting().keep
    }

    /// Whether the layout of this document can be kept for the next key at all
    pub(crate) fn lay_cacheable(&self, composed: &Document) -> bool {
        !self.setting().keep
            && self.code.is_none()
            && !composed.odf_source
            && !composed.vertical
            && self.form_notes.is_empty()
            && !self.doc.attrs.iter().any(|(k, _)| k == "様式" || k == "form")
    }

    /// The composed document and the faces of the blocks that changed since the last layout,
    /// or `None` when the whole document has to be laid out
    pub(crate) fn lay_incremental(&mut self, cache: LayCache, theme: &typeset::theme::Theme) -> Option<Inc> {
        if self.code.is_some() || self.page_src.is_none() {
            { if paper::timing::on() { eprintln!("[timing] incremental falls back: 1"); } return None; }
        }
        let mut lap = paper::timing::Lap::new("incremental");
        if cache.key != self.lay_key() {
            { if paper::timing::on() { eprintln!("[timing] incremental falls back: 2"); } return None; }
        }
        lap.mark("key");
        let nb = bare(&mut self.doc);
        if nb != cache.src_nb {
            { if paper::timing::on() { eprintln!("[timing] incremental falls back: 3"); } return None; }
        }
        lap.mark("settings");
        // The blocks that differ
        let (old, new) = (&cache.src, &self.doc.blocks);
        let (head, tail) = same_ends(old, new);
        lap.mark("diff blocks");
        let (old_to, new_to) = (old.len() - tail, new.len() - tail);
        if new_to - head > MAX_CHANGED || old_to - head > MAX_CHANGED {
            { if paper::timing::on() { eprintln!("[timing] incremental falls back: 4"); } return None; }
        }
        // The blocks made again are one more either side: what a paragraph takes from its
        // neighbours (the space between two paragraphs of a style) is decided there
        let n_new = new.len();
        let from = head.saturating_sub(1);
        let made_to = (new_to + 1).min(n_new);
        let made_old_to = (old_to + 1).min(old.len());
        let ctx_from = from.saturating_sub(1);
        let ctx_to = (made_to + 1).min(n_new);
        let mut mini = Document { blocks: new[ctx_from..ctx_to].to_vec(), ..nb.clone() };
        let mut composed = paper::compose_doc(&mini, Some(theme));
        if composed.blocks.len() != mini.blocks.len() {
            { if paper::timing::on() { eprintln!("[timing] incremental falls back: 5"); } return None; }
        }
        // The answers of the formulas of a table depend on that table only
        if ops::table::has_formula(&composed) {
            ops::table::fill_with(&mut composed, ui::calc_iter_setting());
        }
        lap.mark("compose");
        let known = &self.page_src.as_ref()?.run_fonts;
        let new_fonts = paper::resolve_run_fonts_blocks(&mut composed, known);
        lap.mark("run_fonts");
        // What belongs to the whole document must come out as it did
        let ps = self.page_src.as_mut()?;
        if bare(&mut composed) != bare(&mut ps.doc) {
            { if paper::timing::on() { eprintln!("[timing] incremental falls back: 6"); } return None; }
        }
        lap.mark("compare settings");
        mini.blocks.clear();
        let made: Vec<Block> = composed.blocks.drain(from - ctx_from..made_to - ctx_from).collect();
        // Take over the composed document of the last layout
        let ps = self.page_src.take()?;
        let mut doc = ps.doc;
        let mut run_fonts = ps.run_fonts;
        if made_old_to > doc.blocks.len() || doc.blocks.len() != cache.src.len() {
            { if paper::timing::on() { eprintln!("[timing] incremental falls back: 7"); } return None; }
        }
        doc.blocks.splice(from..made_old_to, made);
        for f in new_fonts {
            if !run_fonts.iter().any(|(n, _)| *n == f.0) {
                run_fonts.push(f);
            }
        }
        lap.mark("splice");
        // A block next to a block that was made again may look at it (the line between two
        // paragraphs), so the layout puts those in again too
        let reuse_head = from.saturating_sub(1);
        let reuse_new_tail = (made_to + 1).min(n_new);
        let reuse_old_tail = (reuse_new_tail as isize + old.len() as isize - n_new as isize) as usize;
        Some(Inc {
            composed: doc,
            run_fonts,
            cache,
            from: head,
            old_to,
            new_to,
            reuse_head,
            reuse_new_tail,
            reuse_old_tail,
        })
    }
}

#[cfg(test)]
mod same_ends_tests {
    use super::*;

    fn blocks(texts: &[&str]) -> Vec<Block> {
        texts
            .iter()
            .map(|t| {
                Block::Para(typeset::Paragraph {
                    runs: vec![typeset::Run { text: t.to_string(), size_pt: None, font: None, fmt: Default::default() }],
                    ..Default::default()
                })
            })
            .collect()
    }

    /// What the plain comparison from both ends says
    fn plain(old: &[Block], new: &[Block]) -> (usize, usize) {
        let common = old.len().min(new.len());
        let mut h = 0;
        while h < common && old[h] == new[h] {
            h += 1;
        }
        let mut t = 0;
        while t < common - h && old[old.len() - 1 - t] == new[new.len() - 1 - t] {
            t += 1;
        }
        (h, t)
    }

    #[test]
    fn the_ends_found_on_several_threads_are_the_ends_found_one_by_one() {
        let texts: Vec<String> = (0..1000).map(|i| format!("paragraph {i}")).collect();
        let base: Vec<&str> = texts.iter().map(|s| s.as_str()).collect();
        let old = blocks(&base);
        // A change at each place, a block added or taken out, several changes, and no change
        for at in [0usize, 1, 2, 255, 256, 499, 500, 998, 999] {
            let mut t = base.clone();
            t[at] = "changed";
            assert_eq!(same_ends(&old, &blocks(&t)), plain(&old, &blocks(&t)), "changed {at}");
            let mut t = base.clone();
            t.insert(at, "added");
            assert_eq!(same_ends(&old, &blocks(&t)), plain(&old, &blocks(&t)), "added {at}");
            let mut t = base.clone();
            t.remove(at);
            assert_eq!(same_ends(&old, &blocks(&t)), plain(&old, &blocks(&t)), "removed {at}");
        }
        let mut t = base.clone();
        t[10] = "a";
        t[700] = "b";
        assert_eq!(same_ends(&old, &blocks(&t)), plain(&old, &blocks(&t)));
        assert_eq!(same_ends(&old, &blocks(&base)), (1000, 0));
        assert_eq!(same_ends(&old, &[]), (0, 0));
        // Blocks that all look alike
        let same = blocks(&vec!["x"; 600]);
        let more = blocks(&vec!["x"; 601]);
        assert_eq!(same_ends(&same, &more), plain(&same, &more));
    }
}

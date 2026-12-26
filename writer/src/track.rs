//! **Recording of changes** ("Track changes"). While it is on, the edits are made on the text
//! as usual and the difference from the document as it was when recording began (or when the
//! last review command took the changes into the model) is put into the model as revisions of
//! ECMA-376 17.13.5 when a review command needs them and when the file is saved.
//!
//! The difference is worked out for every group of paragraphs that is edited as a text: the
//! body, each cell of a table, and the header and footer parts. Inside a paragraph it is worked
//! out by characters (several edits in one paragraph are several changes).
//!
//! * Text another person inserted (`w:ins`) that is deleted stays as a deletion inside their
//!   insertion (`w:ins` holding `w:del`, 17.13.5.14), so that rejecting all gives the text before
//!   either of them. Text that the recording author inserted and deletes again simply goes.
//! * Text typed inside somebody else's insertion is inserted by the recording author.

use std::sync::Arc;

use crate::util::{para_text, track_diff, PMark};
use typeset::{DelSpan, Document, Paragraph, RevKind, Revision};

/// Where a group of paragraphs is
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Key {
    Body,
    Cell(usize, usize, usize),
    /// A header or footer part: of the section (`None`: of the document) and the number of the part
    Head(Option<usize>, usize),
    /// A cell of a table of such a part: the table among those of the part, the row, the column
    HeadCell(Option<usize>, usize, (usize, usize, usize)),
}

/// The paragraphs of the document as they were when recording began
#[derive(Clone, Default)]
pub(crate) struct TrackBase {
    groups: Vec<(Key, Vec<Paragraph>)>,
}

/// The part `i` (0 header, 1 footer, 2 first header, 3 first footer, 4 even header, 5 even
/// footer) of the document itself (`None`) or of the section with this key in `sect_hf`
fn head_at(doc: &Document, sect: Option<usize>, i: usize) -> Option<&typeset::HeadFoot> {
    let (h, f, fh, ff, eh, ef) = match sect {
        None => (&doc.header, &doc.footer, &doc.first_header, &doc.first_footer, &doc.even_header, &doc.even_footer),
        Some(k) => {
            let s = doc.sect_hf.get(&k)?;
            (&s.header, &s.footer, &s.first_header, &s.first_footer, &s.even_header, &s.even_footer)
        }
    };
    match i {
        0 => Some(h),
        1 => Some(f),
        2 => fh.as_ref(),
        3 => ff.as_ref(),
        4 => eh.as_ref(),
        5 => ef.as_ref(),
        _ => None,
    }
}

fn head_at_mut(doc: &mut Document, sect: Option<usize>, i: usize) -> Option<&mut typeset::HeadFoot> {
    let (h, f, fh, ff, eh, ef) = match sect {
        None => (&mut doc.header, &mut doc.footer, &mut doc.first_header, &mut doc.first_footer, &mut doc.even_header, &mut doc.even_footer),
        Some(k) => {
            let s = doc.sect_hf.get_mut(&k)?;
            (&mut s.header, &mut s.footer, &mut s.first_header, &mut s.first_footer, &mut s.even_header, &mut s.even_footer)
        }
    };
    match i {
        0 => Some(h),
        1 => Some(f),
        2 => fh.as_mut(),
        3 => ff.as_mut(),
        4 => eh.as_mut(),
        5 => ef.as_mut(),
        _ => None,
    }
}

impl TrackBase {
    pub(crate) fn of(doc: &Document) -> TrackBase {
        let mut groups = vec![(Key::Body, doc.paragraphs().cloned().collect::<Vec<_>>())];
        for (ti, t) in doc.tables().enumerate() {
            for (ri, row) in t.rows.iter().enumerate() {
                for (ci, c) in row.iter().enumerate() {
                    groups.push((Key::Cell(ti, ri, ci), c.paragraphs.clone()));
                }
            }
        }
        let sects: Vec<Option<usize>> = std::iter::once(None).chain(doc.sect_hf.keys().copied().map(Some)).collect();
        for sect in sects {
            for i in 0..6 {
                if let Some(h) = head_at(doc, sect, i) {
                    groups.push((Key::Head(sect, i), h.paragraphs.clone()));
                    for (ti, t) in h.blocks.iter().filter_map(|b| match b { typeset::Block::Table(t) => Some(t), _ => None }).enumerate() {
                        for (ri, row) in t.rows.iter().enumerate() {
                            groups.extend(row.iter().enumerate().map(|(ci, c)| (Key::HeadCell(sect, i, (ti, ri, ci)), c.paragraphs.clone())));
                        }
                    }
                }
            }
        }
        TrackBase { groups }
    }

    /// The texts of the paragraphs of the body
    #[cfg(test)]
    pub(crate) fn body_texts(&self) -> Vec<String> {
        self.groups.first().map(|(_, v)| v.iter().map(para_text).collect()).unwrap_or_default()
    }
}

/// Who records, and when
struct Who {
    author: String,
    date: Option<String>,
    no: usize,
}

impl Who {
    fn rev(&self, kind: RevKind) -> Revision {
        Revision::new(kind, &self.author, self.date.clone(), self.no)
    }
}

/// The char hunks that turn `old` into `new`: `(old range, new range)` in bytes, in order.
/// A longest common subsequence of the chars; one hunk for the whole middle when the paragraphs
/// are too long for it
fn hunks(old: &str, new: &str) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    let oc: Vec<(usize, char)> = old.char_indices().collect();
    let nc: Vec<(usize, char)> = new.char_indices().collect();
    let ob = |i: usize| oc.get(i).map_or(old.len(), |c| c.0);
    let nb = |i: usize| nc.get(i).map_or(new.len(), |c| c.0);
    let mut pre = 0;
    while pre < oc.len() && pre < nc.len() && oc[pre].1 == nc[pre].1 {
        pre += 1;
    }
    let mut suf = 0;
    while suf < oc.len() - pre && suf < nc.len() - pre && oc[oc.len() - 1 - suf].1 == nc[nc.len() - 1 - suf].1 {
        suf += 1;
    }
    let (n, m) = (oc.len() - pre - suf, nc.len() - pre - suf);
    if n == 0 && m == 0 {
        return Vec::new();
    }
    if n * m > 4_000_000 || n == 0 || m == 0 {
        return vec![(ob(pre)..ob(pre + n), nb(pre)..nb(pre + m))];
    }
    let (o, w) = (&oc[pre..pre + n], &nc[pre..pre + m]);
    let idx = |i: usize, j: usize| i * (m + 1) + j;
    let mut dp = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[idx(i, j)] = if o[i].1 == w[j].1 { dp[idx(i + 1, j + 1)] + 1 } else { dp[idx(i + 1, j)].max(dp[idx(i, j + 1)]) };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut hi, mut hj): (Option<usize>, Option<usize>) = (None, None);
    let flush = |out: &mut Vec<_>, hi: &mut Option<usize>, hj: &mut Option<usize>, i: usize, j: usize| {
        if hi.is_some() || hj.is_some() {
            let (a, b) = (hi.take().unwrap_or(i), hj.take().unwrap_or(j));
            out.push((ob(pre + a)..ob(pre + i), nb(pre + b)..nb(pre + j)));
        }
    };
    while i < n || j < m {
        if i < n && j < m && o[i].1 == w[j].1 {
            flush(&mut out, &mut hi, &mut hj, i, j);
            i += 1;
            j += 1;
        } else if j >= m || (i < n && dp[idx(i + 1, j)] >= dp[idx(i, j + 1)]) {
            hi.get_or_insert(i);
            hj.get_or_insert(j);
            i += 1;
        } else {
            hi.get_or_insert(i);
            hj.get_or_insert(j);
            j += 1;
        }
    }
    flush(&mut out, &mut hi, &mut hj, i, j);
    out
}

/// The deletions that stand for the text `from..to` of the base paragraph `bp` (in bytes), in
/// the order of the text. Text that `who` inserted is not a deletion (it just goes). Text that
/// another author inserted is deleted inside their insertion. Deletions the paragraph already
/// had inside the range are kept, in their place. `whole`: the range is the whole paragraph, so
/// that the deletions at its ends count as inside
fn deleted_spans(bp: &Paragraph, from: usize, to: usize, who: &Who, whole: bool) -> Vec<DelSpan> {
    let mine = Arc::new(who.rev(RevKind::Del));
    let inside = |off: usize| if whole { off >= from && off <= to } else { off > from && off < to };
    let mut cuts = vec![from, to];
    cuts.extend(bp.rev.deleted.iter().map(|d| d.off).filter(|o| inside(*o)));
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<DelSpan> = Vec::new();
    let spans_at = |out: &mut Vec<DelSpan>, off: usize| {
        for d in bp.rev.deleted.iter().filter(|d| d.off == off) {
            out.push(d.clone());
        }
    };
    if whole {
        spans_at(&mut out, from);
    }
    for (k, w) in cuts.windows(2).enumerate() {
        let (x, y) = (w[0], w[1]);
        if k > 0 {
            spans_at(&mut out, x);
        }
        let mut pos = 0usize;
        for r in &bp.runs {
            let (rs, re) = (pos, pos + r.text.len());
            pos = re;
            let (a, b) = (x.max(rs), y.min(re));
            if a >= b {
                continue;
            }
            let outer = match &r.fmt.rev {
                Some(rv) if rv.kind == RevKind::Ins => {
                    if rv.author == who.author {
                        continue;
                    }
                    Some(rv.clone())
                }
                _ => None,
            };
            let mut look = r.clone();
            look.text = r.text[a - rs..b - rs].to_string();
            look.fmt.rev = None;
            look.fmt.rpr_change = None;
            match out.last_mut() {
                Some(last) if Arc::ptr_eq(&last.rev, &mine) && last.outer == outer => last.runs.push(look),
                _ => out.push(DelSpan { off: 0, rev: mine.clone(), outer, raw: None, runs: vec![look] }),
            }
        }
    }
    if whole && cuts.len() > 1 {
        spans_at(&mut out, to);
    }
    out
}

/// Record the difference between the paragraph and its base. Returns whether there was one
fn record_para(p: &mut Paragraph, bp: &Paragraph, who: &Who) -> bool {
    let (t, bt) = (para_text(p), para_text(bp));
    let mut any = false;
    // How many deletions this paragraph got from the hunks before (they stand before the next one)
    let mut added = 0usize;
    for (old, new) in hunks(&bt, &t) {
        any = true;
        if new.start < new.end {
            p.mark_inserted_over(new.start, new.end, &who.rev(RevKind::Ins));
        }
        if old.start < old.end {
            let mut spans = deleted_spans(bp, old.start, old.end, who, false);
            for s in &mut spans {
                s.off = new.start;
            }
            // Deleted text that stood at the place before the deleted range stays before it, the
            // text that stood behind it stays behind (the places are the same in the new text)
            let before = bp.rev.deleted.iter().filter(|d| d.off <= old.start).count() + added;
            let at = before.min(p.rev.deleted.len());
            added += spans.len();
            for (k, sp) in spans.into_iter().enumerate() {
                p.rev.deleted.insert(at + k, sp);
            }
            p.rev.deleted.sort_by_key(|d| d.off);
        }
    }
    any
}

/// The paragraphs of `cur` against `base`. Returns whether anything was recorded and the
/// paragraphs that are gone (each with the number of the paragraph of `cur` it stands before),
/// to be put back by the caller, which owns the list
fn record_group(cur: &mut [&mut Paragraph], base: &[Paragraph], who: &Who) -> (bool, Vec<(usize, Paragraph)>) {
    let cur_t: Vec<String> = cur.iter().map(|p| para_text(p)).collect();
    let base_t: Vec<String> = base.iter().map(para_text).collect();
    let (marks, mut deleted) = track_diff(&base_t, &cur_t);
    let mut any = false;
    // Paragraphs that were joined (Backspace at the head of one, Delete at the end of the one
    // before): only the paragraph mark between them is deleted, 17.13.5.15 (w:rPr/w:del in w:pPr)
    let mut gone = Vec::new();
    let mut joined = vec![0usize; cur.len()];
    for i in 0..cur.len() {
        let PMark::Changed(bi) = marks.get(i).copied().unwrap_or(PMark::Same) else { continue };
        let mut best = 0usize;
        let mut text = base_t[bi].clone();
        for m in 1..=(base.len() - bi - 1) {
            if !deleted.iter().any(|&(at, bj)| bj == bi + m && at == i + 1) {
                break;
            }
            text.push_str(&base_t[bi + m]);
            if text == cur_t[i] {
                best = m;
            }
        }
        if best == 0 || !(bi..=bi + best).all(|k| plain_for_join(&base[k])) || !plain_for_join(cur[i]) {
            continue;
        }
        deleted.retain(|&(at, bj)| !(at == i + 1 && bj > bi && bj <= bi + best));
        joined[i] = best;
        // cut the runs of the paragraph at the ends of the paragraphs it was joined from
        let mut runs = std::mem::take(&mut cur[i].runs);
        for k in 0..=best {
            let n = base_t[bi + k].len();
            let (head, tail) = split_runs(runs, n);
            runs = tail;
            let mut q = base[bi + k].clone();
            q.runs = if head.is_empty() { vec![typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }] } else { head };
            if k < best {
                q.rev.mark.push(who.rev(RevKind::Del));
                gone.push((i, q));
            } else {
                *cur[i] = q;
            }
        }
        any = true;
    }
    for (i, p) in cur.iter_mut().enumerate() {
        if joined[i] > 0 {
            continue;
        }
        match marks.get(i).copied().unwrap_or(PMark::Same) {
            PMark::Same => {}
            PMark::New => {
                let len = p.text_len();
                p.mark_inserted_over(0, len, &who.rev(RevKind::Ins));
                p.rev.mark.push(who.rev(RevKind::Ins));
                any = true;
            }
            PMark::Changed(bi) => any |= record_para(p, &base[bi], who),
        }
    }
    let mut dels = deleted;
    dels.sort_by_key(|(at, _)| *at);
    for (at, bi) in dels {
        let bp = &base[bi];
        let spans = deleted_spans(bp, 0, bp.text_len(), who, true);
        let own_mark = bp.rev.mark.iter().any(|r| r.kind == RevKind::Ins && r.author == who.author);
        if spans.is_empty() && (bp.text_len() > 0 || own_mark) {
            continue; // it was this author's own insertion: it just goes
        }
        let mut p = Paragraph {
            line_spacing: 1.0,
            runs: vec![typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }],
            ..Default::default()
        };
        p.rev.deleted = spans;
        p.rev.mark.push(who.rev(RevKind::Del));
        gone.push((at, p));
        any = true;
    }
    gone.sort_by_key(|(at, _)| *at);
    (any, gone)
}

/// A paragraph with nothing at offsets of its text that a split would have to share out
fn plain_for_join(p: &Paragraph) -> bool {
    p.comments.is_empty()
        && p.bookmarks.is_empty()
        && p.fields.is_empty()
        && p.anchors.is_empty()
        && p.images.is_empty()
        && p.images_new.is_empty()
        && p.sect.is_none()
        && p.rev.deleted.is_empty()
}

/// The runs cut at byte `n` of their text
fn split_runs(runs: Vec<typeset::Run>, n: usize) -> (Vec<typeset::Run>, Vec<typeset::Run>) {
    let (mut head, mut tail) = (Vec::new(), Vec::new());
    let mut pos = 0usize;
    for r in runs {
        let end = pos + r.text.len();
        if end <= n {
            head.push(r);
        } else if pos >= n {
            tail.push(r);
        } else {
            let mut a = r.clone();
            let mut b = r;
            a.text = a.text[..n - pos].to_string();
            b.text = b.text[n - pos..].to_string();
            head.push(a);
            tail.push(b);
        }
        pos = end;
    }
    (head, tail)
}

/// Put the edits made since `base` into the document as revisions. Returns whether there were any
pub(crate) fn apply_recorded(doc: &mut Document, base: &TrackBase) -> bool {
    // The author is the name set in the app (never the computer's user name), and the date is
    // the local wall clock followed by a Z, as Word writes w:date. w:author is required on a
    // tracked change, so an unset name is written as the name Euro-Office gives an unnamed user
    let author = ui::author_name();
    let who = Who { date: Some(format!("{}Z", book::tz::local_now().1)), no: doc.rev_author_no(&author), author };
    let mut any = false;
    for (key, bparas) in &base.groups {
        match *key {
            Key::Body => {
                let gone = {
                    let mut cur: Vec<&mut Paragraph> = doc.paragraphs_mut().collect();
                    let (a, gone) = record_group(&mut cur, bparas, &who);
                    any |= a;
                    gone
                };
                // A paragraph that is gone is put where it was, with all its text and its mark deleted
                let pbi: Vec<usize> = doc.blocks.iter().enumerate().filter(|(_, b)| matches!(b, typeset::Block::Para(_))).map(|(i, _)| i).collect();
                for (at, p) in gone.into_iter().rev() {
                    let pos = pbi.get(at).copied().unwrap_or(doc.blocks.len());
                    doc.insert_block(pos, typeset::Block::Para(p));
                }
            }
            Key::Cell(t, r, c) => {
                let table = doc.blocks.iter_mut().filter_map(|b| match b { typeset::Block::Table(t) => Some(t), _ => None }).nth(t);
                let Some(cell) = table.and_then(|tb| tb.rows.get_mut(r)).and_then(|row| row.get_mut(c)) else { continue };
                any |= record_vec(&mut cell.paragraphs, bparas, &who);
            }
            Key::Head(sect, i) => {
                let Some(hf) = head_at_mut(doc, sect, i) else { continue };
                any |= hf.edit_paras(None, None, |paras| record_vec(paras, bparas, &who));
            }
            Key::HeadCell(sect, i, cell) => {
                let Some(hf) = head_at_mut(doc, sect, i) else { continue };
                any |= hf.edit_paras(Some(cell), None, |paras| record_vec(paras, bparas, &who));
            }
        }
    }
    // A first-page or even-page header or footer that was made after recording began has no
    // base: everything in it is new
    let sects: Vec<Option<usize>> = std::iter::once(None).chain(doc.sect_hf.keys().copied().map(Some)).collect();
    for sect in sects {
        for i in 2..6 {
            if base.groups.iter().any(|(k, _)| *k == Key::Head(sect, i)) {
                continue;
            }
            let Some(hf) = head_at_mut(doc, sect, i) else { continue };
            if hf.paragraphs.iter().all(|p| p.text_len() == 0) {
                continue;
            }
            any |= hf.edit_paras(None, None, |paras| record_vec(paras, &[], &who));
        }
    }
    any
}

fn record_vec(paras: &mut Vec<Paragraph>, base: &[Paragraph], who: &Who) -> bool {
    let gone = {
        let mut cur: Vec<&mut Paragraph> = paras.iter_mut().collect();
        let (a, gone) = record_group(&mut cur, base, who);
        if !a {
            return false;
        }
        gone
    };
    for (at, p) in gone.into_iter().rev() {
        paras.insert(at.min(paras.len()), p);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_find_each_edit() {
        assert_eq!(hunks("one two three", "one 2 three"), vec![(4..7, 4..5)]);
        assert_eq!(hunks("abcdef", "aXcdeY"), vec![(1..2, 1..2), (5..6, 5..6)]);
        assert_eq!(hunks("same", "same"), vec![]);
        assert_eq!(hunks("日本語です", "日本です"), vec![(6..9, 6..6)]);
        assert_eq!(hunks("", "new"), vec![(0..0, 0..3)]);
    }
}

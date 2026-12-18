//! Tracked changes of an odt (ODF 1.3 part 3, 5.5) read into the revisions of
//! the document model (`typeset::revision`), the ones a docx's `w:ins`,
//! `w:del` and `w:rPrChange` become. Display, accepting and rejecting, the
//! display modes and the Python API then work on them without knowing where
//! the file came from.
//!
//! **How an odt says it.** `text:tracked-changes` at the start of
//! `office:text` lists the changes as `text:changed-region`. A region holds
//! `text:insertion`, `text:deletion` or `text:format-change`, each with
//! `office:change-info` (`dc:creator`, `dc:date`). The body points at the
//! region by `text:change-id`:
//!
//! * `text:change-start` … `text:change-end` bracket the text of an
//!   *insertion* or a *format change*. The range may cross paragraph ends, and
//!   the markers may stand between blocks. A range that goes over the end of a
//!   paragraph has inserted that paragraph end.
//! * `text:change` stands where a *deletion* was. The deleted text is not in the
//!   body: it is the `text:p` elements inside `text:deletion`. A deletion over
//!   a paragraph end has two or more `text:p`; the body holds the paragraph
//!   joined, as if the deletion were accepted.
//! * A region with both a `text:deletion` and a `text:insertion` is text that one
//!   author inserted and another author deleted.
//!
//! **How the model holds it.** An insertion is the format of the runs
//! (`CharFormat::rev`). A deletion is a `DelSpan` of the paragraph at the byte
//! where it was. A deletion over paragraph ends cuts the paragraph there and
//! gives each part but the last a deleted paragraph mark, which is how Word
//! writes the same deletion. A format change is `CharFormat::rpr_change`,
//! without old properties: an odt does not keep them, so the change can be
//! accepted and not rejected.

use std::collections::HashMap;

use typeset::{Block, CharFormat, DelSpan, Document, Paragraph, RevKind, Revision, Run};
use std::sync::Arc;

use crate::xml::{Kid, Node};
use crate::{Collector, Conv};

/// Who made a change and when
#[derive(Debug, Clone, Default)]
pub(crate) struct Info {
    pub author: String,
    pub date: Option<String>,
}

/// One `text:changed-region`
#[derive(Debug, Clone, Default)]
pub(crate) struct Region {
    pub ins: Option<Info>,
    pub del: Option<Info>,
    pub fmt: Option<Info>,
    /// The `text:p` and `text:h` of the `text:deletion`, which is the deleted
    /// text
    pub deleted: Vec<Node>,
    /// `text:merge-last-paragraph` (default true): the last paragraph of the
    /// deletion is joined to the text after the deletion
    pub merge_last: bool,
}

/// A marker of a change in a paragraph, with the byte of the text it stands at
#[derive(Debug, Clone)]
pub(crate) enum Ev {
    Start(String),
    End(String),
    Point(String),
}

/// What the reader knows of the changes of the document
#[derive(Default)]
pub(crate) struct Changes {
    pub regions: HashMap<String, Region>,
    /// The ranges open at this point of the body (`text:change-start` seen, no
    /// `text:change-end` yet). It is carried from one paragraph to the next
    pub open: Vec<String>,
    /// The authors in the order their changes first appear in the body, which
    /// gives the colour of an author
    authors: Vec<String>,
    /// Some change was put in the model
    pub used: bool,
    /// A format change was read (its old properties are not in an odt)
    pub format_change: bool,
}

impl Changes {
    /// Read the list of changes (`text:tracked-changes`). Returns whether the
    /// file says recording is on
    pub fn read(&mut self, list: &Node) -> bool {
        for r in list.nodes().filter(|n| n.name == "text:changed-region") {
            let Some(id) = r.attr("text:id").or_else(|| r.attr("xml:id")) else { continue };
            let mut region = Region { merge_last: r.attr("text:merge-last-paragraph") != Some("false"), ..Default::default() };
            for k in r.nodes() {
                let info = info_of(k);
                match k.name.as_str() {
                    "text:insertion" => region.ins = Some(info),
                    "text:deletion" => {
                        region.del = Some(info);
                        region.deleted = k.nodes().filter(|n| n.name == "text:p" || n.name == "text:h").cloned().collect();
                    }
                    "text:format-change" => region.fmt = Some(info),
                    _ => {}
                }
            }
            self.regions.insert(id.to_string(), region);
        }
        // ODF 1.3 part 3, 5.5.1: the default of `text:track-changes` is true
        list.attr("text:track-changes") != Some("false")
    }

    fn author_no(&mut self, author: &str) -> usize {
        match self.authors.iter().position(|a| a == author) {
            Some(i) => i,
            None => {
                self.authors.push(author.to_string());
                self.authors.len() - 1
            }
        }
    }

    fn revision(&mut self, kind: RevKind, info: &Info) -> Revision {
        self.used = true;
        let no = self.author_no(&info.author);
        Revision::new(kind, &info.author, info.date.clone(), no)
    }
}

fn info_of(n: &Node) -> Info {
    let text = |name: &str| -> Option<String> {
        let c = n.child("office:change-info")?.child(name)?;
        let s: String = c.kids.iter().filter_map(|k| if let Kid::Text(t) = k { Some(t.as_str()) } else { None }).collect();
        let s = s.trim().to_string();
        (!s.is_empty()).then_some(s)
    };
    Info { author: text("dc:creator").unwrap_or_default(), date: text("dc:date") }
}

impl Conv {
    /// A marker in the body between blocks (`text:change-start` and the
    /// others outside a paragraph): it opens or closes a range for the
    /// paragraphs that follow
    pub(crate) fn block_marker(&mut self, n: &Node) {
        let Some(id) = n.attr("text:change-id") else { return };
        match n.name.as_str() {
            "text:change-start" => {
                if self.ch.regions.get(id).is_some_and(|r| r.del.is_none()) {
                    self.ch.open.push(id.to_string());
                }
            }
            "text:change-end" => self.ch.open.retain(|o| o != id),
            _ => {
                if self.ch.regions.get(id).is_some_and(|r| r.del.is_some()) {
                    self.rep.note("a deletion between blocks (a deleted table) is not read");
                }
            }
        }
    }

    /// The text of a deletion, one entry for each of its paragraphs: the
    /// paragraph with its properties and no content, and the runs
    fn deleted_pieces(&mut self, r: &Region) -> Vec<(Paragraph, Vec<Run>)> {
        let saved = std::mem::take(&mut self.extra);
        let mut out = Vec::new();
        for n in &r.deleted {
            let (shell, tp) = self.shell(n);
            let mut col = Collector::fragment();
            self.inline(n, &tp, &mut col, &mut Vec::new());
            let mut runs = col.finish(self, None);
            // A note mark has no place in deleted text
            runs.retain(|r| r.fmt.footnote.is_none());
            for r in &mut runs {
                r.fmt.rev = None;
            }
            out.push((shell, runs));
        }
        self.extra = saved;
        out
    }

    /// Mark the text `a..b` of the paragraph for the ranges that are open
    fn paint(&mut self, p: &mut Paragraph, a: usize, b: usize, open: &[String]) {
        if a >= b {
            return;
        }
        for id in open {
            let Some(r) = self.ch.regions.get(id).cloned() else { continue };
            if r.del.is_some() {
                continue;
            }
            if let Some(i) = &r.ins {
                let rev = self.ch.revision(RevKind::Ins, i);
                p.mark_inserted(a, b, &rev);
            }
            if let Some(i) = &r.fmt {
                let rev = self.ch.revision(RevKind::RPrChange, i);
                self.ch.format_change = true;
                p.mark_formatted(a, b, &rev);
            }
        }
    }

    /// **Put the changes of a paragraph into the model**: the ranges open over
    /// its text, the deletions at their places, and the paragraph end when a
    /// range goes over it. The result is the paragraph, or the parts of it
    /// when a deletion went over a paragraph end.
    pub(crate) fn track(&mut self, mut p: Paragraph, events: Vec<(usize, Ev)>) -> Vec<Paragraph> {
        if events.is_empty() && self.ch.open.is_empty() {
            return vec![p];
        }
        let len = p.text_len();
        let mut open = std::mem::take(&mut self.ch.open);
        let mut prev = 0usize;
        let mut points: Vec<(usize, String)> = Vec::new();
        for (pos, ev) in events {
            let pos = pos.min(len);
            self.paint(&mut p, prev, pos, &open);
            prev = pos;
            let (id, start) = match ev {
                Ev::Start(id) => (id, true),
                Ev::Point(id) => (id, false),
                Ev::End(id) => {
                    open.retain(|o| *o != id);
                    continue;
                }
            };
            let Some(r) = self.ch.regions.get(&id) else { continue };
            if r.del.is_some() {
                points.push((pos, id));
            } else if start {
                open.push(id);
            }
        }
        self.paint(&mut p, prev, len, &open);

        // The deletions
        let mut parts: Vec<Paragraph> = Vec::new();
        let mut cur = p;
        let mut base = 0usize;
        for (pos, id) in points {
            let Some(r) = self.ch.regions.get(&id).cloned() else { continue };
            let Some(del_info) = r.del.clone() else { continue };
            // The insertion the deletion is inside of, if any, comes first
            let outer = r.ins.as_ref().map(|i| self.ch.revision(RevKind::Ins, i));
            let del = self.ch.revision(RevKind::Del, &del_info);
            let outer_arc = outer.clone().map(Arc::new);
            let del_arc = Arc::new(del.clone());
            let marks = |outer: &Option<Revision>| -> Vec<Revision> {
                outer.iter().cloned().chain(std::iter::once(del.clone())).collect()
            };
            let span = |off: usize, runs: Vec<Run>| DelSpan { off, rev: del_arc.clone(), outer: outer_arc.clone(), raw: None, runs };
            let mut pieces = self.deleted_pieces(&r);
            let at = pos.saturating_sub(base).min(cur.text_len());
            if pieces.len() <= 1 {
                let runs = pieces.pop().map(|x| x.1).unwrap_or_default();
                if !runs.is_empty() {
                    cur.rev.deleted.push(span(at, runs));
                    cur.rev.deleted.sort_by_key(|d| d.off);
                }
                continue;
            }
            // The deletion went over paragraph ends: cut the paragraph here
            let mut tail = cur.cut_at(at);
            let mut it = pieces.into_iter();
            let (_, first) = it.next().expect("a piece");
            if !first.is_empty() {
                cur.rev.deleted.push(span(at, first));
                cur.rev.deleted.sort_by_key(|d| d.off);
            }
            cur.rev.mark = marks(&outer);
            parts.push(cur);
            let rest: Vec<_> = it.collect();
            let last = rest.len() - 1;
            for (i, (mut shell, runs)) in rest.into_iter().enumerate() {
                if i == last && r.merge_last {
                    // The last paragraph of the deletion is joined to the text after it
                    if !runs.is_empty() {
                        let mut spans = vec![span(0, runs)];
                        spans.append(&mut tail.rev.deleted);
                        tail.rev.deleted = spans;
                    }
                } else {
                    shell.runs = vec![Run { text: String::new(), size_pt: None, font: None, fmt: CharFormat::default() }];
                    if !runs.is_empty() {
                        shell.rev.deleted.push(span(0, runs));
                    }
                    shell.rev.mark = marks(&outer);
                    parts.push(shell);
                }
            }
            cur = tail;
            base = pos;
        }
        // A range that goes over the end of the paragraph has inserted the paragraph end
        for id in &open {
            if let Some(i) = self.ch.regions.get(id).and_then(|r| r.ins.clone()) {
                let rev = self.ch.revision(RevKind::Ins, &i);
                cur.rev.mark.push(rev);
            }
        }
        parts.push(cur);
        self.ch.open = open;
        parts
    }
}

impl Collector {
    /// A collector for a piece of text that is not a whole paragraph (the text
    /// of a deletion): the spaces at its start and end are kept
    pub(crate) fn fragment() -> Collector {
        Collector { started: true, fragment: true, ..Default::default() }
    }
}


/// **Number the authors as the engine does** (`Document::rev_authors`): the
/// colour of an author is its place there, and the changes the app records
/// later look for the author in the same list. The reader makes the changes
/// first and counts the authors after, because the engine counts the runs of
/// a paragraph before its deleted text and the cut paragraphs one by one.
pub(crate) fn renumber(doc: &mut Document) {
    if !doc.tracked_changes {
        return;
    }
    let order = doc.rev_authors();
    let no = |a: &str| order.iter().position(|x| x == a).unwrap_or(0);
    fn para(p: &mut Paragraph, no: &dyn Fn(&str) -> usize) {
        for r in &mut p.runs {
            for rev in [&mut r.fmt.rev, &mut r.fmt.rpr_change].into_iter().flatten() {
                let n = no(&rev.author);
                Arc::make_mut(rev).author_no = n;
            }
        }
        for d in &mut p.rev.deleted {
            let n = no(&d.rev.author);
            Arc::make_mut(&mut d.rev).author_no = n;
            if let Some(o) = &mut d.outer {
                let n = no(&o.author);
                Arc::make_mut(o).author_no = n;
            }
        }
        for m in p.rev.mark.iter_mut() {
            m.author_no = no(&m.author);
        }
    }
    for b in &mut doc.blocks {
        match b {
            Block::Para(p) => para(p, &no),
            Block::Table(t) => {
                for c in t.rows.iter_mut().flatten() {
                    for p in &mut c.paragraphs {
                        para(p, &no);
                    }
                }
            }
        }
    }
}

//! Tracked changes (`text:tracked-changes`, ODF 1.3, 5.5): the inverse of
//! `crate::changes`.
//!
//! * An **insertion** is the runs with `CharFormat::rev` (and a paragraph end
//!   with an inserted mark, `ParaRev::mark`). The text is bracketed by
//!   `text:change-start` and `text:change-end`; a range goes over a paragraph
//!   end when the mark of the paragraph was inserted by the same author at
//!   the same time.
//! * A **deletion** is a `DelSpan` of the paragraph, at its byte. The body has
//!   `text:change` there; the deleted text is the `text:p` of the
//!   `text:deletion` in the list of changes. A deletion over paragraph ends
//!   is cut into paragraphs in the model, each with a deleted mark: they are
//!   put back together here ([`join_deleted`]).
//! * A **format change** is `CharFormat::rpr_change`. ODF keeps no old
//!   properties, so the model's old properties are not written.
//!
//! Changes in a header or footer are not written (LibreOffice writes them in
//! a place of their own, and the reader does not read them either): the text
//! is written as it is after the changes.

use std::fmt::Write as _;
use std::sync::Arc;

use typeset::{Paragraph, RevKind, Revision, Run};

use super::block::Item;
use super::text::Skip;
use super::{esc, W};

/// Who changed and when, the identity of a change
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Info {
    pub author: String,
    pub date: Option<String>,
}

impl Info {
    fn of(r: &Revision) -> Info {
        Info { author: r.author.clone(), date: r.date.clone() }
    }

    fn xml(&self) -> String {
        let mut s = String::from("<office:change-info>");
        if !self.author.is_empty() {
            let _ = write!(s, "<dc:creator>{}</dc:creator>", esc(&self.author));
        }
        if let Some(d) = &self.date {
            let _ = write!(s, "<dc:date>{}</dc:date>", esc(d));
        }
        s.push_str("</office:change-info>");
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ins,
    Fmt,
}

/// A range that is open: the kind, who and when, the id
#[derive(Clone, Debug)]
struct Open {
    kind: Kind,
    info: Info,
    id: String,
}

/// A deletion of the text of one place
#[derive(Clone)]
pub(crate) struct Del {
    pub off: usize,
    pub info: Info,
    /// The insertion the deletion is inside of (inserted by one author, deleted by another)
    pub outer: Option<Info>,
    /// The deleted paragraphs: the paragraph that gives the properties and the runs
    pub pieces: Vec<(Paragraph, Vec<Run>)>,
    /// The last paragraph of the deletion is joined to the text after it
    pub merge_last: bool,
}

/// A paragraph made of paragraphs that a deletion joined, with the deletions it holds
#[derive(Clone)]
pub(crate) struct Joined {
    pub p: Paragraph,
    pub dels: Vec<Del>,
}

/// An entry of the list of changes
struct Region {
    id: String,
    ins: Option<Info>,
    del: Option<Del>,
    fmt: Option<Info>,
}

/// The changes found while the body is written
#[derive(Default)]
pub(crate) struct Tracked {
    regions: Vec<Region>,
    open: Vec<Open>,
    pub next: u32,
    /// The deletions of the paragraph being written that cover paragraph ends
    pub joined: Vec<Del>,
    /// There is a paragraph after the one being written, in the same flow
    pub next_is_para: bool,
    /// The pieces of a deletion are being written: they hold no changes
    pub suspend: bool,
    /// Recording of changes is on (`text:track-changes`)
    pub record: bool,
}

impl Tracked {
    /// No range of a change is open
    pub(crate) fn is_closed(&self) -> bool {
        self.open.is_empty()
    }
}

fn ins_info(r: &Revision) -> Option<Info> {
    matches!(r.kind, RevKind::Ins | RevKind::MoveTo).then(|| Info::of(r))
}

fn is_del(r: &Revision) -> bool {
    matches!(r.kind, RevKind::Del | RevKind::MoveFrom)
}

/// The runs of a deleted piece, with no change of their own
fn plain(runs: &[Run]) -> Vec<Run> {
    runs.iter()
        .map(|r| {
            let mut r = r.clone();
            r.fmt.rev = None;
            r.fmt.rpr_change = None;
            r.fmt.footnote = None;
            r
        })
        .collect()
}

fn same_rev(a: &Revision, b: &Revision) -> bool {
    a.author == b.author && a.date == b.date
}

/// Put together the paragraphs that a deletion over paragraph ends cut apart
pub(crate) fn join_deleted(items: Vec<Item<'_>>) -> Vec<Item<'_>> {
    fn del_mark(p: &Paragraph) -> Option<&Revision> {
        p.rev.mark.iter().find(|m| is_del(m))
    }
    let mut out: Vec<Item<'_>> = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let Item::Para(p0) = &items[i] else {
            out.push(match &items[i] {
                Item::Para(p) => Item::Para(p),
                Item::Table(t) => Item::Table(t),
                Item::Joined(j) => Item::Joined(j.clone()),
            });
            i += 1;
            continue;
        };
        let Some(mark) = del_mark(p0) else {
            out.push(Item::Para(p0));
            i += 1;
            continue;
        };
        let mark = mark.clone();
        let mut merged = (*p0).clone();
        merged.rev.mark.retain(|m| !(is_del(m) && same_rev(m, &mark)));
        let off = merged.text_len();
        // The first piece: the span at the end of the first paragraph
        let take = |p: &mut Paragraph, at: usize| -> Option<(Vec<Run>, Option<Info>)> {
            let k = p.rev.deleted.iter().position(|d| d.off == at && same_rev(&d.rev, &mark))?;
            let d = p.rev.deleted.remove(k);
            Some((plain(&d.runs), d.outer.as_ref().map(|o| Info::of(o))))
        };
        let mut outer = None;
        let first = match take(&mut merged, off) {
            Some((r, o)) => {
                outer = o;
                r
            }
            None => Vec::new(),
        };
        let mut pieces: Vec<(Paragraph, Vec<Run>)> = vec![((*p0).clone(), first)];
        let mut merge_last = false;
        let mut j = i + 1;
        while let Some(Item::Para(q)) = items.get(j) {
            let mut q = (*q).clone();
            if del_mark(&q).is_some_and(|m| same_rev(m, &mark)) {
                // A paragraph that is deleted whole
                let runs = take(&mut q, 0).map(|(r, o)| {
                    outer = outer.take().or(o);
                    r
                });
                pieces.push((q, runs.unwrap_or_default()));
                j += 1;
                continue;
            }
            // The paragraph after: its start is the end of the deletion, and its
            // text goes on the first paragraph
            let runs = take(&mut q, 0).map(|(r, o)| {
                outer = outer.take().or(o);
                r
            });
            merge_last = true;
            pieces.push((q.clone(), runs.unwrap_or_default()));
            let shift = merged.text_len();
            merged.runs.extend(std::mem::take(&mut q.runs));
            for mut d in std::mem::take(&mut q.rev.deleted) {
                d.off += shift;
                merged.rev.deleted.push(d);
            }
            for mut img in std::mem::take(&mut q.images) {
                if img.off != usize::MAX {
                    img.off += shift;
                }
                merged.images.push(img);
            }
            merged.anchors.append(&mut q.anchors);
            merged.rev.mark = std::mem::take(&mut q.rev.mark);
            j += 1;
            break;
        }
        merged.rev.deleted.sort_by_key(|d| d.off);
        let del = Del { off, info: Info::of(&mark), outer, pieces, merge_last };
        out.push(Item::Joined(Arc::new(Joined { p: merged, dels: vec![del] })));
        i = j;
    }
    out
}

impl W<'_> {
    /// The list of changes, which stands first in the text
    pub(crate) fn tracked_changes_xml(&mut self) -> String {
        let regions = std::mem::take(&mut self.tracked.regions);
        if regions.is_empty() && !self.tracked.record {
            return String::new();
        }
        let mut s = format!(r#"<text:tracked-changes text:track-changes="{}">"#, self.tracked.record);
        for r in regions {
            let _ = write!(s, r#"<text:changed-region text:id="{}""#, r.id);
            if r.del.as_ref().is_some_and(|d| !d.merge_last) {
                s.push_str(r#" text:merge-last-paragraph="false""#);
            }
            s.push('>');
            if let Some(d) = r.del {
                let mut body = String::new();
                self.tracked.suspend = true;
                for (p, runs) in &d.pieces {
                    let mut pp = p.clone();
                    pp.runs = runs.clone();
                    pp.rev = Default::default();
                    pp.images.clear();
                    pp.anchors.clear();
                    pp.bookmarks.clear();
                    pp.comments.clear();
                    pp.sect = None;
                    pp.page_break_before = false;
                    body.push_str(&self.para(&pp, "Standard", Skip::default(), false));
                }
                self.tracked.suspend = false;
                let _ = write!(s, "<text:deletion>{}{body}</text:deletion>", d.info.xml());
            }
            if let Some(i) = &r.ins {
                let _ = write!(s, "<text:insertion>{}</text:insertion>", i.xml());
            }
            if let Some(f) = &r.fmt {
                let _ = write!(s, "<text:format-change>{}</text:format-change>", f.xml());
            }
            s.push_str("</text:changed-region>");
        }
        s.push_str("</text:tracked-changes>");
        s
    }

    /// What goes around the content of a paragraph for its changes: nothing
    /// (the marks stand inside)
    pub(crate) fn change_wrap(&mut self, _p: &Paragraph) -> (String, String) {
        (String::new(), String::new())
    }

    fn new_id(&mut self) -> String {
        self.tracked.next += 1;
        format!("ct{}", self.tracked.next)
    }

    fn start(&mut self, kind: Kind, info: &Info) -> Open {
        let id = self.new_id();
        let mut r = Region { id: id.clone(), ins: None, del: None, fmt: None };
        match kind {
            Kind::Ins => r.ins = Some(info.clone()),
            Kind::Fmt => r.fmt = Some(info.clone()),
        }
        self.tracked.regions.push(r);
        Open { kind, info: info.clone(), id }
    }

    /// The marks of the changes inside a paragraph
    pub(crate) fn change_events(&mut self, p: &Paragraph) -> Vec<(usize, String)> {
        let mut ev: Vec<(usize, String)> = Vec::new();
        if self.in_styles || self.tracked.suspend {
            self.tracked.joined.clear();
            return ev;
        }
        let joined = std::mem::take(&mut self.tracked.joined);
        let has = p.runs.iter().any(|r| r.fmt.rev.is_some() || r.fmt.rpr_change.is_some()) || !p.rev.deleted.is_empty() || !p.rev.mark.is_empty() || !joined.is_empty();
        if !has && self.tracked.open.is_empty() {
            return ev;
        }
        let len = p.text_len();
        // The ranges: from run to run, those that no longer hold end and the new ones begin
        let mut off = 0usize;
        for r in &p.runs {
            if r.text.is_empty() {
                continue;
            }
            let mut want: Vec<(Kind, Info)> = Vec::new();
            if let Some(i) = r.fmt.rev.as_deref().and_then(ins_info) {
                want.push((Kind::Ins, i));
            }
            if let Some(rc) = &r.fmt.rpr_change {
                want.push((Kind::Fmt, Info::of(rc)));
            }
            self.transition(&want, off, &mut ev);
            off += r.text.len();
        }
        // The end of the paragraph: an inserted paragraph end keeps its range open
        let mark_ins = p.rev.mark.iter().find_map(ins_info);
        let mut want: Vec<(Kind, Info)> = Vec::new();
        if let Some(i) = mark_ins {
            if self.tracked.next_is_para {
                want.push((Kind::Ins, i));
            }
        }
        // (Ranges of the last run that go on are kept only when the mark was inserted)
        let keep: Vec<(Kind, Info)> = want.clone();
        self.transition_end(&keep, len, &mut ev);
        // The deletions
        let mut dels: Vec<Del> = joined;
        for d in &p.rev.deleted {
            if d.runs.is_empty() {
                continue;
            }
            dels.push(Del {
                off: d.off,
                info: Info::of(&d.rev),
                outer: d.outer.as_ref().map(|o| Info::of(o)),
                pieces: vec![(p.clone(), plain(&d.runs))],
                merge_last: true,
            });
        }
        for d in dels {
            let id = self.new_id();
            let at = d.off.min(len);
            self.tracked.regions.push(Region { id: id.clone(), ins: d.outer.clone(), del: Some(d), fmt: None });
            ev.push((at, format!(r#"<text:change text:change-id="{id}"/>"#)));
        }
        ev
    }

    /// The ranges open at `off` become `want`
    fn transition(&mut self, want: &[(Kind, Info)], off: usize, ev: &mut Vec<(usize, String)>) {
        let open = std::mem::take(&mut self.tracked.open);
        let mut still = Vec::new();
        for o in open {
            if want.iter().any(|(k, i)| *k == o.kind && *i == o.info) {
                still.push(o);
            } else {
                ev.push((off, format!(r#"<text:change-end text:change-id="{}"/>"#, o.id)));
            }
        }
        for (k, i) in want {
            if !still.iter().any(|o| o.kind == *k && o.info == *i) {
                let o = self.start(*k, i);
                ev.push((off, format!(r#"<text:change-start text:change-id="{}"/>"#, o.id)));
                still.push(o);
            }
        }
        self.tracked.open = still;
    }

    /// The end of a paragraph: the ranges in `keep` stay open (starting them if they are not)
    fn transition_end(&mut self, keep: &[(Kind, Info)], off: usize, ev: &mut Vec<(usize, String)>) {
        self.transition(keep, off, ev);
    }
}

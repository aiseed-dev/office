//! **Tracked changes (変更履歴) in the document model.**
//!
//! ECMA-376 17.13.5 ("Revisions") lets a file say who inserted, deleted or
//! moved a piece of the document and what a piece of formatting was before
//! it was changed. The model holds all of it, so that opening a file and
//! saving it again keeps every change, and so that the screen and the print
//! can show them.
//!
//! * **Inserted text and moved-to text** (`w:ins`, `w:moveTo` around runs) is
//!   ordinary text of the paragraph. The run says it is inserted in its
//!   character format ([`crate::CharFormat::rev`]), as a hyperlink or a
//!   content control does, so cutting and pasting runs and typing inside the
//!   text work as they always did.
//! * **Deleted text and moved-from text** (`w:del`, `w:moveFrom`) is *not*
//!   part of the text of the paragraph. It is held as [`DelSpan`]s at byte
//!   offsets of the paragraph, the way bookmarks and fields are held
//!   ([`crate::bookmark`], [`crate::field`]). Everything that reads the
//!   text (search, AsciiDoc, HTML, the `text` of the Python API, the
//!   cursor) sees the document **as if every change were accepted**. The
//!   layout puts the deleted text back in, struck through, and the cursor
//!   steps over it.
//! * **Formatting that was changed** (`w:rPrChange`, `w:pPrChange`, and the
//!   table, row, cell, grid and section ones) keeps the old properties as the
//!   XML the file had, in [`Revision::inner`]. Nothing here looks inside it:
//!   only a later accept or reject would need to.
//! * **Paragraph marks** that were inserted, deleted or moved
//!   (`w:pPr/w:rPr/w:ins` and the others) are in [`ParaRev::mark`].
//!
//! Every element carries `w:id`, `w:author` and `w:date`. The `w:id` is kept
//! as read to pair things up; saving numbers the changes again.
//!
//! **Colours.** ECMA-376 says nothing about how a consumer draws a change.
//! The layout uses one fixed palette ([`REV_PALETTE`]): an author gets the
//! colour of its place in the order the authors first appear in the file
//! (the 1st author the 1st colour, and so on, round again after eight), and
//! moved text is green. Inserted text is underlined, deleted text is struck
//! through, both in the colour. A bar stands in the left margin of every line
//! that holds a change.

use std::sync::Arc;

use crate::doc::{CharFormat, Paragraph, Run};

/// The kinds of revision element of ECMA-376 17.13.5
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RevKind {
    /// `w:ins` (17.13.5.18, 17.13.5.16): inserted run content, an inserted
    /// paragraph mark, an inserted table row, inserted numbering
    Ins,
    /// `w:del` (17.13.5.14, 17.13.5.15)
    Del,
    /// `w:moveFrom` (17.13.5.22, 17.13.5.23): the place the text was moved from
    MoveFrom,
    /// `w:moveTo` (17.13.5.25, 17.13.5.26)
    MoveTo,
    /// `w:rPrChange` (17.13.5.31, 17.13.5.30)
    RPrChange,
    /// `w:pPrChange` (17.13.5.29)
    PPrChange,
    /// `w:sectPrChange` (17.13.5.32)
    SectPrChange,
    /// `w:tblPrChange` (17.13.5.34)
    TblPrChange,
    /// `w:tblPrExChange` (17.13.5.35)
    TblPrExChange,
    /// `w:tblGridChange` (17.13.5.33)
    TblGridChange,
    /// `w:trPrChange` (17.13.5.37)
    TrPrChange,
    /// `w:tcPrChange` (17.13.5.36)
    TcPrChange,
    /// `w:cellIns` (17.13.5.2)
    CellIns,
    /// `w:cellDel` (17.13.5.1)
    CellDel,
    /// `w:cellMerge` (17.13.5.3)
    CellMerge,
    /// `w:numberingChange` (17.13.5.27)
    NumberingChange,
}

impl RevKind {
    /// The local name of the element
    pub fn tag(self) -> &'static str {
        match self {
            RevKind::Ins => "ins",
            RevKind::Del => "del",
            RevKind::MoveFrom => "moveFrom",
            RevKind::MoveTo => "moveTo",
            RevKind::RPrChange => "rPrChange",
            RevKind::PPrChange => "pPrChange",
            RevKind::SectPrChange => "sectPrChange",
            RevKind::TblPrChange => "tblPrChange",
            RevKind::TblPrExChange => "tblPrExChange",
            RevKind::TblGridChange => "tblGridChange",
            RevKind::TrPrChange => "trPrChange",
            RevKind::TcPrChange => "tcPrChange",
            RevKind::CellIns => "cellIns",
            RevKind::CellDel => "cellDel",
            RevKind::CellMerge => "cellMerge",
            RevKind::NumberingChange => "numberingChange",
        }
    }

    pub fn from_tag(tag: &str) -> Option<RevKind> {
        Some(match tag {
            "ins" => RevKind::Ins,
            "del" => RevKind::Del,
            "moveFrom" => RevKind::MoveFrom,
            "moveTo" => RevKind::MoveTo,
            "rPrChange" => RevKind::RPrChange,
            "pPrChange" => RevKind::PPrChange,
            "sectPrChange" => RevKind::SectPrChange,
            "tblPrChange" => RevKind::TblPrChange,
            "tblPrExChange" => RevKind::TblPrExChange,
            "tblGridChange" => RevKind::TblGridChange,
            "trPrChange" => RevKind::TrPrChange,
            "tcPrChange" => RevKind::TcPrChange,
            "cellIns" => RevKind::CellIns,
            "cellDel" => RevKind::CellDel,
            "cellMerge" => RevKind::CellMerge,
            "numberingChange" => RevKind::NumberingChange,
            _ => return None,
        })
    }

    /// The text of this kind is not part of the text of the document (deleted
    /// or moved away)
    pub fn removes_text(self) -> bool {
        matches!(self, RevKind::Del | RevKind::MoveFrom)
    }

    /// The text of this kind was put in (inserted or moved here)
    pub fn adds_text(self) -> bool {
        matches!(self, RevKind::Ins | RevKind::MoveTo)
    }
}

/// One revision element: the attributes of `CT_TrackChange` (17.13.5, `w:id`,
/// `w:author`, `w:date`) and, for a change of properties, the old properties
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub kind: RevKind,
    /// `w:id` as the file had it. Saving numbers the changes again
    pub id: String,
    /// `w:author`. Empty for the elements that state none (`w:tblGridChange`
    /// is a `CT_Markup`, 17.13.5.33)
    pub author: String,
    /// `w:date`, as the file wrote it (ST_DateTime)
    pub date: Option<String>,
    /// The other attributes of the element with their qualified names, in the
    /// order of the file: `w:vMerge` and `w:vMergeOrig` of `w:cellMerge`
    /// (17.13.5.3), `w:original` of `w:numberingChange` (17.13.5.27)
    pub attrs: Vec<(String, String)>,
    /// The children of the element as the file wrote them. For a change of
    /// properties this is the old properties (`<w:pPr>…</w:pPr>`); for the
    /// others it is empty
    pub inner: String,
    /// The namespace declarations the children need (` xmlns:w14="…"`), put
    /// in the opening tag when the element is written
    pub xmlns: String,
    /// The place of the author in the order the authors first appear in the
    /// document, 0 for the first. The layout takes the colour from it
    pub author_no: usize,
}

impl Revision {
    /// A revision made by the app for `author`. `id` joins nothing; saving
    /// numbers the changes
    pub fn new(kind: RevKind, author: &str, date: Option<String>, author_no: usize) -> Revision {
        Revision {
            kind,
            id: String::new(),
            author: author.to_string(),
            date,
            attrs: Vec::new(),
            inner: String::new(),
            xmlns: String::new(),
            author_no,
        }
    }

    /// The colour the layout draws this change in (`RRGGBB`)
    pub fn colour(&self) -> &'static str {
        match self.kind {
            RevKind::MoveFrom | RevKind::MoveTo => REV_MOVE_COLOUR,
            _ => REV_PALETTE[self.author_no % REV_PALETTE.len()],
        }
    }
}

/// The colours of the authors of changes, in the order the authors appear.
/// ECMA-376 gives none (the consumer chooses), so the palette is the app's
pub const REV_PALETTE: [&str; 8] = [
    "C00000", "0070C0", "00863D", "7030A0", "D86B00", "008B8B", "9C6B00", "5F5F5F",
];

/// The colour of text that was moved (both ends)
pub const REV_MOVE_COLOUR: &str = "008000";

/// **Deleted (or moved-away) content at a place in a paragraph.**
///
/// The content is not in the text of the paragraph; `off` is the byte offset
/// of the text where it was. Several spans may stand at one offset, in the
/// order they are written.
#[derive(Debug, Clone, PartialEq)]
pub struct DelSpan {
    pub off: usize,
    /// The `w:del` or `w:moveFrom`
    pub rev: Arc<Revision>,
    /// The insertion the deletion is inside of (`<w:ins><w:del>`: text that
    /// one author inserted and another deleted), if any
    pub outer: Option<Arc<Revision>>,
    /// The whole element as the file wrote it, children included. Its
    /// opening tag carries the namespace declarations it needs. When the span
    /// is saved the `w:id` is replaced. `None` for a deletion the app
    /// recorded: it is written from `runs`
    pub raw: Option<String>,
    /// The deleted content as runs: what the layout draws. Only text, tabs
    /// and line breaks are here; anything else (a picture, a note mark, a
    /// field) is only in `raw`
    pub runs: Vec<Run>,
}

impl DelSpan {
    /// The deleted text
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// What a paragraph mark says about itself in `w:pPr/w:rPr` (ECMA-376 17.3.1.29), besides its
/// tracked changes: the elements as the file wrote them. They number a list item the way the mark
/// is formatted and give an empty paragraph its line, so a save writes them again. `font_at` and
/// `size_at` are the face and the size the empty run of the paragraph had when the file was read:
/// when the app has changed them, they are written from the run and the ones here are put away
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MarkRpr {
    pub xml: String,
    pub font_at: Option<String>,
    pub size_at: Option<f32>,
}

/// **The tracked changes a paragraph holds besides the ones in its runs**
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParaRev {
    /// The properties of the paragraph mark (see [`MarkRpr`]). Not a revision: it is here because
    /// the mark's `w:rPr` is where the revisions of the mark are written, too
    pub mark_rpr: Option<Box<MarkRpr>>,
    /// Deleted content, ordered by `off`
    pub deleted: Vec<DelSpan>,
    /// The paragraph mark was inserted, deleted or moved: the `w:ins`,
    /// `w:del`, `w:moveFrom`, `w:moveTo` of `w:pPr/w:rPr` (17.13.5.16),
    /// in that order. A deleted mark joins the paragraph to the next one when
    /// the change is accepted
    pub mark: Vec<Revision>,
    /// `w:rPrChange` inside the run properties of the paragraph mark
    /// (`w:pPr/w:rPr`, 17.13.5.30)
    pub mark_rpr_change: Option<Revision>,
    /// `w:pPrChange` (17.13.5.29): the properties before the change
    pub ppr_change: Option<Revision>,
    /// `w:numPr/w:numberingChange` and `w:numPr/w:ins` (17.13.5.27, 17.9.17)
    pub num: Vec<Revision>,
    /// The `w:beforeLines` and `w:afterLines` of `w:spacing` (17.3.1.33), kept as the file wrote them
    /// (`at` is the space before and after in twips, see `spacing_key` of the reader): they are
    /// written again while the space is still that. Not a revision either
    pub spacing_lines: Option<Box<crate::doc::KeptAttrs>>,
    /// The theme fill and the pattern of the paragraph's `w:shd` (17.3.1.31), kept like
    /// [`crate::doc::Cellbox::shade_kept`]; `at` is the fill the element stated
    pub shd_kept: Option<Box<crate::doc::KeptAttrs>>,
}

impl ParaRev {
    pub fn is_empty(&self) -> bool {
        self.deleted.is_empty()
            && self.mark.is_empty()
            && self.mark_rpr_change.is_none()
            && self.ppr_change.is_none()
            && self.num.is_empty()
    }
}

impl CharFormat {
    /// The text is deleted or moved away (a run of the display copy the
    /// layout makes; the model keeps such text in [`DelSpan`]s)
    pub fn is_deleted_text(&self) -> bool {
        self.rev.as_ref().is_some_and(|r| r.kind.removes_text())
    }
}

impl Paragraph {
    /// Whether the paragraph holds a tracked change of any kind: a run
    /// inserted, moved or reformatted, deleted content, a paragraph mark
    /// change, a change of the paragraph's properties
    pub fn has_revisions(&self) -> bool {
        !self.rev.is_empty()
            || self.runs.iter().any(|r| r.fmt.rev.is_some() || r.fmt.rpr_change.is_some())
    }

    /// The deleted text at offset `off`, in order
    pub fn deleted_at(&self, off: usize) -> impl Iterator<Item = &DelSpan> {
        self.rev.deleted.iter().filter(move |d| d.off == off)
    }

    /// The paragraph with its deleted content as the layout draws it: the
    /// runs of the paragraph with the runs of every [`DelSpan`] put in at its
    /// offset. The second value of each pair is true for the runs of deleted
    /// content, which take no room in the text (the layout gives them the
    /// offset of the next character of the text).
    ///
    /// Inserted and moved-to runs are drawn underlined, deleted and moved-from
    /// runs struck through, each in the colour of its author
    /// ([`Revision::colour`]). `None` when the paragraph has no change that
    /// is drawn, so that a document without changes is laid out as it always
    /// was.
    pub fn display_runs(&self) -> Option<Vec<(Run, bool)>> {
        let drawn = !self.rev.deleted.is_empty()
            || self.runs.iter().any(|r| r.fmt.rev.is_some());
        if !drawn {
            return None;
        }
        fn mark(r: &mut Run, rev: &Revision) {
            let c = rev.colour();
            r.fmt.color = Some(c.to_string());
            r.fmt.explicit.color = true;
            if rev.kind.removes_text() {
                r.fmt.strike = true;
            } else {
                r.fmt.underline = true;
            }
        }
        let styled = |r: &Run| -> Run {
            let mut r = r.clone();
            if let Some(rev) = r.fmt.rev.clone() {
                if !r.text.is_empty() && !rev.kind.removes_text() {
                    mark(&mut r, &rev);
                }
            }
            r
        };
        let deleted_runs = |d: &DelSpan| -> Vec<(Run, bool)> {
            d.runs
                .iter()
                .map(|r| {
                    let mut r = r.clone();
                    r.fmt.rev = Some(d.rev.clone());
                    mark(&mut r, &d.rev);
                    (r, true)
                })
                .collect()
        };
        let mut out: Vec<(Run, bool)> = Vec::new();
        let mut spans = self.rev.deleted.iter().peekable();
        let mut pos = 0usize;
        for r in &self.runs {
            let len = r.text.len();
            let mut local = 0usize;
            while let Some(d) = spans.peek() {
                if d.off < pos + len && d.off >= pos + local {
                    let k = d.off - pos;
                    if k > local {
                        let mut piece = r.clone();
                        piece.text = r.text[local..k].to_string();
                        out.push((styled(&piece), false));
                        local = k;
                    }
                    out.extend(deleted_runs(d));
                    spans.next();
                } else {
                    break;
                }
            }
            if local == 0 {
                out.push((styled(r), false));
            } else if local < len {
                let mut piece = r.clone();
                piece.text = r.text[local..].to_string();
                out.push((styled(&piece), false));
            }
            pos += len;
        }
        for d in spans {
            out.extend(deleted_runs(d));
        }
        Some(out)
    }
}

/// **Where deleted content goes when `a..b` of the text is replaced by `n`
/// bytes** (see [`crate::bookmark::remap_marks`] for the same rules on the
/// marks of bookmarks).
///
/// A span stands between two characters. Text typed at its place goes after
/// it. A span inside the replaced part (`a < off < b`) goes with it: the
/// user replaced a selection that, to the model, included it. A span at an
/// end of the replaced part stays.
pub(crate) fn remap_del_spans(
    old: &[&Paragraph],
    new: &mut [Paragraph],
    first: usize,
    a: usize,
    b: usize,
    n: usize,
) {
    let mut at = first;
    let mut spans: Vec<(usize, DelSpan)> = Vec::new();
    for p in old {
        let len = p.text_len();
        for d in &p.rev.deleted {
            spans.push((at + d.off.min(len), d.clone()));
        }
        at += len + 1;
    }
    let mut starts = Vec::with_capacity(new.len());
    let mut at = first;
    for p in new.iter() {
        starts.push(at);
        at += p.text_len() + 1;
    }
    for p in new.iter_mut() {
        p.rev.deleted.clear();
    }
    for (pos, mut d) in spans {
        if a < b && a < pos && pos < b {
            continue;
        }
        let q = if a == b {
            // Typed at the span's place: the span stays in front of the text
            if pos > a { pos + n } else { pos }
        } else if pos <= a {
            pos
        } else {
            pos - (b - a) + n
        };
        let j = starts.iter().rposition(|s| *s <= q).unwrap_or(0);
        if let Some(p) = new.get_mut(j) {
            d.off = q.saturating_sub(starts[j]).min(p.text_len());
            p.rev.deleted.push(d);
        }
    }
    for p in new.iter_mut() {
        p.rev.deleted.sort_by_key(|d| d.off);
    }
}

impl Paragraph {
    /// **Record that `text` was deleted at byte offset `off`** as the app
    /// records its own edits: a deletion by `author`. The deleted content is
    /// held with the runs given, formatted like `look`.
    pub fn push_deleted(&mut self, off: usize, rev: Revision, text: &str, look: &Run) {
        let mut r = look.clone();
        r.text = text.to_string();
        r.fmt.rev = None;
        r.fmt.rpr_change = None;
        self.rev.deleted.push(DelSpan {
            off: off.min(self.text_len()),
            rev: Arc::new(rev),
            outer: None,
            raw: None,
            runs: vec![r],
        });
        self.rev.deleted.sort_by_key(|d| d.off);
    }

    /// Mark the bytes `from..to` of the text as inserted by `rev`. A run that
    /// already carries a change of its own is left as it is (its first author
    /// keeps it)
    pub fn mark_inserted(&mut self, from: usize, to: usize, rev: &Revision) {
        let (head, rest) = crate::doc::split_runs(&self.runs, from);
        let (mid, tail) = crate::doc::split_runs(&rest, to - from);
        let rev = Arc::new(rev.clone());
        let mut runs = head;
        for mut r in mid {
            if r.fmt.rev.is_none() && !r.text.is_empty() {
                r.fmt.rev = Some(rev.clone());
            }
            runs.push(r);
        }
        runs.extend(tail);
        self.runs = runs;
    }
}

impl Paragraph {
    /// Mark the bytes `from..to` of the text as inserted by `rev`, **also where a run carries a
    /// change of another author**: text typed inside somebody else's insertion inherits the run's
    /// change, and it was typed by whoever records now (ECMA-376 17.13.5.18)
    pub fn mark_inserted_over(&mut self, from: usize, to: usize, rev: &Revision) {
        let (head, rest) = crate::doc::split_runs(&self.runs, from);
        let (mid, tail) = crate::doc::split_runs(&rest, to - from);
        let rev = Arc::new(rev.clone());
        let mut runs = head;
        for mut r in mid {
            // Text that is already this author's own insertion keeps its change, so that
            // typing on does not cut the insertion into one piece per key
            let own = r.fmt.rev.as_ref().is_some_and(|v| v.kind == RevKind::Ins && v.author == rev.author);
            if !r.text.is_empty() && !own {
                r.fmt.rev = Some(rev.clone());
            }
            runs.push(r);
        }
        runs.extend(tail);
        // Neighbouring pieces of this author's insertion that look the same are one run again
        let mut out: Vec<Run> = Vec::with_capacity(runs.len());
        for r in runs {
            let joins = match out.last() {
                Some(l) => {
                    let mine = |x: &Run| x.fmt.rev.as_ref().is_some_and(|v| v.kind == RevKind::Ins && v.author == rev.author);
                    let bare = |x: &Run| CharFormat { rev: None, ..x.fmt.clone() };
                    mine(l) && mine(&r) && l.size_pt == r.size_pt && l.font == r.font && bare(l) == bare(&r)
                        && l.fmt.field.is_none() && l.fmt.footnote.is_none() && l.fmt.sdt.is_none()
                }
                None => false,
            };
            if joins {
                out.last_mut().unwrap().text.push_str(&r.text);
            } else {
                out.push(r);
            }
        }
        self.runs = out;
    }
}

impl Paragraph {
    /// Mark the bytes `from..to` of the text as reformatted by `rev` (a
    /// `rPrChange`). A run that already carries a change of formatting is left
    /// as it is
    pub fn mark_formatted(&mut self, from: usize, to: usize, rev: &Revision) {
        let (head, rest) = crate::doc::split_runs(&self.runs, from);
        let (mid, tail) = crate::doc::split_runs(&rest, to - from);
        let rev = Arc::new(rev.clone());
        let mut runs = head;
        for mut r in mid {
            if r.fmt.rpr_change.is_none() && !r.text.is_empty() {
                r.fmt.rpr_change = Some(rev.clone());
            }
            runs.push(r);
        }
        runs.extend(tail);
        self.runs = runs;
    }

    /// **Cut the paragraph at byte `at` of its text** and return the part
    /// after the cut, with the properties of the paragraph. A file that
    /// deleted text over a paragraph end (ODF `text:deletion` with more than
    /// one `text:p`) is read this way: the paragraphs are cut where the deleted
    /// text was, as Word writes the same deletion (paragraph marks that were
    /// deleted). Pictures at or after `at` go with the second part. Both parts
    /// keep a run, so that an empty paragraph keeps its line.
    pub fn cut_at(&mut self, at: usize) -> Paragraph {
        let (mut left, mut right) = crate::doc::split_runs(&self.runs, at);
        let look = self.runs.first().cloned();
        let empty = |look: &Option<Run>| {
            look.as_ref().map(|r| {
                let mut e = r.clone();
                e.text.clear();
                e.fmt.rev = None;
                e.fmt.rpr_change = None;
                e.fmt.footnote = None;
                e.fmt.link = None;
                e.fmt.link_attrs = None;
                e
            })
        };
        if left.is_empty() {
            left.extend(empty(&look));
        }
        if right.is_empty() {
            right.extend(empty(&look));
        }
        let mut tail = self.clone();
        tail.runs = right;
        self.runs = left;
        let (keep, go): (Vec<_>, Vec<_>) = std::mem::take(&mut self.images).into_iter().partition(|i| i.off < at);
        self.images = keep;
        tail.images = go.into_iter().map(|mut i| { i.off -= at; i }).collect();
        // The marks of bookmarks go with the text they stand at
        let (b_before, b_after): (Vec<_>, Vec<_>) = std::mem::take(&mut self.bookmarks).into_iter().partition(|m| m.off < at || (!m.start && m.off == at));
        self.bookmarks = b_before;
        tail.bookmarks = b_after.into_iter().map(|mut m| { m.off -= at; m }).collect();
        // The things that belong to the paragraph once stay with the first part
        tail.anchors.clear();
        tail.comments.clear();
        tail.page_break_before = false;
        // A section break stands after the last part
        self.sect = None;
        // Deleted text stays on its side of the cut. The state of the
        // paragraph mark belongs to the last part, the changes of the
        // properties to the first
        let (before, after): (Vec<_>, Vec<_>) = std::mem::take(&mut self.rev.deleted).into_iter().partition(|d| d.off <= at);
        self.rev.deleted = before;
        tail.rev.deleted = after.into_iter().map(|mut d| { d.off -= at; d }).collect();
        tail.rev.ppr_change = None;
        tail.rev.num.clear();
        self.rev.mark.clear();
        self.rev.mark_rpr_change = None;
        tail
    }
}

/// Where a revision of a table sits
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableRevAt {
    /// In `w:tblPr`: `w:tblPrChange`
    Table,
    /// In `w:tblGrid`: `w:tblGridChange`
    Grid,
    /// In the `w:tblPrEx` of row `r`: `w:tblPrExChange`
    RowEx(usize),
    /// In the `w:trPr` of row `r`: `w:ins`, `w:del` (an inserted or deleted
    /// row, 17.13.5.17 and 17.13.5.13) and `w:trPrChange`
    Row(usize),
    /// In the `w:tcPr` of the cell `c` of row `r` (counted among the `w:tc`
    /// of the row, as [`crate::TableAt::Cell`] does): `w:cellIns`,
    /// `w:cellDel`, `w:cellMerge`, `w:tcPrChange`
    Cell(usize, usize),
}

/// A revision of a table, row or cell
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRev {
    pub at: TableRevAt,
    pub rev: Revision,
}

impl crate::doc::Table {
    /// Whether the table holds a tracked change
    pub fn has_revisions(&self) -> bool {
        !self.revs.is_empty()
            || self.rows.iter().flatten().any(|c| c.paragraphs.iter().any(|p| p.has_revisions()))
    }

    /// The revisions at one place, in file order
    pub fn revs_at(&self, at: TableRevAt) -> impl Iterator<Item = &Revision> {
        self.revs.iter().filter(move |t| t.at == at).map(|t| &t.rev)
    }

    /// A row was inserted before row `at`: the revisions from there on move down
    pub fn revs_row_inserted(&mut self, at: usize) {
        for t in &mut self.revs {
            match &mut t.at {
                TableRevAt::Row(r) | TableRevAt::RowEx(r) | TableRevAt::Cell(r, _) if *r >= at => *r += 1,
                _ => {}
            }
        }
    }

    /// Row `at` was removed: its revisions go with it
    pub fn revs_row_removed(&mut self, at: usize) {
        self.revs.retain(|t| !matches!(t.at,
            TableRevAt::Row(r) | TableRevAt::RowEx(r) | TableRevAt::Cell(r, _) if r == at));
        for t in &mut self.revs {
            match &mut t.at {
                TableRevAt::Row(r) | TableRevAt::RowEx(r) | TableRevAt::Cell(r, _) if *r > at => *r -= 1,
                _ => {}
            }
        }
    }

    /// A cell was inserted before cell `at` of every row
    pub fn revs_col_inserted(&mut self, at: usize) {
        for t in &mut self.revs {
            if let TableRevAt::Cell(_, c) = &mut t.at {
                if *c >= at {
                    *c += 1;
                }
            }
        }
    }

    /// A cell was inserted before cell `at` of row `row`
    pub fn revs_cell_inserted(&mut self, row: usize, at: usize) {
        for t in &mut self.revs {
            if let TableRevAt::Cell(r, c) = &mut t.at {
                if *r == row && *c >= at {
                    *c += 1;
                }
            }
        }
    }

    /// `n` cells from cell `at` on were removed from row `row`: their revisions go with them
    pub fn revs_cells_removed(&mut self, row: usize, at: usize, n: usize) {
        self.revs.retain(|t| !matches!(t.at, TableRevAt::Cell(r, c) if r == row && c >= at && c < at + n));
        for t in &mut self.revs {
            if let TableRevAt::Cell(r, c) = &mut t.at {
                if *r == row && *c >= at + n {
                    *c -= n;
                }
            }
        }
    }

    /// Cell `at` was removed from every row: its revisions go with it
    pub fn revs_col_removed(&mut self, at: usize) {
        self.revs.retain(|t| !matches!(t.at, TableRevAt::Cell(_, c) if c == at));
        for t in &mut self.revs {
            if let TableRevAt::Cell(_, c) = &mut t.at {
                if *c > at {
                    *c -= 1;
                }
            }
        }
    }
}

impl crate::doc::Document {
    /// **The authors of the tracked changes of the document**, in the order
    /// they first appear in the body (and its tables). The place of an author
    /// here is the place of its colour ([`Revision::colour`])
    pub fn rev_authors(&self) -> Vec<String> {
        fn para(p: &Paragraph, out: &mut Vec<String>) {
            let mut put = |a: &str| {
                if !a.is_empty() && !out.iter().any(|x| x == a) {
                    out.push(a.to_string());
                }
            };
            for r in &p.runs {
                for rev in r.fmt.rev.iter().chain(r.fmt.rpr_change.iter()) {
                    put(&rev.author);
                }
            }
            for d in &p.rev.deleted {
                if let Some(o) = &d.outer {
                    put(&o.author);
                }
                put(&d.rev.author);
            }
            for r in p.rev.mark.iter().chain(&p.rev.ppr_change).chain(&p.rev.mark_rpr_change).chain(&p.rev.num) {
                put(&r.author);
            }
            if let Some(t) = p.nested.as_deref() {
                table(t, out);
            }
        }
        fn table(t: &crate::doc::Table, out: &mut Vec<String>) {
            for r in &t.revs {
                if !r.rev.author.is_empty() && !out.contains(&r.rev.author) {
                    out.push(r.rev.author.clone());
                }
            }
            for c in t.rows.iter().flatten() {
                for p in &c.paragraphs {
                    para(p, out);
                }
            }
        }
        let mut out = Vec::new();
        for b in &self.blocks {
            match b {
                crate::doc::Block::Para(p) => para(p, &mut out),
                crate::doc::Block::Table(t) => table(t, &mut out),
            }
        }
        out
    }

    /// The place of `author` among the authors of the changes, as the next one
    /// when it has none yet
    pub fn rev_author_no(&self, author: &str) -> usize {
        let a = self.rev_authors();
        a.iter().position(|x| x == author).unwrap_or(a.len())
    }
}

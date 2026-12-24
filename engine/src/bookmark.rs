//! **Bookmarks (しおり) with their exact places.**
//!
//! A bookmark is a pair of marks, a start and an end (ECMA-376 17.13.6.2
//! `w:bookmarkStart`, 17.13.6.1 `w:bookmarkEnd`). Each mark sits in a
//! paragraph at a byte offset of the paragraph's text, so that the range
//! can begin in the middle of one paragraph and end in another, and so that
//! the text between the marks is known exactly (a `REF` field shows it).
//!
//! A mark can also sit outside the `w:p` element, between two blocks
//! ([`MarkPlace::Before`] and [`MarkPlace::After`] of a paragraph or a table)
//! and, inside a table, between two rows or two cells ([`TableMark`]).
//!
//! The marks of a paragraph are held in document order. Editing keeps them
//! with the text ([`remap_marks`]).

use crate::doc::{Block, Document, Paragraph, Table};

/// Where a mark sits in relation to the `w:p` element of its paragraph
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkPlace {
    /// Inside the paragraph, at the byte offset
    #[default]
    In,
    /// Outside, directly before the paragraph (at offset 0). A start or an
    /// end between two paragraphs, or at the head of a table cell
    Before,
    /// Outside, directly after the paragraph (at the end of its text)
    After,
}

/// `w:displacedByCustomXml` (ECMA-376 17.18.13): the mark is displaced by
/// the block-level custom XML element after (`next`) or before (`prev`) it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Displaced {
    Next,
    Prev,
}

impl Displaced {
    pub fn from_docx(v: &str) -> Option<Displaced> {
        match v {
            "next" => Some(Displaced::Next),
            "prev" => Some(Displaced::Prev),
            _ => None,
        }
    }
    pub fn as_docx(self) -> &'static str {
        match self {
            Displaced::Next => "next",
            Displaced::Prev => "prev",
        }
    }
}

/// What a [`BookmarkMark`] marks. A bookmark is the ordinary case. The range
/// marks of tracked changes (ECMA-376 17.13.5) stand in the text exactly as a
/// bookmark does, so they are held and followed through editing the same way;
/// only their tags and their `w:author` and `w:date` differ
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RangeKind {
    #[default]
    Bookmark,
    /// A range of a tracked change: the tag without `Start` or `End`
    /// (`moveFromRange`, `moveToRange`, `customXmlInsRange`, `customXmlDelRange`,
    /// `customXmlMoveFromRange`, `customXmlMoveToRange`), with the author and
    /// the date of the start (17.13.5.5 and the others)
    Revision { tag: String, author: String, date: Option<String> },
}

/// One end of a bookmark
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkMark {
    /// True for `w:bookmarkStart`, false for `w:bookmarkEnd`
    pub start: bool,
    /// The `w:id` as the file had it. The end is matched with the start by
    /// this value (17.13.6.1). A bookmark made by the app gets an id of its
    /// own ([`BookmarkMark::pair`]); saving numbers them again
    pub id: String,
    /// `w:name` (start only; empty on an end). Hidden bookmarks (`_Toc…`,
    /// `_Ref…`, `_GoBack`) are held like any other
    pub name: String,
    /// Byte offset in the text of the paragraph that holds the mark
    pub off: usize,
    pub place: MarkPlace,
    /// `w:colFirst` and `w:colLast` (17.13.6.2): the columns of a table that
    /// the bookmark covers (start only)
    pub col_first: Option<u32>,
    pub col_last: Option<u32>,
    pub displaced: Option<Displaced>,
    /// A bookmark, or the range mark of a tracked change. For the latter the
    /// `id` is prefixed with the tag, so that it cannot meet a bookmark's
    pub kind: RangeKind,
}

impl BookmarkMark {
    /// Whether this is a bookmark (and not the range mark of a change)
    pub fn is_bookmark(&self) -> bool {
        self.kind == RangeKind::Bookmark
    }

    /// A start and an end for the whole text of a paragraph of `len` bytes,
    /// the way a bookmark made by the app is held
    pub fn pair(name: &str, len: usize) -> [BookmarkMark; 2] {
        let id = format!("n:{name}");
        [
            BookmarkMark {
                start: true, id: id.clone(), name: name.to_string(), off: 0,
                place: MarkPlace::In, col_first: None, col_last: None, displaced: None, kind: RangeKind::Bookmark,
            },
            BookmarkMark {
                start: false, id, name: String::new(), off: len,
                place: MarkPlace::In, col_first: None, col_last: None, displaced: None, kind: RangeKind::Bookmark,
            },
        ]
    }
}

/// Where a mark of a table sits (the marks that no paragraph holds)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableAt {
    /// Directly before the `w:tbl` element
    Before,
    /// Directly after it
    After,
    /// Between the rows: before row `n` (`n == rows.len()` is after the last)
    Row(usize),
    /// Inside row `r`, between its cells: before the cell `c` that is written
    /// as a `w:tc` (`c` is the count of those, so the cells that stand for
    /// `w:gridBefore` and `w:gridAfter` do not count)
    Cell(usize, usize),
}

/// A mark that sits in a table, outside every paragraph
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableMark {
    pub at: TableAt,
    pub mark: BookmarkMark,
}

impl Table {
    /// A row was inserted before row `at`: the marks from there on move down
    pub fn marks_row_inserted(&mut self, at: usize) {
        // The tracked changes of the table move with the rows and cells
        self.revs_row_inserted(at);
        for m in &mut self.marks {
            match &mut m.at {
                TableAt::Row(n) if *n >= at => *n += 1,
                TableAt::Cell(r, _) if *r >= at => *r += 1,
                _ => {}
            }
        }
    }

    /// Row `at` was removed. The marks inside it go; the marks between rows
    /// stay between the rows that are left
    pub fn marks_row_removed(&mut self, at: usize) {
        // The tracked changes of the table move with the rows and cells
        self.revs_row_removed(at);
        self.marks.retain(|m| !matches!(m.at, TableAt::Cell(r, _) if r == at));
        for m in &mut self.marks {
            match &mut m.at {
                TableAt::Row(n) if *n > at => *n -= 1,
                TableAt::Cell(r, _) if *r > at => *r -= 1,
                _ => {}
            }
        }
    }

    /// A cell was inserted before cell `at` of every row
    pub fn marks_col_inserted(&mut self, at: usize) {
        // The tracked changes of the table move with the rows and cells
        self.revs_col_inserted(at);
        for m in &mut self.marks {
            if let TableAt::Cell(_, c) = &mut m.at {
                if *c >= at {
                    *c += 1;
                }
            }
        }
    }

    /// A cell was inserted before cell `at` of row `row`
    pub fn marks_cell_inserted(&mut self, row: usize, at: usize) {
        self.revs_cell_inserted(row, at);
        for m in &mut self.marks {
            if let TableAt::Cell(r, c) = &mut m.at {
                if *r == row && *c >= at {
                    *c += 1;
                }
            }
        }
    }

    /// `n` cells from cell `at` on were removed from row `row`
    pub fn marks_cells_removed(&mut self, row: usize, at: usize, n: usize) {
        self.revs_cells_removed(row, at, n);
        self.marks.retain(|m| !matches!(m.at, TableAt::Cell(r, c) if r == row && c >= at && c < at + n));
        for m in &mut self.marks {
            if let TableAt::Cell(r, c) = &mut m.at {
                if *r == row && *c >= at + n {
                    *c -= n;
                }
            }
        }
    }

    /// Cell `at` was removed from every row
    pub fn marks_col_removed(&mut self, at: usize) {
        // The tracked changes of the table move with the rows and cells
        self.revs_col_removed(at);
        for m in &mut self.marks {
            if let TableAt::Cell(_, c) = &mut m.at {
                if *c > at {
                    *c -= 1;
                }
            }
        }
    }
}

impl Paragraph {
    /// The text length in bytes (what the marks' offsets count in)
    pub fn text_len(&self) -> usize {
        self.runs.iter().map(|r| r.text.len()).sum()
    }

    /// The names of the bookmarks that start in this paragraph
    pub fn bookmark_names(&self) -> impl Iterator<Item = &str> {
        self.bookmarks.iter().filter(|m| m.start && m.is_bookmark()).map(|m| m.name.as_str())
    }

    /// Whether a bookmark of this name starts here
    pub fn has_bookmark(&self, name: &str) -> bool {
        self.bookmark_names().any(|n| n == name)
    }

    /// Bookmark the whole text of the paragraph
    pub fn add_bookmark(&mut self, name: &str) {
        let len = self.text_len();
        let [s, e] = BookmarkMark::pair(name, len);
        self.bookmarks.insert(0, s);
        self.bookmarks.push(e);
        self.sort_marks();
    }

    /// Put the marks in the order they are written: the ones before the
    /// paragraph, the ones inside by offset, the ones after. The order of
    /// marks at one place is kept
    pub fn sort_marks(&mut self) {
        let rank = |p: MarkPlace| match p {
            MarkPlace::Before => 0,
            MarkPlace::In => 1,
            MarkPlace::After => 2,
        };
        self.bookmarks.sort_by_key(|m| (rank(m.place), m.off));
    }

    /// Make the places agree with the offsets: a mark that is called "before
    /// the paragraph" but is not at its head (the text before it changed) is
    /// inside the paragraph now. The same for "after"
    fn settle_marks(&mut self) {
        let len = self.text_len();
        for m in &mut self.bookmarks {
            m.off = m.off.min(len);
            match m.place {
                MarkPlace::Before if m.off != 0 => m.place = MarkPlace::In,
                MarkPlace::After if m.off != len => m.place = MarkPlace::In,
                _ => {}
            }
        }
        self.sort_marks();
    }

    /// The text of the paragraph, when it holds bookmark marks (to be given to
    /// [`Paragraph::follow_text`] after the text was changed in place); `None`
    /// when it holds none and there is nothing to follow
    pub fn snap_text(&self) -> Option<String> {
        (!self.bookmarks.is_empty() || !self.fields.is_empty() || !self.rev.deleted.is_empty())
            .then(|| self.runs.iter().map(|r| r.text.as_str()).collect())
    }

    /// **Carry the marks over a change of the paragraph's text** made in place
    /// (a field refreshed, a control filled, the text set): `snap` is what
    /// [`Paragraph::snap_text`] gave before the change. The change is taken as
    /// one replacement, as an edit of the body is ([`remap_marks`])
    pub fn follow_text(&mut self, snap: Option<String>) {
        self.follow_text_with(snap, false)
    }

    /// [`Paragraph::follow_text`] for the result of a field that was worked
    /// out again: the field stays, and its end moves to the end of the new
    /// result (`follow_text` removes a field whose marks lie in the replaced
    /// text, as editing over it does)
    pub fn follow_field_text(&mut self, snap: Option<String>) {
        self.follow_text_with(snap, true)
    }

    fn follow_text_with(&mut self, snap: Option<String>, keep_fields: bool) {
        let Some(old) = snap else { return };
        let new: String = self.runs.iter().map(|r| r.text.as_str()).collect();
        if old == new {
            return;
        }
        let (a, b, n) = diff_range(&old, &new);
        let before = Paragraph {
            runs: vec![crate::doc::Run { text: old, size_pt: None, font: None, fmt: Default::default() }],
            bookmarks: std::mem::take(&mut self.bookmarks),
            fields: std::mem::take(&mut self.fields),
            rev: crate::revision::ParaRev {
                deleted: std::mem::take(&mut self.rev.deleted),
                ..Default::default()
            },
            ..Default::default()
        };
        remap_marks_with(&[&before], std::slice::from_mut(self), 0, a, b, n, keep_fields);
    }
}

/// The marks of a run of paragraphs as positions in one text: the
/// paragraphs are joined by a newline, `first` is where the first one starts
fn collect(old: &[&Paragraph], first: usize) -> Vec<(usize, BookmarkMark)> {
    let mut at = first;
    let mut out = Vec::new();
    for p in old {
        let len = p.text_len();
        for m in &p.bookmarks {
            out.push((at + m.off.min(len), m.clone()));
        }
        at += len + 1;
    }
    out
}

/// **Where a mark goes when `a..b` of the text is replaced by `n` bytes.**
///
/// * Before the replaced part, nothing moves. After it, the mark moves by the
///   difference.
/// * Text typed at a place where nothing is deleted (`a == b`) stays outside
///   the bookmarks that begin or end at that place: a start there moves
///   behind the new text, an end stays in front of it. A bookmark that has
///   no text (its start and its end at that place) does not move, and the new
///   text goes after it.
/// * Text that replaces some other text (`a < b`) takes the place of the old
///   text: a start at `a` and an end at `b` keep the new text inside. A mark
///   inside the replaced part goes to the edge of the new text that is away
///   from the bookmark's own text: a start behind the new text, an end in
///   front of it.
fn map_pos(p: usize, start: bool, collapsed: bool, a: usize, b: usize, n: usize) -> usize {
    if a == b {
        if p > a || (p == a && start && !collapsed) {
            p + n
        } else {
            p
        }
    } else if p <= a {
        p
    } else if p >= b {
        p - (b - a) + n
    } else if start {
        a + n
    } else {
        a
    }
}

/// The ranges of the comments follow the text like the marks of a bookmark do. A comment
/// is found in the new paragraphs by its author, text and date. One whose text is deleted goes
/// with it; else one whose range no longer lies inside the paragraph it is in is on the whole
/// paragraph
fn remap_comment_ranges(old: &[&Paragraph], new: &mut [Paragraph], first: usize, a: usize, b: usize, n: usize) {
    type Key = (String, String, Option<String>);
    let key = |c: &crate::Comment| -> Key { (c.author.clone(), c.text.clone(), c.date.clone()) };
    let mut table: Vec<(Key, usize, usize)> = Vec::new();
    let mut at = first;
    for p in old {
        let len = p.text_len();
        for c in &p.comments {
            if let Some((s, e)) = c.range {
                table.push((key(c), at + s.min(len), at + e.min(len)));
            }
        }
        at += len + 1;
    }
    if table.is_empty() {
        return;
    }
    let mut at = first;
    for p in new.iter_mut() {
        let (ps, pe) = (at, at + p.text_len());
        at = pe + 1;
        p.comments.retain_mut(|c| {
            let Some(row) = table.iter().find(|r| r.0 == key(c)) else { return true };
            let s2 = map_pos(row.1, true, false, a, b, n);
            let e2 = map_pos(row.2, false, false, a, b, n);
            // All of the commented text was replaced and nothing stands in its place
            if a < b && row.1 < row.2 && a <= row.1 && row.2 <= b && s2 >= e2 {
                return false;
            }
            c.range = (s2 >= ps && e2 <= pe && s2 < e2).then(|| (s2 - ps, e2 - ps));
            true
        });
    }
}

/// **Carry the marks of `old` over to `new` after the text from `a` to `b` was
/// replaced by `n` bytes.** `new` are the paragraphs the replacement made,
/// with their runs set and no marks; the positions count from `first`, where
/// the first paragraph of both starts.
///
/// A bookmark whose two marks lie in `a..b`, with some text between them, is
/// removed: its text is gone (a bookmark that was only at the edge of the
/// deleted part stays, with nothing between its marks).
pub(crate) fn remap_marks(
    old: &[&Paragraph],
    new: &mut [Paragraph],
    first: usize,
    a: usize,
    b: usize,
    n: usize,
) {
    remap_marks_with(old, new, first, a, b, n, false)
}

/// [`remap_marks`]; with `keep_fields` a field whose marks lie in the replaced
/// text is kept (the text is the result of a field that was refreshed)
pub(crate) fn remap_marks_with(
    old: &[&Paragraph],
    new: &mut [Paragraph],
    first: usize,
    a: usize,
    b: usize,
    n: usize,
    keep_fields: bool,
) {
    // The field marks follow the text the same way
    crate::field::remap_field_marks(old, new, first, a, b, n, keep_fields);
    crate::revision::remap_del_spans(old, new, first, a, b, n);
    remap_comment_ranges(old, new, first, a, b, n);
    let marks = collect(old, first);
    // The two marks of each bookmark: id → (position of the start, position of the end)
    let mut ends: std::collections::HashMap<&str, (Option<usize>, Option<usize>)> = Default::default();
    for (pos, m) in &marks {
        let e = ends.entry(m.id.as_str()).or_default();
        if m.start {
            e.0.get_or_insert(*pos);
        } else {
            e.1.get_or_insert(*pos);
        }
    }
    let gone: std::collections::HashSet<String> = ends
        .iter()
        .filter_map(|(id, (s, e))| {
            let (s, e) = ((*s)?, (*e)?);
            let inside = a < b && a <= s && e <= b && s <= e;
            // A bookmark of no length that sits at an edge of the deleted part
            // has lost no text
            (inside && (s < e || (a < s && s < b))).then(|| id.to_string())
        })
        .collect();
    let collapsed: std::collections::HashSet<String> = ends
        .iter()
        .filter(|(_, (s, e))| s.is_some() && s == e)
        .map(|(id, _)| id.to_string())
        .collect();
    // Where the new paragraphs start
    let mut starts = Vec::with_capacity(new.len());
    let mut at = first;
    for p in new.iter() {
        starts.push(at);
        at += p.text_len() + 1;
    }
    for p in new.iter_mut() {
        p.bookmarks.clear();
    }
    for (pos, mut m) in marks {
        if gone.contains(&m.id) {
            continue;
        }
        let q = map_pos(pos, m.start, collapsed.contains(&m.id), a, b, n);
        let j = starts.iter().rposition(|s| *s <= q).unwrap_or(0);
        if let Some(p) = new.get_mut(j) {
            m.off = q.saturating_sub(starts[j]).min(p.text_len());
            p.bookmarks.push(m);
        }
    }
    for p in new.iter_mut() {
        p.settle_marks();
    }
}

/// The change of two texts as one replacement: `old[a..b]` became
/// `new[a..a + n]`. The common head and tail are left out, at character
/// boundaries
pub(crate) fn diff_range(old: &str, new: &str) -> (usize, usize, usize) {
    let (ob, nb) = (old.as_bytes(), new.as_bytes());
    let mut pre = ob.iter().zip(nb).take_while(|(a, b)| a == b).count();
    while pre > 0 && !(old.is_char_boundary(pre) && new.is_char_boundary(pre)) {
        pre -= 1;
    }
    let max_suf = (ob.len() - pre).min(nb.len() - pre);
    let mut suf = ob
        .iter()
        .rev()
        .zip(nb.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(max_suf);
    while suf > 0 && !(old.is_char_boundary(ob.len() - suf) && new.is_char_boundary(nb.len() - suf)) {
        suf -= 1;
    }
    (pre, ob.len() - suf, nb.len() - suf - pre)
}

/// Every mark of the blocks in the order they are written
pub fn marks_in_order(blocks: &[Block]) -> Vec<&BookmarkMark> {
    fn para<'a>(p: &'a Paragraph, out: &mut Vec<&'a BookmarkMark>) {
        let rank = |pl: MarkPlace| match pl {
            MarkPlace::Before => 0,
            MarkPlace::In => 1,
            MarkPlace::After => 2,
        };
        let mut ms: Vec<&BookmarkMark> = p.bookmarks.iter().collect();
        ms.sort_by_key(|m| (rank(m.place), m.off));
        match p.nested.as_deref() {
            // A paragraph that holds a table writes its marks around the table
            Some(t) => {
                let (before, after): (Vec<_>, Vec<_>) =
                    ms.into_iter().partition(|m| m.place != MarkPlace::After);
                out.extend(before);
                table(t, out);
                out.extend(after);
            }
            None => out.extend(ms),
        }
    }
    fn table<'a>(t: &'a Table, out: &mut Vec<&'a BookmarkMark>) {
        let at = |a: TableAt, out: &mut Vec<&'a BookmarkMark>| {
            out.extend(t.marks.iter().filter(|m| m.at == a).map(|m| &m.mark));
        };
        at(TableAt::Before, out);
        for (ri, row) in t.rows.iter().enumerate() {
            at(TableAt::Row(ri), out);
            let n = row.len();
            for (ci, cell) in row.iter().enumerate() {
                at(TableAt::Cell(ri, ci), out);
                for p in &cell.paragraphs {
                    para(p, out);
                }
            }
            at(TableAt::Cell(ri, n), out);
        }
        at(TableAt::Row(t.rows.len()), out);
        at(TableAt::After, out);
    }
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Para(p) => para(p, &mut out),
            Block::Table(t) => table(t, &mut out),
        }
    }
    out
}

/// The ids of the bookmarks that have both a start and an end, the start
/// first. Saving writes these only: a mark without its partner would make a
/// file that Word refuses (17.13.6.1)
pub fn complete_ids(blocks: &[Block]) -> std::collections::HashSet<String> {
    complete_from(marks_in_order(blocks))
}

/// [`complete_ids`] for the marks of some paragraphs
pub fn complete_ids_of_paras(paras: &[Paragraph]) -> std::collections::HashSet<String> {
    let blocks: Vec<Block> = paras.iter().cloned().map(Block::Para).collect();
    complete_ids(&blocks)
}

fn complete_from(marks: Vec<&BookmarkMark>) -> std::collections::HashSet<String> {
    let mut open: std::collections::HashSet<&str> = Default::default();
    let mut done = std::collections::HashSet::new();
    for m in marks {
        if m.start {
            open.insert(m.id.as_str());
        } else if open.contains(m.id.as_str()) {
            done.insert(m.id.clone());
        }
    }
    done
}

impl Document {
    /// The names of the bookmarks of the body, in the order they start
    pub fn bookmark_names(&self) -> Vec<String> {
        marks_in_order(&self.blocks)
            .into_iter()
            .filter(|m| m.start && m.is_bookmark())
            .map(|m| m.name.clone())
            .collect()
    }

    /// Whether a bookmark of this name starts in the body
    pub fn has_bookmark(&self, name: &str) -> bool {
        marks_in_order(&self.blocks).into_iter().any(|m| m.start && m.is_bookmark() && m.name == name)
    }

    /// **The place of a bookmark in the text of the body** ([`Document::body_text`],
    /// whose paragraphs are joined by a newline and which leaves out the
    /// tables): the byte where it starts and where it ends. `None` when there
    /// is no bookmark of this name. A mark that sits in a table is taken at the
    /// next body paragraph, and a bookmark whose end is not in the body ends
    /// where its paragraph ends
    pub fn bookmark_range(&self, name: &str) -> Option<std::ops::Range<usize>> {
        let mut at = 0usize;
        let mut start: Option<(usize, String)> = None;
        let mut end: Option<usize> = None;
        let mut ends: Vec<(usize, String)> = Vec::new();
        for b in &self.blocks {
            let Block::Para(p) = b else { continue };
            let len = p.text_len();
            for m in &p.bookmarks {
                let pos = at + m.off.min(len);
                if m.start {
                    if start.is_none() && m.name == name {
                        start = Some((pos, m.id.clone()));
                    }
                } else {
                    ends.push((pos, m.id.clone()));
                }
            }
            at += len + 1;
        }
        let (s, id) = start?;
        for (pos, eid) in ends {
            if eid == id && pos >= s {
                end = Some(pos);
                break;
            }
        }
        let e = end.unwrap_or_else(|| {
            // The end is not in the body paragraphs: take the end of the paragraph
            let mut at = 0usize;
            for p in self.paragraphs() {
                let len = p.text_len();
                if s <= at + len {
                    return at + len;
                }
                at += len + 1;
            }
            s
        });
        Some(s..e.max(s))
    }

    /// **Bookmark the text from `start` to `end`** of [`Document::body_text`]
    /// (the paragraphs joined by a newline). The start is put in the paragraph
    /// that holds `start` and the end in the one that holds `end`, so the
    /// range may cover several paragraphs. Returns false when a bookmark of
    /// the name is there already
    pub fn add_bookmark_range(&mut self, name: &str, start: usize, end: usize) -> bool {
        if self.has_bookmark(name) {
            return false;
        }
        let end = end.max(start);
        let id = format!("n:{name}");
        let mut at = 0usize;
        let (mut put_s, mut put_e) = (false, false);
        let paras: Vec<usize> = self
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| matches!(b, Block::Para(_)).then_some(i))
            .collect();
        let last = paras.len().saturating_sub(1);
        for (k, bi) in paras.into_iter().enumerate() {
            let Block::Para(p) = &mut self.blocks[bi] else { continue };
            let len = p.text_len();
            let in_p = |pos: usize| pos >= at && (pos <= at + len || k == last);
            if !put_s && in_p(start) {
                p.bookmarks.push(BookmarkMark {
                    start: true, id: id.clone(), name: name.to_string(),
                    off: (start - at).min(len), place: MarkPlace::In,
                    col_first: None, col_last: None, displaced: None, kind: RangeKind::Bookmark,
                });
                put_s = true;
            }
            if !put_e && in_p(end) {
                p.bookmarks.push(BookmarkMark {
                    start: false, id: id.clone(), name: String::new(),
                    off: (end - at).min(len), place: MarkPlace::In,
                    col_first: None, col_last: None, displaced: None, kind: RangeKind::Bookmark,
                });
                put_e = true;
            }
            p.settle_marks();
            at += len + 1;
        }
        put_s && put_e
    }

    /// Remove the bookmark of this name, both its marks, wherever they are.
    /// Returns whether there was one
    pub fn remove_bookmark(&mut self, name: &str) -> bool {
        let Some(id) = marks_in_order(&self.blocks)
            .into_iter()
            .find(|m| m.start && m.is_bookmark() && m.name == name)
            .map(|m| m.id.clone())
        else {
            return false;
        };
        fn para(p: &mut Paragraph, id: &str) {
            p.bookmarks.retain(|m| m.id != id);
            if let Some(t) = p.nested.as_deref_mut() {
                table(t, id);
            }
        }
        fn table(t: &mut Table, id: &str) {
            t.marks.retain(|m| m.mark.id != id);
            for c in t.rows.iter_mut().flatten() {
                for p in c.paragraphs.iter_mut() {
                    para(p, id);
                }
            }
        }
        for b in &mut self.blocks {
            match b {
                Block::Para(p) => para(p, &id),
                Block::Table(t) => table(t, &id),
            }
        }
        true
    }

    /// The text a bookmark covers (what a `REF` field shows), leaving out
    /// the tables. `None` when there is no such bookmark
    pub fn bookmark_text(&self, name: &str) -> Option<String> {
        let r = self.bookmark_range(name)?;
        let t = self.body_text();
        t.get(r).map(str::to_string)
    }
}

#[cfg(test)]
mod deleted_comment_tests {
    use crate::{Block, Comment, Document, Paragraph, Run};

    fn doc(range: (usize, usize)) -> Document {
        let mut d = Document::plain("");
        d.blocks = vec![Block::Para(Paragraph {
            runs: vec![Run { text: "aaa bbb ccc".into(), size_pt: None, font: None, fmt: Default::default() }],
            comments: vec![Comment { text: "note".into(), range: Some(range), ..Default::default() }],
            ..Default::default()
        })];
        d
    }

    fn ranges(d: &Document) -> Vec<Option<(usize, usize)>> {
        d.paragraphs().flat_map(|p| p.comments.iter().map(|c| c.range)).collect()
    }

    /// A comment whose text is deleted goes with it (Euro-Office); it was put on the whole
    /// paragraph
    #[test]
    fn a_comment_goes_with_its_deleted_text() {
        for (a, b) in [(2, 9), (4, 7), (0, 11)] {
            let mut d = doc((4, 7));
            d.splice_text(a, b, "");
            assert!(ranges(&d).is_empty(), "{a}..{b}: {:?}", ranges(&d));
        }
        // part of it deleted: the comment stays on the rest; the text replaced: on the new text
        let mut d = doc((4, 7));
        d.splice_text(5, 9, "");
        assert_eq!(ranges(&d), [Some((4, 5))]);
        let mut d = doc((4, 7));
        d.splice_text(4, 7, "xy");
        assert_eq!(ranges(&d), [Some((4, 6))]);
    }
}

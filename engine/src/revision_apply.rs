//! **Accepting and rejecting tracked changes** (ECMA-376 17.13.5).
//!
//! A revision records a change from an old state to the state the document is
//! in now. Accepting makes the new state the normal one and forgets the
//! record. Rejecting goes back to the old state. What the old state is depends
//! on the element (the spec text for each is in the section named below):
//!
//! | element | accept | reject |
//! |---|---|---|
//! | `w:ins`, `w:moveTo` (17.13.5.18, 17.13.5.26) | the text stays | the text goes |
//! | `w:del`, `w:moveFrom` (17.13.5.14, 17.13.5.22) | the text goes | the text stays |
//! | `w:rPrChange` (17.13.5.31) | keep the run properties | the old run properties |
//! | `w:pPrChange` (17.13.5.29) | keep the paragraph properties | the old ones (the child is "the complete set") |
//! | paragraph mark `w:ins` (17.13.5.16) | the mark stays | the mark goes: the paragraph joins the next one |
//! | paragraph mark `w:del` (17.13.5.15) | the mark goes: the paragraph joins the next one | the mark stays |
//! | row `w:ins`, `w:del` (17.13.5.17, 17.13.5.13) | row stays / row goes | row goes / row stays |
//! | `w:cellIns`, `w:cellDel` (17.13.5.2, 17.13.5.1) | cell stays / cell goes | cell goes / cell stays |
//! | `w:cellMerge` (17.13.5.3) | keep `w:vMerge` | `w:vMergeOrig` |
//! | `w:sectPrChange` (17.13.5.32) | forget the record | not done (see below) |
//! | `w:tblPrChange` and the other table property changes | forget the record | not done |
//!
//! The text of the spec for the paragraph mark `w:ins` says "deleted" where it
//! means "inserted" (its own example shows an inserted mark); this follows the
//! example. A joined paragraph takes the properties of the *following*
//! paragraph, whose mark survives: that is what the spec says of a deleted
//! mark ("combined with the following paragraph") and what Euro-Office does
//! (`Paragraph.Concat` copies the second paragraph's properties).
//!
//! **A move is one change.** Accepting or rejecting either end of a move
//! (`w:moveFrom` or `w:moveTo`) does the same to the other end, which the
//! range marks of the moves pair up by name.
//!
//! **What is left alone, and counted in [`Resolved::skipped`]:** a rejected
//! change of properties of a section, table, row or cell (the old properties
//! are kept as XML and the model cannot read them back); a rejected
//! `w:pPrChange` whose old properties name a style or a numbering (the
//! definitions are in parts the engine does not see); a rejected deletion
//! whose content holds more than text, tabs and line breaks (a picture, a
//! note mark, a field). The reader of the file supplies the old properties
//! through [`OldProps`]; without it those changes are skipped too.
//!
//! Changes in the headers, footers and notes are not touched: they are parts
//! the model carries over as the file had them.

use std::collections::HashSet;
use std::sync::Arc;

use crate::doc::{
    normalize_runs, Block, CharFormat, Document, ListKind, Paragraph, Run, Table, VMerge,
};
use crate::bookmark::RangeKind;
use crate::revision::{DelSpan, RevKind, Revision, TableRevAt};

/// Accept or reject
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevAction {
    Accept,
    Reject,
}

/// **The old properties of a change of properties**, read from the XML the
/// file had. The engine does not read XML of a file; the crate that reads the
/// file supplies this
pub trait OldProps {
    /// The run properties (`<w:rPr>…</w:rPr>`, with the namespace
    /// declarations it needs): size, face and the character format
    fn run(&self, rpr: &str, xmlns: &str) -> Option<(Option<f32>, Option<String>, CharFormat)>;
    /// The paragraph properties (`<w:pPr>…</w:pPr>`) as a paragraph with no
    /// runs
    fn para(&self, ppr: &str, xmlns: &str) -> Option<Paragraph>;
}

/// What a resolution did
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resolved {
    /// The changes accepted or rejected
    pub done: usize,
    /// The changes that were to be done and were left, because the model
    /// cannot do them (see the module text)
    pub skipped: usize,
}

impl Resolved {
    fn add(&mut self, o: Resolved) {
        self.done += o.done;
        self.skipped += o.skipped;
    }
}

/// The kinds of change the user sees (the words of Euro-Office's list of
/// changes: text added, text removed, formatting, paragraph, table)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Insertion,
    Deletion,
    MovedTo,
    MovedFrom,
    TextFormat,
    ParagraphFormat,
    ParagraphMarkInserted,
    ParagraphMarkDeleted,
    ParagraphMarkFormat,
    Numbering,
    SectionFormat,
    TableFormat,
    RowFormat,
    RowInserted,
    RowDeleted,
    CellInserted,
    CellDeleted,
    CellMerged,
    CellFormat,
}

impl ChangeKind {
    /// A stable name for the Python API
    pub fn name(self) -> &'static str {
        match self {
            ChangeKind::Insertion => "insertion",
            ChangeKind::Deletion => "deletion",
            ChangeKind::MovedTo => "move_to",
            ChangeKind::MovedFrom => "move_from",
            ChangeKind::TextFormat => "text_format",
            ChangeKind::ParagraphFormat => "paragraph_format",
            ChangeKind::ParagraphMarkInserted => "paragraph_mark_inserted",
            ChangeKind::ParagraphMarkDeleted => "paragraph_mark_deleted",
            ChangeKind::ParagraphMarkFormat => "paragraph_mark_format",
            ChangeKind::Numbering => "numbering",
            ChangeKind::SectionFormat => "section_format",
            ChangeKind::TableFormat => "table_format",
            ChangeKind::RowFormat => "row_format",
            ChangeKind::RowInserted => "row_inserted",
            ChangeKind::RowDeleted => "row_deleted",
            ChangeKind::CellInserted => "cell_inserted",
            ChangeKind::CellDeleted => "cell_deleted",
            ChangeKind::CellMerged => "cell_merged",
            ChangeKind::CellFormat => "cell_format",
        }
    }

    /// Which change wins when the caret is on several: Euro-Office's
    /// `CRevisionsChange.GetWeight` (a move 100, text 90, text format 80,
    /// paragraph format 70, paragraph mark 60, rows 50, table 40)
    pub fn weight(self) -> u8 {
        match self {
            ChangeKind::MovedTo | ChangeKind::MovedFrom => 100,
            ChangeKind::Insertion | ChangeKind::Deletion => 90,
            ChangeKind::TextFormat => 80,
            ChangeKind::ParagraphFormat | ChangeKind::Numbering => 70,
            ChangeKind::ParagraphMarkInserted
            | ChangeKind::ParagraphMarkDeleted
            | ChangeKind::ParagraphMarkFormat => 60,
            ChangeKind::RowInserted
            | ChangeKind::RowDeleted
            | ChangeKind::CellInserted
            | ChangeKind::CellDeleted
            | ChangeKind::CellMerged => 50,
            _ => 40,
        }
    }
}

/// Where a change is: in the body, or in a cell of a table of the body. The
/// offsets are bytes of the text the editor holds for that place (the
/// paragraphs of the body joined by a newline; likewise in a cell)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// `(table, row, col)` of a cell; `table` counts the tables of the body.
    /// `None` is the body
    pub cell: Option<(usize, usize, usize)>,
    pub start: usize,
    pub end: usize,
}

/// One change, as a list of changes shows it
#[derive(Debug, Clone)]
pub struct ChangeInfo {
    /// The place in the list (document order)
    pub index: usize,
    pub kind: ChangeKind,
    pub author: String,
    pub date: Option<String>,
    /// The text inserted or deleted; empty for the others
    pub text: String,
    pub place: Place,
    /// The paragraph holding it, as a count of the paragraphs of the body
    /// (or of the cell)
    pub para: usize,
    addr: Addr,
}

/// Where to look: which changes a command works on
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevScope {
    /// Every change of the document
    All,
    /// The change with this index in [`Document::tracked_changes`]
    Change(usize),
    /// The changes in a selection, or at a caret when `start == end`: the
    /// one with the greatest weight
    Range(Place),
}

// ---------------------------------------------------------------- items of a paragraph

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    ParaFmt,
    Del,
    MoveFrom,
    Ins,
    MoveTo,
    TextFmt,
    Num,
    MarkIns,
    MarkDel,
    MarkRpr,
}

/// One change inside a paragraph. `a..b` index the runs (`Ins`, `MoveTo`,
/// `TextFmt`) or the deleted spans (`Del`, `MoveFrom`); `a` indexes
/// `rev.mark` or `rev.num` for the others
#[derive(Debug, Clone)]
struct Item {
    class: Class,
    start: usize,
    end: usize,
    a: usize,
    b: usize,
    rev: Arc<Revision>,
    text: String,
}

impl Item {
    fn rank(&self) -> u8 {
        match self.class {
            Class::ParaFmt => 0,
            Class::Num => 1,
            Class::Del | Class::MoveFrom => 2,
            Class::Ins | Class::MoveTo => 3,
            Class::TextFmt => 4,
            Class::MarkIns | Class::MarkDel | Class::MarkRpr => 5,
        }
    }

    fn kind(&self) -> ChangeKind {
        match self.class {
            Class::ParaFmt => ChangeKind::ParagraphFormat,
            Class::Del => ChangeKind::Deletion,
            Class::MoveFrom => ChangeKind::MovedFrom,
            Class::Ins => ChangeKind::Insertion,
            Class::MoveTo => ChangeKind::MovedTo,
            Class::TextFmt => ChangeKind::TextFormat,
            Class::Num => ChangeKind::Numbering,
            Class::MarkIns => ChangeKind::ParagraphMarkInserted,
            Class::MarkDel => ChangeKind::ParagraphMarkDeleted,
            Class::MarkRpr => ChangeKind::ParagraphMarkFormat,
        }
    }
}

fn same_who(a: &Revision, b: &Revision) -> bool {
    a.author == b.author
}

/// The changes of a paragraph in the order they stand in the text
fn para_items(p: &Paragraph) -> Vec<Item> {
    let len = p.text_len();
    let mut out: Vec<Item> = Vec::new();
    if let Some(r) = &p.rev.ppr_change {
        out.push(Item { class: Class::ParaFmt, start: 0, end: len, a: 0, b: 0, rev: Arc::new(r.clone()), text: String::new() });
    }
    for (i, r) in p.rev.num.iter().enumerate() {
        out.push(Item { class: Class::Num, start: 0, end: 0, a: i, b: i + 1, rev: Arc::new(r.clone()), text: String::new() });
    }
    // Runs
    let mut at = 0usize;
    for (k, r) in p.runs.iter().enumerate() {
        let (s, e) = (at, at + r.text.len());
        at = e;
        if let Some(rev) = &r.fmt.rev {
            let class = if rev.kind == RevKind::MoveTo { Class::MoveTo } else { Class::Ins };
            let extend = out
                .iter_mut()
                .rev()
                .find(|i| i.class == class)
                .filter(|i| i.b == k && same_who(&i.rev, rev) && i.end == s);
            match extend {
                Some(i) => {
                    i.end = e;
                    i.b = k + 1;
                    i.text.push_str(&r.text);
                }
                None => out.push(Item { class, start: s, end: e, a: k, b: k + 1, rev: rev.clone(), text: r.text.clone() }),
            }
        }
        if let Some(rev) = &r.fmt.rpr_change {
            let extend = out
                .iter_mut()
                .rev()
                .find(|i| i.class == Class::TextFmt)
                .filter(|i| i.b == k && same_who(&i.rev, rev) && i.end == s);
            match extend {
                Some(i) => {
                    i.end = e;
                    i.b = k + 1;
                }
                None => out.push(Item { class: Class::TextFmt, start: s, end: e, a: k, b: k + 1, rev: rev.clone(), text: String::new() }),
            }
        }
    }
    // Deleted spans
    for (k, d) in p.rev.deleted.iter().enumerate() {
        let class = if d.rev.kind == RevKind::MoveFrom { Class::MoveFrom } else { Class::Del };
        let extend = out
            .iter_mut()
            .rev()
            .find(|i| i.class == class)
            .filter(|i| i.b == k && i.start == d.off && same_who(&i.rev, &d.rev));
        match extend {
            Some(i) => {
                i.b = k + 1;
                i.text.push_str(&d.text());
            }
            None => out.push(Item { class, start: d.off, end: d.off, a: k, b: k + 1, rev: d.rev.clone(), text: d.text() }),
        }
    }
    // The state of the paragraph mark
    for (i, r) in p.rev.mark.iter().enumerate() {
        let class = if r.kind.adds_text() { Class::MarkIns } else { Class::MarkDel };
        out.push(Item { class, start: len, end: len + 1, a: i, b: i + 1, rev: Arc::new(r.clone()), text: String::new() });
    }
    if let Some(r) = &p.rev.mark_rpr_change {
        out.push(Item { class: Class::MarkRpr, start: len, end: len + 1, a: 0, b: 1, rev: Arc::new(r.clone()), text: String::new() });
    }
    out.sort_by_key(|i| (i.start, i.rank()));
    out
}

// ---------------------------------------------------------------- the address of a change

type Path = Vec<usize>;

/// Where a change is, for applying it
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Addr {
    /// Item `item` of paragraph `para` of the container at `path`. The path of
    /// the body is empty; a cell is `[block, row, col]`
    Item { path: Path, para: usize, item: usize },
    /// Revision `rev` of the table at `path`
    Table { path: Path, rev: usize },
    /// The `w:sectPrChange` of the paragraph `para` of the body, or of the
    /// document when `para` is `None`
    Sect { para: Option<usize> },
}

fn table_rev_kind(k: RevKind, at: TableRevAt) -> ChangeKind {
    match (k, at) {
        (RevKind::Ins, TableRevAt::Row(_)) => ChangeKind::RowInserted,
        (RevKind::Del, TableRevAt::Row(_)) => ChangeKind::RowDeleted,
        (RevKind::TrPrChange, _) => ChangeKind::RowFormat,
        (RevKind::CellIns, _) => ChangeKind::CellInserted,
        (RevKind::CellDel, _) => ChangeKind::CellDeleted,
        (RevKind::CellMerge, _) => ChangeKind::CellMerged,
        (RevKind::TcPrChange, _) => ChangeKind::CellFormat,
        _ => ChangeKind::TableFormat,
    }
}

impl Document {
    /// **The tracked changes of the body and its tables, in the order they
    /// stand in the document** (changes in nested tables, headers, footers
    /// and notes are not listed). A change that is not a change in text keeps
    /// the place of the paragraph or cell it is in
    pub fn tracked_changes(&self) -> Vec<ChangeInfo> {
        let mut out = Vec::new();
        let mut at = 0usize;
        let mut n_para = 0usize;
        let mut table_no = 0usize;
        for (bi, b) in self.blocks.iter().enumerate() {
            match b {
                Block::Para(p) => {
                    let len = p.text_len();
                    for (ii, it) in para_items(p).into_iter().enumerate() {
                        out.push(ChangeInfo {
                            index: 0,
                            kind: it.kind(),
                            author: it.rev.author.clone(),
                            date: it.rev.date.clone(),
                            text: it.text.clone(),
                            place: Place { cell: None, start: at + it.start, end: at + it.end },
                            para: n_para,
                            addr: Addr::Item { path: vec![], para: bi, item: ii },
                        });
                    }
                    if let Some(s) = &p.sect {
                        if s.raw.contains("<w:sectPrChange") {
                            out.push(ChangeInfo {
                                index: 0,
                                kind: ChangeKind::SectionFormat,
                                author: sect_change_attr(&s.raw, "author"),
                                date: Some(sect_change_attr(&s.raw, "date")).filter(|d| !d.is_empty()),
                                text: String::new(),
                                place: Place { cell: None, start: at + len, end: at + len + 1 },
                                para: n_para,
                                addr: Addr::Sect { para: Some(bi) },
                            });
                        }
                    }
                    at += len + 1;
                    n_para += 1;
                }
                Block::Table(t) => {
                    collect_table(t, &mut out, bi, table_no);
                    table_no += 1;
                }
            }
        }
        if let Some(raw) = &self.sect_raw {
            if raw.contains("<w:sectPrChange") {
                let end = at.saturating_sub(1);
                out.push(ChangeInfo {
                    index: 0,
                    kind: ChangeKind::SectionFormat,
                    author: sect_change_attr(raw, "author"),
                    date: Some(sect_change_attr(raw, "date")).filter(|d| !d.is_empty()),
                    text: String::new(),
                    place: Place { cell: None, start: end, end },
                    para: n_para.saturating_sub(1),
                    addr: Addr::Sect { para: None },
                });
            }
        }
        for (i, c) in out.iter_mut().enumerate() {
            c.index = i;
        }
        out
    }

    /// Whether the body or a table holds a tracked change
    pub fn has_tracked_changes(&self) -> bool {
        self.blocks.iter().any(|b| match b {
            Block::Para(p) => p.has_revisions() || p.sect.as_ref().is_some_and(|s| s.raw.contains("<w:sectPrChange")),
            Block::Table(t) => t.has_revisions(),
        }) || self.sect_raw.as_deref().is_some_and(|r| r.contains("<w:sectPrChange"))
    }

    /// **Accept or reject the changes `scope` names** and say what was done.
    /// One call is one edit: the caller makes one undo step of it
    pub fn resolve_changes(&mut self, action: RevAction, scope: &RevScope, props: Option<&dyn OldProps>) -> Resolved {
        let sel = match scope {
            RevScope::All => Sel::All,
            _ => {
                let list = self.tracked_changes();
                let mut picked = pick(&list, scope);
                // Both ends of a move go together
                let names = move_names(self, &list, &picked);
                if !names.is_empty() {
                    for c in &list {
                        if matches!(c.kind, ChangeKind::MovedTo | ChangeKind::MovedFrom) && !picked.contains(&c.index) {
                            if let Some(n) = move_name_of(self, c) {
                                if names.contains(&n) {
                                    picked.insert(c.index);
                                }
                            }
                        }
                    }
                }
                let set: HashSet<Addr> = list.iter().filter(|c| picked.contains(&c.index)).map(|c| c.addr.clone()).collect();
                Sel::Set(set)
            }
        };
        let mut res = Resolved::default();
        let mut moved: HashSet<String> = HashSet::new();
        // The names of the moves that are resolved: their range marks go
        if !matches!(sel, Sel::All) || self.has_moves() {
            moved = resolved_move_names(self, &sel);
        }
        let mut ctx = Ctx { action, sel: &sel, props, res: &mut res };
        let mut blocks = std::mem::take(&mut self.blocks);
        process_blocks(&mut blocks, &mut vec![], &mut ctx);
        // Rejecting every change: a deletion that was inside an insertion
        // with no text of its own comes back as that insertion, which is
        // rejected in a second turn
        if action == RevAction::Reject && matches!(sel, Sel::All) {
            let mut again = Resolved::default();
            let mut ctx2 = Ctx { action, sel: &sel, props, res: &mut again };
            process_blocks(&mut blocks, &mut vec![], &mut ctx2);
            ctx.res.done += again.done;
        }
        self.blocks = blocks;
        // Joined paragraphs and emptied tables went from the body: a hidden section of an odt
        // stays inside it
        let n = self.blocks.len();
        for h in &mut self.hidden_sections {
            h.at = h.at.min(n);
        }
        // The section properties
        for_sect(self, &mut ctx);
        if !moved.is_empty() {
            drop_move_marks(self, &moved);
        }
        res
    }

    /// Accept every change
    pub fn accept_all_changes(&mut self) -> Resolved {
        self.resolve_changes(RevAction::Accept, &RevScope::All, None)
    }

    /// The document as it is with every change accepted (a copy)
    pub fn accepted_view(&self) -> Document {
        let mut d = self.clone();
        d.accept_all_changes();
        d
    }

    /// The document as it was before the changes (a copy). The old
    /// properties come from `props`
    pub fn original_view(&self, props: Option<&dyn OldProps>) -> Document {
        let mut d = self.clone();
        d.resolve_changes(RevAction::Reject, &RevScope::All, props);
        d
    }

    fn has_moves(&self) -> bool {
        self.blocks.iter().any(|b| match b {
            Block::Para(p) => p.rev.deleted.iter().any(|d| d.rev.kind == RevKind::MoveFrom) || p.runs.iter().any(|r| r.fmt.rev.as_ref().is_some_and(|v| v.kind == RevKind::MoveTo)),
            Block::Table(_) => true,
        })
    }
}

fn sect_change_attr(raw: &str, attr: &str) -> String {
    let Some(i) = raw.find("<w:sectPrChange") else { return String::new() };
    let head = &raw[i..i + raw[i..].find('>').unwrap_or(raw.len() - i)];
    let key = format!("w:{attr}=\"");
    match head.find(&key) {
        Some(k) => {
            let v = &head[k + key.len()..];
            v[..v.find('"').unwrap_or(v.len())].to_string()
        }
        None => String::new(),
    }
}

fn collect_table(t: &Table, out: &mut Vec<ChangeInfo>, bi: usize, table_no: usize) {
    // The changes of the table, rows and cells first, at the cell they belong to
    for (ri, tr) in t.revs.iter().enumerate() {
        let (row, col) = match tr.at {
            TableRevAt::Table | TableRevAt::Grid => (0, 0),
            TableRevAt::RowEx(r) | TableRevAt::Row(r) => (r, 0),
            TableRevAt::Cell(r, c) => (r, c),
        };
        out.push(ChangeInfo {
            index: 0,
            kind: table_rev_kind(tr.rev.kind, tr.at),
            author: tr.rev.author.clone(),
            date: tr.rev.date.clone(),
            text: String::new(),
            place: Place { cell: Some((table_no, row, col)), start: 0, end: 0 },
            para: 0,
            addr: Addr::Table { path: vec![bi], rev: ri },
        });
    }
    for (r, row) in t.rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let mut at = 0usize;
            for (pi, p) in cell.paragraphs.iter().enumerate() {
                let len = p.text_len();
                for (ii, it) in para_items(p).into_iter().enumerate() {
                    out.push(ChangeInfo {
                        index: 0,
                        kind: it.kind(),
                        author: it.rev.author.clone(),
                        date: it.rev.date.clone(),
                        text: it.text.clone(),
                        place: Place { cell: Some((table_no, r, c)), start: at + it.start, end: at + it.end },
                        para: pi,
                        addr: Addr::Item { path: vec![bi, r, c], para: pi, item: ii },
                    });
                }
                at += len + 1;
            }
        }
    }
}

/// The indexes of the changes `scope` picks
fn pick(list: &[ChangeInfo], scope: &RevScope) -> HashSet<usize> {
    let mut out = HashSet::new();
    match scope {
        RevScope::All => out.extend(0..list.len()),
        RevScope::Change(i) => {
            if *i < list.len() {
                out.insert(*i);
            }
        }
        RevScope::Range(r) => {
            let caret = r.start == r.end;
            if caret {
                // The change with the greatest weight at the caret; the first of them
                let mut best: Option<&ChangeInfo> = None;
                for c in list {
                    if c.place.cell != r.cell {
                        continue;
                    }
                    let hit = c.place.start <= r.start && r.start <= c.place.end;
                    // A caret in a paragraph is in the change of its properties
                    if hit && best.is_none_or(|b| c.kind.weight() > b.kind.weight()) {
                        best = Some(c);
                    }
                }
                if let Some(b) = best {
                    out.insert(b.index);
                }
            } else {
                for c in list {
                    if c.place.cell != r.cell {
                        continue;
                    }
                    let (s, e) = (c.place.start, c.place.end);
                    let hit = match c.kind {
                        // Deleted text has no extent: it is in the selection when it is inside
                        ChangeKind::Deletion | ChangeKind::MovedFrom => r.start < s && s < r.end,
                        // The properties of a paragraph: the whole paragraph is selected
                        ChangeKind::ParagraphFormat => r.start <= s && e <= r.end,
                        _ if s == e => r.start <= s && s <= r.end,
                        _ => s < r.end && r.start < e,
                    };
                    if hit {
                        out.insert(c.index);
                    }
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- moves

/// The name of the move an item or a deleted span belongs to, from the range
/// marks of the paragraph
fn move_name_in(p: &Paragraph, tag: &str, at: usize) -> Option<String> {
    for m in &p.bookmarks {
        if let RangeKind::Revision { tag: t, .. } = &m.kind {
            if m.start && t == tag {
                let end = p.bookmarks.iter().find(|e| !e.start && e.id == m.id).map_or(usize::MAX, |e| e.off);
                if m.off <= at && at <= end && !m.name.is_empty() {
                    return Some(m.name.clone());
                }
            }
        }
    }
    None
}

fn get_para<'a>(doc: &'a Document, path: &Path, para: usize) -> Option<&'a Paragraph> {
    match path.as_slice() {
        [] => match doc.blocks.get(para)? {
            Block::Para(p) => Some(p),
            _ => None,
        },
        [bi, r, c] => match doc.blocks.get(*bi)? {
            Block::Table(t) => t.rows.get(*r)?.get(*c)?.paragraphs.get(para),
            _ => None,
        },
        _ => None,
    }
}

fn move_name_of(doc: &Document, c: &ChangeInfo) -> Option<String> {
    let Addr::Item { path, para, item } = &c.addr else { return None };
    let p = get_para(doc, path, *para)?;
    let it = para_items(p).into_iter().nth(*item)?;
    let tag = if it.class == Class::MoveFrom { "moveFromRange" } else { "moveToRange" };
    let at = it.start;
    move_name_in(p, tag, at)
}

fn move_names(doc: &Document, list: &[ChangeInfo], picked: &HashSet<usize>) -> HashSet<String> {
    list.iter()
        .filter(|c| picked.contains(&c.index) && matches!(c.kind, ChangeKind::MovedTo | ChangeKind::MovedFrom))
        .filter_map(|c| move_name_of(doc, c))
        .collect()
}

/// The names of the moves whose ends are resolved by `sel`
fn resolved_move_names(doc: &Document, sel: &Sel) -> HashSet<String> {
    let list = doc.tracked_changes();
    list.iter()
        .filter(|c| matches!(c.kind, ChangeKind::MovedTo | ChangeKind::MovedFrom))
        .filter(|c| sel.has(&c.addr))
        .filter_map(|c| move_name_of(doc, c))
        .collect()
}

/// Take away the range marks of the moves that were resolved
fn drop_move_marks(doc: &mut Document, names: &HashSet<String>) {
    fn go(p: &mut Paragraph, names: &HashSet<String>) {
        let ids: HashSet<String> = p
            .bookmarks
            .iter()
            .filter(|m| m.start && matches!(&m.kind, RangeKind::Revision { tag, .. } if tag == "moveFromRange" || tag == "moveToRange") && names.contains(&m.name))
            .map(|m| m.id.clone())
            .collect();
        if !ids.is_empty() {
            p.bookmarks.retain(|m| !ids.contains(&m.id));
        }
    }
    for b in &mut doc.blocks {
        match b {
            Block::Para(p) => go(p, names),
            Block::Table(t) => t.for_each_paragraph_mut(&mut |p| go(p, names)),
        }
    }
}

// ---------------------------------------------------------------- applying

enum Sel {
    All,
    Set(HashSet<Addr>),
}

impl Sel {
    fn has(&self, a: &Addr) -> bool {
        match self {
            Sel::All => true,
            Sel::Set(s) => s.contains(a),
        }
    }
}

struct Ctx<'a> {
    action: RevAction,
    sel: &'a Sel,
    props: Option<&'a dyn OldProps>,
    res: &'a mut Resolved,
}

/// What a paragraph's resolution leaves for its container to do
#[derive(Default)]
struct ParaOutcome {
    res: Resolved,
    /// The paragraph mark goes: the paragraph joins the next one
    join: bool,
}

/// Handle the paragraphs and tables of one container. `path` is the path of
/// the container (empty for the body). Paragraph indexes are the block indexes
fn process_blocks(blocks: &mut Vec<Block>, path: &mut Path, ctx: &mut Ctx) {
    let mut joins: Vec<usize> = Vec::new();
    let mut remove_tables: Vec<usize> = Vec::new();
    for bi in 0..blocks.len() {
        match &mut blocks[bi] {
            Block::Para(p) => {
                let out = resolve_para(p, path, bi, ctx);
                ctx.res.add(out.res);
                if out.join {
                    joins.push(bi);
                }
                if let Some(n) = p.nested.as_deref_mut() {
                    let mut np = path.clone();
                    np.extend([bi, usize::MAX, usize::MAX]);
                    if process_table(n, &mut np, ctx) {
                        p.nested = None;
                    }
                }
            }
            Block::Table(t) => {
                let mut tp = path.clone();
                tp.push(bi);
                // The cells
                for r in 0..t.rows.len() {
                    for c in 0..t.rows[r].len() {
                        let mut cp = vec![bi, r, c];
                        if !path.is_empty() {
                            cp = path.clone();
                            cp.extend([bi, r, c]);
                        }
                        let mut paras: Vec<Block> =
                            std::mem::take(&mut t.rows[r][c].paragraphs).into_iter().map(Block::Para).collect();
                        process_blocks(&mut paras, &mut cp, ctx);
                        t.rows[r][c].paragraphs = paras
                            .into_iter()
                            .filter_map(|b| match b {
                                Block::Para(p) => Some(p),
                                _ => None,
                            })
                            .collect();
                        if t.rows[r][c].paragraphs.is_empty() {
                            t.rows[r][c].paragraphs.push(Paragraph::default());
                        }
                    }
                }
                if process_table(t, &mut tp, ctx) {
                    remove_tables.push(bi);
                }
            }
        }
    }
    // Join the paragraphs whose mark went, from the last, so the indexes hold
    for &bi in joins.iter().rev() {
        join_next(blocks, bi);
    }
    // The tables with no row left (from the last)
    let mut rm = remove_tables;
    rm.sort_unstable();
    for &bi in rm.iter().rev() {
        // `joins` may have shifted the block, so look for the table by position
        let bi = bi.min(blocks.len().saturating_sub(1));
        if matches!(blocks.get(bi), Some(Block::Table(t)) if t.rows.is_empty()) {
            blocks.remove(bi);
        }
    }
    if blocks.is_empty() {
        blocks.push(Block::Para(Paragraph::default()));
    }
}

/// Join paragraph `bi` to the one after it: the text of `bi` goes in front of
/// the text of the next, which keeps its properties and its mark. When no
/// paragraph follows (the end of the container, or a table), an empty
/// paragraph is removed and one with text stays
fn join_next(blocks: &mut Vec<Block>, bi: usize) {
    if bi >= blocks.len() {
        return;
    }
    let next_is_para = matches!(blocks.get(bi + 1), Some(Block::Para(_)));
    if next_is_para {
        let Block::Para(a) = blocks.remove(bi) else { return };
        if let Some(Block::Para(b)) = blocks.get_mut(bi) {
            concat_into(a, b);
        }
        return;
    }
    // Nothing to join to
    let empty = matches!(&blocks[bi], Block::Para(p) if p.text_len() == 0 && p.nested.is_none());
    if empty && blocks.len() > 1 {
        blocks.remove(bi);
    }
}

/// `a` followed by `b` in one paragraph with the properties of `b`
fn concat_into(a: Paragraph, b: &mut Paragraph) {
    let alen = a.text_len();
    let mut runs = a.runs;
    runs.append(&mut b.runs);
    b.runs = runs;
    normalize_runs(&mut b.runs);
    let mut deleted = a.rev.deleted;
    for mut d in std::mem::take(&mut b.rev.deleted) {
        d.off += alen;
        deleted.push(d);
    }
    b.rev.deleted = deleted;
    let mut marks = a.bookmarks;
    for mut m in std::mem::take(&mut b.bookmarks) {
        m.off += alen;
        marks.push(m);
    }
    b.bookmarks = marks;
    for m in &mut b.bookmarks {
        if m.place != crate::bookmark::MarkPlace::In {
            m.place = crate::bookmark::MarkPlace::In;
        }
    }
    b.sort_marks();
    let mut fields = a.fields;
    for mut f in std::mem::take(&mut b.fields) {
        f.off += alen;
        fields.push(f);
    }
    b.fields = fields;
    let mut anchors = a.anchors;
    anchors.append(&mut b.anchors);
    b.anchors = anchors;
    let mut images = a.images;
    images.append(&mut b.images);
    b.images = images;
    let mut images_new = a.images_new;
    images_new.append(&mut b.images_new);
    b.images_new = images_new;
    let mut comments = a.comments;
    comments.append(&mut b.comments);
    b.comments = comments;
}

/// Handle one paragraph: the changes in it that `ctx.sel` picks
fn resolve_para(p: &mut Paragraph, path: &Path, para: usize, ctx: &mut Ctx) -> ParaOutcome {
    let items = para_items(p);
    if items.is_empty() {
        return ParaOutcome::default();
    }
    let chosen: Vec<usize> = (0..items.len())
        .filter(|&i| ctx.sel.has(&Addr::Item { path: path.clone(), para, item: i }) || matches!(ctx.sel, Sel::All))
        .collect();
    let mut out = ParaOutcome::default();
    if chosen.is_empty() {
        return out;
    }
    let accept = ctx.action == RevAction::Accept;

    // 1. The properties of the paragraph
    let mut mark_removed = false;
    let mut drop_mark_records: Vec<usize> = Vec::new();
    let mut drop_num: Vec<usize> = Vec::new();
    // Edits of the runs and spans
    let mut remove_runs: HashSet<usize> = HashSet::new();
    let mut clear_rev: HashSet<usize> = HashSet::new();
    let mut clear_rpr: HashSet<usize> = HashSet::new();
    let mut drop_spans: HashSet<usize> = HashSet::new();
    let mut restore_spans: HashSet<usize> = HashSet::new();

    // The insertions first: a deletion inside a rejected insertion is moot
    let mut chosen = chosen;
    chosen.sort_by_key(|&i| match items[i].class {
        Class::Ins | Class::MoveTo => 0,
        _ => 1,
    });
    for &i in &chosen {
        let it = &items[i];
        match it.class {
            Class::ParaFmt => {
                if accept {
                    p.rev.ppr_change = None;
                    out.res.done += 1;
                } else if restore_para_props(p, ctx.props) {
                    out.res.done += 1;
                } else {
                    out.res.skipped += 1;
                }
            }
            Class::Num => {
                drop_num.push(it.a);
                if !accept && it.rev.kind == RevKind::Ins {
                    p.list = ListKind::None;
                    p.list_id = None;
                    p.list_level = None;
                    p.list_fmt = None;
                    p.list_text = None;
                }
                out.res.done += 1;
            }
            Class::TextFmt => {
                if accept {
                    for k in it.a..it.b {
                        clear_rpr.insert(k);
                    }
                    out.res.done += 1;
                } else {
                    let mut ok = true;
                    for k in it.a..it.b {
                        if !restore_run_props(&mut p.runs[k], ctx.props) {
                            ok = false;
                        }
                    }
                    if ok {
                        out.res.done += 1;
                    } else {
                        out.res.skipped += 1;
                    }
                }
            }
            Class::Ins | Class::MoveTo => {
                for k in it.a..it.b {
                    if accept {
                        clear_rev.insert(k);
                    } else {
                        remove_runs.insert(k);
                    }
                }
                // Text that another author deleted inside this insertion: the
                // deletion goes with a rejected insertion, and a deletion
                // inside an accepted one is of ordinary text
                for (k, d) in p.rev.deleted.iter_mut().enumerate() {
                    if d.outer.as_ref().is_some_and(|o| o.author == it.rev.author && o.id == it.rev.id && o.kind == it.rev.kind) {
                        if accept {
                            d.outer = None;
                        } else {
                            drop_spans.insert(k);
                        }
                    }
                }
                out.res.done += 1;
            }
            Class::Del | Class::MoveFrom => {
                if accept {
                    for k in it.a..it.b {
                        drop_spans.insert(k);
                    }
                    out.res.done += 1;
                } else if (it.a..it.b).all(|k| drop_spans.contains(&k) || span_is_plain(&p.rev.deleted[k])) {
                    for k in it.a..it.b {
                        if !drop_spans.contains(&k) {
                            restore_spans.insert(k);
                        }
                    }
                    out.res.done += 1;
                } else {
                    out.res.skipped += 1;
                }
            }
            Class::MarkIns => {
                drop_mark_records.push(it.a);
                if !accept {
                    mark_removed = true;
                }
                out.res.done += 1;
            }
            Class::MarkDel => {
                drop_mark_records.push(it.a);
                if accept {
                    mark_removed = true;
                }
                out.res.done += 1;
            }
            Class::MarkRpr => {
                p.rev.mark_rpr_change = None;
                out.res.done += 1;
            }
        }
    }

    // 2. The runs and the deleted spans
    let touches_text = !remove_runs.is_empty()
        || !clear_rev.is_empty()
        || !clear_rpr.is_empty()
        || !drop_spans.is_empty()
        || !restore_spans.is_empty()
        || chosen.iter().any(|&i| items[i].class == Class::TextFmt);
    if touches_text {
        rebuild_text(p, &remove_runs, &clear_rev, &clear_rpr, &drop_spans, &restore_spans);
    }
    // 3. The records of the mark and of the numbering
    if !drop_mark_records.is_empty() {
        drop_mark_records.sort_unstable();
        for &i in drop_mark_records.iter().rev() {
            if i < p.rev.mark.len() {
                p.rev.mark.remove(i);
            }
        }
    }
    if !drop_num.is_empty() {
        drop_num.sort_unstable();
        for &i in drop_num.iter().rev() {
            if i < p.rev.num.len() {
                p.rev.num.remove(i);
            }
        }
    }
    if mark_removed {
        // A pending mark of the other author keeps the paragraph mark
        out.join = true;
        p.rev.mark.clear();
    }
    out
}

/// A deleted span whose content is only text, tabs and line breaks, so that
/// its runs are all of it
fn span_is_plain(d: &DelSpan) -> bool {
    match &d.raw {
        None => true,
        Some(raw) => {
            const OTHER: [&str; 12] = [
                "<w:drawing", "<w:pict", "<w:object", "<w:footnoteReference", "<w:endnoteReference",
                "<w:fldChar", "<w:instrText", "<w:sym ", "<w:ptab", "<w:commentReference", "<mc:", "<w:fldSimple",
            ];
            !OTHER.iter().any(|t| raw.contains(t))
        }
    }
}

/// Put the old properties of the paragraph back (`w:pPrChange`). False when
/// they cannot be read
fn restore_para_props(p: &mut Paragraph, props: Option<&dyn OldProps>) -> bool {
    let Some(rev) = p.rev.ppr_change.clone() else { return true };
    let Some(props) = props else { return false };
    // A numbering is defined in a part the engine does not see, so the old list
    // cannot be built from the properties alone
    if rev.inner.is_empty() || rev.inner.contains("<w:numPr") {
        return false;
    }
    let Some(mut old) = props.para(&rev.inner, &rev.xmlns) else { return false };
    old.runs = std::mem::take(&mut p.runs);
    old.comments = std::mem::take(&mut p.comments);
    old.toc = p.toc;
    old.bookmarks = std::mem::take(&mut p.bookmarks);
    old.rev = std::mem::take(&mut p.rev);
    old.rev.ppr_change = None;
    old.fields = std::mem::take(&mut p.fields);
    old.anchors = std::mem::take(&mut p.anchors);
    old.sect = p.sect.take();
    old.images = std::mem::take(&mut p.images);
    old.images_new = std::mem::take(&mut p.images_new);
    old.nested = p.nested.take();
    old.raw_adoc = p.raw_adoc.take();
    *p = old;
    true
}

/// Put the old properties of a run back (`w:rPrChange`)
fn restore_run_props(r: &mut Run, props: Option<&dyn OldProps>) -> bool {
    let Some(rev) = r.fmt.rpr_change.clone() else { return true };
    let Some(props) = props else { return false };
    if rev.inner.is_empty() {
        return false;
    }
    let Some((size, font, mut fmt)) = props.run(&rev.inner, &rev.xmlns) else { return false };
    // What is not a property of the run stays
    fmt.field = r.fmt.field.take();
    fmt.merge = r.fmt.merge.take();
    fmt.ruby = r.fmt.ruby.take();
    fmt.footnote = r.fmt.footnote.take();
    fmt.sdt = r.fmt.sdt.take();
    fmt.sdt_raw = r.fmt.sdt_raw.take();
    fmt.link = r.fmt.link.take();
    fmt.link_attrs = r.fmt.link_attrs.take();
    fmt.rev = r.fmt.rev.take();
    fmt.rpr_change = None;
    r.size_pt = size;
    r.font = font;
    r.fmt = fmt;
    true
}

/// Rebuild the runs and the deleted spans of a paragraph after the changes in
/// them were resolved, and move the marks with the text. The sets name runs
/// and spans by their index before the change
fn rebuild_text(
    p: &mut Paragraph,
    remove_runs: &HashSet<usize>,
    clear_rev: &HashSet<usize>,
    clear_rpr: &HashSet<usize>,
    drop_spans: &HashSet<usize>,
    restore_spans: &HashSet<usize>,
) {
    // Edits in the old coordinates: bytes removed, bytes put in
    enum Ev {
        Remove(usize, usize),
        Insert(usize, usize),
    }
    let mut events: Vec<Ev> = Vec::new();
    let mut new_runs: Vec<Run> = Vec::new();
    // Deleted content that comes back, by the offset it comes back at
    let mut back: Vec<(usize, usize)> = restore_spans.iter().map(|&k| (p.rev.deleted[k].off, k)).collect();
    back.sort_unstable();
    let mut bi = 0usize;
    let put_back = |bi: &mut usize, upto: usize, new_runs: &mut Vec<Run>, events: &mut Vec<Ev>, p: &Paragraph| {
        while *bi < back.len() && back[*bi].0 <= upto {
            let d = &p.rev.deleted[back[*bi].1];
            let mut n = 0usize;
            for r in &d.runs {
                let mut r = r.clone();
                r.fmt.rev = d.outer.clone();
                n += r.text.len();
                new_runs.push(r);
            }
            if n > 0 {
                events.push(Ev::Insert(back[*bi].0, n));
            }
            *bi += 1;
        }
    };
    let mut at = 0usize;
    for (k, r) in p.runs.iter().enumerate() {
        let len = r.text.len();
        // Where deleted content comes back inside this run, the run is cut
        let mut cuts: Vec<usize> = back[bi..]
            .iter()
            .map(|&(o, _)| o)
            .filter(|&o| o > at && o < at + len)
            .map(|o| o - at)
            .collect();
        cuts.dedup();
        let mut bounds = vec![0usize];
        bounds.extend(cuts.iter().copied());
        bounds.push(len);
        let cut = bounds.len() > 2;
        for w in bounds.windows(2) {
            let (s, e) = (w[0], w[1]);
            put_back(&mut bi, at + s, &mut new_runs, &mut events, p);
            if remove_runs.contains(&k) {
                if e > s {
                    events.push(Ev::Remove(at + s, at + e));
                }
                continue;
            }
            let mut piece = r.clone();
            if cut {
                piece.text = r.text[s..e].to_string();
                piece.fmt.field = None;
                piece.fmt.ruby = None;
            }
            if clear_rev.contains(&k) {
                piece.fmt.rev = None;
            }
            if clear_rpr.contains(&k) {
                piece.fmt.rpr_change = None;
            }
            new_runs.push(piece);
        }
        at += len;
    }
    put_back(&mut bi, usize::MAX, &mut new_runs, &mut events, p);
    // The map of an old offset to the new one
    let map = |x: usize| -> usize {
        let mut y = x as isize;
        for e in &events {
            match *e {
                Ev::Remove(a, b) => {
                    if x > a {
                        y -= (x.min(b) - a) as isize;
                    }
                }
                Ev::Insert(a, n) => {
                    if x > a {
                        y += n as isize;
                    }
                }
            }
        }
        y.max(0) as usize
    };
    // The spans that stay move with the text
    let mut kept: Vec<DelSpan> = Vec::new();
    for (k, mut d) in std::mem::take(&mut p.rev.deleted).into_iter().enumerate() {
        if drop_spans.contains(&k) || restore_spans.contains(&k) {
            continue;
        }
        d.off = map(d.off);
        kept.push(d);
    }
    p.rev.deleted = kept;
    for m in &mut p.bookmarks {
        m.off = map(m.off);
    }
    for f in &mut p.fields {
        f.off = map(f.off);
    }
    p.runs = new_runs;
    normalize_runs(&mut p.runs);
    p.sort_marks();
}

// ---------------------------------------------------------------- tables

/// Handle the revisions of a table: rows and cells that go, merges that
/// return. The table has had its cells handled already. True when the table
/// has no row left
fn process_table(t: &mut Table, path: &mut Path, ctx: &mut Ctx) -> bool {
    if t.revs.is_empty() {
        return t.rows.is_empty();
    }
    let accept = ctx.action == RevAction::Accept;
    let mut drop: Vec<usize> = Vec::new();
    let mut rows_remove: Vec<usize> = Vec::new();
    let mut cells_remove: Vec<(usize, usize)> = Vec::new();
    // Changes of properties that are not rejected; they count only when the row
    // or the cell they are in is not removed in this turn
    let mut skipped: Vec<TableRevAt> = Vec::new();
    for (i, tr) in t.revs.iter().enumerate() {
        let a = Addr::Table { path: path.clone(), rev: i };
        if !(matches!(ctx.sel, Sel::All) || ctx.sel.has(&a)) {
            continue;
        }
        match (tr.rev.kind, tr.at) {
            (RevKind::Ins, TableRevAt::Row(r)) => {
                if !accept {
                    rows_remove.push(r);
                }
                drop.push(i);
                ctx.res.done += 1;
            }
            (RevKind::Del, TableRevAt::Row(r)) => {
                if accept {
                    rows_remove.push(r);
                }
                drop.push(i);
                ctx.res.done += 1;
            }
            (RevKind::CellIns, TableRevAt::Cell(r, c)) => {
                if !accept {
                    cells_remove.push((r, c));
                }
                drop.push(i);
                ctx.res.done += 1;
            }
            (RevKind::CellDel, TableRevAt::Cell(r, c)) => {
                if accept {
                    cells_remove.push((r, c));
                }
                drop.push(i);
                ctx.res.done += 1;
            }
            (RevKind::CellMerge, TableRevAt::Cell(r, c)) => {
                if !accept {
                    let orig = tr.rev.attrs.iter().find(|(k, _)| k == "w:vMergeOrig").map(|(_, v)| v.as_str());
                    let m = match orig {
                        Some("rest") => VMerge::Start,
                        Some("cont") => VMerge::Continue,
                        _ => VMerge::None,
                    };
                    if let Some(cell) = t.rows.get_mut(r).and_then(|row| row.get_mut(c)) {
                        cell.v_merge = m;
                    }
                }
                drop.push(i);
                ctx.res.done += 1;
            }
            // Changes of properties: accepting forgets the record. Rejecting
            // needs the old properties, which the model cannot read back
            (
                RevKind::TblPrChange | RevKind::TblPrExChange | RevKind::TblGridChange | RevKind::TrPrChange | RevKind::TcPrChange
                | RevKind::SectPrChange,
                _,
            ) => {
                if accept {
                    drop.push(i);
                    ctx.res.done += 1;
                } else {
                    skipped.push(tr.at);
                }
            }
            _ => {
                drop.push(i);
            }
        }
    }
    // Remove cells, then rows, from the last. The records of the table follow
    cells_remove.sort_unstable();
    cells_remove.dedup();
    let removed_cells = cells_remove.clone();
    for &(r, c) in cells_remove.iter().rev() {
        if let Some(row) = t.rows.get_mut(r) {
            if c < row.len() {
                row.remove(c);
            }
        }
        // The records of the cells after it in the row move left
        for tr in &mut t.revs {
            if let TableRevAt::Cell(rr, cc) = &mut tr.at {
                if *rr == r && *cc > c {
                    *cc -= 1;
                }
            }
        }
    }
    // A column that every row lost: its width goes
    if !removed_cells.is_empty() {
        let cols: HashSet<usize> = removed_cells.iter().map(|&(_, c)| c).collect();
        for c in cols {
            let rows_with: HashSet<usize> = removed_cells.iter().filter(|&&(_, cc)| cc == c).map(|&(r, _)| r).collect();
            if rows_with.len() == t.rows.len() && c < t.col_mm.len() {
                t.col_mm.remove(c);
            }
        }
    }
    drop.sort_unstable();
    for &i in drop.iter().rev() {
        t.revs.remove(i);
    }
    rows_remove.sort_unstable();
    rows_remove.dedup();
    for at in skipped {
        let gone = match at {
            TableRevAt::Row(r) | TableRevAt::RowEx(r) => rows_remove.contains(&r),
            TableRevAt::Cell(r, c) => rows_remove.contains(&r) || removed_cells.contains(&(r, c)),
            _ => false,
        };
        if !gone {
            ctx.res.skipped += 1;
        }
    }
    for &r in rows_remove.iter().rev() {
        if r < t.rows.len() {
            t.rows.remove(r);
            if r < t.row_mm.len() {
                t.row_mm.remove(r);
            }
            if r < t.row_exact.len() {
                t.row_exact.remove(r);
            }
            if r < t.row_keep.len() {
                t.row_keep.remove(r);
            }
            if r < t.row_jc.len() {
                t.row_jc.remove(r);
            }
            if r < t.row_hrule.len() {
                t.row_hrule.remove(r);
            }
            if r < t.row_pr_ex.len() {
                t.row_pr_ex.remove(r);
            }
            if r < t.row_pr_raw.len() {
                t.row_pr_raw.remove(r);
            }
            t.marks_row_removed(r);
        }
    }
    t.rows.is_empty()
}

// ---------------------------------------------------------------- sections

/// The `w:sectPrChange` of a section: accepting forgets it. Rejecting needs
/// the old properties in the model, which the section does not keep apart
fn for_sect(doc: &mut Document, ctx: &mut Ctx) {
    let accept = ctx.action == RevAction::Accept;
    let all = matches!(ctx.sel, Sel::All);
    let strip = |raw: &str| -> Option<String> {
        let a = raw.find("<w:sectPrChange")?;
        let close = "</w:sectPrChange>";
        let b = raw[a..].find(close)? + a + close.len();
        Some(format!("{}{}", &raw[..a], &raw[b..]))
    };
    for bi in 0..doc.blocks.len() {
        if let Block::Para(p) = &mut doc.blocks[bi] {
            if let Some(s) = &mut p.sect {
                if s.raw.contains("<w:sectPrChange") && (all || ctx.sel.has(&Addr::Sect { para: Some(bi) })) {
                    if accept {
                        if let Some(n) = strip(&s.raw) {
                            s.raw = n;
                            ctx.res.done += 1;
                        }
                    } else {
                        ctx.res.skipped += 1;
                    }
                }
            }
        }
    }
    if let Some(raw) = &mut doc.sect_raw {
        if raw.contains("<w:sectPrChange") && (all || ctx.sel.has(&Addr::Sect { para: None })) {
            if accept {
                if let Some(n) = strip(raw) {
                    *raw = n;
                    ctx.res.done += 1;
                }
            } else {
                ctx.res.skipped += 1;
            }
        }
    }
}

impl Document {
    /// The change at which the next/previous command goes, from the index of
    /// the current one (`None`: from the place `from`). Euro-Office does not
    /// wrap around: at the last change it stays
    pub fn neighbour_change(&self, current: Option<usize>, from: &Place, forward: bool) -> Option<usize> {
        let list = self.tracked_changes();
        if list.is_empty() {
            return None;
        }
        if let Some(c) = current.filter(|&c| c < list.len()) {
            let n = if forward { (c + 1).min(list.len() - 1) } else { c.saturating_sub(1) };
            return Some(n);
        }
        // From the caret: the first change that starts after it, or the last that ends before it
        let key = |c: &ChangeInfo| (c.place.cell.map_or((0, 0, 0, 0), |(t, r, k)| (1, t, r, k)), c.place.start);
        let here = (from.cell.map_or((0, 0, 0, 0), |(t, r, k)| (1, t, r, k)), from.start);
        if forward {
            list.iter().find(|c| key(c) > here).map(|c| c.index).or(Some(list.len() - 1))
        } else {
            list.iter().rev().find(|c| key(c) < here).map(|c| c.index).or(Some(0))
        }
    }
}

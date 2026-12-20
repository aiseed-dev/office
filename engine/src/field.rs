//! **Fields (フィールド) in the document model.**
//!
//! A field is an instruction and the result the instruction gave when it was
//! last worked out (ECMA-376 17.16). The file writes it in one of two forms:
//!
//! * a complex field: `w:fldChar` `begin`, the instruction in `w:instrText`
//!   runs, `separate`, the result runs, `end` (17.16.18, 17.16.4.1, 17.16.23).
//!   The result may hold paragraphs and other fields, and the whole field may
//!   begin in one paragraph and end in another (a table of contents);
//! * a simple field: `w:fldSimple` with `w:instr` and the result runs inside
//!   it (17.16.19).
//!
//! **The result stays what it was in the file: ordinary runs.** They are
//! shown, edited and laid out as any text. The field itself is held as
//! marks, [`FieldMark`], that stand at byte offsets of the paragraph text just
//! as bookmark marks do ([`crate::bookmark`]), so a field may begin and end
//! anywhere. A field of this model has a [`FieldPart::Begin`] (it holds the
//! instruction and the flags) and a [`FieldPart::End`], and a
//! [`FieldPart::Separate`] when the file had a result. Marks of one field share
//! an `id`. Fields inside the result of another field are nested by their
//! positions.
//!
//! The marks follow the text through editing (`remap_field_marks`). A field
//! whose marks both lie in a deleted part goes with it.
//!
//! The kinds the layout works out itself keep the run they have had for a
//! long time (the page number mark of a header, the run of a cross reference
//! or a mail merge field, which sits in [`crate::CharFormat`]). The marks
//! stand around that run, so that saving writes the instruction as the file
//! had it, with its switches and its form.

use crate::doc::{Block, Document, Paragraph, Run, Table};

/// Which end of a field a mark is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldPart {
    /// `w:fldChar w:fldCharType="begin"`, or the start of `w:fldSimple`
    Begin,
    /// `separate`: the instruction ends here and the result starts. A field
    /// whose file had no result has none (17.16.18 allows that)
    Separate,
    /// `end`, or the end of `w:fldSimple`
    End,
}

/// One mark of a field
#[derive(Debug, Clone, PartialEq)]
pub struct FieldMark {
    pub part: FieldPart,
    /// Joins the marks of one field. A field made by the app gets an id of
    /// its own; saving does not write it
    pub id: String,
    /// Byte offset in the text of the paragraph that holds the mark
    pub off: usize,
    /// The instruction as the file had it, the pieces of its `w:instrText`
    /// runs joined, leading and trailing spaces kept (begin only)
    pub instr: String,
    /// The field was a `w:fldSimple` (begin only). It is written the same way
    /// when its marks are in one paragraph
    pub simple: bool,
    /// `w:dirty` (17.16.18): the result is out of date and the consumer is to
    /// work it out again on opening
    pub dirty: bool,
    /// `w:fldLock`: the result is not to be updated
    pub locked: bool,
    /// The children of the `w:fldChar` as the file wrote them (`w:ffData` of
    /// a form field, `w:numberingChange`; begin only)
    pub inner: String,
    /// The run properties of the run the mark was in. The instruction run
    /// takes those of the begin
    pub look: Option<Box<Run>>,
}

impl FieldMark {
    /// A mark of the given part with nothing else stated
    pub fn new(part: FieldPart, id: &str, off: usize) -> FieldMark {
        FieldMark {
            part,
            id: id.to_string(),
            off,
            instr: String::new(),
            simple: false,
            dirty: false,
            locked: false,
            inner: String::new(),
            look: None,
        }
    }

    /// The three marks of a field made by the app, around `len` bytes of text
    /// that start at `off`
    pub fn field(id: &str, instr: &str, off: usize, len: usize) -> [FieldMark; 3] {
        let mut b = FieldMark::new(FieldPart::Begin, id, off);
        b.instr = instr.to_string();
        [
            b,
            FieldMark::new(FieldPart::Separate, id, off),
            FieldMark::new(FieldPart::End, id, off + len),
        ]
    }
}

/// A field whose marks lie in one paragraph
#[derive(Debug, Clone)]
pub struct FieldSpan {
    pub id: String,
    pub instr: String,
    pub simple: bool,
    pub dirty: bool,
    pub locked: bool,
    /// Where the result starts and ends (byte offsets). With no result they
    /// are equal, at the begin
    pub from: usize,
    pub to: usize,
    pub has_result: bool,
    /// How many fields this one lies in (0 for the outermost)
    pub depth: usize,
}

impl Paragraph {
    /// The fields that begin and end in this paragraph, in the order they
    /// begin
    pub fn field_spans(&self) -> Vec<FieldSpan> {
        let mut open: Vec<(usize, Option<usize>)> = Vec::new(); // (index of begin in marks, separate)
        let mut out: Vec<FieldSpan> = Vec::new();
        let mut slots: Vec<Option<usize>> = Vec::new(); // begin index → out index
        for (i, m) in self.fields.iter().enumerate() {
            match m.part {
                FieldPart::Begin => {
                    open.push((i, None));
                    slots.push(None);
                }
                FieldPart::Separate => {
                    if let Some(o) = open.iter_mut().rev().find(|(b, _)| self.fields[*b].id == m.id) {
                        o.1 = Some(i);
                    }
                }
                FieldPart::End => {
                    let Some(k) = open.iter().rposition(|(b, _)| self.fields[*b].id == m.id) else {
                        continue;
                    };
                    let (b, s) = open.remove(k);
                    let bm = &self.fields[b];
                    let from = s.map(|s| self.fields[s].off).unwrap_or(bm.off);
                    out.push(FieldSpan {
                        id: bm.id.clone(),
                        instr: bm.instr.clone(),
                        simple: bm.simple,
                        dirty: bm.dirty,
                        locked: bm.locked,
                        from,
                        to: m.off.max(from),
                        has_result: s.is_some(),
                        depth: open.len(),
                    });
                }
            }
        }
        let _ = slots;
        // The order they begin: by the begin mark's place in the marks
        let pos = |id: &str| self.fields.iter().position(|m| m.id == id).unwrap_or(0);
        out.sort_by_key(|f| pos(&f.id));
        out
    }

    /// Whether a field mark is in this paragraph
    pub fn has_fields(&self) -> bool {
        !self.fields.is_empty()
    }

    /// Put the marks in the order they are written. Marks at one offset
    /// keep their order
    pub fn sort_field_marks(&mut self) {
        self.fields.sort_by_key(|m| m.off);
    }

    /// Make the offsets agree with the text (it may have got shorter)
    pub(crate) fn settle_field_marks(&mut self) {
        let len = self.text_len();
        for m in &mut self.fields {
            m.off = m.off.min(len);
        }
        self.sort_field_marks();
    }

    /// Wrap `from..to` (bytes) of the text in a field made by the app
    pub fn add_field(&mut self, instr: &str, from: usize, to: usize) {
        let id = format!("n:{}:{}", instr.trim(), self.fields.len());
        let [b, s, e] = FieldMark::field(&id, instr, from, to.saturating_sub(from));
        self.fields.extend([b, s, e]);
        self.sort_field_marks();
    }

    /// Replace the text of the result of the field `id` (both its ends in
    /// this paragraph) with `text`, which takes the look of the first run of
    /// the result. The marks and the text after it are carried over. Returns
    /// whether the field was found
    pub fn set_field_result(&mut self, id: &str, text: &str) -> bool {
        let Some(sp) = self.field_spans().into_iter().find(|f| f.id == id && f.has_result) else {
            return false;
        };
        self.replace_result(&sp, text);
        true
    }

    /// The language of the run that holds the result of a field
    /// ([`CharFormat::lang`]): that of its first run, or of the run before it
    /// when the result is empty. `None` is American English
    pub fn field_result_lang(&self, sp: &FieldSpan) -> Option<String> {
        let (head, rest) = crate::doc::split_runs(&self.runs, sp.from);
        let (mid, tail) = crate::doc::split_runs(&rest, sp.to - sp.from);
        mid.first().or(head.last()).or(tail.first()).and_then(|r| r.fmt.lang.clone())
    }

    /// The language and the character style of the run that holds the result of a field, as
    /// [`Paragraph::field_result_lang`] picks the run; the document works the language out
    /// with them ([`Document::run_lang`](crate::doc::Document::run_lang))
    pub fn field_result_lang_style(&self, sp: &FieldSpan) -> (Option<String>, Option<String>) {
        let (head, rest) = crate::doc::split_runs(&self.runs, sp.from);
        let (mid, tail) = crate::doc::split_runs(&rest, sp.to - sp.from);
        mid.first()
            .or(head.last())
            .or(tail.first())
            .map(|r| (r.fmt.lang.clone(), r.fmt.style_id.clone()))
            .unwrap_or_default()
    }

    /// The text of the runs from `from` to `to` (bytes)
    pub fn text_between(&self, from: usize, to: usize) -> String {
        let all: String = self.runs.iter().map(|r| r.text.as_str()).collect();
        all.get(from..to.min(all.len())).unwrap_or("").to_string()
    }

    fn replace_result(&mut self, sp: &FieldSpan, text: &str) {
        let (head, rest) = crate::doc::split_runs(&self.runs, sp.from);
        let (mid, tail) = crate::doc::split_runs(&rest, sp.to - sp.from);
        // The result takes the look of the first run it had
        let look = mid.first().or(head.last()).or(tail.first()).cloned();
        let mut runs = head;
        if !text.is_empty() {
            runs.push(result_run(&look, text));
        }
        runs.extend(tail);
        if runs.is_empty() {
            runs.push(result_run(&look, ""));
        }
        self.runs = runs;
        let delta = text.len() as isize - (sp.to - sp.from) as isize;
        let adjust = |o: usize| -> usize {
            if o >= sp.to {
                (o as isize + delta).max(0) as usize
            } else if o > sp.from {
                sp.from + text.len()
            } else {
                o
            }
        };
        for m in &mut self.fields {
            if m.id == sp.id {
                if m.part == FieldPart::End {
                    m.off = sp.from + text.len();
                }
            } else {
                m.off = adjust(m.off);
            }
        }
        for m in &mut self.bookmarks {
            m.off = adjust(m.off);
        }
        self.settle_field_marks();
    }
}

fn result_run(look: &Option<Run>, text: &str) -> Run {
    let mut r = look.clone().unwrap_or(Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() });
    r.text = text.to_string();
    r
}

// ----------------------------------------------------------------------
// Editing: the marks follow the text
// ----------------------------------------------------------------------

/// Where a mark goes when `a..b` of the text is replaced by `n` bytes. The
/// rule is the one of bookmarks ([`crate::bookmark`]): the begin and the
/// separate are starts, the end is an end
pub(crate) fn map_field_pos(p: usize, part: FieldPart, collapsed: bool, a: usize, b: usize, n: usize) -> usize {
    let start = part != FieldPart::End;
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

/// Carry the field marks of `old` over to `new` after the text from `a` to
/// `b` was replaced by `n` bytes (the same call as for bookmarks,
/// `crate::bookmark::remap_marks`, which calls this). A field whose marks
/// both lie inside a replaced part with something between them goes with
/// it. The ones that only touch the edge stay
pub(crate) fn remap_field_marks(
    old: &[&Paragraph],
    new: &mut [Paragraph],
    first: usize,
    a: usize,
    b: usize,
    n: usize,
    keep: bool,
) {
    // The marks of the old paragraphs as positions in one text
    let mut at = first;
    let mut marks: Vec<(usize, FieldMark)> = Vec::new();
    for p in old {
        let len = p.text_len();
        for m in &p.fields {
            marks.push((at + m.off.min(len), m.clone()));
        }
        at += len + 1;
    }
    let mut ends: std::collections::HashMap<&str, (Option<usize>, Option<usize>)> = Default::default();
    for (pos, m) in &marks {
        let e = ends.entry(m.id.as_str()).or_default();
        match m.part {
            FieldPart::Begin => {
                e.0.get_or_insert(*pos);
            }
            FieldPart::End => {
                e.1.get_or_insert(*pos);
            }
            FieldPart::Separate => {}
        }
    }
    let gone: std::collections::HashSet<String> = ends
        .iter()
        .filter_map(|(id, (s, e))| {
            let (s, e) = ((*s)?, (*e)?);
            let inside = !keep && a < b && a <= s && e <= b && s <= e;
            (inside && (s < e || (a < s && s < b))).then(|| id.to_string())
        })
        .collect();
    let collapsed: std::collections::HashSet<String> = ends
        .iter()
        .filter(|(_, (s, e))| s.is_some() && s == e)
        .map(|(id, _)| id.to_string())
        .collect();
    let mut starts = Vec::with_capacity(new.len());
    let mut at = first;
    for p in new.iter() {
        starts.push(at);
        at += p.text_len() + 1;
    }
    for p in new.iter_mut() {
        p.fields.clear();
    }
    for (pos, mut m) in marks {
        if gone.contains(&m.id) {
            continue;
        }
        let q = map_field_pos(pos, m.part, collapsed.contains(&m.id), a, b, n);
        let j = starts.iter().rposition(|s| *s <= q).unwrap_or(0);
        if let Some(p) = new.get_mut(j) {
            m.off = q.saturating_sub(starts[j]).min(p.text_len());
            p.fields.push(m);
        }
    }
    for p in new.iter_mut() {
        p.settle_field_marks();
    }
}

// ----------------------------------------------------------------------
// The instruction
// ----------------------------------------------------------------------

/// A field instruction taken apart (ECMA-376 17.16.1): the field type, the
/// arguments that come before the first switch, and the switches
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldInstr {
    /// The field type in capitals (field type names are case-insensitive,
    /// 17.16.1)
    pub name: String,
    /// The arguments before the first switch, quotes taken off
    pub args: Vec<String>,
    /// The switches with the argument each takes, in the order written. The
    /// name has no backslash and is lower-case for a letter (the characters
    /// after the backslash are case-insensitive, 17.16.1)
    pub switches: Vec<(String, Option<String>)>,
}

impl FieldInstr {
    /// Take an instruction apart. `\"` and `\\` inside quotes are the
    /// character after the backslash
    pub fn parse(instr: &str) -> FieldInstr {
        let toks = tokens(instr);
        let mut it = toks.into_iter().peekable();
        let mut f = FieldInstr::default();
        if let Some(Tok::Word(w)) | Some(Tok::Quoted(w)) = it.next() {
            f.name = w.to_uppercase();
        }
        while let Some(t) = it.peek() {
            if matches!(t, Tok::Switch(_)) {
                break;
            }
            if let Some(Tok::Word(w)) | Some(Tok::Quoted(w)) = it.next() {
                f.args.push(w);
            }
        }
        while let Some(t) = it.next() {
            match t {
                Tok::Switch(name) => {
                    let arg = match it.peek() {
                        Some(Tok::Word(_)) | Some(Tok::Quoted(_)) => match it.next() {
                            Some(Tok::Word(w)) | Some(Tok::Quoted(w)) => Some(w),
                            _ => None,
                        },
                        _ => None,
                    };
                    f.switches.push((name, arg));
                }
                Tok::Word(w) | Tok::Quoted(w) => f.args.push(w),
            }
        }
        f
    }

    /// Whether the switch is given (`h` for `\h`)
    pub fn has(&self, name: &str) -> bool {
        self.switches.iter().any(|(n, _)| n == name)
    }

    /// The argument of a switch, if it is given and takes one
    pub fn arg_of(&self, name: &str) -> Option<&str> {
        self.switches.iter().find(|(n, _)| n == name).and_then(|(_, a)| a.as_deref())
    }
}

enum Tok {
    Word(String),
    Quoted(String),
    Switch(String),
}

fn tokens(s: &str) -> Vec<Tok> {
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' || c == '\u{201C}' {
            // A quoted argument; `\"` is a quote and `\\` a backslash
            i += 1;
            let mut t = String::new();
            while i < cs.len() && cs[i] != '"' && cs[i] != '\u{201D}' {
                if cs[i] == '\\' && i + 1 < cs.len() && matches!(cs[i + 1], '"' | '\\') {
                    t.push(cs[i + 1]);
                    i += 2;
                } else {
                    t.push(cs[i]);
                    i += 1;
                }
            }
            i += 1;
            out.push(Tok::Quoted(t));
        } else if c == '\\' && i + 1 < cs.len() && !cs[i + 1].is_whitespace() {
            // `\` and one or two characters (17.16.1): two when both are
            // letters (`\ad`, `\al`), one for a symbol (`\@`, `\*`, `\#`)
            let a = cs[i + 1];
            i += 2;
            let mut name: String = a.to_lowercase().collect();
            if a.is_alphabetic() && i < cs.len() && cs[i].is_alphabetic() && cs[i].is_ascii() && a.is_ascii() {
                // `\ad` is two letters; `\hz` may be too. A letter that is
                // followed by a space is a one-letter switch
                let two = format!("{}{}", a.to_ascii_lowercase(), cs[i].to_ascii_lowercase());
                if matches!(two.as_str(), "ad" | "al" | "ac" | "ar" | "up" | "dn") {
                    name = two;
                    i += 1;
                }
            }
            out.push(Tok::Switch(name));
        } else {
            let mut t = String::new();
            while i < cs.len() && !cs[i].is_whitespace() {
                if cs[i] == '\\' && i + 1 < cs.len() && !t.is_empty() && !cs[i + 1].is_whitespace() {
                    break;
                }
                t.push(cs[i]);
                i += 1;
            }
            out.push(Tok::Word(t));
        }
    }
    out
}

// ----------------------------------------------------------------------
// EQ
// ----------------------------------------------------------------------

/// The `EQ \o\ad(text, pad)` field of Japanese forms: the text spread over
/// the width of the pad (Word's old way to distribute a heading evenly, as
/// "商号又は名称" over six full-width characters). ECMA-376 does not define EQ
/// (it is not among the fields of 17.16.5); the reading here is the one of
/// the forms
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EqDistribute {
    /// The first argument: the text that is drawn
    pub text: String,
    /// What comes after the text: the comma, the pad and the closing
    /// parenthesis, as written. The pad is what lies between the first
    /// top-level comma and the last parenthesis
    pub tail: String,
    /// The pad: the characters whose width the text takes
    pub pad: String,
    /// What comes before the text: `eq \o\ad(`
    pub head: String,
    /// How many bytes the text takes in the instruction as written (escapes
    /// counted); it starts where `head` ends
    pub raw_len: usize,
}

impl EqDistribute {
    /// Take an `EQ \o\ad(...)` instruction apart. `None` for any other
    /// instruction (and for the other `EQ` switches)
    pub fn parse(instr: &str) -> Option<EqDistribute> {
        let t = instr.trim_start();
        let name_end = t.find(|c: char| c.is_whitespace() || c == '\\')?;
        if !t[..name_end].eq_ignore_ascii_case("eq") {
            return None;
        }
        // The switches before the parenthesis: `\o\ad`
        let open = t.find('(')?;
        let sw: String = t[name_end..open].chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        if sw != "\\o\\ad" {
            return None;
        }
        // The first argument ends at the first comma that is not escaped and
        // not inside a nested parenthesis
        let rest = &t[open + 1..];
        let mut depth = 0usize;
        let mut comma = None;
        let mut prev_bs = false;
        for (i, c) in rest.char_indices() {
            if prev_bs {
                prev_bs = false;
                continue;
            }
            match c {
                '\\' => prev_bs = true,
                '(' => depth += 1,
                ')' if depth > 0 => depth -= 1,
                ')' => break,
                ',' if depth == 0 => {
                    comma = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let comma = comma?;
        let close = rest.rfind(')')?;
        if close < comma {
            return None;
        }
        // A backslash that escapes something other than the four characters of `escape_eq` is a
        // switch of EQ inside the argument (`\s\up11(ruby)`): the argument is not plain text, so
        // the field is kept as the instruction it is
        let arg = &rest[..comma];
        let mut chars = arg.chars();
        while let Some(c) = chars.next() {
            if c == '\\' && !matches!(chars.next(), Some(',' | '(' | ')' | '\\')) {
                return None;
            }
        }
        let lead = instr.len() - t.len();
        Some(EqDistribute {
            head: format!("{}{}", &instr[..lead], &t[..open + 1]),
            text: unescape_eq(&rest[..comma]),
            pad: unescape_eq(&rest[comma + 1..close]),
            tail: rest[comma..].to_string(),
            raw_len: comma,
        })
    }

    /// The instruction for the same field with another text
    pub fn with_text(&self, text: &str) -> String {
        format!("{}{}{}", self.head, escape_eq(text), self.tail)
    }
}

fn unescape_eq(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// An argument of `EQ` as it is written: the characters that end it are
/// escaped with a backslash
pub fn escape_eq(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if matches!(c, ',' | '(' | ')' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Every paragraph of the blocks in the order they are written, the ones in
/// tables and in tables inside paragraphs too
pub fn paragraphs_in_order(blocks: &[Block]) -> Vec<&Paragraph> {
    fn para<'a>(p: &'a Paragraph, out: &mut Vec<&'a Paragraph>) {
        match p.nested.as_deref() {
            Some(t) => table(t, out),
            None => out.push(p),
        }
    }
    fn table<'a>(t: &'a Table, out: &mut Vec<&'a Paragraph>) {
        for row in &t.rows {
            for cell in row {
                for p in &cell.paragraphs {
                    para(p, out);
                }
            }
        }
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

/// The ids of the fields that have both a begin and an end, the begin first.
/// Saving writes these only: a `w:fldChar` that is not paired would make
/// Word read the rest of the text as a field
pub fn complete_field_ids(blocks: &[Block]) -> std::collections::HashSet<String> {
    complete_from_paras(paragraphs_in_order(blocks))
}

/// [`complete_field_ids`] for some paragraphs
pub fn complete_field_ids_of_paras(paras: &[Paragraph]) -> std::collections::HashSet<String> {
    complete_from_paras(paras.iter().collect())
}

fn complete_from_paras(paras: Vec<&Paragraph>) -> std::collections::HashSet<String> {
    let mut open: std::collections::HashSet<&str> = Default::default();
    let mut done = std::collections::HashSet::new();
    for p in paras {
        for m in &p.fields {
            match m.part {
                FieldPart::Begin => {
                    open.insert(m.id.as_str());
                }
                FieldPart::End if open.contains(m.id.as_str()) => {
                    done.insert(m.id.clone());
                }
                _ => {}
            }
        }
    }
    done
}

impl Document {
    /// Every field of the body that begins and ends in one paragraph, with
    /// the text of its result, in the order they begin
    pub fn fields(&self) -> Vec<(FieldSpan, String)> {
        let mut out = Vec::new();
        for p in paragraphs_in_order(&self.blocks) {
            for sp in p.field_spans() {
                let t = p.text_between(sp.from, sp.to);
                out.push((sp, t));
            }
        }
        out
    }
}

// ----------------------------------------------------------------------
// The fill-in fields of an ODF document
// ----------------------------------------------------------------------

/// What kind of fill-in field an instruction is, and its name. The name of an
/// input field (`text:text-input`) is its description, as LibreOffice shows
/// it; a user field (`text:user-field-get`) and a variable (`text:variable-set`)
/// have the name the file gives them.
fn odf_fill_name(instr: &str) -> Option<(String, FieldInstr)> {
    let f = FieldInstr::parse(instr);
    match f.name.as_str() {
        "FILLIN" | "DOCPROPERTY" | "SET" => {
            let n = f.args.first()?.clone();
            if n.is_empty() {
                None
            } else {
                Some((n, f))
            }
        }
        _ => None,
    }
}

/// The instruction with the quoted argument number `k` (counted from 0, the
/// command word excluded) replaced by `value`
fn replace_quoted_arg(instr: &str, k: usize, value: &str) -> String {
    let cs: Vec<char> = instr.chars().collect();
    let (mut i, mut seen) = (0, 0);
    let mut out = String::new();
    while i < cs.len() {
        if cs[i] == '"' {
            let start = i;
            i += 1;
            while i < cs.len() && cs[i] != '"' {
                if cs[i] == '\\' && i + 1 < cs.len() {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            if seen == k {
                out.push('"');
                out.push_str(&value.replace('\\', "\\\\").replace('"', "\\\""));
                out.push('"');
            } else {
                out.extend(&cs[start..i.min(cs.len())]);
            }
            seen += 1;
        } else {
            out.push(cs[i]);
            i += 1;
        }
    }
    out
}

impl Document {
    /// The fill-in fields of an ODF document as `(name, value now)`, in reading
    /// order: an input field (`text:text-input`) for each place it stands, a
    /// user field (`text:user-field-get`) and a variable (`text:variable-set`)
    /// once for each name. A document that did not come from ODF has none (a
    /// docx has its content controls, [`Document::sdt_values`])
    pub fn odf_fields(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        if !self.odf_source {
            return out;
        }
        let mut seen: std::collections::HashSet<(String, String)> = Default::default();
        for p in paragraphs_in_order(&self.blocks) {
            for sp in p.field_spans() {
                let Some((name, f)) = odf_fill_name(&sp.instr) else { continue };
                let value = match f.name.as_str() {
                    "FILLIN" => p.text_between(sp.from, sp.to),
                    "DOCPROPERTY" => f.arg_of("v").map(str::to_string).unwrap_or_else(|| p.text_between(sp.from, sp.to)),
                    _ => f.args.get(1).cloned().unwrap_or_default(),
                };
                if f.name != "FILLIN" && !seen.insert((f.name.clone(), name.clone())) {
                    continue;
                }
                out.push((name, value));
            }
        }
        out
    }

    /// Write `value` into the fill-in fields of an ODF document named `name`:
    /// every input field of that description, and a user field or variable of
    /// that name in its declaration, so that each place that shows it shows the
    /// new value. Returns the number written (a user field counts once)
    pub fn odf_fill(&mut self, name: &str, value: &str) -> usize {
        if !self.odf_source {
            return 0;
        }
        fn go(p: &mut Paragraph, name: &str, value: &str, users: &mut std::collections::HashSet<String>, set_exists: bool) -> usize {
            let mut n = 0;
            for sp in p.field_spans() {
                let Some((fname, f)) = odf_fill_name(&sp.instr) else {
                    // A shown variable follows the setting by its name
                    if set_exists
                        && FieldInstr::parse(&sp.instr).name == "DOCVARIABLE"
                        && FieldInstr::parse(&sp.instr).args.first().map(String::as_str) == Some(name)
                    {
                        p.set_field_result(&sp.id, value);
                    }
                    continue;
                };
                if fname != name {
                    continue;
                }
                match f.name.as_str() {
                    "FILLIN" => {
                        p.set_field_result(&sp.id, value);
                        n += 1;
                    }
                    kind => {
                        // The value is in the instruction (`\v` of a user field, the
                        // second argument of a setting)
                        for m in &mut p.fields {
                            if m.id == sp.id && m.part == FieldPart::Begin {
                                m.instr = replace_quoted_arg(&m.instr, 1, value);
                            }
                        }
                        let shows = kind == "DOCPROPERTY" || f.arg_of("d").unwrap_or("value") == "value";
                        if shows {
                            p.set_field_result(&sp.id, value);
                        }
                        if users.insert(format!("{kind}:{fname}")) {
                            n += 1;
                        }
                    }
                }
            }
            n
        }
        let mut users = Default::default();
        let mut n = 0;
        // Shown variables follow only a variable that is set in the document
        let set_exists = paragraphs_in_order(&self.blocks)
            .iter()
            .any(|p| p.field_spans().iter().any(|sp| matches!(odf_fill_name(&sp.instr), Some((x, f)) if f.name == "SET" && x == name)));
        // A user field is found before the variables that show it (a get can come before the
        // paragraph that declares it), so the pass runs over every paragraph once
        for b in &mut self.blocks {
            match b {
                Block::Para(p) => n += go(p, name, value, &mut users, set_exists),
                Block::Table(t) => t.for_each_paragraph_mut(&mut |p| n += go(p, name, value, &mut users, set_exists)),
            }
        }
        n
    }
}

//! **Reading fields (ECMA-376 17.16.18, 17.16.19).**
//!
//! A complex field is a run of `w:fldChar` and `w:instrText` runs (`begin`,
//! the instruction, `separate`, the result, `end`); a simple field is a
//! `w:fldSimple`. Both give the same thing here: a [`typeset::FieldMark`]
//! for each of the three places, the result as the ordinary runs it is, and,
//! for the kinds the layout works out itself (the page number, a cross
//! reference, a mail merge field), the run the model has long had for them.
//!
//! The reader of the body ([`super::read`]) calls the methods below at each
//! `w:fldChar`, `w:instrText`, `w:fldSimple` and text, and asks
//! [`FieldReader::hiding`] whether the text it has is the result of a field
//! that the model replaces.

use typeset::{CharFormat, EqDistribute, FieldMark, FieldPart, Run};

use super::read::{field_mark, merge_instr, ref_instr};

/// What the layout does with a field's result
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The result is kept as the ordinary runs it is
    Plain,
    /// The result is replaced by the run of the model (a page number mark,
    /// a cross reference, a mail merge field)
    Own,
}

struct Frame {
    id: String,
    instr: String,
    /// The instruction pieces with the runs they had, for `EQ`
    pieces: Vec<Vec<Run>>,
    sep: bool,
    kind: Kind,
    /// Inside a field the model replaces: the marks are not kept
    silent: bool,
    toc: bool,
    /// The text of the result, held while the model replaces it
    buf: String,
    buf_look: Option<Run>,
    /// The index of the begin mark in the marks of the paragraph that is
    /// being read; `None` once that paragraph is closed
    begin_at: Option<usize>,
    /// The field began inside the instruction of the field below it
    /// (`IF { MERGEFIELD a } = 1 ...`). Its result text is joined to the
    /// instruction of that field
    in_instr: bool,
}

/// The fields that are open
#[derive(Default)]
pub(super) struct FieldReader {
    stack: Vec<Frame>,
    /// A TOC field ended in the paragraph being read
    toc_ended: bool,
    next: usize,
    /// The `w:instrText` text that has come in the run being read
    piece: String,
    /// How many fields began inside the instruction of another one. The
    /// model keeps the text such a field showed in the instruction and not
    /// the field
    pub flattened: usize,
}

fn on(v: Option<String>) -> bool {
    matches!(v.as_deref(), Some("1") | Some("true") | Some("on"))
}

/// The properties a mark keeps of its run: not a link, not a control
fn look_of(run: &Run) -> Box<Run> {
    let mut r = run.clone();
    r.text.clear();
    let f: &mut CharFormat = &mut r.fmt;
    f.link = None;
    f.link_attrs = None;
    f.sdt = None;
    f.sdt_raw = None;
    f.field = None;
    f.merge = None;
    f.ruby = None;
    f.footnote = None;
    f.fit_text = None;
    Box::new(r)
}

impl FieldReader {
    fn text_len(para: &Option<Vec<Run>>) -> Option<usize> {
        para.as_ref().map(|p| p.iter().map(|r| r.text.len()).sum())
    }

    /// `w:fldChar w:fldCharType="begin"`; `dirty` and `locked` are the
    /// attributes of the element, `inner` its children as written
    pub fn begin(
        &mut self,
        para: &Option<Vec<Run>>,
        marks: &mut Vec<FieldMark>,
        look: &Run,
        dirty: Option<String>,
        locked: Option<String>,
        inner: String,
    ) {
        let in_instr = self.stack.last().is_some_and(|f| !f.sep);
        let silent = in_instr || self.stack.iter().any(|f| f.kind == Kind::Own && f.sep) || self.in_silent();
        self.next += 1;
        let id = format!("f{}", self.next);
        let mut frame = Frame {
            id: id.clone(),
            instr: String::new(),
            pieces: Vec::new(),
            sep: false,
            kind: Kind::Plain,
            silent,
            toc: false,
            buf: String::new(),
            buf_look: None,
            begin_at: None,
            in_instr,
        };
        if let (false, Some(off)) = (silent, Self::text_len(para)) {
            let mut m = FieldMark::new(FieldPart::Begin, &id, off);
            m.dirty = on(dirty);
            m.locked = on(locked);
            m.inner = inner;
            m.look = Some(look_of(look));
            frame.begin_at = Some(marks.len());
            marks.push(m);
        }
        self.stack.push(frame);
        self.piece.clear();
    }

    fn in_silent(&self) -> bool {
        self.stack.last().is_some_and(|f| f.silent)
    }

    /// The text of the `w:instrText` element that is being read
    pub fn piece_text(&self) -> &str {
        &self.piece
    }

    /// Text of a `w:instrText` element
    pub fn instr_text(&mut self, text: &str) {
        self.piece.push_str(text);
    }

    /// The end of a `w:instrText` element: its text has come. `runs` are the
    /// runs the text makes (cut by script, with their properties)
    pub fn instr_end(&mut self, marks: &mut [FieldMark], runs: Vec<Run>) {
        let text = std::mem::take(&mut self.piece);
        let Some(f) = self.stack.last_mut() else { return };
        if f.sep {
            return;
        }
        f.instr.push_str(&text);
        f.pieces.push(runs);
        if let Some(i) = f.begin_at {
            if let Some(m) = marks.get_mut(i) {
                m.instr = f.instr.clone();
            }
        }
    }

    /// `w:fldChar w:fldCharType="separate"`
    pub fn separate(&mut self, para: &Option<Vec<Run>>, marks: &mut Vec<FieldMark>, look: &Run) {
        let Some(f) = self.stack.last_mut() else { return };
        if f.sep {
            return;
        }
        f.sep = true;
        f.kind = if f.in_instr
            || field_mark(&f.instr).is_some()
            || ref_instr(&f.instr).is_some()
            || merge_instr(&f.instr).is_some()
        {
            Kind::Own
        } else {
            Kind::Plain
        };
        f.toc = f.instr.trim_start().to_uppercase().starts_with("TOC");
        if let (false, Some(off)) = (f.silent, Self::text_len(para)) {
            let mut m = FieldMark::new(FieldPart::Separate, &f.id, off);
            m.look = Some(look_of(look));
            marks.push(m);
        }
    }

    /// Whether the text that comes now is the result of a field that the
    /// model replaces
    pub fn hiding(&self) -> bool {
        self.stack.iter().any(|f| f.kind == Kind::Own && f.sep)
    }

    /// Hold the text of a result the model replaces
    pub fn hide_text(&mut self, text: &str, look: &Run) {
        if let Some(f) = self.stack.iter_mut().find(|f| f.kind == Kind::Own && f.sep) {
            f.buf.push_str(text);
            if f.buf_look.is_none() {
                f.buf_look = Some(look.clone());
            }
        }
    }

    /// Whether the paragraph that is being read lies in the result of a `TOC`
    /// field (ECMA-376 17.16.5.68)
    pub fn toc_open(&self) -> bool {
        self.stack.iter().any(|f| f.toc && f.sep)
    }

    /// [`Self::toc_open`] for the paragraph that was just closed, with the one that holds the end
    /// of the field (its last line), and starts counting for the next paragraph
    pub fn toc_paragraph(&mut self, has_text: bool) -> bool {
        // Word ends the field in a paragraph of its own after the result: that one is not a line of it
        let r = self.toc_open() || (self.toc_ended && has_text);
        self.toc_ended = false;
        r
    }

    /// A paragraph was closed: the begin marks of the fields still open are
    /// in an earlier paragraph now
    pub fn paragraph_closed(&mut self) {
        for f in &mut self.stack {
            f.begin_at = None;
        }
    }

    /// `w:fldChar w:fldCharType="end"`, or the end of `w:fldSimple`
    pub fn end(&mut self, para: &mut Option<Vec<Run>>, marks: &mut Vec<FieldMark>, look: &Run) {
        let Some(f) = self.stack.pop() else { return };
        // The paragraph that holds the end of a TOC field is the last line of its result
        if f.toc && f.sep {
            self.toc_ended = true;
        }
        if f.in_instr {
            // The text it showed joins the instruction of the field below
            self.flattened += 1;
            if let Some(parent) = self.stack.last_mut() {
                parent.instr.push_str(&f.buf);
                parent.pieces.push(vec![Run {
                    text: f.buf.clone(),
                    size_pt: look.size_pt,
                    font: look.font.clone(),
                    fmt: look.fmt.clone(),
                }]);
            }
            return;
        }
        if f.silent {
            return;
        }
        let instr = f.instr.trim().to_string();
        let own = field_mark(&instr).is_some() || ref_instr(&instr).is_some() || merge_instr(&instr).is_some();
        if own {
            // The run the model has for this kind
            let rl = f.buf_look.as_ref().unwrap_or(look);
            let (text, fmt) = if let Some(mark) = field_mark(&instr) {
                (mark.to_string(), rl.fmt.clone())
            } else if let Some(rf) = ref_instr(&instr) {
                let mut fmt = rl.fmt.clone();
                fmt.field = Some(rf);
                (f.buf.clone(), fmt)
            } else {
                let mut fmt = rl.fmt.clone();
                fmt.merge = merge_instr(&instr);
                (f.buf.clone(), fmt)
            };
            if let Some(p) = para.as_mut() {
                p.push(Run { text, size_pt: rl.size_pt, font: rl.font.clone(), fmt });
            }
        } else if !f.sep {
            // A field without a result: `EQ \o\ad(text, pad)` shows its first
            // argument. The runs of the argument, with the properties the
            // instruction runs had, are the result
            if let (Some(eq), Some(p)) = (EqDistribute::parse(&f.instr), para.as_mut()) {
                let (from, to) = (eq.head.len(), eq.head.len() + eq.raw_len);
                let mut at = 0usize;
                for run in f.pieces.iter().flatten() {
                    let (a, b) = (at, at + run.text.len());
                    at = b;
                    let (s, e) = (from.max(a), to.min(b));
                    if s >= e {
                        continue;
                    }
                    let mut r = run.clone();
                    r.text = unescape(&run.text[s - a..e - a]);
                    if !r.text.is_empty() {
                        p.push(r);
                    }
                }
            }
        }
        if let Some(off) = Self::text_len(para) {
            let mut m = FieldMark::new(FieldPart::End, &f.id, off);
            m.look = Some(look_of(look));
            marks.push(m);
        }
    }

    /// `w:fldSimple`: the begin and the separate at once. `instr` is the
    /// value of the attribute
    pub fn begin_simple(
        &mut self,
        para: &Option<Vec<Run>>,
        marks: &mut Vec<FieldMark>,
        look: &Run,
        instr: &str,
        dirty: Option<String>,
        locked: Option<String>,
    ) {
        self.begin(para, marks, look, dirty, locked, String::new());
        let instr = instr.to_string();
        if let Some(f) = self.stack.last_mut() {
            f.instr = instr.clone();
            if let Some(i) = f.begin_at {
                if let Some(m) = marks.get_mut(i) {
                    m.instr = instr;
                    m.simple = true;
                }
            }
        }
        self.separate(para, marks, look);
        // A simple field has a separate in the model only when it has a
        // result; the writer decides by the runs between the marks
    }
}

fn unescape(s: &str) -> String {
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

/// A `w:fldChar` element: `begin`, `separate` or `end`. `inner` is what it
/// holds (`w:ffData`)
pub(super) fn fld_char(
    fr: &mut FieldReader,
    e: &quick_xml::events::BytesStart,
    para: &mut Option<Vec<Run>>,
    marks: &mut Vec<FieldMark>,
    look: &Run,
    inner: String,
) {
    match super::read::attr(e, "fldCharType").as_deref() {
        Some("begin") => fr.begin(
            para,
            marks,
            look,
            super::read::attr(e, "dirty"),
            super::read::attr(e, "fldLock"),
            inner,
        ),
        Some("separate") => fr.separate(para, marks, look),
        Some("end") => fr.end(para, marks, look),
        _ => {}
    }
}

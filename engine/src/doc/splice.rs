//! Replaces a stretch of the body text ([`Document::splice_text`]): typing, deleting, Enter and
//! pasting plain text all come here.
use super::*;

fn para_of(b: &Block) -> Option<&Paragraph> {
    match b {
        Block::Para(p) => Some(p),
        _ => None,
    }
}

/// A paragraph of the body
struct Stand {
    /// Where it stands in `Document::blocks`
    block: usize,
    /// Where its text begins in the text of the body
    at: usize,
    len: usize,
}

/// The stretch that is replaced, with the paragraphs it touches
struct Cut<'a> {
    /// The touched paragraphs, from the first to the last (at least one)
    paras: Vec<&'a Paragraph>,
    /// Where the stretch begins in the text of the first paragraph
    from: usize,
    /// Where it ends in the text of the last paragraph
    to: usize,
    /// Nothing is replaced: text is only put in
    empty: bool,
    /// The runs before the stretch
    before: Vec<Run>,
    /// The runs after it
    after: Vec<Run>,
}

impl<'a> Cut<'a> {
    fn new(paras: Vec<&'a Paragraph>, from: usize, to: usize) -> Cut<'a> {
        let (first, last) = (paras[0], paras[paras.len() - 1]);
        let empty = paras.len() == 1 && from == to;
        let (before, _) = split_runs(&first.runs, from);
        let (gone, mut after) = split_runs(&last.runs, to);
        // A note mark holds no letters. One that stands where the replaced text ends is after
        // that text, not in it, so it stays
        if !empty {
            let marks = gone.iter().rev().take_while(|r| r.text.is_empty()).filter(|r| r.fmt.footnote.is_some());
            let mut keep: Vec<Run> = marks.cloned().collect();
            keep.reverse();
            after.splice(0..0, keep);
        }
        Cut { paras, from, to, empty, before, after }
    }

    fn first(&self) -> &'a Paragraph {
        self.paras[0]
    }

    fn last(&self) -> &'a Paragraph {
        self.paras[self.paras.len() - 1]
    }

    /// The stretch lies in one paragraph
    fn in_one(&self) -> bool {
        self.paras.len() == 1
    }

    /// The run whose look the new text takes. In place of replaced text it is the look of the
    /// first replaced character (Euro-Office does the same), and else the look of the character
    /// before it
    fn look(&self) -> Option<&Run> {
        let mut end = 0;
        let replaced = self.first().runs.iter().find(|r| {
            end += r.text.len();
            self.from < end
        });
        replaced
            .filter(|_| !self.empty)
            .or_else(|| self.before.iter().rev().find(|r| !r.text.is_empty()))
            .or_else(|| self.first().runs.first())
    }

    /// The new text as a run
    fn typed(&self, text: &str) -> Run {
        let mut r = self
            .look()
            .cloned()
            .unwrap_or_else(|| Run { text: String::new(), size_pt: None, font: None, fmt: CharFormat::default() });
        r.text = text.to_string();
        // Text typed behind a reference (a field) is no part of it, and has no reading above it
        r.fmt.field = None;
        r.fmt.ruby = None;
        // Text typed inside an insertion (`w:ins`) is part of it; the old
        // properties of a reformatted run (`w:rPrChange`) are not the
        // typed text's
        r.fmt.rpr_change = None;
        // A check box or a radio button is its one character: what is typed before or
        // behind it is outside the control (17.5.2.31; Euro-Office does the same)
        if r.fmt.sdt.as_deref().is_some_and(|s| matches!(s.kind, SdtKind::Checkbox | SdtKind::Radio)) {
            r.fmt.sdt = None;
            r.fmt.sdt_raw = None;
        }
        r
    }

    /// The one paragraph that is left when no paragraph ends in the new text.
    ///
    /// The pictures, the drawings and the comments follow their text: what stands in the deleted
    /// text goes with it, what stands after it moves with the text, and what the last paragraph
    /// holds is joined to this one
    fn joined(&self, text: &str) -> Paragraph {
        let (a, b, n) = (self.from, self.to, text.len());
        let mut p = self.first().clone();
        if self.in_one() {
            p.attach_retain(&|k, floating| match k {
                k if k <= a => Place::At(k),
                k if k >= b => Place::At(k + n - (b - a)),
                _ if floating => Place::At(a),
                _ => Place::Remove,
            });
        } else {
            p.attach_retain(&|k, floating| match (k <= a, floating) {
                (true, _) => Place::At(k),
                (false, true) => Place::At(a),
                (false, false) => Place::Remove,
            });
            let mut back = self.last().clone();
            back.attach_retain(&|k, floating| match (k >= b, floating) {
                (true, _) => Place::At(k - b + a + n),
                (false, true) => Place::At(a + n),
                (false, false) => Place::Remove,
            });
            p.attach_join(back);
        }
        p.runs = [&self.before[..], &[self.typed(text)], &self.after[..]].concat();
        if !self.in_one() {
            // Joined paragraphs take the properties of the first one, except when the whole of
            // the first one was deleted (an empty paragraph too): then the one that is left
            // keeps its own, as in Euro-Office
            if a == 0 && text.is_empty() {
                p = Paragraph {
                    anchors: p.anchors,
                    anchor_offs: p.anchor_offs,
                    images: p.images,
                    images_new: p.images_new,
                    comments: p.comments,
                    picture_swaps: p.picture_swaps,
                    bookmarks: p.bookmarks,
                    fields: p.fields,
                    sect: p.sect,
                    runs: p.runs,
                    ..self.last().clone()
                };
            }
            (p.sdt_open, p.sdt_close) = joined_controls(&self.paras);
        }
        p
    }

    /// The paragraphs that come of text with line breaks: `texts` are its lines, two or more.
    /// `next` is the style of the paragraph that Enter makes at the end of this one, when it is
    /// another one
    fn divided(&self, texts: &[&str], next: Option<Paragraph>) -> Vec<Paragraph> {
        let (head, tail) = (texts[0], texts[texts.len() - 1]);
        let mut first = self.first_half(head);
        let mut last = self.last_half(tail, next);
        if self.in_one() {
            // A comment goes with its text: all of them when the split is before the
            // paragraph's first character, else those whose range starts behind the split
            let len: usize = self.last().runs.iter().map(|r| r.text.len()).sum();
            let whole = self.from == 0 && self.to == 0 && len > 0;
            let moves = |c: &Comment| whole || c.range.is_some_and(|(s, _)| s >= self.to);
            last.comments.retain(&moves);
            first.comments.retain(|c| !moves(c));
            // (what else is noted of the paragraph stays with the first half)
            last.bookmarks = Vec::new();
            last.fields = Vec::new();
            last.rev.deleted = Vec::new();
            last.sdt_open = Vec::new();
        } else if self.paras.len() > 2 {
            let (open, close) = joined_controls(&self.paras[1..self.paras.len() - 1]);
            last.sdt_open.splice(0..0, open);
            first.sdt_close += close;
        }
        let middle = texts[1..texts.len() - 1].iter().map(|t| self.middle(t));
        std::iter::once(first).chain(middle).chain(std::iter::once(last)).collect()
    }

    /// The first paragraph up to the stretch, with the first line of the new text
    fn first_half(&self, text: &str) -> Paragraph {
        let (a, b, one) = (self.from, self.to, self.in_one());
        let mut p = self.first().clone();
        p.runs.clone_from(&self.before);
        p.runs.push(self.typed(text));
        // The paragraph mark that ends the first half is a new one: the
        // tracked state of the mark stays with the second half
        p.rev.mark = Vec::new();
        // What stands after the split goes to the second half (the break at the end of a
        // section stays with it)
        if one {
            p.sect = None;
            // (a content control around the paragraph is around both halves)
            p.sdt_close = 0;
        }
        p.attach_retain(&|k, floating| match k {
            k if k <= a => Place::At(k),
            k if floating && (k < b || !one) => Place::At(a),
            _ => Place::Remove,
        });
        p
    }

    /// A paragraph that holds only new text. It looks like the first one, but nothing that is
    /// attached to that one is repeated
    fn middle(&self, text: &str) -> Paragraph {
        let mut p = self.first().clone();
        p.anchors = Vec::new();
        p.images = Vec::new();
        p.images_new = Vec::new();
        p.comments = Vec::new();
        p.bookmarks = Vec::new();
        p.fields = Vec::new();
        p.rev.deleted = Vec::new();
        p.rev.mark = Vec::new();
        (p.sdt_open, p.sdt_close) = (Vec::new(), 0);
        p.runs = vec![self.typed(text)];
        p
    }

    /// The last paragraph from the end of the stretch, with the last line of the new text before
    /// it. It keeps the properties of the paragraph, unless `next` says others
    fn last_half(&self, text: &str, next: Option<Paragraph>) -> Paragraph {
        let (a, b, one, n) = (self.from, self.to, self.in_one(), text.len());
        let styled = next.is_some();
        let mut p = next.unwrap_or_else(|| self.last().clone());
        // Enter at the end of a paragraph whose mark has a look of its own (a character
        // button pressed there): the next paragraph continues in it
        let at_end = self.after.iter().all(|r| r.text.is_empty());
        let typed = match self.first().mark.as_deref().filter(|_| at_end) {
            _ if styled => Run { text: text.to_string(), size_pt: None, font: None, fmt: CharFormat::default() },
            Some(m) => {
                let fmt = CharFormat { field: None, ruby: None, rpr_change: None, ..m.fmt.clone() };
                Run { text: text.to_string(), size_pt: m.size_pt, font: m.font.clone(), fmt }
            }
            None => self.typed(text),
        };
        p.runs = vec![typed];
        p.runs.extend_from_slice(&self.after);
        p.attach_retain(&|k, floating| match k {
            k if k >= b && (!one || k > a) => Place::At(k - b + n),
            _ if floating && !one => Place::At(n),
            _ => Place::Remove,
        });
        p
    }
}

impl Document {
    /// Replaces the bytes `start..end` of the text of the body (its paragraphs joined by `\n`) by
    /// `insert`. The runs and the properties of the paragraphs outside of the stretch stay
    pub fn splice_text(&mut self, start: usize, end: usize, insert: &str) {
        let stands = self.stands_until(end);
        if stands.is_empty() {
            self.blocks.push(Block::Para(Paragraph {
                line_spacing: 1.0,
                runs: vec![Run { text: insert.to_string(), size_pt: None, font: None, fmt: CharFormat::default() }],
                ..Default::default()
            }));
            return;
        }
        // The paragraphs the two ends stand in. The place behind the last letter (that of the
        // `\n`) belongs to the paragraph too
        let stand_of = |pos: usize| stands.iter().rposition(|s| s.at <= pos).unwrap_or(0);
        let touched = &stands[stand_of(start)..=stand_of(end)];
        let (first, last) = (&touched[0], &touched[touched.len() - 1]);
        let paras = touched.iter().filter_map(|s| para_of(&self.blocks[s.block])).collect();
        let cut = Cut::new(paras, (start - first.at).min(first.len), (end - last.at).min(last.len));

        let texts: Vec<&str> = insert.split('\n').collect();
        let mut out = match texts[..] {
            [text] => vec![cut.joined(text)],
            _ => cut.divided(&texts, self.next_paragraph(&cut, first.len)),
        };
        let had_text = [cut.first(), cut.last()].iter().any(|p| p.runs.iter().any(|r| !r.text.is_empty()));
        for p in &mut out {
            self.tidy_runs(p, had_text);
        }
        // The bookmark marks of the paragraphs the replacement touched follow
        // the text ([`crate::bookmark::remap_marks`])
        crate::bookmark::remap_marks(&cut.paras, &mut out, first.at, start, end, insert.len());

        // The tables and other blocks between the replaced paragraphs stay, behind the text
        let blocks = first.block..last.block + 1;
        let kept = self.blocks[blocks.clone()].iter().filter(|b| para_of(b).is_none()).cloned();
        let new = out.into_iter().map(Block::Para).chain(kept).collect();
        self.splice_blocks(blocks, new);
    }

    /// The paragraphs of the body that begin at `end` or before it (the first one always)
    fn stands_until(&self, end: usize) -> Vec<Stand> {
        let mut out: Vec<Stand> = Vec::new();
        let mut at = 0usize;
        for (block, b) in self.blocks.iter().enumerate() {
            let Block::Para(p) = b else { continue };
            if at > end && !out.is_empty() {
                break;
            }
            let len = p.runs.iter().map(|r| r.text.len()).sum();
            out.push(Stand { block, at, len });
            at += len + 1;
        }
        out
    }

    /// Enter at the end of a paragraph: the new one is of the style that its style names as
    /// the next one (`w:next`, ECMA-376 17.7.4.10; after a heading comes body text). `None` when
    /// the style names none, or itself: then the settings of the paragraph go on
    fn next_paragraph(&self, cut: &Cut, len: usize) -> Option<Paragraph> {
        if !cut.empty || cut.from != len || len == 0 {
            return None;
        }
        let p = cut.first();
        let (style, style_id) = self.style_after(p)?;
        let mut rev = p.rev.clone();
        rev.deleted = Vec::new();
        Some(Paragraph {
            // A file with styles of its own: the line spacing is the one of the style
            // (the paragraphs of a cell come without the styles)
            line_spacing: if self.styles.is_empty() && !p.flags.from_file { 1.0 } else { 0.0 },
            style,
            style_id,
            flags: ParaFlags { bidi: p.flags.bidi, ..Default::default() },
            sect: p.sect.clone(),
            rev,
            sdt_close: p.sdt_close,
            ..Default::default()
        })
    }

    /// Joins the runs that look the same. A paragraph left without letters keeps the look of
    /// those that were there, so that what is typed next goes on in it
    fn tidy_runs(&self, p: &mut Paragraph, had_text: bool) {
        let empty = p.runs.iter().all(|r| r.text.is_empty() && r.fmt.footnote.is_none());
        let look = p.runs.first().filter(|_| empty).cloned();
        normalize_runs(&mut p.runs);
        let Some(mut r) = look else { return };
        (r.fmt.field, r.fmt.ruby, r.fmt.ruby_kept, r.fmt.rpr_change, r.fmt.merge) = (None, None, None, None, None);
        for f in std::iter::once(&mut r.fmt).chain(p.mark.as_deref_mut().map(|m| &mut m.fmt)) {
            self.end_link(f);
            (f.sdt, f.sdt_raw) = (None, None);
        }
        // The line is as high as its run says, and what the file said of the mark of the
        // paragraph that was split is not what this one shows
        if had_text {
            p.rev.mark_rpr = None;
        }
        p.runs = vec![r];
    }
}

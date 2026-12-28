//! Breaks the text of a paragraph into lines.
//!
//! The text comes as tokens, a word or a single character each ([`Tok`]). [`Breaker`] puts them on
//! the line one after the other. What does not fit begins the next line, together with what the
//! rules for line starts and line ends take over with it (ECMA-376 17.3.1.16; UAX #14 for an odt).
use super::*;
use crate::wrap::WrapPlan;
use std::collections::HashMap;

pub(crate) fn break_para(para: &Paragraph, m: &Metrics, measure: f32, marker: Option<&str>,
              hyphenate: bool, notes: &mut NoteCount, base: f32, squeeze: bool, text_of: f32,
              wrap_trail: bool, kin: &KinsokuRules) -> Vec<Vec<Cell>> {
    break_para_with(para, m, measure, marker, hyphenate, notes, base, squeeze, text_of, wrap_trail, kin, None, None)
}

/// [`break_para`] with the first `narrow.0` lines `narrow.1` mm shorter: the room a drop cap
/// takes beside them. With a `plan` each line has the width of its stretch beside the floating
/// drawings ([`crate::wrap::WrapPlan`]) and a stretch that a word does not fit in is refused
#[allow(clippy::too_many_arguments)]
pub(crate) fn break_para_with(para: &Paragraph, m: &Metrics, measure: f32, marker: Option<&str>,
              hyphenate: bool, notes: &mut NoteCount, base: f32, squeeze: bool, text_of: f32,
              wrap_trail: bool, kin: &KinsokuRules, narrow: Option<(usize, f32)>,
              plan: Option<&mut WrapPlan>) -> Vec<Vec<Cell>> {
    // A heading is larger and bold ([`head_scale`]). Only the size of the runs that state none
    // grows: what a run states goes before its style, as in a docx
    let scale = para_scale(para);
    let base = base * scale;
    let (toks, kerns, auto_gaps) = tokenize_odf(para, m, notes, base, text_of, kin.uax14);
    let mut b = Breaker {
        para, m, kin, hyphenate, squeeze, wrap_trail, measure, narrow, plan, base, kerns, auto_gaps,
        kinsoku: para.flags.kinsoku_on(),
        overflow: para.flags.overflow_on(),
        // Only the length of the first line changes here; the caller moves its letters
        first: first_line_mm(para, base),
        on_grid: text_of != 0.0 && crate::font::odf_lines() && para.snaps_to_grid(),
        shrinks: para.align == Align::Justify && crate::font::odf_shrinks() && !on_char_grid(para, text_of),
        indent: (para.right_twips.max(0) as f32) / 20.0 * PT_TO_MM,
        tab_over: crate::font::odf_tab_over_mm(),
        past_indent: None,
        done: Vec::new(),
        cur: Vec::new(),
        w: 0.0,
    };
    if let Some(mark) = marker {
        b.mark(mark);
    }
    for at in 0..toks.len() {
        b.token(&toks, at);
    }
    let mut lines = b.finish();
    // **Only the cells on the page become bold**, not the run of the document: it would be saved
    // with a `<w:b/>` of its own. (A run that states it is not bold becomes bold as well)
    if scale > 1.0 {
        for c in lines.iter_mut().flatten() {
            c.fmt.bold = true;
        }
    }
    lines
}

struct Breaker<'a, 'f> {
    para: &'a Paragraph,
    m: &'a Metrics<'a>,
    kin: &'a KinsokuRules,
    /// The rules for characters that may not begin or end a line, and the
    /// punctuation that may stand beyond the end of a line, as the paragraph
    /// (its style, the document default) states them: both are on unless
    /// turned off (`w:kinsoku` 17.3.1.16, `w:overflowPunct` 17.3.1.21)
    kinsoku: bool,
    overflow: bool,
    hyphenate: bool,
    /// Punctuation may get narrower to keep a character on the line
    squeeze: bool,
    /// `w:wrapTrailSpaces`: the spaces that end a line are broken too
    wrap_trail: bool,
    measure: f32,
    narrow: Option<(usize, f32)>,
    plan: Option<&'a mut WrapPlan<'f>>,
    base: f32,
    /// The indent of the first line (mm)
    first: f32,
    /// What is added to the width of a character, by its offset, and the part of it that is the
    /// space between East Asian and Latin text of an odt
    kerns: HashMap<usize, f32>,
    auto_gaps: HashMap<usize, f32>,
    /// The character grid of an odt
    on_grid: bool,
    /// The spaces of a justified line of an odt may shrink ([`odf_give`])
    shrinks: bool,
    /// The right indent, and how far past the margin a tab may go
    indent: f32,
    tab_over: f32,
    /// A tab stop between the right indent and the margin is used, and the text after the tab may
    /// stand there: a table of contents keeps its entries short with a right indent and puts the
    /// page numbers at the margin. This is the number of the line with such a tab
    past_indent: Option<usize>,

    done: Vec<Vec<Cell>>,
    /// The line that is being filled, and its width
    cur: Vec<Cell>,
    w: f32,
}

/// What a character is set in: its size (pt), format and face
type Look<'t> = (f32, &'t CharFormat, &'t Option<String>);

fn cell(ch: char, w_mm: f32, (size_pt, fmt, font): Look<'_>, off: usize, kern_mm: f32) -> Cell {
    Cell { ch, x_mm: 0.0, w_mm, size_pt, fmt: fmt.clone(), font: font.clone(), off, kern_mm }
}

fn is_break(tok: &Tok) -> bool {
    matches!(tok, Tok::Space('\n', ..) | Tok::One('\n', ..))
}

/// The end of a line, and what the next one begins with
impl Breaker<'_, '_> {
    fn end_line(&mut self) {
        self.done.push(std::mem::take(&mut self.cur));
        self.w = 0.0;
    }

    fn end_line_before(&mut self, next: Vec<Cell>) {
        self.w = next.iter().map(|c| c.w_mm).sum();
        self.done.push(std::mem::replace(&mut self.cur, next));
    }

    fn put(&mut self, c: Cell) {
        self.w += c.w_mm;
        self.cur.push(c);
    }

    /// Whether the two characters around place `i` of the line, before `next`, stay together (odt)
    fn joins_at(&self, i: usize, next: char) -> bool {
        self.kin.uax14_joins_at(|k| self.cur[k].ch, i, next)
    }

    /// Closes the line before `head` and takes to the next one what the rules for the start and the
    /// end of a line ask for.
    ///
    /// When the paragraph turns `w:kinsoku` off (ECMA-376 17.3.1.16),
    /// no character is taken over to keep one from the start or
    /// the end of a line
    fn close(&mut self, head: Option<char>) {
        // 1) Where the Unicode line breaking rules allow no break (ODF text
        //    only, `KinsokuRules::uax14`; it holds when the paragraph turns
        //    the list rules off, as `style:line-break="normal"` does), take
        //    the last character over to the next line. LibreOffice finds this
        //    break first and moves it back by the lists afterwards, without
        //    looking at these rules again (a space that the lists leave at the
        //    head of a line is the proof; checked 2026-11-03)
        // (A line without any such place ends at its last space: "x /usr" + "/bin", where UAX #14
        // keeps the space with the slash)
        let last_space = self.cur.iter().rposition(|c| c.ch == ' ');
        if let Some(k) = last_space.filter(|_| self.kin.uax14 && !self.has_break(head)) {
            let next = self.cur.split_off(k + 1);
            return self.end_line_before(next);
        }
        let mut carry: Vec<Cell> = Vec::new();
        let word = head.map_or(0, |h| self.kin.slash_word(|k| self.cur[k].ch, self.cur.len(), h));
        if word > 0 && word < self.cur.len() {
            carry = self.cur.split_off(self.cur.len() - word);
            if self.cur.last().is_some_and(|c| c.ch == ' ') {
                return self.end_line_before(carry);
            }
        }
        while self.kin.uax14 && self.cur.len() > 1 {
            let Some(next) = carry.first().map(|c| c.ch).or(head) else { break };
            if !self.joins_at(self.cur.len(), next) {
                break;
            }
            carry.insert(0, self.cur.pop().unwrap());
        }
        // 2) The character that causes the break may not begin a line: take
        //    characters back until the new line's head is allowed to begin one
        let head = carry.first().map(|c| c.ch).or(head);
        if self.kinsoku && head.is_some_and(|c| self.kin.bars_start(c)) {
            while self.cur.len() > 1 {
                let c = self.cur.pop().unwrap();
                let head_ok = !self.kin.bars_start(c.ch);
                carry.insert(0, c);
                if head_ok {
                    break;
                }
            }
        }
        // 3) Leave no character that may not end a line (an opening bracket)
        //    at the end
        while self.kinsoku && self.cur.len() > 1 && self.cur.last().is_some_and(|c| self.kin.bars_end(c.ch)) {
            carry.insert(0, self.cur.pop().unwrap());
        }
        self.end_line_before(carry);
    }

    /// Whether the line may end somewhere before `head`
    fn has_break(&self, head: Option<char>) -> bool {
        let cur = &self.cur;
        if self.kinsoku && cur.iter().all(|c| self.kin.bars_end(c.ch)) {
            return false;
        }
        !self.kin.uax14 || (1..=cur.len()).any(|i| {
            let next = cur.get(i).map(|c| c.ch).or(head);
            next.is_none_or(|n| !self.joins_at(i, n))
        })
    }

    /// The room of line `n`
    fn room(&mut self, n: usize) -> f32 {
        let (line, first) = match self.plan.as_deref_mut() {
            Some(p) => (p.width(n), p.first_indent(0, self.first)),
            None => match self.narrow {
                Some((k, w)) if n < k => ((self.measure - w).max(1.0), self.first),
                _ => (self.measure, self.first),
            },
        };
        if n == 0 { (line - first).max(1.0) } else { line }
    }

    fn finish(mut self) -> Vec<Vec<Cell>> {
        // **A break at the end of the paragraph is followed by an empty line** (Word 16.0: a resume
        // template has the same 43.36pt from a line that ends with a break to the next heading as over
        // an empty paragraph; LibreOffice 26.8 does the same, 2026-12-26). A picture after the break
        // stands in that line and is placed by the caller
        let ends_in_break = self.done.last().and_then(|l| l.last()).is_some_and(|c| {
            c.ch == '\n' && !self.para.images.iter().chain(self.para.images_new.iter()).any(|im| im.off == c.off + 1)
        });
        if !self.cur.is_empty() || self.done.is_empty() || ends_in_break {
            self.end_line();
        }
        // The space after the last character of a line is not part of the line
        for c in self.done.iter_mut().filter_map(|l| l.last_mut()) {
            if let Some(g) = self.auto_gaps.get(&c.off) {
                c.w_mm = (c.w_mm - g).max(0.0);
                c.kern_mm = (c.kern_mm - g).max(0.0);
            }
        }
        self.done
    }
}

/// The mark of a list, and tabs
impl Breaker<'_, '_> {
    /// Puts the mark of a list item before the text. **It is no part of the text**: it is only
    /// there while the lines are set, so the offsets do not move
    fn mark(&mut self, mark: &str) {
        let (para, base) = (self.para, self.base);
        let cells = mark_cells(para, self.m, mark, base);
        let (size, fmt, font) = cells.first().map_or((base, CharFormat::default(), None), |c| (c.size_pt, c.fmt.clone(), c.font.clone()));
        // **A mark aligned right ends where the others begin** (`w:lvlJc`, ECMA-376 17.9.7; "III."
        // of a table of contents stands left of "I."), one aligned at the center stands round that
        // place. A tab that goes back takes it there
        let before = cells.iter().map(|c| c.w_mm).sum::<f32>() * para.list_jc;
        if before > 0.0 {
            self.put(cell('\t', -before, (size, &CharFormat::default(), &font), 0, 0.0));
        }
        for c in cells {
            self.put(c);
        }
        // **The text after the mark starts at the left indent**: Word puts a tab after the number,
        // which goes on as far as the text hangs.
        //
        // **The gap is a tab, and it goes in as one.** `w:suff` is left out
        // of most levels, and its default is `tab` (ECMA-376 17.9.28), so the
        // text carries on at the level's tab stop, which sits where
        // `w:ind w:left` does. Widening the last mark cell instead put the
        // width in the model and nowhere else: the writers join cells that
        // touch into one string and let the face advance it, so the extra
        // width was dropped and Word's booklet template drew its bullet text
        // 9.43pt to the left of Word's (2026-09-21). A tab cell breaks that
        // run, and both writers already give it width without a glyph.
        // An odt list in the old mode gives a least space after the mark too: the text starts
        // at the larger of the hanging indent and the mark's width plus that space
        let hang = (-self.first).max(if para.list_gap_pt > 0.0 { self.w + para.list_gap_pt * PT_TO_MM } else { 0.0 });
        if !tab_after_mark(para, hang) {
            return;
        }
        if self.w < hang {
            self.cur.push(cell('\t', hang - self.w, (size, &fmt, &font), 0, 0.0));
            self.w = hang;
        } else if para.list_gap_pt <= 0.0 {
            // A mark wider than the hanging indent (a level of "1.1.1." in a narrow hang): the tab
            // after it goes on to the next tab stop of the paragraph, or the next default one, as
            // Word's does (17.9.28, 17.15.1.25)
            let start = left_mm(para, base * PT_TO_MM) + self.first;
            let step = self.kin.tab_step() as f32 / 20.0 * PT_TO_MM;
            let stop = ((start + self.w) / step).floor() * step + step;
            let own = para.tab_stops.iter().map(|t| t.twips as f32 / 20.0 * PT_TO_MM).filter(|t| *t > start + self.w + 0.02);
            let stop = own.min_by(f32::total_cmp).unwrap_or(stop);
            // (at least a thin space: a mark that ends just short of a stop must not touch the text)
            self.put(cell('\t', (stop - start - self.w).max(1.0), (size, &fmt, &font), 0, 0.0));
        }
    }

    /// The next tab stop after `x`, and what it does to the text after it: a stop of the paragraph
    /// (`w:tabs`), or past all of them the next default one.
    ///
    /// `w:pos` counts from the page text margin, not from the paragraph's
    /// own left edge (ECMA-376 17.3.1.38), so the left indent comes off it.
    /// Word's ATS resume puts the Skills columns at `w:pos="3874"` on a
    /// paragraph indented `w:left="994"`, and we placed them 49.7pt too far
    /// right (2026-09-21)
    fn next_stop(&self, x: f32) -> (f32, crate::TabKind, Option<char>) {
        let left = left_mm(self.para, self.base * 25.4 / 72.0) * 72.0 * 20.0 / 25.4;
        let now = x * 72.0 * 20.0 / 25.4 + left;
        let own = self.para.tab_stops.iter().filter(|t| t.twips as f32 > now + 0.5).min_by_key(|t| t.twips);
        let (at, kind, leader) = own.map(|t| (t.twips as f32, t.kind, t.leader)).unwrap_or_else(|| {
            let step = self.kin.tab_step() as f32;
            (((now / step).floor() + 1.0) * step, crate::TabKind::Left, None)
        });
        (((at - left) / 20.0) * 25.4 / 72.0, kind, leader)
    }

    /// A tab goes from where the line is now to the next stop
    fn tab(&mut self, (size, fmt, font): Look<'_>, off: usize, after: &[Tok]) -> Tok {
        let line = self.done.len();
        let x = self.w + if line == 0 { self.first } else { 0.0 };
        let (stop, kind, leader) = self.next_stop(x);
        // **A stop past the end of the line stands at the end of
        // the line.** The `TOC1` style of Word's business plan
        // template 8989d4b5 puts its last stop at 10790 twips on a
        // 9360 twip line, and Word ends those entries at the right
        // margin (2026-09-21)
        let far = stop.min(self.measure + self.indent + if kind == crate::TabKind::Left { 0.0 } else { self.tab_over });
        if far > self.measure + FIT_EPS_MM && kind != crate::TabKind::Left {
            self.past_indent = Some(line);
        }
        let stop = if self.past_indent == Some(line) { far } else { stop.min(self.measure) };
        let held = match kind {
            crate::TabKind::Center => width_to_tab(after) / 2.0,
            crate::TabKind::Right => width_to_tab(after),
            _ => 0.0,
        };
        let w = (stop - held - x).max(0.0);
        // **The leader fills the gap** (`w:leader`, ECMA-376
        // 17.3.1.37): a table of contents draws its dotted line
        // this way. The dots are not body text, so they carry the
        // tab's own byte position, like a list mark
        let Some(ch) = leader.filter(|_| w > 0.0) else {
            return Tok::Space('\t', w, size, fmt.clone(), font.clone(), off);
        };
        let dot = self.m.advance_for(font.as_deref(), ch, size).max(0.01);
        let n = (w / dot).floor().max(0.0) as usize;
        let rest = w - dot * n as f32;
        let mut cs: Vec<(char, f32, usize)> = Vec::with_capacity(n + 1);
        if rest > 0.01 {
            cs.push(('\t', rest, off));
        }
        cs.extend((0..n).map(|_| (ch, dot, off)));
        Tok::Word(cs, size, fmt.clone(), font.clone())
    }
}

/// **The width of the text a tab carries to its stop.** A centre or a
/// right stop needs to know how wide the run after the tab is, up to the
/// next tab or the end of the line (ECMA-376 17.3.1.37), so the tokens
/// are measured ahead. Word's business plan template 8989d4b5 sends its
/// page number to a right stop at 9360 twips, and we left it right after
/// the company name (2026-09-21)
fn width_to_tab(after: &[Tok]) -> f32 {
    let mut w = 0.0f32;
    for t in after {
        match t {
            Tok::One('\t' | '\n', ..) | Tok::Space('\t' | '\n', ..) => break,
            Tok::One(_, x, ..) | Tok::Space(_, x, ..) => w += *x,
            Tok::Word(cs, ..) => w += cs.iter().map(|(_, x, _)| *x).sum::<f32>(),
        }
    }
    w
}

/// The tokens put on the line
impl Breaker<'_, '_> {
    fn token(&mut self, toks: &[Tok], at: usize) {
        let is_word = matches!(&toks[at], Tok::Word(..));
        let tabbed;
        let tok = match &toks[at] {
            Tok::One('\t', _, size, fmt, font, off) => {
                tabbed = self.tab((*size, fmt, font), *off, &toks[at + 1..]);
                &tabbed
            }
            t => t,
        };
        if is_break(tok) {
            return self.line_break(tok, at + 1 < toks.len());
        }
        let (cells, w) = self.cells_of(tok);
        let measure = self.stretch_for(tok, w);
        let broke = !self.fits(tok, &cells, w, measure);
        if broke {
            // **The spaces that end a line hang into the right margin**, narrow and wide ones alike
            // and without a limit (measured in PDFs of Word: 38 wide spaces of a form end 43pt past
            // the edge of the paper). Only a docx with `w:wrapTrailSpaces` breaks them
            if let Tok::Space(..) = tok {
                if self.wrap_trail {
                    self.close(None);
                } else {
                    self.w += w;
                    self.cur.extend(cells);
                }
                return;
            }
            if self.hyphenated(tok, measure) {
                return;
            }
            // **Where a blank is what no longer fits, an odt breaks after the blanks**, whatever
            // follows them: 「理由：」 and 18 wide blanks past the end of the line are followed by a
            // line with the closing bracket alone (sw/source/core/text/guess.cxx looks at the
            // character at the cut first; LibreOffice 26.8.3.1, 2026-12-26)
            let blanks = self.cur.iter().rev().take_while(|c| matches!(c.ch, ' ' | '\u{3000}')).count();
            let after_blanks = self.kin.uax14 && blanks > 0 && blanks < self.cur.len() && self.w > measure + FIT_EPS_MM;
            if !after_blanks {
                if let Some(n) = self.letters_that_stay(&cells, measure) {
                    let mut rest = cells;
                    self.cur.extend(rest.drain(..n));
                    return self.end_line_before(rest);
                }
            }
            let head = cells.first().map(|c| c.ch);
            if after_blanks {
                self.end_line();
            } else if self.has_break(head) || self.kin.uax14 && self.cur.iter().any(|c| c.ch == ' ') {
                self.close(head);
            } else if !is_word {
                // No place to break in the whole line: it ends where it is full
                self.end_line();
            }
            // The word starts a new line: it may not fit the stretch of that line either
            if self.cur.is_empty() {
                let n = self.done.len();
                if let Some(p) = self.plan.as_deref_mut() {
                    while w > p.width(n) + FIT_EPS_MM && p.can_reject(n) {
                        p.reject(n);
                    }
                }
            }
        }
        // **The space between two words is not set at the start of a line.** But at the start of
        // the paragraph it is: Japanese documents often indent with spaces instead of `w:ind`. A
        // wide space is a character, and stays at the start of any line (Word makes a line of
        // spaces alone).
        // (After a line break in the paragraph the spaces were typed there: they stay, as in
        // Word and in LibreOffice 26.8, 2026-12-26)
        let after_break = self.done.last().and_then(|l| l.last()).is_some_and(|c| c.ch == '\n');
        if self.cur.is_empty() && !self.done.is_empty() && !after_break && matches!(tok, Tok::Space(' ', ..)) {
            return;
        }
        // **A word longer than a line** (a long address, a row of letters without a space) goes
        // on to the next line where the line is full, as in Word and LibreOffice. It ran on
        // past the paper (2026-12-26)
        if is_word && (broke || self.cur.is_empty()) && self.w + w - self.tail_gap(tok) > self.room(self.done.len()) + FIT_EPS_MM {
            for c in cells {
                if !self.cur.is_empty() && self.w + c.w_mm > self.room(self.done.len()) + FIT_EPS_MM {
                    self.end_line();
                }
                self.put(c);
            }
            return;
        }
        self.w += w;
        self.cur.extend(cells);
    }

    fn kern(&self, off: usize) -> f32 {
        self.kerns.get(&off).copied().unwrap_or(0.0)
    }

    fn cells_of(&self, tok: &Tok) -> (Vec<Cell>, f32) {
        match tok {
            Tok::One(ch, w, size, fmt, font, off) | Tok::Space(ch, w, size, fmt, font, off) => {
                (vec![cell(*ch, *w, (*size, fmt, font), *off, self.kern(*off))], *w)
            }
            Tok::Word(cs, size, fmt, font) => (self.letters(cs, (*size, fmt, font)), cs.iter().map(|(_, w, _)| *w).sum()),
        }
    }

    fn letters(&self, cs: &[(char, f32, usize)], look: Look<'_>) -> Vec<Cell> {
        cs.iter().map(|(ch, w, off)| cell(*ch, *w, look, *off, self.kern(*off))).collect()
    }

    /// **A line break in the paragraph** (`w:br` of a docx, ` +` at the end of a line of AsciiDoc)
    /// ends the line. Its character stays there without a width, because the offsets count it
    fn line_break(&mut self, tok: &Tok, more: bool) {
        let (Tok::One(ch, _, size, fmt, font, off) | Tok::Space(ch, _, size, fmt, font, off)) = tok else { return };
        let look = (*size, fmt, font);
        self.cur.push(cell(*ch, 0.0, look, *off, self.kern(*off)));
        self.end_line();
        // **A picture right after the break stands at the start of the next
        // line** (LibreOffice and Word do the same). Its width is a cell
        // of its own that draws nothing (a line break character, which
        // the writers skip), so the line breaks with it and the text
        // after it starts after the picture
        let lead: f32 = self.para.images.iter().chain(self.para.images_new.iter())
            .filter(|im| is_mid_image(self.para, im) && im.off == *off + 1)
            .map(|im| im.w_mm)
            .sum();
        if lead > 0.0 && more {
            self.cur.push(cell('\n', lead, look, *off + 1, 0.0));
            self.w = lead;
        }
    }

    /// The room of this line. A word that does not fit the stretch beside a floating drawing is not
    /// put into it: the line takes the next stretch or moves below the drawing
    fn stretch_for(&mut self, tok: &Tok, w: f32) -> f32 {
        let n = self.done.len();
        let line = loop {
            let line = self.room(n);
            match self.plan.as_deref_mut() {
                Some(p) if self.cur.is_empty() && !matches!(tok, Tok::Space(..)) && w > line + FIT_EPS_MM && p.can_reject(n) => p.reject(n),
                _ => break line,
            }
        };
        if self.past_indent == Some(n) { line + self.indent + self.tab_over } else { line }
    }

    /// Whether the token, `w` wide, stays on the line
    fn fits(&self, tok: &Tok, cells: &[Cell], w: f32, measure: f32) -> bool {
        let cur = &self.cur;
        if cur.is_empty() {
            return true;
        }
        let uncounted = self.uncounted(tok);
        // Characters may get narrower for it: punctuation ([`squeeze_room`], Word's
        // `compressPunctuation`), and the spaces of a justified line of an odt
        let punctuation = if self.squeeze { squeeze_total(cur) + squeeze_total(cells) } else { 0.0 };
        let give = if self.shrinks { odf_give(cur, tok) } else { 0.0 };
        // **A hair of room, 0.003mm**: a right tab that is clamped to the end
        // of the line is laid to end exactly there, and float rounding put
        // the page number of a table of contents entry over the end
        // (2026-10-17)
        if self.w + w - give - punctuation - self.tail_gap(tok) - uncounted <= measure + FIT_EPS_MM {
            return true;
        }
        // **A character that may not begin a line stays at the end of the
        // line, past the measure** (hanging punctuation, "oikomi").
        //
        // Punctuation and closing brackets cannot begin a line. Pushing the
        // character before them to the next line (oidashi) made a line hold
        // one or two characters fewer than the original: the Cabinet Office
        // survey form lets a closing 」 stand a full character past the
        // right margin. Only one character hangs; if several followed, the
        // line would keep growing.
        //
        // Which characters those are is `KinsokuRules` (ECMA-376 17.3.1.16):
        // small kana and the long vowel mark are not among them by default
        self.overflow
            && matches!(tok, Tok::One(ch, ..) if self.kin.hangs(*ch))
            // docx: not after a character that may not begin a line itself.
            // With a list of hanging characters (ODF), one character hangs
            // after anything that fits, so 、 hangs after ）, as in
            // LibreOffice's PDF; once the line is over the measure, none
            && if self.kin.hanging.is_some() {
                self.w - uncounted.max(0.0) <= measure + FIT_EPS_MM
            } else {
                !cur.last().is_some_and(|c| self.kin.bars_start(c.ch))
            }
    }

    /// The space between East Asian text and Latin letters of an ODF paragraph is
    /// not counted at the end of a line (LibreOffice breaks the line between the
    /// two characters and the space stays out), so a character fits there
    /// without it.
    /// The letter spacing (`fo:letter-spacing`) of the last character of a line is not counted
    /// either: with 12pt characters and 1pt spacing, LibreOffice sets 10 on a line 129.5pt wide,
    /// where 10 advances are 130pt (checked in its PDFs, 2026-11-06)
    fn tail_gap(&self, tok: &Tok) -> f32 {
        let (off, fmt) = match tok {
            Tok::One(_, _, _, f, _, o) | Tok::Space(_, _, _, f, _, o) => (Some(o), f),
            Tok::Word(cs, _, f, _) => (cs.last().map(|c| &c.2), f),
        };
        let spacing = if self.kin.uax14 { (fmt.spacing_pt * PT_TO_MM).max(0.0) } else { 0.0 };
        off.and_then(|o| self.auto_gaps.get(o)).copied().unwrap_or(0.0) + spacing
    }

    /// **On the character grid of an odt the letter spacing of East Asian text does not count for
    /// the end of the line**: LibreOffice finds the place to break as if there were none, in the
    /// stretch it is breaking, and draws the letters with it. A line with closed-up letters ends
    /// early, one with opened letters runs over the margin (MEASURED on 26.8.3.1, 2026-12-26, with
    /// six spacings from -3 to 3pt; what stands on the line before the stretch counts as drawn)
    fn uncounted(&self, tok: &Tok) -> f32 {
        let (Tok::One(_, _, _, f, _, o) | Tok::Space(_, _, _, f, _, o)) = tok else { return 0.0 };
        if !self.on_grid || f.spacing_pt == 0.0 || !self.kerns.contains_key(o) {
            return 0.0;
        }
        let one = f.spacing_pt * PT_TO_MM;
        let same = self.cur.iter().rev().take_while(|c| c.fmt == *f && self.kerns.contains_key(&c.off)).count();
        // (`tail_gap` has the space after this letter already when it opens the text)
        one * (same as f32 + if one < 0.0 { 1.0 } else { 0.0 })
    }

    /// Divides a Western word between two syllables, when the document asks for it
    fn hyphenated(&mut self, tok: &Tok, measure: f32) -> bool {
        let Tok::Word(cs, size, fmt, font) = tok else { return false };
        if !self.hyphenate {
            return false;
        }
        let Some(k) = hyphen_split(cs, *size, self.m, font.as_deref(), measure - self.w) else { return false };
        let look = (*size, fmt, font);
        let (before, after) = (self.letters(&cs[..k], look), self.letters(&cs[k..], look));
        before.into_iter().for_each(|c| self.put(c));
        // The hyphen is no character of the text: it has the offset of the letter before it
        self.put(cell('-', self.m.advance_for(font.as_deref(), '-', *size), look, cs[k - 1].2, 0.0));
        self.close(None);
        after.into_iter().for_each(|c| self.put(c));
        true
    }

    /// **One letter of the next word stays on the line in Western text whose language is
    /// Japanese**, where one fits and two do not ("Aliquam n" + "on varius"). MEASURED on
    /// LibreOffice 26.8.3.1 (2026-12-26) with 31 texts in 50 widths: with two letters that
    /// fit the word goes on whole; the sign before the word counts as its first letter
    /// ('"' + 'quam"') unless it may not end a line; in English no word is cut.
    /// Returns how many letters of the word stay, when it is divided so
    fn letters_that_stay(&self, cells: &[Cell], measure: f32) -> Option<usize> {
        if !self.kin.uax14 || self.plan.is_some() {
            return None;
        }
        let (kin, cur, room) = (self.kin, &self.cur, measure + FIT_EPS_MM);
        let ja = |c: &Cell| {
            c.fmt.lang.as_deref().is_some_and(|l| l.split('-').next() == Some("ja"))
                && !c.fmt.explicit.asian
                && !c.ch.is_whitespace()
                && crate::font::odf_script(c.ch) != Some(true)
        };
        // Whether the line may end after its first `i` characters, before `next`
        let may_end = |i: usize, next: char| {
            i > 0 && !self.joins_at(i, next) && !(self.kinsoku && (kin.bars_start(next) || kin.bars_end(cur[i - 1].ch)))
        };
        match cells {
            [a, b, ..] if ja(a) && ja(b) && self.w + a.w_mm <= room => {
                let mut w = self.w;
                let fits = |c: &&Cell| {
                    w += c.w_mm;
                    w <= room
                };
                let mut at = cells.iter().take_while(fits).count();
                // (a sign that may not begin a line takes the letter before it along first)
                while self.kinsoku && at > 1 && at < cells.len() && (kin.bars_start(cells[at].ch) || kin.bars_end(cells[at - 1].ch)) {
                    at -= 1;
                }
                (at == 1 && may_end(cur.len(), a.ch)).then_some(1)
            }
            [a, ..] if ja(a) && self.w + a.w_mm > room => {
                let last = cur.len() - 1;
                let c = &cur[last];
                (ja(c) && !(self.kinsoku && (kin.bars_end(c.ch) || kin.bars_start(a.ch)))
                    && self.joins_at(cur.len(), a.ch)
                    && may_end(last, c.ch)).then_some(0)
            }
            _ => None,
        }
    }
}

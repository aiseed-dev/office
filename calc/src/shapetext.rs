//! Text typed into a shape or text box on the sheet, as Euro-Office does it: with a shape
//! selected, typing (also through an input method) starts the text in the shape at once, and
//! a double click or Enter puts the caret in it. Esc or a click outside leaves it, and
//! everything typed is one step of Undo. While it is edited the text lives in the editor of
//! the `shape-text` prompt (no window is shown for it), so the caret, the selection and the
//! keys of any other field work in it. The runs (bold, colour, size ...) and the paragraph
//! looks of the text are kept in `ShapeEdit` beside the editor and written to the shape's
//! paragraphs (`SheetShape::paras`, ECMA-376 21.1.2.2.6) when the editing ends.

use crate::*;
use book::{HAlign, RichRun, ShapePara, SheetShape};

/// The text in a shape, one line for each paragraph (`a:p`, ECMA-376 21.1.2.2.6)
pub(crate) const KIND: &str = "shape-text";

/// A shape of the sheet: one made in the app (`shapes_new`) or one read from the file (`shapes`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShapeRef {
    New(usize),
    Read(usize),
}

/// The alignment and bullet one paragraph has of its own while the text is edited
type ParaLook = (Option<HAlign>, Option<Option<bool>>);

/// What goes with the editor of a shape's text
#[derive(Debug, Clone)]
pub(crate) struct ShapeEdit {
    pub target: ShapeRef,
    /// The text with the runs that differ from the look of the whole text (`shape_look`)
    pub rich: richedit::RichEdit,
    /// One entry for each line of the text
    pub paras: Vec<ParaLook>,
    /// The look the next letters typed take, after a button was pressed with no selection
    pub pending: Option<CellFormat>,
    /// The caret the pending look was set at (it is dropped when the caret moves)
    pub pending_at: usize,
    /// The vertical alignment set while the text was edited
    pub anchor: Option<book::TextAnchor>,
    /// The fields of the text (`a:fld`) by their place in the whole text (bytes): each is one
    /// unit that an edit keeps whole or takes away whole
    pub fields: Vec<book::ParaField>,
    /// Where the caret was when the text was last brought up to date
    pub last_caret: usize,
}

/// The number of line breaks in `t`
fn lines_in(t: &str) -> usize {
    t.matches('\n').count()
}

impl ShapeEdit {
    fn of(sp: &SheetShape, target: ShapeRef) -> ShapeEdit {
        let paras = sp.paras_or_plain();
        let mut runs: Vec<RichRun> = Vec::new();
        for (k, p) in paras.iter().enumerate() {
            if k > 0 {
                runs.push(RichRun { text: "\n".into(), ..Default::default() });
            }
            runs.extend(p.runs.iter().cloned());
        }
        let rich = if sp.rich().is_some() {
            richedit::RichEdit::from_runs(&runs)
        } else {
            richedit::RichEdit::plain(&book::paras_text(&paras))
        };
        let mut fields = Vec::new();
        let mut base = 0usize;
        for p in &paras {
            for f in &p.fields {
                fields.push(book::ParaField { at: base + f.at, len: f.len, xml: f.xml.clone() });
            }
            base += p.text().len() + 1;
        }
        ShapeEdit {
            target,
            rich,
            paras: paras.iter().map(|p| (p.align, p.bullet)).collect(),
            pending: None,
            pending_at: 0,
            anchor: None,
            fields,
            last_caret: 0,
        }
    }

    /// Makes the change from the text held to `now` keep every field whole: letters typed inside
    /// a field go after it, and a change that reaches a field takes all of it away. Returns the
    /// text to use and the caret when that is not `now`.
    pub(crate) fn guard(&mut self, now: &str) -> Option<(String, usize)> {
        let old = self.rich.text.clone();
        if old == now || self.fields.is_empty() {
            return None;
        }
        let mut p = 0;
        let (ob, nb) = (old.as_bytes(), now.as_bytes());
        while p < ob.len() && p < nb.len() && ob[p] == nb[p] {
            p += 1;
        }
        while !old.is_char_boundary(p) || !now.is_char_boundary(p) {
            p -= 1;
        }
        let mut sfx = 0;
        while sfx < ob.len() - p && sfx < nb.len() - p && ob[ob.len() - 1 - sfx] == nb[nb.len() - 1 - sfx] {
            sfx += 1;
        }
        while !old.is_char_boundary(old.len() - sfx) || !now.is_char_boundary(now.len() - sfx) {
            sfx -= 1;
        }
        let (mut a, mut b) = (p, old.len() - sfx);
        let added = now[p..now.len() - sfx].to_string();
        if a == b {
            if let Some(f) = self.fields.iter().find(|f| a > f.at && a < f.at + f.len) {
                a = f.at + f.len;
                b = a;
            }
        } else {
            loop {
                let before = (a, b);
                for f in &self.fields {
                    if f.at < b && f.at + f.len > a {
                        a = a.min(f.at);
                        b = b.max(f.at + f.len);
                    }
                }
                if (a, b) == before {
                    break;
                }
            }
        }
        let fixed = format!("{}{}{}", &old[..a], added, &old[b..]);
        self.fields.retain(|f| !(b > a && f.at >= a && f.at + f.len <= b));
        for f in &mut self.fields {
            if f.at >= b {
                f.at = f.at + added.len() - (b - a);
            }
        }
        (fixed != now).then_some((fixed, a + added.len()))
    }

    /// Brings the runs and the paragraph looks to the text the editor holds now; letters typed
    /// at the caret take the pending look
    pub(crate) fn sync(&mut self, now: &str, caret: usize, base: &CellFormat) {
        if self.rich.text == now {
            if self.pending.is_some() && self.pending_at != caret {
                self.pending = None;
            }
            return;
        }
        let old: Vec<char> = self.rich.text.chars().collect();
        let new: Vec<char> = now.chars().collect();
        let mut p = 0;
        while p < old.len() && p < new.len() && old[p] == new[p] {
            p += 1;
        }
        let mut s = 0;
        while s < old.len() - p && s < new.len() - p && old[old.len() - 1 - s] == new[new.len() - 1 - s] {
            s += 1;
        }
        let removed: String = old[p..old.len() - s].iter().collect();
        let added: String = new[p..new.len() - s].iter().collect();
        // The paragraph looks follow the line breaks that came or went: a new line takes the
        // look of the line it was made in
        let line = old[..p].iter().filter(|c| **c == '\n').count();
        let gone = lines_in(&removed);
        let came = lines_in(&added);
        if line < self.paras.len() {
            let at = line + 1;
            let end = (at + gone).min(self.paras.len());
            self.paras.drain(at..end);
            let like = self.paras[line];
            for _ in 0..came {
                self.paras.insert(at, like);
            }
        }
        self.paras.resize(lines_in(now) + 1, (None, None));
        self.rich.reconcile(now);
        if let Some(pf) = self.pending.take() {
            if !added.is_empty() {
                let (a, b) = (p, p + added.chars().count());
                let was = self.rich.look_at(a, base);
                self.rich.restyle(a, b, &was, &pf, base);
                self.pending = Some(pf);
                self.pending_at = caret;
            }
        }
    }

    /// The paragraphs the text has now
    pub(crate) fn to_paras(&self) -> Vec<ShapePara> {
        let runs: Vec<RichRun> = if self.rich.runs.is_empty() {
            vec![RichRun { text: self.rich.text.clone(), ..Default::default() }]
        } else {
            self.rich.runs.clone()
        };
        let mut out: Vec<ShapePara> = vec![ShapePara::default()];
        for r in runs {
            for (k, piece) in r.text.split('\n').enumerate() {
                if k > 0 {
                    out.push(ShapePara::default());
                }
                if piece.is_empty() {
                    continue;
                }
                let run = RichRun { text: piece.to_string(), ..r.clone() };
                let para = out.last_mut().unwrap();
                match para.runs.last_mut() {
                    Some(prev) if RichRun { text: String::new(), ..prev.clone() } == RichRun { text: String::new(), ..run.clone() } => {
                        prev.text.push_str(&run.text)
                    }
                    _ => para.runs.push(run),
                }
            }
        }
        for (p, (a, b)) in out.iter_mut().zip(&self.paras) {
            p.align = *a;
            p.bullet = *b;
        }
        let mut base = 0usize;
        for p in out.iter_mut() {
            let n = p.text().len();
            p.fields = self
                .fields
                .iter()
                .filter(|f| f.at >= base && f.at + f.len <= base + n)
                .map(|f| book::ParaField { at: f.at - base, len: f.len, xml: f.xml.clone() })
                .collect();
            base += n + 1;
        }
        out
    }
}

impl Calc {
    pub(crate) fn shape_by(&self, r: ShapeRef) -> Option<&SheetShape> {
        match r {
            ShapeRef::New(i) => self.sheet().shapes_new.get(i),
            ShapeRef::Read(i) => self.sheet().shapes.get(i),
        }
    }

    pub(crate) fn shape_by_mut(&mut self, r: ShapeRef) -> Option<&mut SheetShape> {
        match r {
            ShapeRef::New(i) => self.sheet_mut().shapes_new.get_mut(i),
            ShapeRef::Read(i) => self.sheet_mut().shapes.get_mut(i),
        }
    }

    /// The shape that takes text: the selected shape, made in the app or read from the file
    pub(crate) fn text_shape(&self) -> Option<ShapeRef> {
        let ok = |sp: &SheetShape| {
            // A line or a freehand stroke has no inside
            sp.points.is_empty() && !matches!(sp.kind.as_str(), "ink" | "marker" | "spark" | "line")
        };
        if let Some(i) = self.shape_sel {
            return self.sheet().shapes_new.get(i).filter(|sp| ok(sp)).map(|_| ShapeRef::New(i));
        }
        let i = self.rsel?;
        let sp = self.sheet().shapes.get(i)?;
        (ok(sp) && sp.read_chart == 0 && !sp.text_locked && self.rshape_reason(i).is_none()).then_some(ShapeRef::Read(i))
    }

    /// The text of a shape is being edited
    pub(crate) fn shape_text_active(&self) -> bool {
        matches!(&self.prompt, Some((k, _)) if *k == KIND)
    }

    /// The look of the text of a shape as a cell format: what the buttons show and change
    pub(crate) fn shape_look(sp: &SheetShape) -> CellFormat {
        let tf = &sp.text_fmt;
        CellFormat {
            bold: tf.bold,
            size_c: tf.size_pt.map(|p| (p * 100.0).round() as u32),
            color: tf.color.clone(),
            font: tf.font.clone(),
            strike: tf.strike,
            align: tf.align,
            valign: match tf.anchor {
                book::TextAnchor::Top => book::VAlign::Top,
                book::TextAnchor::Middle => book::VAlign::Middle,
                book::TextAnchor::Bottom => book::VAlign::Bottom,
            },
            ..Default::default()
        }
    }

    /// Starts the text of the selected shape, with the caret at the end. False when there is
    /// no such shape or something else has the keys.
    pub(crate) fn begin_shape_text(&mut self) -> bool {
        if self.shape_text_active() {
            return true;
        }
        if self.prompt.is_some() || self.form.is_some() || self.part_ro() || self.sheet().protected {
            return false;
        }
        if self.rsel.is_some() && self.shape_sel.is_none() {
            if let Some(i) = self.rsel {
                if self.sheet().shapes.get(i).is_some_and(|s| s.text_locked) {
                    self.status = ui::t!("read_shape_text_locked").into();
                    return false;
                }
            }
        }
        let Some(target) = self.text_shape() else { return false };
        let Some(sp) = self.shape_by(target) else { return false };
        let edit = ShapeEdit::of(sp, target);
        let cur = edit.rich.text.clone();
        self.shape_edit = Some(edit);
        *self.shape_hit.borrow_mut() = None;
        self.prompt = Some((KIND, Editor::new(&cur)));
        if let Some((_, ed)) = &mut self.prompt {
            ed.move_to(cur.len(), false);
        }
        self.status = ui::t!("text_set_shape_goes").into();
        true
    }

    /// A shape, picture or chart is selected: the keys belong to it and never reach a cell
    pub(crate) fn object_selected(&self) -> bool {
        self.shape_sel.is_some() || self.rsel.is_some() || self.img_sel.is_some()
    }

    /// Typing reaches a selected shape: its text starts, unless another field has the keys
    pub(crate) fn shape_takes_typing(&mut self) -> bool {
        if self.shape_text_active() {
            return true;
        }
        if self.file_page_field() || self.name_edit.is_some() || self.fn_dlg.is_some() || self.fn_args.is_some()
            || self.pick_filter.is_some() || self.dv_dlg.is_some() || self.macro_dlg.is_some() || self.sp_focus
            || self.filter_panel.is_some() || self.key_hint.is_some()
        {
            return false;
        }
        self.begin_shape_text()
    }

    /// Brings the runs of the text being edited up to the editor's text
    pub(crate) fn shape_sync(&mut self) {
        let Some((KIND, ed)) = &self.prompt else { return };
        let Some(edit) = &mut self.shape_edit else { return };
        let (mut text, mut caret) = (ed.text().to_string(), ed.cursor());
        // A field is one unit: a change that would cut it is turned into one that does not
        if ed.marked_range().is_none() {
            if let Some((fixed, at)) = edit.guard(&text) {
                let mut e2 = Editor::new(&fixed);
                e2.move_to(at.min(fixed.len()), false);
                if let Some((_, slot)) = &mut self.prompt {
                    *slot = e2;
                }
                (text, caret) = (fixed, at);
            }
        }
        let base = match edit.target {
            ShapeRef::New(i) => self.book.sheets[self.active].shapes_new.get(i),
            ShapeRef::Read(i) => self.book.sheets[self.active].shapes.get(i),
        }
        .map(Self::shape_look)
        .unwrap_or_default();
        edit.sync(&text, caret, &base);
        // The caret does not stay inside a field: it goes to the end of it when it came from the
        // left, to its start when it came from the right
        let inside = edit.fields.iter().find(|f| caret > f.at && caret < f.at + f.len).cloned();
        if let (Some(f), Some((_, ed))) = (inside, &mut self.prompt) {
            if ed.selection().is_empty() {
                let to = if caret > edit.last_caret { f.at + f.len } else { f.at };
                ed.move_to(to, false);
                edit.last_caret = to;
                return;
            }
        }
        edit.last_caret = caret;
    }

    /// The shape as the typed text would leave it, and the shape it replaces; None when the text
    /// is not being edited or nothing differs from the shape
    fn typed_shape(&mut self) -> Option<(ShapeRef, SheetShape)> {
        self.shape_sync();
        let edit = self.shape_edit.as_ref()?;
        let sp = self.shape_by(edit.target)?;
        let mut paras = edit.to_paras();
        // A paragraph whose look is the whole text's has none of its own
        for (p, _) in paras.iter_mut().zip(&edit.paras) {
            if p.align == Some(sp.text_fmt.align) {
                p.align = None;
            }
            if p.bullet == Some(sp.text_fmt.bullet) {
                p.bullet = None;
            }
        }
        let mut new = sp.clone();
        new.set_paras(paras);
        if let Some(a) = edit.anchor {
            new.text_fmt.anchor = a;
        }
        if new.text == sp.text && new.paras == sp.paras && new.text_fmt == sp.text_fmt {
            return None;
        }
        Some((edit.target, new))
    }

    /// Leaves the text: what was typed is written to the shape in one step of Undo
    pub(crate) fn finish_shape_text(&mut self) {
        if !self.shape_text_active() {
            return;
        }
        let typed = self.typed_shape();
        self.prompt = None;
        self.shape_edit = None;
        *self.shape_hit.borrow_mut() = None;
        if let Some((target, new)) = typed {
            self.checkpoint();
            if let Some(slot) = self.shape_by_mut(target) {
                *slot = new;
            }
            self.dirty = true;
        }
    }

    /// Takes what was typed into the shape's text since the caret went in into the shape, as one
    /// step of Undo, and keeps the caret where it is: the text goes on being edited. Every way
    /// of saving, printing and exporting calls this first, as it does for a cell being typed.
    pub(crate) fn settle_shape_text(&mut self) {
        let Some((target, new)) = self.typed_shape() else { return };
        self.checkpoint();
        if let Some(slot) = self.shape_by_mut(target) {
            *slot = new;
        }
        self.dirty = true;
    }

    /// The text of a shape holds something that is not in the shape yet
    pub(crate) fn shape_text_unsettled(&self) -> bool {
        let (Some(edit), Some((KIND, ed))) = (&self.shape_edit, &self.prompt) else { return false };
        self.shape_by(edit.target).is_some_and(|sp| {
            let shown: Vec<String> = sp.paras_or_plain().iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
            shown.join("\n") != ed.text()
        })
    }

    /// The model with the text being typed into a shape taken in, for a copy that is written
    /// while the typing goes on (the autorecover copy); no step of Undo is made
    pub(crate) fn book_with_typed_shape(&mut self) -> book::Book {
        let typed = self.typed_shape();
        let mut b = self.book.clone();
        if let (Some((target, new)), Some(s)) = (typed, b.sheets.get_mut(self.active)) {
            match target {
                ShapeRef::New(i) => {
                    if let Some(slot) = s.shapes_new.get_mut(i) {
                        *slot = new;
                    }
                }
                ShapeRef::Read(i) => {
                    if let Some(slot) = s.shapes.get_mut(i) {
                        *slot = new;
                    }
                }
            }
        }
        b
    }

    /// Enter in the text of a shape starts a new line
    pub(crate) fn shape_text_newline(&mut self) {
        if let Some((_, ed)) = &mut self.prompt {
            ed.insert("\n");
        }
    }

    /// The start and the end of the line the caret is in (byte positions)
    fn line_span(t: &str, at: usize) -> (usize, usize) {
        let s = t[..at].rfind('\n').map_or(0, |p| p + 1);
        let e = t[at..].find('\n').map_or(t.len(), |p| at + p);
        (s, e)
    }

    /// Home and End in the text of a shape go to the start and the end of the line
    pub(crate) fn shape_text_home_end(&mut self, end: bool, extend: bool) {
        if let Some((_, ed)) = &mut self.prompt {
            let (s, e) = Self::line_span(ed.text(), ed.cursor());
            ed.move_to(if end { e } else { s }, extend);
        }
    }

    /// Ctrl+Left and Ctrl+Right in the text of a shape: to the start of the previous word or the
    /// end of the next one (Shift extends the selection)
    pub(crate) fn shape_text_word(&mut self, right: bool, extend: bool) {
        let Some((_, ed)) = &mut self.prompt else { return };
        let t = ed.text().to_string();
        let mut at = ed.cursor().min(t.len());
        let word = |c: char| c.is_alphanumeric() || c == '_';
        if right {
            while let Some(c) = t[at..].chars().next().filter(|c| !word(*c)) {
                at += c.len_utf8();
            }
            while let Some(c) = t[at..].chars().next().filter(|c| word(*c)) {
                at += c.len_utf8();
            }
        } else {
            while let Some(c) = t[..at].chars().next_back().filter(|c| !word(*c)) {
                at -= c.len_utf8();
            }
            while let Some(c) = t[..at].chars().next_back().filter(|c| word(*c)) {
                at -= c.len_utf8();
            }
        }
        ed.move_to(at, extend);
    }

    /// Up and Down in the text of a shape keep the column of the caret
    pub(crate) fn shape_text_updown(&mut self, down: bool, extend: bool) {
        // By the lines the text is shown in (wrapped lines count), when the last frame has them
        let moved: Option<Option<usize>> = {
            let hit = self.shape_hit.borrow();
            match (hit.as_ref(), &self.prompt) {
                (Some(h), Some((_, ed))) => {
                    let wf = h.width();
                    Some(h.layout.caret(ed.cursor(), &wf).and_then(|(k, x)| {
                        let to = if down { k + 1 } else { k.checked_sub(1)? };
                        (to < h.layout.lines.len()).then(|| h.layout.byte_at(to, x, &wf))
                    }))
                }
                _ => None,
            }
        };
        let Some(moved) = moved else { return self.shape_text_updown_plain(down, extend) };
        match moved {
            Some(at) => {
                if let Some((_, ed)) = &mut self.prompt {
                    ed.move_to(at.min(ed.text().len()), extend);
                }
            }
            None => {
                // The first or last line: the caret goes to the start or the end of the text
                if let Some((_, ed)) = &mut self.prompt {
                    let to = if down { ed.text().len() } else { 0 };
                    ed.move_to(to, extend);
                }
            }
        }
    }

    fn shape_text_updown_plain(&mut self, down: bool, extend: bool) {
        if let Some((_, ed)) = &mut self.prompt {
            let t = ed.text().to_string();
            let at = ed.cursor().min(t.len());
            let (s, e) = Self::line_span(&t, at);
            let col = t[s..at].chars().count();
            let to = if down {
                if e >= t.len() {
                    t.len()
                } else {
                    let (s2, e2) = Self::line_span(&t, e + 1);
                    s2 + t[s2..e2].chars().take(col).map(char::len_utf8).sum::<usize>()
                }
            } else if s == 0 {
                0
            } else {
                let (s2, e2) = Self::line_span(&t, s - 1);
                s2 + t[s2..e2].chars().take(col).map(char::len_utf8).sum::<usize>()
            };
            ed.move_to(to, extend);
        }
    }

    /// The look a shape of the gallery has in Euro-Office: filled with accent 1, an outline
    /// of its darker shade, the text in the light colour, centred both ways
    pub(crate) fn default_shape_look(sp: &mut book::SheetShape) {
        sp.fill = Some("4472C4".into());
        sp.line = Some("2F528F".into());
        sp.text_fmt.color = Some("FFFFFF".into());
        sp.text_fmt.align = book::HAlign::Center;
        sp.text_fmt.anchor = book::TextAnchor::Middle;
    }

    /// The look at the caret, or at the start of the selection, of the text being edited; for a
    /// shape that is only selected, the look of the whole text. None when no shape takes the buttons.
    pub(crate) fn shape_look_now(&mut self) -> Option<CellFormat> {
        self.shape_sync();
        self.shape_look_peek()
    }

    /// The same as `shape_look_now` for a place that only looks (the text is up to date: the
    /// frame starts with `shape_sync`)
    pub(crate) fn shape_look_peek(&self) -> Option<CellFormat> {
        if let (true, Some(edit), Some((_, ed))) = (self.shape_text_active(), &self.shape_edit, &self.prompt) {
            let base = Self::shape_look(self.shape_by(edit.target)?);
            if let Some(p) = &edit.pending {
                return Some(p.clone());
            }
            let at = ed.selection().start.min(ed.text().len());
            let i = ed.text()[..at].chars().count();
            // At the start of a line the letter after the caret decides, elsewhere the one before
            let i = if i > 0 && !ed.has_selection() { i - 1 } else { i };
            let mut l = edit.rich.look_at(i, &base);
            let line = ed.text()[..at].matches('\n').count();
            if let Some(a) = edit.paras.get(line).and_then(|p| p.0) {
                l.align = a;
            }
            return Some(l);
        }
        let t = self.text_shape()?;
        let sp = self.shape_by(t)?;
        let mut l = Self::shape_look(sp);
        // Italic and underline live in the runs: the whole text has them when every run does
        if let Some(p) = sp.rich() {
            let runs: Vec<&RichRun> = p.iter().flat_map(|p| p.runs.iter()).collect();
            l.italic = !runs.is_empty() && runs.iter().all(|r| r.italic == Some(true));
            l.underline = !runs.is_empty() && runs.iter().all(|r| r.underline == Some(true));
        }
        Some(l)
    }

    /// The buttons of the Home tab act on the text of the selected shape: font, size, bold,
    /// italic, underline, strikethrough, colour and alignment. While the text is edited they
    /// act on the selected letters (or, with no selection, on what is typed next); otherwise on
    /// the whole text. Returns whether a shape took the change.
    pub(crate) fn shape_fmt(&mut self, f: &dyn Fn(&mut CellFormat)) -> bool {
        if self.shape_text_active() {
            return self.shape_fmt_editing(f);
        }
        let Some(target) = self.text_shape() else { return false };
        let Some(sp) = self.shape_by(target).cloned() else { return false };
        let before = self.shape_look_now().unwrap_or_default();
        let mut after = before.clone();
        f(&mut after);
        if before == after {
            return true;
        }
        let mut new = sp;
        let tf = &mut new.text_fmt;
        tf.bold = after.bold;
        tf.size_pt = after.size_c.map(|c| c as f32 / 100.0);
        tf.color = after.color.clone();
        tf.font = after.font.clone();
        tf.strike = after.strike;
        tf.align = after.align;
        tf.anchor = match after.valign {
            book::VAlign::Top => book::TextAnchor::Top,
            book::VAlign::Middle => book::TextAnchor::Middle,
            _ => book::TextAnchor::Bottom,
        };
        // The runs that said their own value of what changed follow the whole text again; italic
        // and underline are in the runs only
        let mut paras = new.paras_or_plain();
        for p in &mut paras {
            if after.align != before.align {
                p.align = None;
            }
            for r in &mut p.runs {
                if after.bold != before.bold { r.bold = None }
                if after.strike != before.strike { r.strike = None }
                if after.size_c != before.size_c { r.size_pt = None }
                if after.font != before.font { r.font = None }
                if after.color != before.color { r.color = None }
                if after.italic != before.italic { r.italic = after.italic.then_some(true) }
                if after.underline != before.underline { r.underline = after.underline.then_some(true) }
            }
        }
        if new.text.is_some() {
            new.set_paras(paras);
        }
        self.checkpoint();
        if let Some(slot) = self.shape_by_mut(target) {
            *slot = new;
        }
        self.dirty = true;
        true
    }

    fn shape_fmt_editing(&mut self, f: &dyn Fn(&mut CellFormat)) -> bool {
        self.shape_sync();
        let Some(look) = self.shape_look_now() else { return true };
        let Some(edit) = &self.shape_edit else { return true };
        let target = edit.target;
        let Some(sp) = self.shape_by(target) else { return true };
        let base = Self::shape_look(sp);
        let Some((_, ed)) = &self.prompt else { return true };
        let (sel, text, caret) = (ed.selection(), ed.text().to_string(), ed.cursor());
        let mut new = look.clone();
        f(&mut new);
        if new == look {
            return true;
        }
        let rich_attrs = |x: &CellFormat| (x.bold, x.italic, x.underline, x.strike, x.size_c, x.font.clone(), x.color.clone());
        let line_of = |at: usize| text[..at.min(text.len())].matches('\n').count();
        let Some(edit) = &mut self.shape_edit else { return true };
        if rich_attrs(&look) != rich_attrs(&new) {
            if sel.start < sel.end {
                let a = text[..sel.start].chars().count();
                let b = text[..sel.end].chars().count();
                edit.rich.restyle(a, b, &look, &new, &base);
            } else {
                edit.pending = Some(new.clone());
                edit.pending_at = caret;
            }
        }
        if new.align != look.align {
            for k in line_of(sel.start)..=line_of(sel.end) {
                if let Some(p) = edit.paras.get_mut(k) {
                    p.0 = Some(new.align);
                }
            }
        }
        if new.valign != look.valign {
            edit.anchor = Some(match new.valign {
                book::VAlign::Top => book::TextAnchor::Top,
                book::VAlign::Middle => book::TextAnchor::Middle,
                _ => book::TextAnchor::Bottom,
            });
        }
        self.dirty = true;
        true
    }
}

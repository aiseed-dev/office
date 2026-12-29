//! Text typed into a shape (Euro-Office: double click on a shape, Enter, or just typing while
//! it is selected; Esc or a click outside leaves). The text is the shape's own (`look.text`), so
//! it is drawn at once, saved as `wps:txbx` and is one run of typing in Undo.

use crate::*;
use book::RichRun;

impl Writer {
    /// Starts typing in shape `i`. The caret goes to the end of its text
    pub(crate) fn shape_text_begin(&mut self, i: usize) -> bool {
        if self.view_only || i >= self.doc.shapes.len() || self.code.is_some() {
            return false;
        }
        let text = self.doc.shapes[i].look.text.clone().unwrap_or_default();
        self.shape_ed = Editor::new(&text);
        let end = self.shape_ed.text().len();
        self.shape_ed.move_to(end, false);
        self.shape_text = Some(i);
        // (what is typed now is a step of its own)
        self.typing_run = false;
        self.box_text = false;
        self.shape_drag = None;
        true
    }

    /// The XML of a drawing of the file that may hold a text box: the `i`-th one that stands on a
    /// paragraph, or the `i`-th one in the line
    pub(crate) fn box_xml(&self, kind: paper::BoxKind, i: usize) -> Option<String> {
        match kind {
            paper::BoxKind::Anchor => self.doc.drawing_anchors().get(i).cloned(),
            paper::BoxKind::Inline => self.doc.inline_shape_xml(i),
            _ => None,
        }
    }

    /// Changes the text or the look of the text of a text box of the file
    pub(crate) fn box_edit(&mut self, kind: paper::BoxKind, i: usize, e: &typeset::DrawingEdit) -> bool {
        match kind {
            paper::BoxKind::Anchor => self.doc.edit_drawing(i, e),
            paper::BoxKind::Inline => self.doc.edit_inline_text(i, e),
            _ => false,
        }
    }

    /// Whether the text box `i` of this kind is being typed in
    pub(crate) fn typing_in_box(&self, kind: paper::BoxKind, i: usize) -> bool {
        self.box_text && self.shape_text == Some(i) && self.box_kind == kind
    }

    /// Starts typing in the text box of the drawing `i` (a text box that a docx has, picked on
    /// the page, on a paragraph or in the line); the caret goes to the end of its text. Paragraph and run formats, tables and the
    /// copy for older readers stay as the file has them (`typeset::edited_text_box`)
    pub(crate) fn box_text_begin(&mut self, kind: paper::BoxKind, i: usize) -> bool {
        if self.view_only || self.code.is_some() || !self.draw_grp.is_empty() {
            return false;
        }
        let Some(a) = self.box_xml(kind, i) else { return false };
        if a.contains("<wpg:wgp") {
            return false;
        }
        let Some(lines) = typeset::text_box_lines(&a) else { return false };
        self.shape_ed = Editor::new(&lines.join("\n"));
        let end = self.shape_ed.text().len();
        self.shape_ed.move_to(end, false);
        self.shape_text = Some(i);
        self.typing_run = false;
        self.box_text = true;
        self.box_kind = kind;
        self.draw_drag = None;
        true
    }

    /// Leaves the text of the shape; the shape stays selected
    pub(crate) fn shape_text_end(&mut self) -> bool {
        self.shape_text.take().is_some()
    }

    /// The typed text goes into the shape and the page is drawn again
    pub(crate) fn shape_text_edited(&mut self, i: usize) {
        if self.box_text {
            let t = self.shape_ed.text().to_string();
            let at = self.shape_ed.last_splice().map(|s| t[..s.start.min(t.len())].chars().count());
            self.box_edit(self.box_kind, i, &typeset::DrawingEdit { text: Some(t.clone()), at, ..Default::default() });
            // (the paragraphs of two cells are not joined: the text is the one the box has)
            if let Some(now) = self.box_xml(self.box_kind, i).and_then(|a| typeset::text_box_lines(&a)).map(|l| l.join("\n")).filter(|n| *n != t) {
                let to = self.shape_ed.cursor().min(now.len());
                self.shape_ed = Editor::new(&now);
                self.shape_ed.move_to((0..=to).rev().find(|k| now.is_char_boundary(*k)).unwrap_or(0), false);
            }
            self.dirty = true;
            self.relayout_keep();
            return;
        }
        let Some(sp) = self.doc.shapes.get_mut(i) else {
            self.shape_text = None;
            return;
        };
        let t = self.shape_ed.text().to_string();
        let old = sp.look.text.clone().unwrap_or_default();
        if old != t {
            // The runs follow the edit: what is typed takes the look of the letter before it
            let mut flat = Flat::of(&sp.look);
            flat.edit(&old, &t, self.shape_ed.last_splice().map(|s| t[..s.start.min(t.len())].chars().count()));
            sp.look.set_paras(flat.paras());
            if t.is_empty() {
                sp.look.text = None;
            }
        }
        self.dirty = true;
        self.relayout_keep();
    }
}

impl Writer {
    /// The look the character buttons show for the text being typed in a shape: the look of the
    /// letter at the caret (the start of the selection). A text box of a file has no such look here
    pub(crate) fn shape_run(&self) -> Option<typeset::Run> {
        if self.box_text {
            // The look of the letter before the caret (the first letter of the selection)
            let (lay, _) = self.box_layout()?;
            let at = self.shape_ed.selection().start;
            let back = if self.shape_ed.has_selection() { 0 } else { 1 };
            let mut found = None;
            for l in &lay.lines {
                for sg in &l.segs {
                    if sg.byte0 + back <= at && at < sg.byte0 + sg.text.len() + back {
                        found = Some(&sg.look);
                    }
                }
            }
            let look = found.or_else(|| lay.lines.first().and_then(|l| l.segs.first()).map(|s| &s.look))?;
            return Some(run_of(look));
        }
        let sp = &self.doc.shapes.get(self.shape_text?)?.look;
        let flat = Flat::of(sp);
        let at = self.shape_ed.selection().start;
        let ci = flat.char_index(at).saturating_sub(if self.shape_ed.has_selection() { 0 } else { 1 });
        let r = flat.chars.get(ci).map(|c| c.1.clone()).unwrap_or_default();
        Some(run_of(&book::RunLook::of(&sp.text_fmt, &r)))
    }

    /// A character button pressed while text is typed in a shape: the look of the selected letters
    /// (all of the text when nothing is selected) changes, in one step of Undo
    pub(crate) fn shape_fmt_apply(&mut self, f: &dyn Fn(&mut typeset::Run)) {
        if self.box_text {
            self.box_fmt_apply(f);
            return;
        }
        let Some(i) = self.shape_text.filter(|_| !self.box_text) else { return };
        self.checkpoint_always();
        let sel = self.shape_ed.selection();
        let sp = &mut self.doc.shapes[i].look;
        let mut flat = Flat::of(sp);
        let whole = sel.is_empty();
        let (a, b) = if whole { (0, flat.chars.len()) } else { (flat.char_index(sel.start), flat.char_index(sel.end)) };
        let tf = sp.text_fmt.clone();
        for c in flat.chars[a..b].iter_mut().filter(|c| c.0 != '\n') {
            let mut r = run_of(&book::RunLook::of(&tf, &c.1));
            f(&mut r);
            c.1 = RichRun {
                text: String::new(),
                font: r.font,
                size_pt: r.size_pt,
                bold: Some(r.fmt.bold),
                italic: Some(r.fmt.italic),
                color: r.fmt.color,
                vert: None,
                underline: Some(r.fmt.underline),
                strike: Some(r.fmt.strike),
            };
        }
        if whole {
            // what is typed later follows the whole shape
            let mut r = run_of(&book::RunLook::of(&tf, &RichRun::default()));
            f(&mut r);
            let t = &mut sp.text_fmt;
            t.size_pt = r.size_pt;
            t.font = r.font;
            t.bold = r.fmt.bold;
            t.strike = r.fmt.strike;
            t.color = r.fmt.color;
        }
        sp.set_paras(flat.paras());
        self.dirty = true;
        self.relayout_keep();
    }

    /// The paragraph of the text box being typed in that the caret stands in (the rulers and the
    /// paragraph panel show it); `None` when no text box of a file is being typed in
    pub(crate) fn box_para_at_caret(&self) -> Option<typeset::Paragraph> {
        if !self.box_text || self.shape_text.is_none() {
            return None;
        }
        let (_, blocks) = self.box_shape()?;
        let t = self.shape_ed.text();
        let k = box_paragraph_at(&t[..self.shape_ed.cursor().min(t.len())]);
        box_paragraphs(&blocks).get(k).map(|p| (*p).clone())
    }

    /// The text area of the text box being typed in for the horizontal ruler: the box's left edge
    /// on the roll (mm), its width, and the insets at the left and the right
    pub(crate) fn box_ruler(&self) -> Option<(f32, f32, f32, f32)> {
        if !self.box_text {
            return None;
        }
        let g = self.shape_text_geom()?;
        let look = self.shape_look()?;
        let (l, r, _, _) = look.text_ins_mm(g.rect[2], g.rect[3]);
        Some((g.rect[0], g.rect[2], l, r))
    }

    /// The alignment of the paragraph at the caret
    pub(crate) fn shape_align(&self) -> Option<Align> {
        if self.box_text {
            let (_, blocks) = self.box_shape()?;
            let k = box_paragraph_at(&self.shape_ed.text()[..self.shape_ed.cursor().min(self.shape_ed.text().len())]);
            return box_paragraphs(&blocks).get(k).map(|p| p.align);
        }
        let sp = &self.doc.shapes.get(self.shape_text?)?.look;
        let flat = Flat::of(sp);
        let k = flat.para_of(self.shape_ed.cursor());
        let a = flat.para_props.get(k).and_then(|p| p.0).unwrap_or(sp.text_fmt.align);
        Some(match a {
            book::HAlign::Center => Align::Center,
            book::HAlign::Right => Align::Right,
            _ => Align::Left,
        })
    }

    /// An alignment button: the paragraphs the selection touches (all of them when nothing is selected)
    pub(crate) fn shape_set_align(&mut self, a: Align) {
        if self.box_text {
            let word = match a {
                Align::Center => "center",
                Align::Right => "right",
                Align::Justify | Align::Distribute => "both",
                _ => "left",
            };
            let sel = self.shape_ed.selection();
            let t = self.shape_ed.text().to_string();
            let (from, to) = (char_at(&t, sel.start), char_at(&t, sel.end));
            self.box_format(typeset::BoxFormat { from, to, runs: Vec::new(), align: Some(word), list: None });
            return;
        }
        let (Some(i), false) = (self.shape_text, self.box_text) else { return };
        self.checkpoint_always();
        let sel = self.shape_ed.selection();
        let sp = &mut self.doc.shapes[i].look;
        let mut flat = Flat::of(sp);
        let al = match a {
            Align::Center => book::HAlign::Center,
            Align::Right => book::HAlign::Right,
            _ => book::HAlign::Left,
        };
        let n = flat.para_props.len();
        let (p0, p1) = if sel.is_empty() { (0, n) } else { (flat.para_of(sel.start), flat.para_of(sel.end) + 1) };
        for p in &mut flat.para_props[p0..p1.min(n)] {
            p.0 = Some(al);
        }
        if sel.is_empty() {
            sp.text_fmt.align = al;
        }
        sp.set_paras(flat.paras());
        self.dirty = true;
        self.relayout_keep();
    }
}

/// The number of the letter that starts at byte `at` of `t`
fn char_at(t: &str, at: usize) -> usize {
    t.char_indices().take_while(|(i, _)| *i < at).count()
}

/// The paragraph (counted from 0) that ends the text `before`: the number of its line feeds
fn box_paragraph_at(before: &str) -> usize {
    before.matches('\n').count()
}

/// The paragraphs of the blocks of a text box in the order of the file: a table's cells row by
/// row, the paragraphs of a cell in turn
fn box_paragraphs(blocks: &[typeset::Block]) -> Vec<&typeset::Paragraph> {
    let mut v = Vec::new();
    for b in blocks {
        match b {
            typeset::Block::Para(p) => v.push(p),
            typeset::Block::Table(t) => {
                for p in t.rows.iter().flatten().flat_map(|c| c.paragraphs.iter()) {
                    v.push(p);
                }
            }
        }
    }
    v
}

impl Writer {
    /// A button pressed on the text of a text box of a file: the letters of the selection (the
    /// word at the caret when nothing is selected) take what the button changes. Only the runs
    /// and paragraph properties the button changes are written (ECMA-376 17.3.2), in one step
    /// of Undo
    pub(crate) fn box_fmt_apply(&mut self, f: &dyn Fn(&mut typeset::Run)) {
        let Some((lay, text)) = self.box_layout() else { return };
        let sel = self.shape_ed.selection();
        let (a, b) = if sel.is_empty() {
            match crate::fmtscope::eo_word(&text, sel.start) {
                Some(w) => (w.start, w.end),
                None => return,
            }
        } else {
            (sel.start, sel.end)
        };
        // The looks the letters have now, letter by letter
        let mut looks: Vec<(usize, &book::RunLook)> = Vec::new();
        for l in &lay.lines {
            for sg in &l.segs {
                if sg.byte0 >= a && sg.byte0 < b {
                    looks.push((sg.byte0, &sg.look));
                }
            }
        }
        // Stretches of letters with one look each
        let mut groups: Vec<(usize, usize, book::RunLook)> = Vec::new();
        for (at, look) in looks {
            let end = at + text[at..].chars().next().map_or(1, char::len_utf8);
            match groups.last_mut() {
                Some(g) if g.1 == at && g.2 == *look => g.1 = end,
                _ => groups.push((at, end, look.clone())),
            }
        }
        let mut jobs: Vec<typeset::BoxFormat> = Vec::new();
        for (s, e, look) in groups {
            let before = run_of(&look);
            let mut after = before.clone();
            f(&mut after);
            let mut runs = Vec::new();
            if after.fmt.bold != before.fmt.bold {
                runs.push(typeset::RunChange::Bold(after.fmt.bold));
            }
            if after.fmt.italic != before.fmt.italic {
                runs.push(typeset::RunChange::Italic(after.fmt.italic));
            }
            if after.fmt.underline != before.fmt.underline {
                runs.push(typeset::RunChange::Underline(after.fmt.underline));
            }
            if after.fmt.strike != before.fmt.strike {
                runs.push(typeset::RunChange::Strike(after.fmt.strike));
            }
            if after.size_pt != before.size_pt {
                if let Some(pt) = after.size_pt {
                    runs.push(typeset::RunChange::Size(pt));
                }
            }
            if after.font != before.font {
                if let Some(n) = after.font.clone() {
                    runs.push(typeset::RunChange::Font(n));
                }
            }
            if after.fmt.color != before.fmt.color {
                runs.push(typeset::RunChange::Color(after.fmt.color.clone()));
            }
            if !runs.is_empty() {
                jobs.push(typeset::BoxFormat { from: char_at(&text, s), to: char_at(&text, e), runs, align: None, list: None });
            }
        }
        if jobs.is_empty() {
            return;
        }
        self.checkpoint_always();
        for j in jobs {
            self.box_format_now(j);
        }
        self.dirty = true;
        self.relayout_keep();
    }

    /// One change of a text box's text, with its own step of Undo
    fn box_format(&mut self, f: typeset::BoxFormat) {
        self.checkpoint_always();
        self.box_format_now(f);
        self.dirty = true;
        self.relayout_keep();
    }

    fn box_format_now(&mut self, f: typeset::BoxFormat) {
        let Some(i) = self.shape_text else { return };
        self.box_edit(self.box_kind, i, &typeset::DrawingEdit { format: Some(f), ..Default::default() });
    }
}

fn run_of(l: &book::RunLook) -> typeset::Run {
    let mut r = typeset::Run { text: String::new(), size_pt: Some(l.size_pt), font: l.font.clone(), fmt: Default::default() };
    r.fmt.bold = l.bold;
    r.fmt.italic = l.italic;
    r.fmt.underline = l.underline;
    r.fmt.strike = l.strike;
    r.fmt.color = l.color.clone();
    r
}

type ParaProps = (Option<book::HAlign>, Option<Option<bool>>);

/// The text of a shape letter by letter, each with the look of its run (`text` of the run empty),
/// and the properties of each paragraph, so that an edit can be made on letters and the runs
/// made again from them
struct Flat {
    chars: Vec<(char, RichRun)>,
    para_props: Vec<ParaProps>,
}

impl Flat {
    fn of(sp: &book::SheetShape) -> Flat {
        let mut chars = Vec::new();
        let mut para_props = Vec::new();
        for (k, p) in sp.paras_or_plain().iter().enumerate() {
            if k > 0 {
                let look = chars.last().map(|c: &(char, RichRun)| c.1.clone()).unwrap_or_default();
                chars.push(('\n', look));
            }
            para_props.push((p.align, p.bullet));
            for r in &p.runs {
                let props = RichRun { text: String::new(), ..r.clone() };
                chars.extend(r.text.chars().map(|c| (c, props.clone())));
            }
        }
        if para_props.is_empty() {
            para_props.push((None, None));
        }
        Flat { chars, para_props }
    }

    fn text(&self) -> String {
        self.chars.iter().map(|c| c.0).collect()
    }

    /// The number of the letter that starts at byte `at`
    fn char_index(&self, at: usize) -> usize {
        let mut b = 0;
        for (i, c) in self.chars.iter().enumerate() {
            if b >= at {
                return i;
            }
            b += c.0.len_utf8();
        }
        self.chars.len()
    }

    /// The paragraph the byte `at` is in
    fn para_of(&self, at: usize) -> usize {
        let i = self.char_index(at);
        self.chars[..i].iter().filter(|c| c.0 == '\n').count()
    }

    /// Makes the letters spell `new` after `old` was edited into it: the changed middle replaces
    /// the old middle, and takes the look of the letter before it. `at` is the letter where the
    /// change begins, when it is known
    fn edit(&mut self, old: &str, new: &str, at: Option<usize>) {
        if self.text() != old {
            *self = Flat::of(&book::SheetShape { text: Some(new.to_string()), ..Default::default() });
            return;
        }
        let (o, n): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        let pre = o.iter().zip(&n).take_while(|(a, b)| a == b).count().min(at.unwrap_or(usize::MAX));
        let suf = o[pre..].iter().rev().zip(n[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
        let look = if pre > 0 { self.chars[pre - 1].1.clone() } else { self.chars.first().map(|c| c.1.clone()).unwrap_or_default() };
        let para = self.chars[..pre].iter().filter(|c| c.0 == '\n').count();
        let gone = self.chars[pre..o.len() - suf].iter().filter(|c| c.0 == '\n').count();
        let (a, b) = (para + 1, (para + 1 + gone).min(self.para_props.len()));
        self.para_props.drain(a..b);
        let mut cur = para;
        let mut at = pre;
        self.chars.drain(pre..o.len() - suf);
        for &c in &n[pre..n.len() - suf] {
            self.chars.insert(at, (c, look.clone()));
            at += 1;
            if c == '\n' {
                let props = self.para_props.get(cur).copied().unwrap_or((None, None));
                self.para_props.insert(cur + 1, props);
                cur += 1;
            }
        }
        if self.para_props.is_empty() {
            self.para_props.push((None, None));
        }
    }

    fn paras(&self) -> Vec<book::ShapePara> {
        let mut out = Vec::new();
        let mut k = 0;
        for line in self.chars.split(|c| c.0 == '\n') {
            let mut para = book::ShapePara::default();
            if let Some(p) = self.para_props.get(k) {
                para.align = p.0;
                para.bullet = p.1;
            }
            for (c, props) in line {
                match para.runs.last_mut() {
                    Some(r) if RichRun { text: String::new(), ..r.clone() } == *props => r.text.push(*c),
                    _ => para.runs.push(RichRun { text: c.to_string(), ..props.clone() }),
                }
            }
            out.push(para);
            k += 1;
        }
        out
    }
}

/// Where the text typed into a shape stands on the roll: the box of the shape (mm, as
/// `drawing_rect`) and the lines the paper sets the text in
pub(crate) struct ShapeTextGeom {
    pub(crate) rect: [f32; 4],
    pub(crate) lay: paper::grid::ShapeTextLayout,
}

impl Writer {
    /// The place and the lines of the text being typed (`shape_ed`), the same lines the paper
    /// draws (`paper::grid::shape_text_layout`)
    pub(crate) fn shape_text_geom(&self) -> Option<ShapeTextGeom> {
        let i = self.shape_text?;
        let text = self.shape_ed.text();
        if !self.box_text {
            let sp = self.doc.shapes.get(i)?;
            let oy = self.page_top(sp.page);
            let lay = paper::grid::shape_text_layout_with(&sp.look, text, sp.w_mm, sp.h_mm, 1.0, &*self.shape_adv());
            return Some(ShapeTextGeom { rect: [sp.x_mm, sp.y_mm + oy, sp.w_mm, sp.h_mm], lay });
        }
        let b = self.box_of((self.box_kind, i))?;
        let rect = self.drawing_rect(b);
        // The look the paper gives the text of this box
        let look = self.box_drawn().map(|d| d.look.clone()).unwrap_or_default();
        // The text box of a file whose content the document read is laid out as the body is, and
        // the editor takes its lines from that layout
        if let Some((lay, _)) = self.box_layout() {
            return Some(ShapeTextGeom { rect, lay });
        }
        let lay = paper::grid::shape_text_layout_with(&look, text, b.w_mm, b.h_mm, 1.0, &*self.shape_adv());
        Some(ShapeTextGeom { rect, lay })
    }

    /// The drawing of the text box being typed in, as the page draws it, and the blocks of its
    /// content
    fn box_shape(&self) -> Option<(&typeset::DocShape, std::sync::Arc<Vec<typeset::Block>>)> {
        let d = self.box_drawn()?;
        Some((d, d.boxed.clone()?))
    }

    /// The drawing the page has where the text box being typed in stands
    fn box_drawn(&self) -> Option<&typeset::DocShape> {
        if !self.box_text {
            return None;
        }
        let [x, y, w, _] = self.drawing_rect(self.box_of((self.box_kind, self.shape_text?))?);
        self.foreign.iter().find(|d| {
            let top = self.page_top(d.page);
            (d.x_mm - x).abs() < 1.0 && (d.y_mm + top - y).abs() < 1.0 && (d.w_mm - w).abs() < 1.0
        })
    }

    /// The lines the page draws for the text box being typed in, when they spell the text the
    /// editor holds
    fn box_layout(&self) -> Option<(paper::grid::ShapeTextLayout, String)> {
        let (d, blocks) = self.box_shape()?;
        let src = self.page_src.as_ref()?;
        let (lay, text) = paper::text_box_layout(&src.doc, &src.font, d, &blocks)?;
        (text == self.shape_ed.text()).then_some((lay, text))
    }

    /// The look the text being typed is drawn with (a shape's own, or that of the text box's drawing)
    fn shape_look(&self) -> Option<book::SheetShape> {
        let i = self.shape_text?;
        if !self.box_text {
            return Some(self.doc.shapes.get(i)?.look.clone());
        }
        self.box_drawn().map(|d| d.look.clone())
    }

    /// The width of a letter as the paper draws it: the advance of the face of the page, and the
    /// width the layout counts with when the face has no glyph for it
    fn shape_adv<'a>(&'a self) -> Box<dyn Fn(&book::RunLook, char) -> f32 + 'a> {
        let faces = self.pic_faces.as_ref();
        let src = self.page_src.as_ref();
        let text = self.shape_ed.text().to_string();
        let memo = std::cell::RefCell::new(std::collections::HashMap::<(Option<String>, bool, bool), usize>::new());
        let names: Vec<&str> = src.map_or_else(Vec::new, |s| s.font_names());
        let main_palt = self.screen_palt(None);
        Box::new(move |l: &book::RunLook, c: char| {
            if c == book::LINE_BREAK {
                return 0.0;
            }
            let face = *memo
                .borrow_mut()
                .entry((l.font.clone(), l.bold, l.italic))
                .or_insert_with(|| src.map_or(0, |s| s.shape_face(l.font.as_deref(), l.bold, l.italic, &text)));
            let palt = names.get(face).is_some_and(|n| typeset::font::has_palt_mark(n)) || (face == 0 && main_palt);
            let em = faces.and_then(|f| f.advance_em(face, c, palt)).unwrap_or(if c.is_ascii() { 0.55 } else { 1.0 });
            em * l.drawn().0 * 25.4 / 72.0
        })
    }

    /// The colour (RRGGBB) of the caret in a shape: the colour of the letter it stands in, or
    /// black or white by the fill behind it when the text names none
    pub(crate) fn shape_caret_rgb(&self) -> Option<u32> {
        let look = self.shape_look()?;
        let g = self.shape_text_geom()?;
        let at = self.shape_ed.cursor();
        let (k, _) = g.lay.caret(at, &*self.shape_adv())?;
        let l = &g.lay.lines[k];
        let named = l
            .segs
            .iter()
            .find(|s| at > s.byte0 && at <= s.byte0 + s.text.len())
            .or(l.segs.first())
            .and_then(|s| s.look.color.clone())
            .or(look.text_fmt.color.clone());
        if let Some(c) = named.and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok()) {
            return Some(c);
        }
        let fill = look.fill.as_deref().and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok());
        Some(match fill {
            Some(f) => {
                let lum = 0.299 * ((f >> 16) & 255) as f32 + 0.587 * ((f >> 8) & 255) as f32 + 0.114 * (f & 255) as f32;
                if lum < 140.0 { 0xFFFFFF } else { 0x000000 }
            }
            None => 0x000000,
        })
    }

    /// The caret of the text typed in a shape: x, the baseline (mm on the roll) and the size of
    /// the letters (pt)
    pub(crate) fn shape_caret_xy(&self) -> Option<(f32, f32, f32)> {
        let g = self.shape_text_geom()?;
        let (k, x) = g.lay.caret(self.shape_ed.cursor(), &*self.shape_adv())?;
        let l = &g.lay.lines[k];
        let at = self.shape_ed.cursor();
        let pt = l.segs.iter().find(|s| at > s.byte0 && at <= s.byte0 + s.text.len()).or(l.segs.first()).map_or(g.lay.pt, |s| s.look.size_pt);
        Some((g.rect[0] + x, g.rect[1] + l.base_mm, pt))
    }

    /// The rectangles (mm on the roll) of the selected part of the text of a shape, one for each line
    pub(crate) fn shape_sel_rects(&self) -> Vec<[f32; 4]> {
        self.shape_range_rects(self.shape_ed.selection())
    }

    /// The same for the text being composed with an input method (drawn underlined)
    pub(crate) fn shape_marked_rects(&self) -> Vec<[f32; 4]> {
        self.shape_ed.marked_range().map(|r| self.shape_range_rects(r)).unwrap_or_default()
    }

    fn shape_range_rects(&self, sel: std::ops::Range<usize>) -> Vec<[f32; 4]> {
        let Some(g) = self.shape_text_geom().filter(|_| !sel.is_empty()) else { return Vec::new() };
        g.lay
            .range_rects(sel.start, sel.end, &*self.shape_adv())
            .into_iter()
            .map(|[x, y, w, h]| [g.rect[0] + x, g.rect[1] + y, w, h])
            .collect()
    }

    /// The byte of the typed text at a point of the roll (mm); `None` when the point is not
    /// over the shape
    fn shape_byte_at(&self, x_mm: f32, y_mm: f32) -> Option<usize> {
        let g = self.shape_text_geom()?;
        let k = g.lay.line_at_point(x_mm - g.rect[0], y_mm - g.rect[1]);
        Some(g.lay.byte_at(k, x_mm - g.rect[0], &*self.shape_adv()))
    }

    /// A press (or a drag with `extend`) at a point of the roll while text is typed in a shape:
    /// the caret goes there. True when the point is over the shape
    pub(crate) fn shape_text_point(&mut self, x_mm: f32, y_mm: f32, extend: bool, strict: bool) -> bool {
        let Some(g) = self.shape_text_geom() else { return false };
        let [x, y, w, h] = g.rect;
        if strict && !(x_mm >= x && x_mm <= x + w && y_mm >= y && y_mm <= y + h) {
            return false;
        }
        let Some(b) = self.shape_byte_at(x_mm, y_mm) else { return false };
        self.shape_ed.move_to(b, extend);
        true
    }

    /// Up and Down in the text of a shape: the line above or below, at the same place across
    pub(crate) fn shape_line_move(&mut self, down: bool, extend: bool) {
        let Some(g) = self.shape_text_geom() else { return };
        let at = self.shape_ed.cursor();
        let Some((k, x)) = g.lay.caret(at, &*self.shape_adv()) else { return };
        let to = if down { k + 1 } else { k.wrapping_sub(1) };
        let n = if to < g.lay.lines.len() {
            g.lay.byte_at(to, x, &*self.shape_adv())
        } else if down {
            self.shape_ed.text().len()
        } else {
            0
        };
        self.shape_ed.move_to(n, extend);
    }

    /// Home and End in the text of a shape: the start or the end of the line the caret is on
    pub(crate) fn shape_line_edge(&mut self, end: bool, extend: bool) {
        let Some(g) = self.shape_text_geom() else { return };
        let Some((k, _)) = g.lay.caret(self.shape_ed.cursor(), &*self.shape_adv()) else { return };
        let l = &g.lay.lines[k];
        let n = if end { g.lay.byte_at(k, f32::MAX, &*self.shape_adv()) } else { l.byte0 };
        self.shape_ed.move_to(n, extend);
    }
}

impl Writer {
    /// With the document protected for filling in forms, the caret at the end of a field stays
    /// there for Right and End (the field is the only place that can be typed in)
    pub(crate) fn field_end_holds_caret(&self) -> bool {
        if self.prot_mode() != Some("forms") || self.target != Target::Body || self.ed.has_selection() {
            return false;
        }
        let pos = self.ed.cursor();
        self.doc.sdt_range_at(pos).is_some_and(|r| r.end == pos && r.start < r.end)
    }

    /// The caret stands behind a field (text, combo, drop-down, date …) of the body: arms the
    /// look the next typed text takes, which is the look of the field without the field, so
    /// what is typed stands outside it. True when the caret is at the end of the field and it
    /// was not armed before. A check box or a radio button needs nothing: typing next to it is
    /// always outside (the engine does that)
    pub(crate) fn sdt_step_out(&mut self) -> bool {
        if self.target != Target::Body || self.ed.has_selection() || self.view_only {
            return false;
        }
        let pos = self.ed.cursor();
        if self.pending_here().is_some_and(|p| p.tpl.fmt.sdt.is_none()) {
            return false;
        }
        let Some(range) = self.doc.sdt_range_at(pos).filter(|r| r.end == pos && r.start < r.end) else {
            return false;
        };
        let Some(mut tpl) = self.doc.run_at_pos(pos).cloned() else { return false };
        if !tpl.fmt.sdt.as_deref().is_some_and(|s| {
            !matches!(s.kind, typeset::SdtKind::Checkbox | typeset::SdtKind::Radio)
        }) {
            return false;
        }
        let _ = range;
        tpl.text.clear();
        tpl.fmt.sdt = None;
        tpl.fmt.sdt_raw = None;
        self.pending_fmt = Some(fmtscope::PendingFmt { target: self.target, hf: self.hf_edit.is_some(), pos, len0: self.ed.text().len(), tpl });
        true
    }
}

/// A paragraph of the text of a shape as a paragraph of a document, so that a copy inside a shape
/// and between a shape and the body is one kind of piece (a `typeset::Fragment`)
fn shape_paragraphs(sp: &book::SheetShape) -> Vec<typeset::Paragraph> {
    let tf = &sp.text_fmt;
    sp.paras_or_plain()
        .iter()
        .map(|p| {
            let mut q = typeset::Paragraph::default();
            q.align = match p.align.unwrap_or(tf.align) {
                book::HAlign::Center => Align::Center,
                book::HAlign::Right => Align::Right,
                book::HAlign::Justify => Align::Justify,
                _ => Align::Left,
            };
            q.list = match p.bullet.unwrap_or(tf.bullet.map(Some).unwrap_or(None)) {
                Some(false) => typeset::ListKind::Bullet,
                Some(true) => typeset::ListKind::Number,
                None => typeset::ListKind::None,
            };
            for r in &p.runs {
                let l = book::RunLook::of(tf, r);
                let mut run = run_of(&l);
                run.text = r.text.clone();
                run.fmt.superscript = l.sup;
                run.fmt.subscript = l.sub;
                q.runs.push(run);
            }
            if q.runs.is_empty() {
                q.runs.push(typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() });
            }
            q
        })
        .collect()
}

/// The look a run of a copied piece gives to letters of a shape
fn rich_of(r: &typeset::Run) -> RichRun {
    RichRun {
        text: String::new(),
        font: r.font.clone(),
        size_pt: r.size_pt,
        bold: Some(r.fmt.bold),
        italic: Some(r.fmt.italic),
        color: r.fmt.color.clone(),
        vert: Some(if r.fmt.superscript {
            book::RunPosition::Superscript
        } else if r.fmt.subscript {
            book::RunPosition::Subscript
        } else {
            book::RunPosition::Baseline
        }),
        underline: Some(r.fmt.underline),
        strike: Some(r.fmt.strike),
    }
}

impl Writer {
    /// The selected text of the shape or text box being typed in, as text and a piece with its
    /// looks (Copy and Cut). `None` when the text of the box cannot be matched with its paragraphs
    pub(crate) fn shape_selection_fragment(&self) -> Option<(String, typeset::Fragment)> {
        let i = self.shape_text?;
        let sel = self.shape_ed.selection();
        let text = self.shape_ed.text().get(sel.clone())?.to_string();
        let paras: Vec<typeset::Paragraph> = if self.box_text {
            let (_, blocks) = self.box_shape()?;
            let ps: Vec<typeset::Paragraph> = box_paragraphs(&blocks).into_iter().cloned().collect();
            let joined: Vec<String> = ps.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
            if joined.join("\n") != self.shape_ed.text() {
                return None;
            }
            ps
        } else {
            shape_paragraphs(&self.doc.shapes.get(i)?.look)
        };
        let frag = typeset::fragment_in(paras.iter(), sel);
        (frag.text() == text).then_some((text, frag))
    }

    /// The look of the letter before byte `at` of the text box being typed in (the first letter
    /// when `at` is 0), as the page draws it
    fn box_look_before(&self, at: usize) -> Option<book::RunLook> {
        let (lay, _) = self.box_layout()?;
        let back = at.saturating_sub(1);
        let mut first = None;
        for l in &lay.lines {
            for sg in &l.segs {
                first.get_or_insert(&sg.look);
                if sg.byte0 <= back && back < sg.byte0 + sg.text.len().max(1) {
                    return Some(sg.look.clone());
                }
            }
        }
        first.cloned()
    }

    /// Text that was pasted at byte `at` of the shape or text box being typed in takes the looks of
    /// the piece that was copied: the looks of the letters, and, for the paragraphs the paste
    /// started, their alignment and list. One change of the document with the paste itself
    pub(crate) fn shape_paste_looks(&mut self, at: usize, frag: &typeset::Fragment, into_empty: bool) {
        let Some(i) = self.shape_text else { return };
        let text = self.shape_ed.text().to_string();
        if text.get(at..at + frag.text().len()) != Some(frag.text().as_str()) {
            return;
        }
        let n = frag.paras.len();
        let mut pos = at;
        let mut spans: Vec<(usize, usize, &typeset::Run)> = Vec::new();
        let mut paras: Vec<(&typeset::Paragraph, usize, usize)> = Vec::new();
        for (k, fp) in frag.paras.iter().enumerate() {
            let start = pos;
            for r in &fp.runs {
                let e = pos + r.text.len();
                if e > pos {
                    spans.push((pos, e, r));
                }
                pos = e;
            }
            let at_head = at == 0 || text.as_bytes()[at - 1] == b'\n';
            let with = if k == 0 { frag.starts_at_head && (into_empty || (at_head && n > 1)) } else { k < n - 1 || frag.ends_at_tail };
            if with {
                paras.push((fp, start, pos));
            }
            pos += 1;
        }
        if !self.box_text {
            let sp = &mut self.doc.shapes[i].look;
            let mut flat = Flat::of(sp);
            if flat.text() != text {
                return;
            }
            for (a, b, r) in &spans {
                let (ca, cb) = (flat.char_index(*a), flat.char_index(*b));
                let props = rich_of(r);
                for c in flat.chars[ca..cb].iter_mut().filter(|c| c.0 != '\n') {
                    c.1 = props.clone();
                }
            }
            for (fp, a, _) in &paras {
                let k = flat.para_of(*a);
                if let Some(pp) = flat.para_props.get_mut(k) {
                    pp.0 = Some(match fp.align {
                        Align::Center => book::HAlign::Center,
                        Align::Right => book::HAlign::Right,
                        Align::Justify | Align::Distribute => book::HAlign::Justify,
                        Align::Left => book::HAlign::Left,
                    });
                    pp.1 = match fp.list {
                        typeset::ListKind::None => None,
                        typeset::ListKind::Bullet => Some(Some(false)),
                        typeset::ListKind::Number => Some(Some(true)),
                    };
                }
            }
            sp.set_paras(flat.paras());
            self.dirty = true;
            self.relayout_keep();
            return;
        }
        // A text box of a file: the changes are made on the XML of its paragraphs
        let base = self.box_look_before(at);
        let mut jobs: Vec<typeset::BoxFormat> = Vec::new();
        for (a, b, r) in &spans {
            let mut runs = Vec::new();
            let differs = |now: bool, was: Option<bool>| was.map_or(now, |w| w != now);
            if differs(r.fmt.bold, base.as_ref().map(|l| l.bold)) {
                runs.push(typeset::RunChange::Bold(r.fmt.bold));
            }
            if differs(r.fmt.italic, base.as_ref().map(|l| l.italic)) {
                runs.push(typeset::RunChange::Italic(r.fmt.italic));
            }
            if differs(r.fmt.underline, base.as_ref().map(|l| l.underline)) {
                runs.push(typeset::RunChange::Underline(r.fmt.underline));
            }
            if differs(r.fmt.strike, base.as_ref().map(|l| l.strike)) {
                runs.push(typeset::RunChange::Strike(r.fmt.strike));
            }
            if let Some(pt) = r.size_pt {
                if base.as_ref().is_none_or(|l| (l.size_pt - pt).abs() > 0.01) {
                    runs.push(typeset::RunChange::Size(pt));
                }
            }
            if let Some(f) = &r.font {
                if base.as_ref().is_none_or(|l| l.font.as_ref() != Some(f)) {
                    runs.push(typeset::RunChange::Font(f.clone()));
                }
            }
            if base.as_ref().map_or(r.fmt.color.is_some(), |l| l.color != r.fmt.color) {
                runs.push(typeset::RunChange::Color(r.fmt.color.clone()));
            }
            // Superscript and subscript (`w:vertAlign`, 17.3.2.42)
            let (sup, sub) = (r.fmt.superscript, r.fmt.subscript);
            if base.as_ref().map_or(sup || sub, |l| (l.sup, l.sub) != (sup, sub)) {
                runs.push(typeset::RunChange::VertAlign(if sup { "superscript" } else if sub { "subscript" } else { "baseline" }));
            }
            if !runs.is_empty() {
                jobs.push(typeset::BoxFormat { from: char_at(&text, *a), to: char_at(&text, *b), runs, align: None, list: None });
            }
        }
        for (fp, a, b) in &paras {
            let word = match fp.align {
                Align::Center => "center",
                Align::Right => "right",
                Align::Justify | Align::Distribute => "both",
                Align::Left => "left",
            };
            let list = match fp.list {
                typeset::ListKind::None => typeset::BoxList::Off,
                kind => typeset::BoxList::On {
                    num_id: fp.list_id.filter(|n| !typeset::is_own_list_id(*n)).unwrap_or(if kind == typeset::ListKind::Number { 2 } else { 1 }),
                    level: fp.list_level.map_or(fp.indent.min(8), |l| l.level),
                },
            };
            jobs.push(typeset::BoxFormat { from: char_at(&text, *a), to: char_at(&text, *b), runs: Vec::new(), align: Some(word), list: Some(list) });
        }
        if jobs.is_empty() {
            return;
        }
        for j in jobs {
            self.box_format_now(j);
        }
        self.dirty = true;
        self.relayout_keep();
    }
}
